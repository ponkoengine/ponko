//! Far representations of dense instanced content: one merged, simplified
//! mesh per cell of a town or a forest, drawn instead of the cell's copies
//! beyond a distance (merged far cells, often called HLOD), and the vertex
//! clustering that simplifies it. Plain CPU work on [`MeshData`]: no GPU,
//! no native library, the same on every platform and GPU tier.
//!
//! See the guide's "Far cells" (`book/src/3d.md`) and
//! `crates/ponko_bench/FAR_FIELD.md` for why this representation and how it
//! compares with per-copy simplified levels and impostors.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

use glam::{IVec3, Mat4, Vec3};

use super::MeshData;
use crate::color::Color;

/// Merges copies of meshes into one cell and simplifies the result: the far
/// representation of a town or a forest seen from kilometres away.
///
/// Add every copy that falls in the cell (its mesh, its material's colour
/// and its transform), then [`build`](Self::build) the merged mesh on a
/// grid about as wide as a pixel at the distance it starts at
/// ([`pixel_size`](Self::pixel_size)). The result has corner positions
/// relative to the builder's [`center`](Self::center), normals and corner
/// colours (the material colour times the copy's tint times the mesh's
/// corner colour, averaged in linear light). Draw it with one white
/// material, as a one-copy instance batch at `center` whose level starts
/// at [`switch_distance`](Self::switch_distance), while the copies' own
/// levels end at the distance you chose. A whole cell is then one draw
/// however many copies it holds, on every GPU tier (WebGL2 too).
///
/// Being an instance batch, the cell follows
/// [`origin::shift`](crate::origin::shift) with every
/// other batch, without being built again; and as its positions are
/// relative to its center, a cell far from the world's origin keeps its
/// precision.
///
/// Building is plain CPU work with no engine state, so it runs as well on
/// a worker thread or offline, with the result saved alongside the cell.
/// It takes about 30 ms for a cell of 100,000 triangles on a desktop CPU,
/// and the result holds roughly one triangle per occupied grid cube of
/// surface: memory falls with the square of the grid.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::render::{FarCellBuilder, MeshData};
/// let tree = MeshData::sphere(5.0, 16);
/// let mut cell = FarCellBuilder::new(vec3(512.0, 0.0, 512.0));
/// for i in 0..20 {
///     let at = Mat4::from_translation(vec3(400.0 + i as f32 * 12.0, 5.0, 500.0));
///     cell.add(&tree, Color::rgb(0.2, 0.5, 0.2), &[at], &[]);
/// }
/// // A pixel is about 3 m wide 2 km away at 720 lines and a 60 degree view.
/// let grid = FarCellBuilder::pixel_size(2_000.0, 60f32.to_radians(), 720.0);
/// let far = cell.build(grid);
/// assert!(far.indices.len() / 3 < cell.triangles());
/// assert_eq!(far.colors.len(), far.positions.len());
/// ```
#[derive(Clone, Debug)]
pub struct FarCellBuilder {
    center: Vec3,
    /// Three corners per triangle, relative to `center`.
    corners: Vec<Vec3>,
    /// One linear colour per corner.
    colors: Vec<[f32; 3]>,
    radius: f32,
    copies: usize,
}

impl FarCellBuilder {
    /// An empty cell whose merged mesh is placed at `center` (usually the
    /// cell's centre): positions are kept relative to it.
    #[must_use]
    pub fn new(center: Vec3) -> Self {
        Self {
            center,
            corners: Vec::new(),
            colors: Vec::new(),
            radius: 0.0,
            copies: 0,
        }
    }

