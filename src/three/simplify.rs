//! [`MeshData::simplified`]: a cheaper copy of a mesh for its levels of
//! detail, made by meshoptimizer's simplifier (feature `mesh-simplify`,
//! desktop and native only: the C++ library isn't built for the web).

use std::collections::HashMap;
use std::ops::Range;

use super::MeshData;

/// How [`MeshData::simplified`] simplifies a mesh: how many triangles to
/// aim for, and how far the surface may move to get there.
///
/// ```
/// # use ponko::prelude::*;
/// // A quarter of the triangles, moving the surface at most 2% of the mesh's size.
/// let options = ponko::render::SimplifyOptions::default().with_ratio(0.25).with_max_error(0.02);
/// assert_eq!(options.ratio, 0.25);
/// ```
///
/// # Defaults and cost
///
/// [`Default`] keeps half the triangles (`ratio` 0.5), lets the surface
/// move up to 5% of the mesh's size (`max_error` 0.05) to get there, and
/// lets open borders move along themselves. Simplifying takes time that
/// grows with the triangles, and more the further it goes (15 ms to keep
/// half of 100,000, 40 to 70 ms to keep a tenth or less, in a release
/// build on one fast laptop core), and memory for a copy of the corners:
/// do it while loading, or offline with `ponko cook`'s `"lods"` setting.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct SimplifyOptions {
    /// The fraction of the triangles to keep, 0 to 1. The simplifier stops
    /// short of it where going on would move the surface more than
    /// [`max_error`](Self::max_error), or where the mesh's shape (its
    /// borders and seams) allows no more. Default 0.5.
    pub ratio: f32,
    /// How far the surface may move, as a fraction of the mesh's size (its
    /// [`extent`](MeshData::extent)): 0.01 lets it move 1 cm on a 1 m
    /// mesh. Default 0.05.
    pub max_error: f32,
    /// Keep the corners on the mesh's open borders where they are, so
    /// meshes that meet there (tiles, pieces of one model) still meet once
    /// each is simplified on its own. Default off: border corners may move
    /// along the border, which never opens a hole in the mesh itself.
    pub lock_border: bool,
}

impl Default for SimplifyOptions {
    fn default() -> Self {
        Self {
            ratio: 0.5,
            max_error: 0.05,
            lock_border: false,
        }
    }
}

impl SimplifyOptions {
    /// The same, with [`ratio`](Self::ratio) set to `ratio`.
    #[must_use]
    pub const fn with_ratio(mut self, ratio: f32) -> Self {
        self.ratio = ratio;
        self
    }

    /// The same, with [`max_error`](Self::max_error) set to `max_error`.
    #[must_use]
    pub const fn with_max_error(mut self, max_error: f32) -> Self {
        self.max_error = max_error;
        self
    }

    /// The same, with [`lock_border`](Self::lock_border) set to `lock_border`.
    #[must_use]
    pub const fn with_lock_border(mut self, lock_border: bool) -> Self {
        self.lock_border = lock_border;
        self
    }
}

/// What [`MeshData::simplified`] makes: the simplified mesh and how far
/// its surface moved.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct SimplifiedMesh {
    /// The simplified mesh: a subset of the source's corners, each with
    /// all its attributes (normals, texture coordinates, colors, joints and
    /// weights, morph target offsets) as they were. Normals the source
    /// left to be computed are computed from the source's triangles, so
    /// the copy is lit as the source is.
    pub data: MeshData,
    /// The index ranges of `data`, one for each part given to
    /// [`MeshData::simplified_parts`] and in the same order (one for the
    /// whole mesh from [`simplified`](MeshData::simplified)).
    pub parts: Vec<Range<u32>>,
    /// How far the surface moved, in the mesh's own units: the
    /// simplifier's estimate from its error metric, not an exact bound (on
    /// the bumpy test ball, the source's farthest corner from the copy was
    /// 1.5 to 1.6 times this). With the mesh's
    /// [`extent`](MeshData::extent) it gives the distance where the copy
    /// can stand in for the source unnoticed, as
    /// [`MeshLevels::lod_group`](crate::render::MeshLevels::lod_group) works out.
    pub error: f32,
}

