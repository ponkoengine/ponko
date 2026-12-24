//! Levels of detail of a whole glTF file read as one mesh (`load_mesh`,
//! `load_mesh_levels`): the levels authored in the file, the levels `ponko
//! cook` made of each primitive, and further levels that leave out the
//! parts too small to see.
//!
//! Authored levels are found three ways, the first that applies to a node
//! winning:
//! - `MSFT_lod` on a node: its `ids` are the cheaper versions of it, most
//!   detailed first, with the `MSFT_screencoverage` of its `extras` (read
//!   as screen heights) for where they switch.
//! - `ponko:lod` on a node (the scene convention, see `gltf_props`): its
//!   children with meshes, by name, are its levels, switching at the screen
//!   heights it gives.
//! - Siblings named `<name>_LOD0`, `<name>_LOD1`, ... (any case): the
//!   levels of `<name>`, by number.
//!
//! Only the first level of a group is part of the full mesh. A level
//! without a screen height to switch at is measured: its error is how far
//! its corners are from the first level's surface, and the first level's
//! from its surface.

use std::ops::Range;

use glam::Vec3;
use serde_json::Value;

use super::MeshData;
use super::gltf::LoadedLevel;
use super::lod::MeshLevels;

/// A node of a level-of-detail group: the group (an index into
/// [`Authored::groups`]) and the level.
pub(crate) type Tag = Option<(u32, u32)>;

/// A group of authored levels.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Group {
    /// How many levels it has, the first included.
    pub levels: u32,
    /// The screen height each level is used down to, when the file gives
    /// them (as `LodLevel::screen_height`).
    pub heights: Option<Vec<f32>>,
}

/// The level-of-detail groups a file authors.
#[derive(Debug, Default)]
pub(crate) struct Authored {
    pub groups: Vec<Group>,
    /// Each node's tag where it starts a level (its children follow it).
    pub tag_of: Vec<Tag>,
    /// The cheaper versions of a node with `MSFT_lod`, outside the scene's
    /// tree: walked in its place, each with its tag.
    pub lower: Vec<Vec<(usize, Tag)>>,
}

/// The level a node's name gives it: `Tree_LOD2` is level 2 of `Tree`.
fn named_level(name: &str) -> Option<(&str, u32)> {
    let at = name.len().checked_sub(1)?;
    let digits = name.bytes().rev().take_while(u8::is_ascii_digit).count();
    if digits == 0 || digits > 4 {
        return None;
    }
    let stem = &name[..=at - digits];
    let base = stem.len().checked_sub(4)?;
    if !stem.is_char_boundary(base) || !stem[base..].eq_ignore_ascii_case("_lod") || base == 0 {
        return None;
    }
    Some((&stem[..base], name[at + 1 - digits..].parse().ok()?))
}

/// Screen heights from JSON: a list of numbers from 0 to 1, going down
/// (or a string holding one, as some exporters write custom properties).
fn heights(value: &Value) -> Option<Vec<f32>> {
    let parsed;
    let value = match value {
        Value::String(text) => {
            parsed = serde_json::from_str::<Value>(text).ok()?;
            &parsed
        }
        v => v,
    };
    let list: Option<Vec<f32>> = value
        .as_array()?
        .iter()
        .map(|v| v.as_f64().map(|h| h as f32).filter(|h| (0.0..=1.0).contains(h)))
        .collect();
    list.filter(|l| !l.is_empty() && l.windows(2).all(|w| w[1] <= w[0]))
}