    /// Adds copies of `mesh` at `transforms`, in a material of `color`
    /// (sRGB, like [`MaterialDesc::color`](crate::render::MaterialDesc)),
    /// each tinted by its entry of `colors` (sRGB; empty: white), as an
    /// instance batch draws them. The mesh's corner colours multiply in;
    /// its texture coordinates are not kept, so give a textured material
    /// its average colour. Triangles with a corner out of range are
    /// skipped.
    ///
    /// # Panics
    ///
    /// When `colors` is neither empty nor one per transform.
    pub fn add(&mut self, mesh: &MeshData, color: Color, transforms: &[Mat4], colors: &[Color]) -> &mut Self {
        assert!(
            colors.is_empty() || colors.len() == transforms.len(),
            "far cell: {} colours for {} transforms; give one per transform, or none",
            colors.len(),
            transforms.len()
        );
        let base = linear(color);
        let corner_colors: Vec<[f32; 3]> = (0..mesh.positions.len())
            .map(|i| {
                let c = mesh.colors.get(i).map_or([1.0; 3], |&c| linear(c));
                [base[0] * c[0], base[1] * c[1], base[2] * c[2]]
            })
            .collect();
        let n = mesh.positions.len();
        let triangles: Vec<[u32; 3]> = mesh
            .triangles()
            .iter()
            .copied()
            .filter(|t| t.iter().all(|&i| (i as usize) < n))
            .collect();
        self.corners.reserve(triangles.len() * 3 * transforms.len());
        self.colors.reserve(triangles.len() * 3 * transforms.len());
        let mut positions = Vec::with_capacity(n);
        for (i, transform) in transforms.iter().enumerate() {
            let tint = colors.get(i).map_or([1.0; 3], |&c| linear(c));
            let local = Mat4::from_translation(-self.center) * *transform;
            positions.clear();
            positions.extend(mesh.positions.iter().map(|&p| local.transform_point3(p)));
            for p in &positions {
                self.radius = self.radius.max(p.length());
            }
            for t in &triangles {
                for &corner in t {
                    let k = corner_colors[corner as usize];
                    self.corners.push(positions[corner as usize]);
                    self.colors.push([k[0] * tint[0], k[1] * tint[1], k[2] * tint[2]]);
                }
            }
        }
        self.copies += transforms.len();
        self
    }

    /// Where the merged mesh is placed: the point its positions are
    /// relative to, given to [`new`](Self::new).
    #[must_use]
    pub fn center(&self) -> Vec3 {
        self.center
    }

    /// How many copies were added.
    #[must_use]
    pub fn copies(&self) -> usize {
        self.copies
    }

    /// How many triangles the copies hold in all, before simplifying.
    #[must_use]
    pub fn triangles(&self) -> usize {
        self.corners.len() / 3
    }

    /// The distance from [`center`](Self::center) to the farthest corner
    /// added.
    #[must_use]
    pub fn radius(&self) -> f32 {
        self.radius
    }

    /// The distance (to [`center`](Self::center)) at which the merged mesh
    /// should start, when the copies' own levels end at `copies_end`
    /// (measured to each copy's origin, as instance levels are): `copies_end`
    /// less the cell's [`radius`](Self::radius). From there on no copy in
    /// the cell can have stopped before its cell is drawn, so nothing goes
    /// missing; in a band as wide as the cell both draw, the merged mesh
    /// lying on the copies it stands for.
    #[must_use]
    pub fn switch_distance(&self, copies_end: f32) -> f32 {
        (copies_end - self.radius).max(0.0)
    }

    /// How wide one pixel is at `distance`, for a view `fov_y` radians
    /// high drawn on `screen_height` pixels: a grid for [`build`](Self::build)
    /// that keeps what a pixel can show there. Twice that halves the
    /// triangles again at little cost to the picture.
    ///
    /// ```
    /// use ponko::render::FarCellBuilder;
    /// let pixel = FarCellBuilder::pixel_size(1_000.0, 90f32.to_radians(), 1_000.0);
    /// assert!((pixel - 2.0).abs() < 1e-4);
    /// ```
    #[must_use]
    pub fn pixel_size(distance: f32, fov_y: f32, screen_height: f32) -> f32 {
        2.0 * distance * (fov_y * 0.5).tan() / screen_height.max(1.0)
    }

    /// The merged mesh, simplified on a grid of `grid`-wide cubes: every
    /// corner in one cube becomes one (vertex clustering), and triangles
    /// left without area are dropped. Faces facing different ways keep
    /// separate corners, so walls and roofs stay lit as such. Positions are
    /// relative to [`center`](Self::center); normals and colours are
    /// filled, texture coordinates left empty. Empty (no indices) when
    /// nothing is left: don't make a mesh of it.
    ///
    /// # Panics
    ///
    /// When `grid` is not finite and positive.
    #[must_use]
    pub fn build(&self, grid: f32) -> MeshData {
        cluster(&self.corners, &self.colors, grid)
    }
}