/// Attribute weights in the simplifier's metric, against positions scaled
/// to the mesh's size: normals and colors count half as much as a move
/// of the whole mesh's size, texture coordinates (0..1 across a texture)
/// and skin weights as much.
const NORMAL_WEIGHT: f32 = 0.5;
const UV_WEIGHT: f32 = 1.0;
const COLOR_WEIGHT: f32 = 0.5;
const SKIN_WEIGHT: f32 = 1.0;

impl MeshData {
    /// A cheaper copy of the mesh with about
    /// [`ratio`](SimplifyOptions::ratio) of its triangles, its surface
    /// moved at most [`max_error`](SimplifyOptions::max_error) of its size:
    /// a level of detail for seeing it from afar. Edges collapse onto
    /// corners the mesh already has, so every corner of the copy keeps its
    /// normal, texture coordinates, colour, skin and morph offsets.
    /// Texture seams (corners split to carry two texture coordinates or
    /// normals) and open borders don't tear: both sides move together. For
    /// a mesh with several materials use
    /// [`simplified_parts`](Self::simplified_parts), which also keeps the
    /// seams between them closed.
    ///
    /// A mesh without triangles comes back as it is, with an error of 0.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let ball = ponko::render::MeshData::sphere(1.0, 32);
    /// let cheap = ball.simplified(&ponko::render::SimplifyOptions::default().with_ratio(0.25)).unwrap();
    /// assert!(cheap.data.triangles().len() <= ball.triangles().len() / 4 + 1);
    /// assert!(cheap.error < 0.05 * ball.extent());
    /// ```
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Invalid`](crate::error::ErrorKind::Invalid) if the mesh
    /// doesn't [`check`](Self::check) out (indices past its corners, a
    /// normal for some corners only, numbers that aren't finite).
    pub fn simplified(&self, options: &SimplifyOptions) -> Result<SimplifiedMesh, crate::error::Error> {
        let whole = 0..self.indices.len() as u32;
        self.simplified_parts(std::slice::from_ref(&whole), options)
    }

    /// [`simplified`](Self::simplified) for a mesh whose index ranges
    /// `parts` each have their own material (as
    /// [`Graphics::create_mesh_parts`](crate::gfx::Graphics::create_mesh_parts)
    /// takes them). Each part is simplified within its range, and corners
    /// where two parts meet stay where they are, so no gap opens between
    /// them. The result's [`parts`](SimplifiedMesh::parts) are the new
    /// ranges, in the same order.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let ball = ponko::render::MeshData::sphere(1.0, 32);
    /// let half = ball.indices.len() as u32 / 6 * 3;
    /// let parts = [0..half, half..ball.indices.len() as u32];
    /// let cheap = ball.simplified_parts(&parts, &Default::default()).unwrap();
    /// assert_eq!(cheap.parts.len(), 2);
    /// assert_eq!(cheap.parts[1].end as usize, cheap.data.indices.len());
    /// ```
    ///
    /// # Errors
    ///
    /// As [`simplified`](Self::simplified), and
    /// [`ErrorKind::Invalid`](crate::error::ErrorKind::Invalid) for a part
    /// past the indices or one that doesn't start and end on a triangle.
    pub fn simplified_parts(
        &self,
        parts: &[Range<u32>],
        options: &SimplifyOptions,
    ) -> Result<SimplifiedMesh, crate::error::Error> {
        let invalid = |e: String| crate::error::Error::new(crate::error::ErrorKind::Invalid, e);
        for part in parts {
            if part.start > part.end
                || part.end as usize > self.indices.len()
                || part.start % 3 != 0
                || part.end % 3 != 0
            {
                return Err(invalid(format!(
                    "part {part:?} isn't whole triangles within the mesh's {} indices",
                    self.indices.len()
                )));
            }
        }
        if self.indices.is_empty() {
            return Ok(SimplifiedMesh {
                data: self.clone(),
                parts: parts.to_vec(),
                error: 0.0,
            });
        }
        self.problem().map_err(invalid)?;
        // Corners no triangle uses would count as seams where a used one is
        // at the same place: simplify without them.
        let mut used = vec![false; self.positions.len()];
        for &i in &self.indices {
            used[i as usize] = true;
        }
        if used.contains(&false) {
            let normals = self.normals_or_computed();
            return self
                .subset(&self.indices, Some(normals.as_ref()))
                .simplified_parts(parts, options);
        }
        let flat: Vec<f32> = self.positions.iter().flat_map(|p| p.to_array()).collect();
        let adapter = meshopt::VertexDataAdapter::new(bytemuck::cast_slice(&flat), 12, 0)
            .map_err(|e| invalid(format!("the positions can't be read: {e}")))?;
        let normals = self.normals_or_computed();
        let (attributes, weights) = self.attributes(&normals);
        let locks = part_seams(&self.positions, &self.indices, parts);
        let scale = meshopt::simplify_scale(&adapter);
        let mut flags = meshopt::SimplifyOptions::None;
        if options.lock_border {
            flags |= meshopt::SimplifyOptions::LockBorder;
        }
        let ratio = if options.ratio.is_nan() {
            1.0
        } else {
            options.ratio.clamp(0.0, 1.0)
        };
        let max_error = if options.max_error.is_nan() {
            0.0
        } else {
            options.max_error.max(0.0)
        };
        let mut indices = Vec::with_capacity(self.indices.len());
        let mut ranges = Vec::with_capacity(parts.len());
        let mut error = 0.0f32;
        for part in parts {
            let source = &self.indices[part.start as usize..part.end as usize];
            let first = indices.len() as u32;
            let target = (source.len() as f32 / 3.0 * ratio).round() as usize * 3;
            if target >= source.len() {
                indices.extend_from_slice(source);
            } else {
                let mut part_error = 0.0f32;
                let out = meshopt::simplify_with_attributes_and_locks(
                    source,
                    &adapter,
                    &attributes,
                    &weights,
                    weights.len() * 4,
                    &locks,
                    target,
                    max_error,
                    flags,
                    Some(&mut part_error),
                );
                error = error.max(part_error);
                indices.extend_from_slice(&out);
            }
            ranges.push(first..indices.len() as u32);
        }
        let data = self.subset(&indices, Some(normals.as_ref()));
        Ok(SimplifiedMesh {
            data,
            parts: ranges,
            error: error * scale,
        })
    }