impl Authored {
    /// Finds the groups of the file whose JSON is `json`, with `parents`
    /// giving each node's parent (scene roots and nodes outside the
    /// scene's tree have none) and `meshes` whether a node has a mesh.
    pub(crate) fn find(json: &Value, roots: &[usize], parents: &[Option<usize>], meshes: &[bool]) -> Self {
        let count = parents.len();
        let mut found = Self {
            groups: Vec::new(),
            tag_of: vec![None; count],
            lower: vec![Vec::new(); count],
        };
        let node = |i: usize| &json["nodes"][i];
        for i in 0..count {
            let ids: Vec<usize> = node(i)["extensions"]["MSFT_lod"]["ids"]
                .as_array()
                .map(|ids| ids.iter().filter_map(|v| v.as_u64()).map(|v| v as usize).collect())
                .unwrap_or_default();
            if ids.is_empty() || ids.iter().any(|&id| id >= count || id == i) || found.tag_of[i].is_some() {
                continue;
            }
            let g = found.groups.len() as u32;
            found.groups.push(Group {
                levels: ids.len() as u32 + 1,
                heights: heights(&node(i)["extras"]["MSFT_screencoverage"]),
            });
            found.tag_of[i] = Some((g, 0));
            found.lower[i] = ids
                .iter()
                .enumerate()
                .map(|(k, &id)| (id, Some((g, k as u32 + 1))))
                .collect();
        }
        for i in 0..count {
            let extras = &node(i)["extras"];
            let Some(h) = heights(&extras["ponko:lod"]).or_else(|| heights(&extras["ponko"]["lod"])) else {
                continue;
            };
            // The shapes of a `children` collider aren't levels.
            let property = |n: usize, key: &str| {
                let extras = &node(n)["extras"];
                let value = extras[format!("ponko:{key}")].as_str();
                value.or_else(|| extras["ponko"][key].as_str()).map(str::to_string)
            };
            let has_parts = property(i, "collider").as_deref() == Some("children");
            let is_part = |c: usize| {
                let name = node(c)["name"].as_str().unwrap_or_default();
                has_parts && (property(c, "collider").is_some() || super::gltf_parts::named_shape(name, true).is_some())
            };
            let mut children: Vec<(usize, String)> = (0..count)
                .filter(|&c| parents[c] == Some(i) && meshes[c] && found.tag_of[c].is_none() && !is_part(c))
                .map(|c| (c, node(c)["name"].as_str().unwrap_or_default().to_string()))
                .collect();
            if children.len() < 2 {
                continue;
            }
            children.sort_by(|a, b| a.1.cmp(&b.1));
            let g = found.groups.len() as u32;
            found.groups.push(Group {
                levels: children.len() as u32,
                heights: Some(h),
            });
            for (k, (c, _)) in children.into_iter().enumerate() {
                found.tag_of[c] = Some((g, k as u32));
            }
        }
        // Siblings by name: the scene's roots together, then each node's children.
        let mut families: Vec<Vec<usize>> = vec![roots.to_vec()];
        families.extend((0..count).map(|p| (0..count).filter(|&c| parents[c] == Some(p)).collect()));
        for family in families {
            let mut named: Vec<(&str, u32, usize)> = family
                .iter()
                .filter(|&&c| found.tag_of[c].is_none())
                .filter_map(|&c| node(c)["name"].as_str().and_then(named_level).map(|(s, l)| (s, l, c)))
                .collect();
            named.sort();
            for set in named.chunk_by(|a, b| a.0.eq_ignore_ascii_case(b.0)) {
                if set.len() < 2 {
                    continue;
                }
                let g = found.groups.len() as u32;
                found.groups.push(Group {
                    levels: set.len() as u32,
                    heights: None,
                });
                for (k, &(_, _, c)) in set.iter().enumerate() {
                    found.tag_of[c] = Some((g, k as u32));
                }
            }
        }
        found
    }
}

/// One primitive as a file is walked: the material (an index into the
/// walk's materials) whose corners it is in, its triangles there, the
/// levels `ponko cook` made of it, its authored level and its size.
pub(crate) struct Prim {
    pub at: usize,
    pub indices: Vec<u32>,
    pub cooked: Vec<(Vec<u32>, f32)>,
    pub tag: Tag,
    /// The largest side of the box round its corners, in the file's space.
    pub extent: f32,
}

/// The largest side of the box round `points`.
pub(crate) fn extent_of(points: impl Iterator<Item = Vec3>) -> f32 {
    let (lo, hi) = points.fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| {
        (lo.min(p), hi.max(p))
    });
    if lo.x > hi.x { 0.0 } else { (hi - lo).max_element() }
}

/// A level being planned: the primitives it draws (an index into the
/// primitives, and which of their triangle lists), and its error.
struct Planned {
    drawn: Vec<(usize, Option<usize>)>,
    error: f32,
}

/// A share of a level's triangles that a level leaving out small parts
/// must save over the one before, as `ponko cook` stops at.
const SAVES: f64 = 0.1;