impl MeshData {
    /// A simplified copy of this mesh for far levels and shadow meshes:
    /// every corner within one `grid`-wide cube becomes one (vertex
    /// clustering), and triangles left without area are dropped. Faces
    /// that face different ways keep separate corners, with averaged
    /// normals and corner colours; texture coordinates, skinning and morph
    /// targets are not kept. Pure CPU work, the same on every platform.
    /// Coarse by nature: for what is a few pixels on screen (pick the grid
    /// with [`FarCellBuilder::pixel_size`]; see [`FarCellBuilder`] for
    /// whole cells). Empty (no indices) when nothing is left.
    ///
    /// ```
    /// use ponko::render::MeshData;
    /// let sphere = MeshData::sphere(1.0, 16);
    /// let far = sphere.clustered(0.5);
    /// assert!(!far.indices.is_empty() && far.indices.len() < sphere.indices.len());
    /// ```
    ///
    /// # Panics
    ///
    /// When `grid` is not finite and positive.
    #[must_use]
    pub fn clustered(&self, grid: f32) -> MeshData {
        let mut corners = Vec::with_capacity(self.indices.len());
        let mut colors = Vec::with_capacity(self.indices.len());
        for &[a, b, c] in self.triangles() {
            let (Some(&pa), Some(&pb), Some(&pc)) = (
                self.positions.get(a as usize),
                self.positions.get(b as usize),
                self.positions.get(c as usize),
            ) else {
                continue;
            };
            corners.extend([pa, pb, pc]);
            for i in [a, b, c] {
                colors.push(self.colors.get(i as usize).map_or([1.0; 3], |&c| linear(c)));
            }
        }
        cluster(&corners, &colors, grid)
    }
}

/// A fast hash for grid keys, corner and mesh ids: an FxHash-style multiply
/// and rotate. The keys are small integers the map only needs spread out.
#[derive(Default)]
pub(super) struct GridHasher(u64);

impl Hasher for GridHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.mix(u64::from(b));
        }
    }
    fn write_u8(&mut self, i: u8) {
        self.mix(u64::from(i));
    }
    fn write_u32(&mut self, i: u32) {
        self.mix(u64::from(i));
    }
    fn write_u64(&mut self, i: u64) {
        self.mix(i);
    }
    fn write_i32(&mut self, i: i32) {
        self.mix(u64::from(i.cast_unsigned()));
    }
    fn write_usize(&mut self, i: usize) {
        self.mix(i as u64);
    }
}

