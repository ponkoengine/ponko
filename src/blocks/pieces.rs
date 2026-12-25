//! The blocks themselves: the grey ones, and those of a model file.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use glam::{Vec2, Vec3, vec2, vec3};

use crate::ctx::Ctx;
use crate::error::Error;
use crate::three::{GltfScene, Material, MaterialDesc, Mesh, MeshData};

/// The blocks every map has without a file, in a grey with lines each metre.
/// At no turn a ramp and stairs go up towards -Z, the way a camera looks, and
/// a wall stands at that side of its cell.
///
/// | Name | What it is |
/// |---|---|
/// | `cube` | the whole cell: floors and thick walls |
/// | `half` | its lower half |
/// | `floor` | a thin plate right under the cell, level with the cubes there; for [`set_floor`](super::BlockMap::set_floor) |
/// | `ramp` | from the floor to the top over one cell |
/// | `low_ramp`, `high_ramp` | the same over two cells: the lower and the upper half |
/// | `stairs` | steps of at most 25 cm, from the floor to the top; walked on as a ramp |
/// | `wall` | a thin wall along one side |
/// | `corner` | two of them |
/// | `door`, `window` | a wall with an opening |
/// | `pillar` | a column in the middle |
pub const GREY_BLOCKS: [&str; 12] = [
    "cube",
    "half",
    "floor",
    "ramp",
    "low_ramp",
    "high_ramp",
    "stairs",
    "wall",
    "corner",
    "door",
    "window",
    "pillar",
];

/// A flat piece of a surface: its corners, against the clock seen from
/// outside.
pub(super) type Face = Vec<Vec3>;

/// The six sides of a cell.
pub(super) const SIDES: [Vec3; 6] = [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z];

/// A block as it is once turned, around the middle of its lower side.
#[derive(Debug, Default)]
pub(super) struct Piece {
    /// The faces that aren't at a side of the cell.
    pub inner: Vec<Face>,
    /// Those at each of the [`SIDES`].
    pub at_side: [Vec<Face>; 6],
    /// Whether they cover all of it.
    pub full: [bool; 6],
    /// What a grey one is drawn as, if not as its faces.
    pub drawn: Vec<Face>,
    /// Whether it is a grey ramp or stairs.
    pub slope: bool,
    /// What one of a file is drawn as.
    pub look: Option<Arc<Look>>,
}

/// How a block of a model file is drawn.
#[derive(Debug)]
pub(super) struct Look {
    pub mesh: Mesh,
    pub data: MeshData,
    pub parts: Vec<(Range<u32>, Material)>,
}

/// The blocks of one kind of map, made as they are asked for.
pub(super) struct Set {
    file: String,
    size: Vec3,
    /// The objects of the file, or why there are none.
    objects: Vec<String>,
    looks: HashMap<String, Option<Arc<Look>>>,
    pieces: HashMap<(String, u8), Arc<Piece>>,
}

/// A box from `lo` to `hi`.
fn cuboid(lo: Vec3, hi: Vec3) -> Vec<Face> {
    let at = |x: f32, y: f32, z: f32| {
        let pick = |t: f32, lo: f32, hi: f32| if t > 0.0 { hi } else { lo };
        vec3(pick(x, lo.x, hi.x), pick(y, lo.y, hi.y), pick(z, lo.z, hi.z))
    };
    let side = |n: Vec3| {
        // Two directions along the side, right-handed with `n`.
        let u = if n.y == 0.0 { Vec3::Y } else { Vec3::Z };
        let v = n.cross(u);
        [-u - v, u - v, u + v, v - u]
            .map(|c| c + n)
            .map(|c| at(c.x, c.y, c.z))
            .to_vec()
    };
    SIDES.map(side).to_vec()
}

/// A solid under `tops`, places from the front (+Z) to the back with how high
/// it is there, from side to side.
fn profile(tops: &[Vec2], half: f32) -> Vec<Face> {
    let mut faces = Vec::new();
    let point = |x: f32, p: Vec2| vec3(x, p.y, p.x);
    let mut under = Vec::new();
    for pair in tops.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        faces.push(vec![point(-half, a), point(half, a), point(half, b), point(-half, b)]);
        if a.x != b.x {
            under.push([a, b]);
        }
    }
    for [a, b] in under {
        let [a0, b0] = [vec2(a.x, 0.0), vec2(b.x, 0.0)];
        let mut side: Vec<Vec2> = vec![a0, b0, b];
        if a.y > 0.0 {
            side.push(a);
        }
        faces.push(side.iter().map(|p| point(half, *p)).collect());
        faces.push(side.iter().rev().map(|p| point(-half, *p)).collect());
    }
    let (first, last) = (tops[0], tops[tops.len() - 1]);
    let down = |z: f32| vec2(z, 0.0);
    faces.push(vec![
        point(-half, down(last.x)),
        point(half, down(last.x)),
        point(half, down(first.x)),
        point(-half, down(first.x)),
    ]);
    if first.y > 0.0 {
        let (a, b) = (down(first.x), first);
        faces.push(vec![point(-half, a), point(half, a), point(half, b), point(-half, b)]);
    }
    if last.y > 0.0 {
        let (a, b) = (down(last.x), last);
        faces.push(vec![point(half, a), point(-half, a), point(-half, b), point(half, b)]);
    }
    faces
}