/// The levels of detail of a walked file whose primitives are `prims`, in
/// `materials` (each material's corners), the file's `groups` authored:
/// its authored levels if it has any, else those `ponko cook` made; in
/// each, the parts no larger than its error left out; then further levels
/// leaving out larger parts, while that saves a tenth of the triangles,
/// up to parts smaller than half the model's size. Never the largest part. The
/// indices are into the materials' corners placed one after another, as
/// `merge_by_material` places them.
pub(crate) fn plan(materials: &[(usize, MeshData)], prims: &[Prim], groups: &[Group]) -> Vec<LoadedLevel> {
    let full: Vec<usize> = (0..prims.len())
        .filter(|&p| prims[p].tag.is_none_or(|t| t.1 == 0))
        .collect();
    if full.is_empty() {
        return Vec::new();
    }
    let authored = prims.iter().any(|p| p.tag.is_some_and(|t| t.1 > 0));
    let positions = |p: &Prim, list: Option<usize>| -> Vec<[Vec3; 3]> {
        let indices = match list {
            Some(k) => &p.cooked[k].0,
            None => &p.indices,
        };
        let corners = &materials[p.at].1.positions;
        indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| t.map(|i| corners[i as usize]))
            .collect()
    };
    let size = extent_of(full.iter().flat_map(|&p| positions(&prims[p], None)).flatten());
    let mut levels: Vec<Planned> = Vec::new();
    if authored {
        // Each group's error at each of its levels.
        let errors: Vec<Vec<f32>> = groups
            .iter()
            .enumerate()
            .map(|(g, group)| {
                let of = |level: u32| -> Vec<[Vec3; 3]> {
                    prims
                        .iter()
                        .filter(|p| p.tag == Some((g as u32, level)))
                        .flat_map(|p| positions(p, None))
                        .collect()
                };
                let first = of(0);
                let own = extent_of(first.iter().flatten().copied());
                (0..group.levels)
                    .map(|level| match (level, &group.heights) {
                        (0, _) => 0.0,
                        (l, Some(h)) if h.len() >= l as usize => {
                            let height = h[l as usize - 1];
                            if height > 0.0 {
                                own / (height * MeshLevels::SCREEN_LINES)
                            } else {
                                f32::INFINITY
                            }
                        }
                        (l, _) => surface_gap(&of(l), &first),
                    })
                    .collect()
            })
            .collect();
        let count = groups.iter().map(|g| g.levels).max().unwrap_or(1);
        for level in 1..count {
            let mut error = 0.0f32;
            let drawn = (0..prims.len())
                .filter(|&p| match prims[p].tag {
                    None => true,
                    Some((g, l)) => {
                        let shown = level.min(groups[g as usize].levels - 1);
                        error = error.max(errors[g as usize][shown as usize]);
                        l == shown
                    }
                })
                .map(|p| (p, None))
                .collect();
            levels.push(Planned { drawn, error });
        }
    } else {
        let count = full.iter().map(|&p| prims[p].cooked.len()).max().unwrap_or(0);
        for k in 0..count {
            let mut error = 0.0f32;
            let drawn = full
                .iter()
                .map(|&p| {
                    let cooked = &prims[p].cooked;
                    let list = (!cooked.is_empty()).then(|| k.min(cooked.len() - 1));
                    if let Some(l) = list {
                        error = error.max(cooked[l].1);
                    }
                    (p, list)
                })
                .collect();
            levels.push(Planned { drawn, error });
        }
    }
    let triangles = |drawn: &[(usize, Option<usize>)]| -> usize {
        drawn
            .iter()
            .map(|&(p, list)| match list {
                Some(k) => prims[p].cooked[k].0.len() / 3,
                None => prims[p].indices.len() / 3,
            })
            .sum()
    };
    // The parts a level's error covers go; the largest part always stays.
    let leave_out = |drawn: &mut Vec<(usize, Option<usize>)>, error: f32| {
        let Some(largest) = drawn
            .iter()
            .map(|d| d.0)
            .max_by(|&a, &b| prims[a].extent.total_cmp(&prims[b].extent))
        else {
            return;
        };
        drawn.retain(|&(p, _)| p == largest || prims[p].extent > error);
    };
    for level in &mut levels {
        leave_out(&mut level.drawn, level.error);
    }
    // Then levels leaving out ever larger parts.
    let mut last = match levels.last() {
        Some(l) => Planned {
            drawn: l.drawn.clone(),
            error: l.error,
        },
        None => Planned {
            drawn: full.iter().map(|&p| (p, None)).collect(),
            error: 0.0,
        },
    };
    let cap = size / 2.0;
    loop {
        let before = triangles(&last.drawn);
        let smallest = last
            .drawn
            .iter()
            .map(|d| prims[d.0].extent)
            .fold(f32::INFINITY, f32::min);
        let mut cut = (2.0 * last.error).max(smallest);
        let mut kept = last.drawn.clone();
        while cut < cap {
            kept.clone_from(&last.drawn);
            leave_out(&mut kept, cut);
            if (before - triangles(&kept)) as f64 >= SAVES * before as f64 {
                break;
            }
            cut *= 2.0;
        }
        if cut >= cap || kept.len() == last.drawn.len() {
            break;
        }
        last = Planned {
            drawn: kept,
            error: cut,
        };
        levels.push(Planned {
            drawn: last.drawn.clone(),
            error: cut,
        });
    }
    levels
        .into_iter()
        .map(|planned| {
            let mut level = LoadedLevel {
                indices: Vec::new(),
                parts: Vec::with_capacity(materials.len()),
                error: planned.error,
            };
            let mut base = 0u32;
            for (at, (material, data)) in materials.iter().enumerate() {
                let first = level.indices.len() as u32;
                for &(p, list) in planned.drawn.iter().filter(|d| prims[d.0].at == at) {
                    let indices = match list {
                        Some(k) => &prims[p].cooked[k].0,
                        None => &prims[p].indices,
                    };
                    level.indices.extend(indices.iter().map(|i| i + base));
                }
                let end = level.indices.len() as u32;
                if end > first {
                    level.parts.push((first..end, *material));
                }
                base += data.positions.len() as u32;
            }
            level
        })
        .collect()
}