impl GridHasher {
    fn mix(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

pub(super) type Fast = BuildHasherDefault<GridHasher>;

/// Which of six directions a face mostly faces: corners of faces facing
/// different ways stay apart.
fn facing(normal: Vec3) -> u8 {
    let a = normal.abs();
    if a.x >= a.y && a.x >= a.z {
        u8::from(normal.x < 0.0)
    } else if a.y >= a.z {
        2 + u8::from(normal.y < 0.0)
    } else {
        4 + u8::from(normal.z < 0.0)
    }
}

#[derive(Clone, Copy, Default)]
struct Corner {
    normal: Vec3,
    color: [f32; 3],
    weight: f32,
}

fn cluster(corners: &[Vec3], colors: &[[f32; 3]], grid: f32) -> MeshData {
    assert!(
        grid.is_finite() && grid > 0.0,
        "far mesh: grid {grid} must be finite and > 0; use about a pixel's width at the distance it is drawn from"
    );
    let inverse = 1.0 / grid;
    // One position per cube: the area-weighted mean of what falls in it,
    // shared by every face direction, so the simplified surface has no
    // cracks between walls and roofs.
    let mut cubes: HashMap<IVec3, u32, Fast> = HashMap::default();
    let mut sums: Vec<(Vec3, f32)> = Vec::new();
    // One corner per cube and face direction, for normals and colours.
    let mut keyed: HashMap<(u32, u8), u32, Fast> = HashMap::default();
    let mut shading: Vec<Corner> = Vec::new();
    let mut cube_of: Vec<u32> = Vec::new();
    let mut triangles: Vec<[u32; 3]> = Vec::new();
    let mut seen: HashSet<[u32; 3], Fast> = HashSet::default();
    for (tri, colors) in corners.as_chunks::<3>().0.iter().zip(colors.as_chunks::<3>().0) {
        let cross = (tri[1] - tri[0]).cross(tri[2] - tri[0]);
        let area = cross.length() * 0.5;
        if !(area > 0.0 && area.is_finite()) {
            continue;
        }
        let normal = cross / (2.0 * area);
        let side = facing(normal);
        let mut out = [0u32; 3];
        for k in 0..3 {
            let key = (tri[k] * inverse).floor().as_ivec3();
            let cube = *cubes.entry(key).or_insert_with(|| {
                sums.push((Vec3::ZERO, 0.0));
                (sums.len() - 1) as u32
            });
            let sum = &mut sums[cube as usize];
            sum.0 += tri[k] * area;
            sum.1 += area;
            let vertex = *keyed.entry((cube, side)).or_insert_with(|| {
                shading.push(Corner::default());
                cube_of.push(cube);
                (shading.len() - 1) as u32
            });
            let corner = &mut shading[vertex as usize];
            corner.normal += normal * area;
            for (c, v) in corner.color.iter_mut().zip(colors[k]) {
                *c += v * area;
            }
            corner.weight += area;
            out[k] = vertex;
        }
        let [a, b, c] = out.map(|v| cube_of[v as usize]);
        if a == b || b == c || a == c {
            continue;
        }
        // One copy of each triangle, whichever corner it starts at.
        let start = if out[0] <= out[1] && out[0] <= out[2] {
            0
        } else if out[1] <= out[2] {
            1
        } else {
            2
        };
        let canonical = [out[start], out[(start + 1) % 3], out[(start + 2) % 3]];
        if seen.insert(canonical) {
            triangles.push(canonical);
        }
    }
    // Keep only the corners a triangle uses, in first-use order.
    let mut remap = vec![u32::MAX; shading.len()];
    let mut data = MeshData::default();
    for tri in &mut triangles {
        for v in tri.iter_mut() {
            if remap[*v as usize] == u32::MAX {
                remap[*v as usize] = data.positions.len() as u32;
                let corner = shading[*v as usize];
                let (sum, weight) = sums[cube_of[*v as usize] as usize];
                data.positions.push(sum / weight);
                data.normals.push(corner.normal.normalize_or(Vec3::Y));
                let w = corner.weight.max(f32::MIN_POSITIVE);
                data.colors
                    .push(srgb([corner.color[0] / w, corner.color[1] / w, corner.color[2] / w]));
            }
            *v = remap[*v as usize];
        }
        data.indices.extend_from_slice(tri);
    }
    data
}

/// A colour's red, green and blue as linear light.
fn linear(c: Color) -> [f32; 3] {
    let l = super::linear(c);
    [l[0], l[1], l[2]]
}

/// Linear light back to sRGB, opaque.
fn srgb(c: [f32; 3]) -> Color {
    let encode = |v: f32| super::gltf::to_srgb(v.clamp(0.0, 1.0));
    Color::rgb(encode(c[0]), encode(c[1]), encode(c[2]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prelude::*;

    #[test]
    fn a_far_cell_batch_follows_an_origin_shift_without_being_rebuilt() {
        Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let mut cell = FarCellBuilder::new(vec3(9000.0, 0.0, -4000.0));
            cell.add(
                &MeshData::cube(10.0),
                Color::WHITE,
                &[Mat4::from_translation(vec3(9010.0, 5.0, -4000.0))],
                &[],
            );
            let white = ctx.gfx.default_material();
            let mesh = ctx.gfx.create_mesh(&cell.build(1.0), white);
            let batch = ctx.gfx.create_instance_batch(
                mesh,
                &[Mat4::from_translation(cell.center())],
                crate::render::InstanceBatchOptions::default(),
            );
            let before = ctx.gfx.assets3d.mesh_ids.slot(mesh.id);
            crate::origin::shift(ctx, vec3(8192.0, 0.0, -4096.0));
            let b = ctx.gfx.assets3d.instance_batches[batch.id as usize]
                .as_ref()
                .expect("the batch is live");
            let at = Mat4::from_cols_array_2d(&b.instances[0].model).w_axis.truncate();
            assert_eq!(at, vec3(808.0, 0.0, 96.0));
            assert_eq!(ctx.gfx.assets3d.mesh_ids.slot(mesh.id), before, "same mesh");
            assert_eq!(b.levels[0].mesh, mesh);
        });
    }
}