/// The grey block called `name` for a cell of `size`. Lengths are in metres
/// where a person's size counts.
fn grey(name: &str, size: Vec3) -> Option<Vec<Face>> {
    let half = size / 2.0;
    let (lo, hi) = (vec3(-half.x, 0.0, -half.z), vec3(half.x, size.y, half.z));
    let thick = 0.2f32.min(size.min_element() / 4.0);
    let slope = |from: f32, to: f32| profile(&[vec2(half.z, size.y * from), vec2(-half.z, size.y * to)], half.x);
    // A wall along the far side with an opening from `low` to `high`.
    let opening = |low: f32, high: f32| {
        let wide = (size.x * 0.3).min(0.6);
        let back = lo.z + thick;
        let mut faces = cuboid(lo, vec3(-wide, hi.y, back));
        faces.extend(cuboid(vec3(wide, 0.0, lo.z), vec3(hi.x, hi.y, back)));
        for (from, to) in [(0.0, low), (high, hi.y)] {
            if to > from {
                let bar = cuboid(vec3(-wide, from, lo.z), vec3(wide, to, back));
                // Its ends are in the wall.
                faces.extend(bar.into_iter().skip(2));
            }
        }
        faces
    };
    Some(match name {
        "cube" => cuboid(lo, hi),
        "half" => cuboid(lo, vec3(hi.x, half.y, hi.z)),
        // Thin, so that somebody fits under it in a cell of 2 m.
        "floor" => cuboid(vec3(lo.x, -thick / 2.0, lo.z), vec3(hi.x, 0.0, hi.z)),
        "ramp" => slope(0.0, 1.0),
        "low_ramp" => slope(0.0, 0.5),
        "high_ramp" => slope(0.5, 1.0),
        "stairs" => {
            let tops = steps(size).flat_map(|(front, back)| [front, back]);
            profile(&tops.collect::<Vec<_>>(), half.x)
        }
        "wall" => cuboid(lo, vec3(hi.x, hi.y, lo.z + thick)),
        "corner" => {
            let mut faces = cuboid(lo, vec3(hi.x, hi.y, lo.z + thick));
            let mut side = cuboid(vec3(lo.x, 0.0, lo.z + thick), vec3(lo.x + thick, hi.y, hi.z));
            // The end that touches the other wall.
            side.pop();
            faces.extend(side);
            faces
        }
        "door" => opening(0.0, (size.y * 0.95).min(2.2)),
        "window" => opening((size.y * 0.45).min(1.0), (size.y * 0.9).min(2.2)),
        "pillar" => {
            let r = (size.x.min(size.z) * 0.15).min(0.3);
            cuboid(vec3(-r, 0.0, -r), vec3(r, hi.y, r))
        }
        _ => return None,
    })
}

/// The steps of stairs, each with where it begins and where the next one
/// does.
fn steps(size: Vec3) -> impl Iterator<Item = (Vec2, Vec2)> {
    let count = (size.y / 0.25).ceil().clamp(1.0, 64.0) as usize;
    let at = move |i: usize, step: usize| {
        let part = |i: usize| i as f32 / count as f32;
        vec2(size.z * (0.5 - part(i)), size.y * part(step + 1))
    };
    (0..count).map(move |i| (at(i, i), at(i + 1, i)))
}

/// What is solid of the grey block `name`, if not what is drawn: a character
/// needs more room for its feet than a step has, so stairs are a ramp.
fn grey_solid(name: &str, size: Vec3) -> Option<Vec<Face>> {
    (name == "stairs").then(|| grey("ramp", size)).flatten()
}

/// The area of a flat face.
fn area(face: &[Vec3]) -> f32 {
    let corners = face[1..].windows(2);
    corners
        .map(|w| (w[0] - face[0]).cross(w[1] - face[0]))
        .sum::<Vec3>()
        .length()
        / 2.0
}

impl Piece {
    /// Sorts `faces`, of a block for a cell of `size` that is turned already.
    fn new(faces: Vec<Face>, size: Vec3, look: Option<Arc<Look>>) -> Self {
        let mut piece = Self {
            look,
            ..Self::default()
        };
        let half = vec3(size.x / 2.0, size.y / 2.0, size.z / 2.0);
        let near = 0.002 * size.max_element();
        let mut covered = [0.0; 6];
        for mut face in faces {
            let normal = (face[1] - face[0]).cross(face[2] - face[0]).normalize_or_zero();
            let side = SIDES.iter().position(|n| {
                let there = |p: &Vec3| ((*p - Vec3::Y * half.y).dot(*n) - half.dot(n.abs())).abs() < near;
                n.dot(normal) > 0.999 && face.iter().all(there)
            });
            let Some(side) = side else {
                piece.inner.push(face);
                continue;
            };
            // Exactly there, so that it meets the one of the next cell.
            for p in &mut face {
                let n = SIDES[side];
                *p += n * (half.dot(n.abs()) - (*p - Vec3::Y * half.y).dot(n));
            }
            covered[side] += area(&face);
            piece.at_side[side].push(face);
        }
        for (side, n) in SIDES.iter().enumerate() {
            let whole = size.element_product() / size.dot(n.abs());
            piece.full[side] = covered[side] > 0.995 * whole;
        }
        piece
    }
}