/// How far apart two surfaces of triangles are: the farthest any corner of
/// either is from the other's triangles (0 when either has none).
pub(crate) fn surface_gap(a: &[[Vec3; 3]], b: &[[Vec3; 3]]) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let one_way = |from: &[[Vec3; 3]], to: &[[Vec3; 3]]| {
        let grid = Grid::new(to);
        from.iter().flatten().map(|&p| grid.distance(p)).fold(0.0, f32::max)
    };
    one_way(a, b).max(one_way(b, a))
}

/// Triangles sorted into a grid of cubes, for the nearest one to a point.
struct Grid<'a> {
    triangles: &'a [[Vec3; 3]],
    min: Vec3,
    cell: f32,
    dims: [usize; 3],
    /// Each cube's triangles: `items[starts[c]..starts[c + 1]]`.
    starts: Vec<u32>,
    items: Vec<u32>,
}

impl<'a> Grid<'a> {
    fn new(triangles: &'a [[Vec3; 3]]) -> Self {
        let (min, max) = triangles
            .iter()
            .flatten()
            .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| {
                (lo.min(*p), hi.max(*p))
            });
        let span = (max - min).max(Vec3::splat(1e-6));
        // About two triangles a cube, at most 64 cubes a side.
        let cell = ((span.x * span.y * span.z) / (triangles.len() as f32 * 0.5).max(1.0))
            .cbrt()
            .max(span.max_element() / 64.0);
        let dims = ((span / cell).ceil().as_uvec3().max(glam::UVec3::ONE))
            .to_array()
            .map(|d| d as usize);
        let cube = |p: Vec3| -> [usize; 3] {
            let c = ((p - min) / cell).floor();
            [0, 1, 2].map(|k| (c[k].max(0.0) as usize).min(dims[k] - 1))
        };
        let index = |c: [usize; 3]| (c[2] * dims[1] + c[1]) * dims[0] + c[0];
        let cubes = dims[0] * dims[1] * dims[2];
        let mut counts = vec![0u32; cubes + 1];
        let span_of = |t: &[Vec3; 3]| {
            let lo = cube(t[0].min(t[1]).min(t[2]));
            let hi = cube(t[0].max(t[1]).max(t[2]));
            (lo, hi)
        };
        let each = |t: &[Vec3; 3], f: &mut dyn FnMut(usize)| {
            let (lo, hi) = span_of(t);
            for z in lo[2]..=hi[2] {
                for y in lo[1]..=hi[1] {
                    for x in lo[0]..=hi[0] {
                        f(index([x, y, z]));
                    }
                }
            }
        };
        for t in triangles {
            each(t, &mut |c| counts[c + 1] += 1);
        }
        for c in 0..cubes {
            counts[c + 1] += counts[c];
        }
        let mut fill = counts.clone();
        let mut items = vec![0u32; counts[cubes] as usize];
        for (i, t) in triangles.iter().enumerate() {
            each(t, &mut |c| {
                items[fill[c] as usize] = i as u32;
                fill[c] += 1;
            });
        }
        Self {
            triangles,
            min,
            cell,
            dims,
            starts: counts,
            items,
        }
    }

    /// The distance from `p` to the nearest triangle.
    fn distance(&self, p: Vec3) -> f32 {
        let c = ((p - self.min) / self.cell).floor();
        let at = [0, 1, 2].map(|k| (c[k].max(0.0) as usize).min(self.dims[k] - 1));
        // How far outside the grid the point is: rings closer than that hold nothing new.
        let outside = (self.min - p)
            .max(p - (self.min + self.cell * Vec3::new(self.dims[0] as f32, self.dims[1] as f32, self.dims[2] as f32)))
            .max(Vec3::ZERO)
            .length();
        let mut best = f32::INFINITY;
        let most = self.dims.iter().copied().max().unwrap_or(1);
        for ring in 0..=most {
            let r = ring as isize;
            let range = |k: usize| -> Range<isize> {
                let lo = (at[k] as isize - r).max(0);
                let hi = (at[k] as isize + r).min(self.dims[k] as isize - 1);
                lo..hi + 1
            };
            for z in range(2) {
                for y in range(1) {
                    for x in range(0) {
                        let on_ring = [x, y, z].iter().zip(at).any(|(&v, a)| (v - a as isize).abs() == r);
                        if !on_ring {
                            continue;
                        }
                        let i = (z as usize * self.dims[1] + y as usize) * self.dims[0] + x as usize;
                        for &t in &self.items[self.starts[i] as usize..self.starts[i + 1] as usize] {
                            best = best.min(point_triangle(p, &self.triangles[t as usize]));
                        }
                    }
                }
            }
            // Anything not yet seen is at least this far.
            if best <= ring as f32 * self.cell + outside {
                break;
            }
        }
        best
    }
}