    /// The attributes the simplifier weighs, interleaved per corner, and
    /// their weights: normals always, the rest where the mesh has them.
    fn attributes(&self, normals: &[glam::Vec3]) -> (Vec<f32>, Vec<f32>) {
        let mut weights = vec![NORMAL_WEIGHT; 3];
        if !self.uvs.is_empty() {
            weights.extend([UV_WEIGHT; 2]);
        }
        if !self.colors.is_empty() {
            weights.extend([COLOR_WEIGHT; 4]);
        }
        if !self.weights.is_empty() {
            weights.extend([SKIN_WEIGHT; 4]);
        }
        let mut out = Vec::with_capacity(self.positions.len() * weights.len());
        for (i, normal) in normals.iter().enumerate().take(self.positions.len()) {
            out.extend(normal.to_array());
            if let Some(uv) = self.uvs.get(i) {
                out.extend(uv.to_array());
            }
            if let Some(c) = self.colors.get(i) {
                // Colors brighter than white count as white: a light strip's
                // 40 shouldn't outweigh the shape.
                out.extend([c.r, c.g, c.b, c.a].map(|v| v.clamp(0.0, 1.0)));
            }
            if let Some(w) = self.weights.get(i) {
                out.extend(w);
            }
        }
        (out, weights)
    }
}

/// Which corners to lock: those at a position that two of `parts` use,
/// so the seam between two materials stays closed. None with one part.
fn part_seams(positions: &[glam::Vec3], indices: &[u32], parts: &[Range<u32>]) -> Vec<bool> {
    let mut locks = vec![false; positions.len()];
    if parts.len() < 2 {
        return locks;
    }
    // -0.0 and 0.0 are the same place.
    let key = |p: glam::Vec3| (p + glam::Vec3::ZERO).to_array().map(f32::to_bits);
    const SHARED: usize = usize::MAX;
    let mut owner: HashMap<[u32; 3], usize> = HashMap::new();
    for (k, part) in parts.iter().enumerate() {
        for &i in &indices[part.start as usize..part.end as usize] {
            let slot = owner.entry(key(positions[i as usize])).or_insert(k);
            if *slot != k {
                *slot = SHARED;
            }
        }
    }
    for (lock, &p) in locks.iter_mut().zip(positions) {
        *lock = owner.get(&key(p)) == Some(&SHARED);
    }
    locks
}