impl Set {
    /// The set of model `file`, whose objects are listed; without one, or
    /// one that can't be read, it has the grey blocks alone.
    pub fn new(ctx: &Ctx, file: &str, size: Vec3) -> (Self, Option<Error>) {
        let mut set = Self {
            file: file.to_string(),
            size,
            objects: Vec::new(),
            looks: HashMap::new(),
            pieces: HashMap::new(),
        };
        if file.is_empty() {
            return (set, None);
        }
        match GltfScene::load(ctx, file) {
            Ok(scene) => {
                let nodes = scene.nodes.into_iter();
                set.objects = nodes.filter(|n| n.mesh.is_some()).map(|n| n.name).collect();
                (set, None)
            }
            Err(e) => (set, Some(e)),
        }
    }

    fn look(&mut self, ctx: &mut Ctx, name: &str) -> Option<Arc<Look>> {
        if let Some(look) = self.looks.get(name) {
            return look.clone();
        }
        let same = |o: &&String| o.eq_ignore_ascii_case(name);
        let object = self.objects.iter().find(|o| *o == name);
        let object = object.or_else(|| self.objects.iter().find(same));
        let look = object.and_then(|object| {
            let path = format!("{}#{object}", self.file);
            let look = ctx.gfx.load_block_mesh(&path);
            look.map_err(|e| ponko_base::say!(Error, "error: {e}")).ok()
        });
        let look = look.map(|(mesh, data, parts)| Arc::new(Look { mesh, data, parts }));
        self.looks.insert(name.to_string(), look.clone());
        look
    }

    /// The block called `name` after `turned` quarter turns. One nobody has
    /// is a cube.
    pub fn piece(&mut self, ctx: &mut Ctx, name: &str, turned: u8) -> Arc<Piece> {
        let key = (name.to_string(), turned);
        if let Some(piece) = self.pieces.get(&key) {
            return piece.clone();
        }
        let look = self.look(ctx, name);
        let size = self.size;
        // Turned a quarter, it has to fit the other way round.
        let of = if turned % 2 == 1 {
            vec3(size.z, size.y, size.x)
        } else {
            size
        };
        let faces = match &look {
            Some(look) => {
                let corner = |i: u32| look.data.positions[i as usize];
                let triangles = look.data.indices.as_chunks::<3>().0.iter();
                let real = |face: &Face| area(face) > 1e-10;
                triangles.map(|t| t.map(corner).to_vec()).filter(real).collect()
            }
            None => grey(name, of).unwrap_or_else(|| {
                ponko_base::say!(Error, "error: no block is called \"{name}\"{}", {
                    let file = &self.file;
                    if file.is_empty() {
                        String::new()
                    } else {
                        format!(" in {file}")
                    }
                });
                grey("cube", of).expect("there is a cube")
            }),
        };
        // By whole quarters, so that nothing is a little off.
        let quarter = |p: Vec3| match turned % 4 {
            0 => p,
            1 => vec3(p.z, p.y, -p.x),
            2 => vec3(-p.x, p.y, -p.z),
            _ => vec3(-p.z, p.y, p.x),
        };
        let turned_all = |faces: Vec<Face>| {
            faces
                .into_iter()
                .map(|f| f.into_iter().map(quarter).collect())
                .collect()
        };
        let solid = grey_solid(name, of).filter(|_| look.is_none());
        let slope = look.is_none() && matches!(name, "ramp" | "low_ramp" | "high_ramp" | "stairs");
        let mut piece = match solid {
            Some(solid) => Piece {
                drawn: turned_all(faces),
                ..Piece::new(turned_all(solid), size, None)
            },
            None => Piece::new(turned_all(faces), size, look),
        };
        piece.slope = slope;
        let piece = Arc::new(piece);
        self.pieces.insert(key, piece.clone());
        piece
    }
}

/// The material of the grey blocks: squares of a metre in two greys.
pub(super) fn grey_material(ctx: &mut Ctx) -> Material {
    const N: usize = 256;
    let mut pixels = Vec::with_capacity(N * N * 4);
    for y in 0..N {
        for x in 0..N {
            let square = (x * 2 / N + y * 2 / N) % 2;
            let from_line = |at: usize| (at % (N / 2)).min(N / 2 - 1 - at % (N / 2));
            let grey = match from_line(x).min(from_line(y)) {
                0 => 196,
                _ if square == 0 => 158,
                _ => 146,
            };
            pixels.extend([grey, grey, grey, 255]);
        }
    }
    let texture = ctx.gfx.create_texture(N as u32, N as u32, &pixels);
    let look = MaterialDesc::default()
        .with_texture(texture)
        .with_roughness(0.9)
        .with_weathering(1.0);
    ctx.gfx.create_material(look)
}