/// The distance from `p` to triangle `t` (Ericson, "Real-Time Collision
/// Detection", 5.1.5).
fn point_triangle(p: Vec3, [a, b, c]: &[Vec3; 3]) -> f32 {
    let (a, b, c) = (*a, *b, *c);
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return p.distance(a);
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return p.distance(b);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return p.distance(a + ab * v);
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return p.distance(c);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return p.distance(a + ac * w);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return p.distance(b + (c - b) * w);
    }
    let denom = 1.0 / (va + vb + vc);
    if !denom.is_finite() {
        // A degenerate triangle: its corners.
        return p.distance(a).min(p.distance(b)).min(p.distance(c));
    }
    let (v, w) = (vb * denom, vc * denom);
    p.distance(a + ab * v + ac * w)
}

/// glTF files of several meshes made in code, for the tests of levels.
#[cfg(test)]
pub(crate) mod scene_files {
    use serde_json::{Value, json};

    use crate::render::MeshData;

    /// A file being built: its meshes (one primitive each) and materials.
    #[derive(Default)]
    pub(crate) struct SceneFile {
        bytes: Vec<u8>,
        views: Vec<Value>,
        accessors: Vec<Value>,
        meshes: Vec<Value>,
        materials: Vec<Value>,
    }

    fn base64(bytes: &[u8]) -> String {
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
            let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
            for k in 0..4 {
                if k <= chunk.len() {
                    out.push(alphabet[((n >> (18 - 6 * k)) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    impl SceneFile {
        /// A material of base colour `rgb`: its index.
        pub(crate) fn material(&mut self, rgb: [f32; 3]) -> usize {
            self.materials.push(json!({ "pbrMetallicRoughness": {
                "baseColorFactor": [rgb[0], rgb[1], rgb[2], 1.0], "metallicFactor": 0.0 } }));
            self.materials.len() - 1
        }

        fn view(&mut self, data: &[u8]) -> usize {
            while !self.bytes.len().is_multiple_of(4) {
                self.bytes.push(0);
            }
            self.views
                .push(json!({ "buffer": 0, "byteOffset": self.bytes.len(), "byteLength": data.len() }));
            self.bytes.extend_from_slice(data);
            self.views.len() - 1
        }

        /// A mesh of `data`'s positions, normals and triangles in
        /// `material`: its index.
        pub(crate) fn mesh(&mut self, data: &MeshData, material: usize) -> usize {
            let floats = |v: &[glam::Vec3]| -> Vec<u8> {
                v.iter().flat_map(|p| p.to_array()).flat_map(f32::to_le_bytes).collect()
            };
            let (lo, hi) = data
                .positions
                .iter()
                .fold((glam::Vec3::INFINITY, glam::Vec3::NEG_INFINITY), |(lo, hi), p| {
                    (lo.min(*p), hi.max(*p))
                });
            let positions = self.view(&floats(&data.positions));
            let normals = self.view(&floats(&data.normals));
            let indices: Vec<u8> = data.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
            let indices = self.view(&indices);
            let n = data.positions.len();
            let first = self.accessors.len();
            self.accessors.push(
                json!({ "bufferView": positions, "componentType": 5126, "count": n, "type": "VEC3",
                "min": lo.to_array(), "max": hi.to_array() }),
            );
            self.accessors
                .push(json!({ "bufferView": normals, "componentType": 5126, "count": n, "type": "VEC3" }));
            self.accessors.push(
                json!({ "bufferView": indices, "componentType": 5125, "count": data.indices.len(), "type": "SCALAR" }),
            );
            self.meshes.push(
                json!({ "primitives": [{ "attributes": { "POSITION": first, "NORMAL": first + 1 },
                "indices": first + 2, "material": material }] }),
            );
            self.meshes.len() - 1
        }

        /// The `.gltf` file of `nodes`, the scene's roots being `roots`.
        pub(crate) fn file(&self, nodes: Value, roots: &[usize]) -> String {
            let uri = format!("data:application/octet-stream;base64,{}", base64(&self.bytes));
            json!({
                "asset": { "version": "2.0" },
                "extensionsUsed": ["MSFT_lod"],
                "scene": 0,
                "scenes": [{ "nodes": roots }],
                "nodes": nodes,
                "meshes": self.meshes,
                "materials": self.materials,
                "buffers": [{ "byteLength": self.bytes.len(), "uri": uri }],
                "bufferViews": self.views,
                "accessors": self.accessors,
            })
            .to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    use super::scene_files::SceneFile;
    use crate::render::MeshData;

    fn load(file: &str) -> super::super::gltf::Loaded {
        super::super::gltf::load("scene.gltf", file.as_bytes(), &mut |f| Err(f.to_string()), &|_| false).unwrap()
    }

    fn triangles(level: &LoadedLevel) -> usize {
        level.indices.len() / 3
    }

    /// A vehicle of a 4 m body, four wheels 0.7 m across and thirty
    /// bolts 3 cm across, each its own node.
    fn vehicle(named: bool) -> (String, [usize; 3]) {
        let mut file = SceneFile::default();
        let paint = file.material([0.8, 0.1, 0.1]);
        let rubber = file.material([0.05, 0.05, 0.05]);
        let body = MeshData::cube(4.0);
        let wheel = MeshData::sphere(0.35, 12);
        let bolt = MeshData::cube(0.03);
        let tris = [body.indices.len() / 3, wheel.indices.len() / 3, bolt.indices.len() / 3];
        let meshes = [
            file.mesh(&body, paint),
            file.mesh(&wheel, rubber),
            file.mesh(&bolt, paint),
        ];
        let mut nodes = vec![json!({ "name": "Body", "mesh": meshes[0] })];
        for k in 0..4 {
            let at = [
                if k % 2 == 0 { -1.5 } else { 1.5 },
                -1.6,
                if k < 2 { -1.5 } else { 1.5 },
            ];
            nodes.push(json!({ "name": if named { format!("Wheel{k}") } else { String::new() }, "mesh": meshes[1], "translation": at }));
        }
        for k in 0..30 {
            nodes.push(json!({ "mesh": meshes[2], "translation": [k as f32 * 0.1 - 1.5, 2.0, 0.0] }));
        }
        let roots: Vec<usize> = (0..nodes.len()).collect();
        (file.file(Value::Array(nodes), &roots), tris)
    }

    #[test]
    fn a_model_of_parts_leaves_out_its_small_parts_at_far_levels() {
        let (file, [body, wheel, bolt]) = vehicle(true);
        let loaded = load(&file);
        assert_eq!(
            loaded.data.indices.len() / 3,
            body + 4 * wheel + 30 * bolt,
            "the full mesh has every part"
        );
        assert_eq!(loaded.levels.len(), 2, "without the bolts, then the body alone");
        let [no_bolts, body_only] = &loaded.levels[..] else {
            unreachable!()
        };
        assert_eq!(triangles(no_bolts), body + 4 * wheel);
        assert!(
            (no_bolts.error - 0.03).abs() < 1e-4,
            "a bolt's size: {}",
            no_bolts.error
        );
        assert_eq!(triangles(body_only), body);
        assert!(
            (body_only.error - 0.7).abs() < 1e-3,
            "a wheel's size: {}",
            body_only.error
        );
        // The body alone draws with its own material only.
        assert_eq!(body_only.parts.len(), 1);
    }

    #[test]
    fn a_model_of_one_part_has_no_levels_to_leave_out() {
        let mut file = SceneFile::default();
        let paint = file.material([0.8, 0.1, 0.1]);
        let body = file.mesh(&MeshData::cube(4.0), paint);
        let file = file.file(
            json!([{ "mesh": body }, { "mesh": body, "translation": [4, 0, 0] }]),
            &[0, 1],
        );
        assert!(
            load(&file).levels.is_empty(),
            "two halves of the model: neither is small"
        );
    }

    /// Three versions of a ball: fine, coarse and a box, as nodes named
    /// by `names`.
    fn three_balls(names: [&str; 3]) -> (String, [usize; 3]) {
        let mut file = SceneFile::default();
        let stone = file.material([0.5, 0.5, 0.5]);
        let shapes = [MeshData::sphere(1.0, 24), MeshData::sphere(1.0, 8), MeshData::cube(2.0)];
        let tris = shapes.each_ref().map(|m| m.indices.len() / 3);
        let meshes: Vec<usize> = shapes.iter().map(|m| file.mesh(m, stone)).collect();
        let nodes: Vec<Value> = names
            .iter()
            .zip(&meshes)
            .map(|(n, m)| json!({ "name": n, "mesh": m }))
            .collect();
        (file.file(Value::Array(nodes), &[0, 1, 2]), tris)
    }

    #[test]
    fn levels_named_lod_are_used_and_measured() {
        let (file, [fine, coarse, boxed]) = three_balls(["Ball_LOD0", "Ball_LOD1", "Ball_LOD2"]);
        let loaded = load(&file);
        assert_eq!(
            loaded.data.indices.len() / 3,
            fine,
            "only the first level is the full mesh"
        );
        assert_eq!(loaded.levels.len(), 2);
        assert_eq!(
            (triangles(&loaded.levels[0]), triangles(&loaded.levels[1])),
            (coarse, boxed)
        );
        // The coarse ball's flat faces stay close; the box's corners are
        // sqrt(3) - 1 out.
        let errors = (loaded.levels[0].error, loaded.levels[1].error);
        assert!(errors.0 > 0.0 && errors.0 < 0.15, "{errors:?}");
        assert!((errors.1 - (3f32.sqrt() - 1.0)).abs() < 0.02, "{errors:?}");
        // Negative control: other names are three parts of one mesh.
        let (file, _) = three_balls(["Ball_A", "Ball_B", "Ball_C"]);
        let loaded = load(&file);
        assert_eq!(loaded.data.indices.len() / 3, fine + coarse + boxed);
        assert!(loaded.levels.is_empty());
    }

    #[test]
    fn msft_lod_levels_stand_in_for_their_node_at_their_screen_coverage() {
        let mut file = SceneFile::default();
        let stone = file.material([0.5, 0.5, 0.5]);
        let shapes = [MeshData::sphere(1.0, 24), MeshData::sphere(1.0, 8), MeshData::cube(2.0)];
        let meshes: Vec<usize> = shapes.iter().map(|m| file.mesh(m, stone)).collect();
        let nodes = json!([
            { "name": "Rock", "mesh": meshes[0], "translation": [3, 0, 0],
              "extensions": { "MSFT_lod": { "ids": [1, 2] } }, "extras": { "MSFT_screencoverage": [0.5, 0.2, 0.01] } },
            { "name": "Rock_mid", "mesh": meshes[1], "translation": [3, 0, 0] },
            { "name": "Rock_low", "mesh": meshes[2], "translation": [3, 0, 0] },
        ]);
        let loaded = load(&file.file(nodes, &[0]));
        assert_eq!(loaded.data.indices.len(), shapes[0].indices.len());
        assert_eq!(loaded.levels.len(), 2);
        // In the node's place: under its parent, by their own transforms.
        let low = &loaded.levels[1];
        let x = low
            .indices
            .iter()
            .map(|&i| loaded.data.positions[i as usize].x)
            .fold(f32::INFINITY, f32::min);
        assert!((x - 2.0).abs() < 1e-5, "{x}");
        // Errors that switch where the coverage says: size / (height * 1080).
        let size = loaded.data.extent();
        assert!((loaded.levels[0].error - size / (0.5 * 1080.0)).abs() < 1e-6);
        assert!((loaded.levels[1].error - size / (0.2 * 1080.0)).abs() < 1e-6);
    }

    #[test]
    fn a_ponko_lod_group_is_levels_of_the_whole_model() {
        let mut file = SceneFile::default();
        let wood = file.material([0.4, 0.3, 0.2]);
        let high = file.mesh(&MeshData::sphere(1.0, 24), wood);
        let low = file.mesh(&MeshData::sphere(1.0, 6), wood);
        let nodes = json!([
            { "name": "Tree", "extras": { "ponko:lod": [0.3, 0.1] }, "children": [1, 2] },
            { "name": "b_low", "mesh": low },
            { "name": "a_high", "mesh": high },
        ]);
        let loaded = load(&file.file(nodes, &[0]));
        assert_eq!(
            loaded.data.indices.len(),
            MeshData::sphere(1.0, 24).indices.len(),
            "by name: a_high first"
        );
        assert_eq!(loaded.levels.len(), 1);
        assert!((loaded.levels[0].error - loaded.data.extent() / (0.3 * 1080.0)).abs() < 1e-6);
    }

    #[test]
    fn names_give_levels() {
        assert_eq!(named_level("Car_LOD0"), Some(("Car", 0)));
        assert_eq!(named_level("car_lod12"), Some(("car", 12)));
        assert_eq!(named_level("Tree_Lod3"), Some(("Tree", 3)));
        assert_eq!(named_level("_LOD1"), None, "no name");
        assert_eq!(named_level("Car_LOD"), None, "no number");
        assert_eq!(named_level("CarLOD1"), None);
        assert_eq!(named_level("Car_LOD1x"), None);
        assert_eq!(named_level("Ünïcödé_LOD2"), Some(("Ünïcödé", 2)));
    }

    #[test]
    fn heights_are_read_from_lists_and_text() {
        assert_eq!(heights(&json!([0.5, 0.2, 0.01])), Some(vec![0.5, 0.2, 0.01]));
        assert_eq!(heights(&json!("[0.3, 0.1]")), Some(vec![0.3, 0.1]));
        assert_eq!(heights(&json!([0.1, 0.5])), None, "going up");
        assert_eq!(heights(&json!([2.0])), None, "past a screen");
        assert_eq!(heights(&json!(null)), None);
    }

    #[test]
    fn groups_are_found_by_extension_property_and_name() {
        let doc = json!({ "nodes": [
            { "name": "Car", "extensions": { "MSFT_lod": { "ids": [1, 2] } }, "extras": { "MSFT_screencoverage": [0.4, 0.1, 0.01] } },
            { "name": "Car_mid" },
            { "name": "Car_low" },
            { "name": "Tree", "extras": { "ponko:lod": [0.3, 0.05] }, "children": [4, 5] },
            { "name": "b" },
            { "name": "a" },
            { "name": "Rock_LOD1" },
            { "name": "Rock_LOD0" },
            { "name": "Lamp_LOD0" },
        ]});
        let parents = [None, None, None, None, Some(3), Some(3), None, None, None];
        let roots = [0, 3, 6, 7, 8];
        let found = Authored::find(&doc, &roots, &parents, &[true; 9]);
        assert_eq!(found.groups.len(), 3);
        assert_eq!(found.groups[0].heights.as_deref(), Some(&[0.4, 0.1, 0.01][..]));
        assert_eq!(found.tag_of[0], Some((0, 0)));
        assert_eq!(found.lower[0], vec![(1, Some((0, 1))), (2, Some((0, 2)))]);
        // By name under the group: "a" first.
        assert_eq!((found.tag_of[5], found.tag_of[4]), (Some((1, 0)), Some((1, 1))));
        assert_eq!((found.tag_of[7], found.tag_of[6]), (Some((2, 0)), Some((2, 1))));
        assert_eq!(found.groups[2].heights, None);
        assert_eq!(found.tag_of[8], None, "a level alone is no group");
    }

    fn square(at: Vec3, side: f32) -> Vec<[Vec3; 3]> {
        let (a, b, c, d) = (
            at,
            at + Vec3::X * side,
            at + Vec3::new(side, 0.0, side),
            at + Vec3::Z * side,
        );
        vec![[a, b, c], [a, c, d]]
    }

    #[test]
    fn the_gap_between_surfaces_is_the_farthest_corner() {
        let flat = square(Vec3::ZERO, 2.0);
        assert!(surface_gap(&flat, &flat) < 1e-6);
        // Lifted by 0.25: every corner is 0.25 away.
        let lifted = square(Vec3::Y * 0.25, 2.0);
        assert!((surface_gap(&flat, &lifted) - 0.25).abs() < 1e-5);
        // A bump in the middle of a finely cut square, against the plain one.
        let mut bumpy = Vec::new();
        for i in 0..8 {
            for j in 0..8 {
                bumpy.extend(square(Vec3::new(i as f32 * 0.25, 0.0, j as f32 * 0.25), 0.25));
            }
        }
        for t in &mut bumpy {
            for p in t {
                if (p.x - 1.0).abs() < 1e-3 && (p.z - 1.0).abs() < 1e-3 {
                    p.y = 0.4;
                }
            }
        }
        let gap = surface_gap(&bumpy, &flat);
        assert!((gap - 0.4).abs() < 1e-4, "{gap}");
        // Far from the other surface, outside its grid: the flat square's
        // corner (0, 0, 2) is farthest, from (10, 0, 1).
        let away = square(Vec3::new(10.0, 0.0, 0.0), 1.0);
        assert!((surface_gap(&away, &flat) - 101f32.sqrt()).abs() < 1e-3);
    }

    #[test]
    fn points_measure_to_faces_edges_and_corners() {
        let t = [Vec3::ZERO, Vec3::X, Vec3::Y];
        assert!((point_triangle(Vec3::new(0.2, 0.2, 1.0), &t) - 1.0).abs() < 1e-6);
        assert!((point_triangle(Vec3::new(-1.0, -1.0, 0.0), &t) - 2f32.sqrt()).abs() < 1e-6);
        assert!((point_triangle(Vec3::new(0.5, -2.0, 0.0), &t) - 2.0).abs() < 1e-6);
        assert!((point_triangle(Vec3::new(1.0, 1.0, 0.0), &t) - 0.5f32.sqrt()).abs() < 1e-6);
        let flat = [Vec3::ZERO, Vec3::X, Vec3::X * 2.0];
        assert!(point_triangle(Vec3::Y, &flat).is_finite());
    }
}
