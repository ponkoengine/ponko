//! Persistent static geometry, partitioned into bounded spatial cells.
use super::{Mesh, collect::Instance3D};
use crate::color::Color;
use crate::gfx::Graphics;
use glam::{Mat4, Vec3, Vec4};

/// A persistent batch. Handles are never recycled; freeing twice is harmless.
/// A streamed world adds and drops its instances one cell at a time
/// ([`InstanceCell`](crate::render::InstanceCell)), or makes one batch per
/// streamed region and frees it when that region unloads.
///
/// Free a batch before the meshes it draws. A batch whose mesh (or one of
/// whose level meshes) was freed draws nothing from the next frame on, and
/// never the mesh made later in the freed one's place; it draws again if
/// that mesh comes back under its id (an evicted resident mesh reloaded).
/// ```
/// use ponko::prelude::*;
/// Game::new("instances", 1, 1).run_headless_with(0, |ctx| {
///     let mat = ctx.gfx.create_material(ponko::render::MaterialDesc::default());
///     let mesh = ctx.gfx.create_mesh(&ponko::render::MeshData::cube(1.0), mat);
///     let batch = ctx.gfx.create_instance_batch(mesh, &[Mat4::IDENTITY], ponko::render::InstanceBatchOptions::default());
///     ctx.gfx.free(batch);
/// });
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(C)]
pub struct InstanceBatch {
    pub(crate) id: u32,
}

/// One cell of an [`InstanceBatch`]: instances an open world adds, replaces
/// and removes on their own, without uploading the batch's other instances
/// again. Add one with [`Graphics::add_instance_cell`] (instances at hand)
/// or [`Graphics::stream_instance_cell`] (instances built by a
/// [`Job`](crate::streaming::Job), uploaded within the per-frame upload
/// budget); remove it with [`Ctx::free`](crate::ctx::Ctx::free).
///
/// A cell draws with its batch's levels, options and tint, in every view
/// the batch draws in, and is culled on its own (a cell out of a view costs
/// that view nothing). Freeing the batch frees its cells. A freed cell's
/// handle stays dead; its slot and its GPU memory go to the next cells.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::render::{InstanceBatchOptions, MaterialDesc, MeshData};
/// Game::new("cells", 1, 1).run_headless_with(0, |ctx| {
///     let material = ctx.gfx.create_material(MaterialDesc::default());
///     let tree = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
///     // An empty batch: the world's cells bring its instances.
///     let forest = ctx.gfx.create_instance_batch(tree, &[], InstanceBatchOptions::default());
///     let near = ctx.gfx.add_instance_cell(forest, &[Mat4::from_translation(vec3(4.0, 0.0, 0.0))], &[]);
///     let far = ctx.gfx.add_instance_cell(forest, &[Mat4::IDENTITY; 3], &[]);
///     assert_eq!(ctx.gfx.instance_batch_len(forest), Some(4));
///     ctx.free(far); // only this cell's instances go
///     assert_eq!(ctx.gfx.instance_batch_len(forest), Some(1));
///     assert!(ctx.is_live(near) && !ctx.is_live(far));
/// });
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(C)]
pub struct InstanceCell {
    pub(crate) id: u32,
}
/// Settings for a batch; materials come from the mesh's parts.
/// ```
/// use ponko::prelude::*;
/// let settings = ponko::render::InstanceBatchOptions::default().with_max_distance(500.0);
/// assert!(settings.cast_shadows);
/// ```
///
/// # Defaults and cost
///
/// [`Default`] is 32-unit cells, no distance limit, shadows cast, a white
/// tint and [`BatchCulling::Auto`]. Instances are culled cell by cell, so a
/// smaller `cell_size` culls more precisely and a larger one tests fewer
/// cells; an infinite `max_distance` draws everything the camera sees, while
/// a finite one drops far instances before they cost a draw. `cast_shadows`
/// adds the batch to every shadow view that reaches it (the sun's cascades
/// and each shadow-casting light), so turning it off for small props saves
/// shadow draws.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct InstanceBatchOptions {
    /// Width of each spatial cell in world units. Must be finite and positive.
    pub cell_size: f32,
    /// Maximum distance from this view's camera or shadow-casting light to
    /// an instance's bounding sphere. Sun cascades use the main camera.
    /// Positive infinity disables distance culling.
    pub max_distance: f32,
    /// Whether the batch casts sun, point-light and spot-light shadows.
    pub cast_shadows: bool,
    /// Uniform tint, in sRGB like `Model::with_color`.
    pub tint: Color,
    /// Which culling path the batch takes: the renderer's choice, or yours.
    pub culling: BatchCulling,
}

impl InstanceBatchOptions {
    /// The same, with [`cell_size`](Self::cell_size) set to `cell_size`.
    #[must_use]
    pub const fn with_cell_size(mut self, cell_size: f32) -> Self {
        self.cell_size = cell_size;
        self
    }

    /// The same, with [`max_distance`](Self::max_distance) set to `max_distance`.
    #[must_use]
    pub const fn with_max_distance(mut self, max_distance: f32) -> Self {
        self.max_distance = max_distance;
        self
    }

    /// The same, with [`cast_shadows`](Self::cast_shadows) set to `cast_shadows`.
    #[must_use]
    pub const fn with_cast_shadows(mut self, cast_shadows: bool) -> Self {
        self.cast_shadows = cast_shadows;
        self
    }

    /// The same, with [`tint`](Self::tint) set to `tint`.
    #[must_use]
    pub const fn with_tint(mut self, tint: Color) -> Self {
        self.tint = tint;
        self
    }

    /// The same, with [`culling`](Self::culling) set to `culling`.
    #[must_use]
    pub const fn with_culling(mut self, culling: BatchCulling) -> Self {
        self.culling = culling;
        self
    }
}
/// How a batch is culled and drawn: [`InstanceBatchOptions::culling`].
/// Both paths draw the same picture; they cost differently. The renderer's
/// own choice (`Auto`) comes from a benchmark on one machine, so a game
/// that measured its own scene can overrule it per batch.
///
/// The path is chosen when the batch is made, updated, or its preference
/// changes. An automatic batch is also reselected immediately when one of
/// its materials changes between opaque/cutout and transparent blending.
/// ```
/// use ponko::render::{BatchCulling, InstanceBatchOptions};
/// // A few thousand heavy meshes: cull them one by one on the GPU.
/// let options = InstanceBatchOptions::default().with_culling(BatchCulling::PreferGpu);
/// assert_eq!(InstanceBatchOptions::default().culling, BatchCulling::Auto);
/// # let _ = options;
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BatchCulling {
    /// The renderer picks by the batch's size, and keeps batches of several
    /// distance levels and see-through batches on the CPU path (see the
    /// guide's "Which path a batch takes"). WebGL2 always takes the CPU path.
    #[default]
    Auto,
    /// Cull every instance in the compute pass and draw with indirect
    /// draws, where the device has compute culling (elsewhere, and for a
    /// batch past a device limit, the CPU path is used all the same).
    ///
    /// Visible instances keep the batch's stable cell order, including depth
    /// ties. Transparent instances are not sorted back to front; `Auto`
    /// conservatively keeps blended batches on the CPU path.
    PreferGpu,
    /// Cull cell by cell on the CPU and draw directly, also where the
    /// device has compute culling.
    PreferCpu,
}
impl Default for InstanceBatchOptions {
    fn default() -> Self {
        Self {
            cell_size: 32.0,
            max_distance: f32::INFINITY,
            cast_shadows: true,
            tint: Color::WHITE,
            culling: BatchCulling::Auto,
        }
    }
}
/// A mesh drawn in a half-open distance band, measured to the instance origin.
/// Overlapping bands draw both levels. Sun views use the main camera; local
/// shadows use the light position. Mesh shadow settings still apply.
///
/// ```
/// # use ponko::prelude::*;
/// use ponko::render::{InstanceBatchOptions, InstanceLevel, MaterialDesc, MeshData};
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let mat = ctx.gfx.create_material(MaterialDesc::default());
///     let near = ctx.gfx.create_mesh(&MeshData::cube(1.0), mat);
///     let far = ctx.gfx.create_mesh(&MeshData::cube(0.5), mat);
///     // The detailed mesh up to 50 units, a cheaper one beyond.
///     let levels = [
///         InstanceLevel { mesh: near, min_distance: 0.0, max_distance: 50.0, camera: true, shadows: true },
///         InstanceLevel { mesh: far, min_distance: 50.0, max_distance: f32::INFINITY, camera: true, shadows: false },
///     ];
///     let batch = ctx.gfx.create_instance_batch_levels(&levels, &[Mat4::IDENTITY], &[], InstanceBatchOptions::default());
///     assert_eq!(ctx.gfx.instance_batch_len(batch), Some(1));
/// });
/// ```
#[derive(Clone, Copy, Debug)]
pub struct InstanceLevel {
    /// Mesh and materials for this level. Must outlive the batch: while it
    /// is freed, the whole batch draws nothing.
    pub mesh: Mesh,
    /// Inclusive, finite, nonnegative lower distance.
    pub min_distance: f32,
    /// Exclusive upper distance; positive infinity is allowed.
    pub max_distance: f32,
    /// Draw in the main camera and target cameras.
    pub camera: bool,
    /// Cast sun and local-light shadows (also requires `cast_shadows`).
    pub shadows: bool,
}
#[cfg(test)]
impl InstanceLevel {
    pub(crate) fn contains(&self, distance: f32) -> bool {
        distance >= self.min_distance && distance < self.max_distance
    }
}
#[derive(Clone, Debug)]
pub(crate) struct Cell {
    pub min: Vec3,
    pub max: Vec3,
    pub start: u32,
    pub count: u32,
    /// The largest radius global illumination's probes test an instance of
    /// the cell with for their size cut: its bounding sphere's, or for
    /// distance levels a sphere around its origin that holds it. Its
    /// centre is in the cell's box, so a probe farther from the box than
    /// `reach / GI_SMALLEST` sees none of them a pixel wide.
    pub reach: f32,
}
pub(crate) struct Batch {
    pub levels: Vec<InstanceLevel>,
    pub legacy_distance: bool,
    pub min: Vec3,
    pub max: Vec3,
    pub options: InstanceBatchOptions,
    pub instances: Vec<Instance3D>,
    /// Where each instance went in `instances`, in the order the game gave
    /// them (sorted by cell there), for setting one by its index (see
    /// [`Graphics::set_instance_emissive`]). Engine side only: 4 bytes an
    /// instance, nothing on the GPU.
    pub order: Vec<u32>,
    /// Each instance's bounding sphere in the world. Shared with the
    /// renderer's copy of a batch of distance levels on the CPU path, which
    /// reads it only while global illumination is on (nothing is copied).
    pub spheres: std::sync::Arc<Vec<[f32; 4]>>,
    pub cells: Vec<Cell>,
    /// Withdrawn from the renderer because a level's mesh was freed (see
    /// `Assets3D::validate_instance_batches`).
    pub suspended: bool,
    /// The level meshes' bounds this batch was built with: its cells are
    /// built with them too, also while a mesh is evicted.
    pub bounds: (Vec3, f32),
    /// Instances counted for the automatic path choice: its own, or for an
    /// instance cell, its whole batch's when it was uploaded.
    pub route_count: u32,
    /// For an instance cell's row: the batch it belongs to.
    pub parent: Option<u32>,
    /// For a batch: its live instance cells (see `instance_cells.rs`).
    pub members: Vec<super::InstanceCell>,
    /// For a batch: how many instances its uploaded cells hold in all, kept
    /// as cells are uploaded and freed, so a cell's upload needn't sum its
    /// siblings.
    pub members_len: usize,
    /// Each instance's custom value for material shaders
    /// ([`Graphics::set_instance_custom`]), in the order of `instances`;
    /// `None` until one is set, and then the renderer keeps a buffer (or
    /// a wider record) for them: a batch that never sets one keeps none.
    pub custom: Option<Vec<[f32; 4]>>,
    /// Where in `instances` the instances moved since the renderer last
    /// heard of it are ([`Graphics::set_instance_transforms`]), in the
    /// order they were moved and possibly more than once. Their matrices
    /// are set already; their spheres and cells are worked out, and the
    /// renderer told, once a frame (`Assets3D::flush_instance_moves`).
    pub moved: Vec<u32>,
    /// How many of the instances' transforms mirror the mesh (see
    /// [`Instance3D::mirrored`]).
    pub mirrored: u32,
    /// Whether moved instances changed the batch's [`facing`](Self::facing)
    /// since the renderer last heard of it: it is handed over whole then.
    pub turned: bool,
    /// For a batch whose instances travel along paths
    /// ([`Graphics::create_path_batch`]): the paths, each instance's motion
    /// and the batch's clock (see `paths.rs`). Its `instances` hold where
    /// they were last placed on the CPU (or made).
    pub paths: Option<Box<super::paths::PathState>>,
}
/// Which of a batch's instances mirror the mesh: the renderer draws those
/// with other pipelines than the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BatchFacing {
    /// None of them.
    Plain,
    /// All of them.
    Mirrored,
    /// Some of them: each level is drawn as two, one for either kind.
    Mixed,
}

impl BatchFacing {
    /// Whether level `level` of the `levels` the renderer draws the batch
    /// with is for instances that mirror the mesh, and whether the batch
    /// also has others.
    pub(crate) fn of_level(self, level: usize, levels: usize) -> (bool, bool) {
        match self {
            BatchFacing::Plain => (false, false),
            BatchFacing::Mirrored => (true, false),
            BatchFacing::Mixed => (level >= levels / 2, true),
        }
    }
}

impl Batch {
    pub(crate) fn facing(&self) -> BatchFacing {
        match self.mirrored as usize {
            0 => BatchFacing::Plain,
            n if n == self.instances.len() => BatchFacing::Mirrored,
            _ => BatchFacing::Mixed,
        }
    }
    /// Moves every instance, sphere and box by `-delta` (see
    /// `Graphics::shift_origin`).
    pub(crate) fn shift_origin(&mut self, delta: Vec3) {
        for instance in &mut self.instances {
            let t = &mut instance.model[3];
            t[0] -= delta.x;
            t[1] -= delta.y;
            t[2] -= delta.z;
        }
        for sphere in std::sync::Arc::make_mut(&mut self.spheres) {
            sphere[0] -= delta.x;
            sphere[1] -= delta.y;
            sphere[2] -= delta.z;
        }
        for cell in &mut self.cells {
            cell.min -= delta;
            cell.max -= delta;
        }
        self.min -= delta;
        self.max -= delta;
        if let Some(paths) = &mut self.paths {
            paths.baked.shift_origin(delta);
            paths.paths_changed = true;
        }
    }
    fn new(mesh: Mesh, transforms: &[Mat4], options: InstanceBatchOptions, bounds: (Vec3, f32)) -> Self {
        Self::levels(
            &[InstanceLevel {
                mesh,
                min_distance: 0.0,
                max_distance: options.max_distance,
                camera: true,
                shadows: true,
            }],
            transforms,
            &[],
            &[],
            &[],
            options,
            bounds,
            true,
        )
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn levels(
        levels: &[InstanceLevel],
        transforms: &[Mat4],
        colors: &[Color],
        emissive: &[f32],
        custom: &[Vec4],
        options: InstanceBatchOptions,
        bounds: (Vec3, f32),
        legacy_distance: bool,
    ) -> Self {
        Self::keyed(
            levels,
            transforms,
            colors,
            emissive,
            custom,
            options,
            bounds,
            legacy_distance,
            None,
        )
    }
    /// [`levels`](Self::levels), with the instances grouped into cells by
    /// `keys` (one an instance) where given, instead of by the cell of the
    /// world their bounding sphere's centre is in.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn keyed(
        levels: &[InstanceLevel],
        transforms: &[Mat4],
        colors: &[Color],
        emissive: &[f32],
        custom: &[Vec4],
        options: InstanceBatchOptions,
        bounds: (Vec3, f32),
        legacy_distance: bool,
        keys: Option<&[[i32; 3]]>,
    ) -> Self {
        assert!(
            colors.is_empty() || colors.len() == transforms.len(),
            "instance colors must be empty or match transform count"
        );
        assert!(
            emissive.is_empty() || emissive.len() == transforms.len(),
            "instance emissive strengths: {} given for {} instances; give one per instance, or none for 1 each",
            emissive.len(),
            transforms.len()
        );
        check_emissive(emissive);
        assert!(
            custom.is_empty() || custom.len() == transforms.len(),
            "instance custom values: {} given for {} instances; give one per instance, or none",
            custom.len(),
            transforms.len()
        );
        check_custom(custom);
        assert!(
            options.cell_size.is_finite() && options.cell_size > 0.0,
            "instance batch: cell_size must be finite and > 0; choose a positive cell size"
        );
        assert!(
            options.max_distance >= 0.0,
            "instance batch: max_distance must be >= 0; use 0 for unlimited distance"
        );
        assert!(
            transforms.len() <= 16_777_216,
            "instance batch: too many instances; split into batches of at most 16777216"
        );
        let mut sorted: Vec<_> = transforms
            .iter()
            .enumerate()
            .map(|(index, &m)| {
                assert!(
                    m.is_finite() && m.row(3) == glam::Vec4::W,
                    "instances require finite affine transforms"
                );
                let center = m.transform_point3(bounds.0);
                let radius = bounds.1 * Vec3::new(m.x_axis.length(), m.y_axis.length(), m.z_axis.length()).length();
                let key = match keys {
                    Some(keys) => keys[index],
                    None => (center / options.cell_size).floor().as_ivec3().to_array(),
                };
                (
                    key,
                    m,
                    center,
                    radius,
                    colors.get(index).copied().unwrap_or(options.tint),
                    emissive.get(index).copied().unwrap_or(1.0),
                    index as u32,
                )
            })
            .collect();
        sorted.sort_by_key(|e| e.0);
        let mut batch = Self {
            levels: levels.to_vec(),
            legacy_distance,
            min: Vec3::splat(f32::INFINITY),
            max: Vec3::splat(f32::NEG_INFINITY),
            options,
            instances: Vec::with_capacity(sorted.len()),
            order: vec![0; sorted.len()],
            spheres: Default::default(),
            cells: Vec::new(),
            suspended: false,
            bounds,
            route_count: transforms.len() as u32,
            parent: None,
            members: Vec::new(),
            members_len: 0,
            custom: (!custom.is_empty()).then(|| Vec::with_capacity(custom.len())),
            moved: Vec::new(),
            mirrored: 0,
            turned: false,
            paths: None,
        };
        let mut spheres = Vec::with_capacity(sorted.len());
        let mut previous = None;
        for (key, matrix, center, radius, color, emissive, index) in sorted {
            batch.order[index as usize] = batch.instances.len() as u32;
            if previous != Some(key) || batch.cells.last().is_some_and(|c| c.count == 256) {
                batch.cells.push(Cell {
                    min: center - radius,
                    max: center + radius,
                    start: batch.instances.len() as u32,
                    count: 0,
                    reach: 0.0,
                });
                previous = Some(key);
            }
            let cell = batch.cells.last_mut().unwrap();
            cell.min = cell.min.min(center - radius);
            cell.max = cell.max.max(center + radius);
            if !legacy_distance {
                // Origin bounds keep broad distance rejection conservative even
                // for off-centre meshes and shadow proxies.
                cell.min = cell.min.min(matrix.w_axis.truncate());
                cell.max = cell.max.max(matrix.w_axis.truncate());
            }
            batch.min = batch.min.min(cell.min);
            batch.max = batch.max.max(cell.max);
            cell.count += 1;
            let reach = if legacy_distance {
                radius
            } else {
                center.distance(matrix.w_axis.truncate()) + radius
            };
            cell.reach = cell.reach.max(reach);
            let mut model = matrix.to_cols_array_2d();
            model[0][3] = super::projected::receiver_mask(None);
            batch.instances.push(
                Instance3D {
                    model,
                    color: super::linear(color),
                }
                .with_emissive(emissive),
            );
            spheres.push(center.extend(radius).to_array());
            if let Some(values) = &mut batch.custom {
                values.push(custom[index as usize].to_array());
            }
        }
        batch.spheres = std::sync::Arc::new(spheres);
        batch.mirrored = batch.instances.iter().filter(|i| i.mirrored()).count() as u32;
        batch
    }
}
impl Batch {
    /// Works the cells, spheres and box out again for level meshes now
    /// within `bounds` (`Graphics::update_mesh`): each instance stays in
    /// its cell, whose box and reach grow or shrink to hold it. No
    /// allocation unless the spheres are shared with the renderer.
    pub(crate) fn rebound(&mut self, bounds: (Vec3, f32)) {
        self.bounds = bounds;
        self.min = Vec3::splat(f32::INFINITY);
        self.max = Vec3::splat(f32::NEG_INFINITY);
        let spheres = std::sync::Arc::make_mut(&mut self.spheres);
        for cell in &mut self.cells {
            cell.min = Vec3::splat(f32::INFINITY);
            cell.max = Vec3::splat(f32::NEG_INFINITY);
            cell.reach = 0.0;
            for at in cell.start as usize..(cell.start + cell.count) as usize {
                let m = &self.instances[at].model;
                // Column 0's w holds the receiver mask and column 3's the
                // emissive strength; the transform is affine.
                let axis = |c: usize| Vec3::new(m[c][0], m[c][1], m[c][2]);
                let origin = axis(3);
                let center = axis(0) * bounds.0.x + axis(1) * bounds.0.y + axis(2) * bounds.0.z + origin;
                let radius = bounds.1 * Vec3::new(axis(0).length(), axis(1).length(), axis(2).length()).length();
                cell.min = cell.min.min(center - radius);
                cell.max = cell.max.max(center + radius);
                if !self.legacy_distance {
                    cell.min = cell.min.min(origin);
                    cell.max = cell.max.max(origin);
                }
                let reach = if self.legacy_distance {
                    radius
                } else {
                    center.distance(origin) + radius
                };
                cell.reach = cell.reach.max(reach);
                spheres[at] = center.extend(radius).to_array();
            }
            self.min = self.min.min(cell.min);
            self.max = self.max.max(cell.max);
        }
        // A path batch's cells hold its paths, not where it was placed.
        self.path_cells(None);
    }
}

impl Graphics {
    /// Builds the instance batches (and instance cells) with `mesh` in a
    /// level again around its new bounds, and hands the renderer the live
    /// ones, whose draws read the mesh's new place (`update_mesh`).
    pub(crate) fn rebound_instance_batches(&mut self, mesh: Mesh) {
        let mut changed = false;
        for row in 0..self.assets3d.instance_batches.len() {
            let Some(batch) = &self.assets3d.instance_batches[row] else {
                continue;
            };
            if !batch.levels.iter().any(|l| l.mesh == mesh) {
                continue;
            }
            let bounds = if batch.legacy_distance {
                self.assets3d.live_bounds(batch.levels[0].mesh.id)
            } else {
                self.instance_level_bounds(&batch.levels)
            };
            // A level's mesh is freed: the batch is withdrawn until it is
            // live again, built with the bounds it has.
            let (Some(bounds), Some(batch)) = (bounds, self.assets3d.instance_batches[row].as_mut()) else {
                continue;
            };
            batch.rebound(bounds);
            if !batch.suspended
                && let Some(r) = self.renderer.as_mut()
            {
                r.set_instance_batch(row as u32, Some(batch));
            }
            changed = true;
        }
        if changed {
            self.assets3d.instance_batch_revision = self.assets3d.instance_batch_revision.wrapping_add(1);
        }
    }
}

/// Panics for a custom value a shader can't be given exactly: one with a
/// component that is not finite (a GPU may change a NaN's bits).
pub(crate) fn check_custom(custom: &[Vec4]) {
    assert!(
        custom.iter().all(|v| v.is_finite()),
        "instance custom values must be finite; pack integers as floats (exact up to 16777216), not as float bits"
    );
}
/// Panics for an emissive strength a shader can't take: one that is not
/// finite or is below zero.
pub(crate) fn check_emissive(emissive: &[f32]) {
    assert!(
        emissive.iter().all(|e| e.is_finite() && *e >= 0.0),
        "instance emissive strengths must be finite and >= 0 (0: dark, 1: the material's emissive)"
    );
}

impl Batch {
    /// Sets the emissive strengths of the instances the game gave from
    /// `first` on (in its order) to `emissive`, and lists where the ones that
    /// changed are in `instances` in `changed`, ascending.
    pub(crate) fn set_emissive(&mut self, first: usize, emissive: &[f32], changed: &mut Vec<u32>) {
        assert!(
            first
                .checked_add(emissive.len())
                .is_some_and(|end| end <= self.order.len()),
            "instance emissive: first {first} + {} values is past the {} instances; set the ones the batch or cell has",
            emissive.len(),
            self.order.len()
        );
        check_emissive(emissive);
        changed.clear();
        for (&at, &value) in self.order[first..].iter().zip(emissive) {
            let instance = &mut self.instances[at as usize];
            if instance.emissive().to_bits() != value.to_bits() {
                *instance = instance.with_emissive(value);
                changed.push(at);
            }
        }
        changed.sort_unstable();
    }

    /// The emissive strength of the instance the game gave at `index`.
    pub(crate) fn emissive(&self, index: usize) -> Option<f32> {
        let at = *self.order.get(index)?;
        Some(self.instances[at as usize].emissive())
    }

    /// Sets the custom values of the instances the game gave from `first`
    /// on to `values`, and lists where the ones that changed are in
    /// `instances` in `changed`, ascending. True when the batch had none
    /// until now (every other instance's is then zero, and the renderer
    /// makes room for them all); setting only zeros on such a batch
    /// changes nothing.
    pub(crate) fn set_custom(&mut self, first: usize, values: &[Vec4], changed: &mut Vec<u32>) -> bool {
        assert!(
            first
                .checked_add(values.len())
                .is_some_and(|end| end <= self.order.len()),
            "instance custom values: first {first} + {} values is past the {} instances; set the ones the batch or cell has",
            values.len(),
            self.order.len()
        );
        check_custom(values);
        changed.clear();
        let added = self.custom.is_none();
        if added && values.iter().all(|v| *v == Vec4::ZERO) {
            return false;
        }
        let len = self.instances.len();
        let custom = self.custom.get_or_insert_with(|| vec![[0.0; 4]; len]);
        for (&at, value) in self.order[first..].iter().zip(values) {
            let value = value.to_array();
            let kept = &mut custom[at as usize];
            if kept.map(f32::to_bits) != value.map(f32::to_bits) {
                *kept = value;
                changed.push(at);
            }
        }
        changed.sort_unstable();
        added
    }

    /// The custom value of the instance the game gave at `index` (zero
    /// unless set).
    pub(crate) fn custom_at(&self, index: usize) -> Option<Vec4> {
        let at = *self.order.get(index)? as usize;
        Some(self.custom.as_ref().map_or(Vec4::ZERO, |c| Vec4::from_array(c[at])))
    }

    /// The transform of the instance the game gave at `index`.
    pub(crate) fn transform_at(&self, index: usize) -> Option<Mat4> {
        let at = *self.order.get(index)?;
        if let Some(paths) = &self.paths {
            return Some(paths.transform_at(at as usize));
        }
        Some(affine(&self.instances[at as usize]))
    }

    /// Gives the instances the game gave from `first` on the transforms
    /// `transforms`, where they are in `instances` (their cells stay), and
    /// notes them in `moved`. Their spheres and cells follow in
    /// [`finish_moves`](Self::finish_moves).
    pub(crate) fn move_instances(&mut self, first: usize, transforms: &[Mat4]) {
        assert!(
            first
                .checked_add(transforms.len())
                .is_some_and(|end| end <= self.order.len()),
            "instance transforms: first {first} + {} transforms is past the {} instances; move the ones the batch or cell has",
            transforms.len(),
            self.order.len()
        );
        let facing = self.facing();
        for (&at, m) in self.order[first..].iter().zip(transforms) {
            assert!(
                m.is_finite() && m.row(3) == Vec4::W,
                "instances require finite affine transforms"
            );
            let instance = &mut self.instances[at as usize];
            let mut model = m.to_cols_array_2d();
            // The w components carry the instance's own data (decal
            // layers, fade, lightmap, emissive strength): kept.
            for (column, kept) in model.iter_mut().zip(&instance.model) {
                column[3] = kept[3];
            }
            let was = instance.mirrored();
            instance.model = model;
            match (was, instance.mirrored()) {
                (false, true) => self.mirrored += 1,
                (true, false) => self.mirrored -= 1,
                _ => {}
            }
            self.moved.push(at);
        }
        self.turned |= self.facing() != facing;
    }

    /// Works out what the instances in `moved` changed: their bounding
    /// spheres, the boxes and reach of the cells they are in (each worked
    /// out again from all its instances, so a cell shrinks too when its
    /// instances come back together) and the batch's box. `cells` gets the
    /// touched cells, ascending; `moved` is left sorted, each once. The
    /// spheres must not be shared (the renderer lets go of its copy first),
    /// or they are copied.
    pub(crate) fn finish_moves(&mut self, cells: &mut Vec<u32>) {
        cells.clear();
        if self.moved.is_empty() {
            return;
        }
        self.moved.sort_unstable();
        self.moved.dedup();
        let (center, radius) = self.bounds;
        let spheres = std::sync::Arc::make_mut(&mut self.spheres);
        for &at in &self.moved {
            let m = affine(&self.instances[at as usize]);
            let c = m.transform_point3(center);
            let r = radius * Vec3::new(m.x_axis.length(), m.y_axis.length(), m.z_axis.length()).length();
            spheres[at as usize] = c.extend(r).to_array();
        }
        for &at in &self.moved {
            let cell = self.cells.partition_point(|c| c.start <= at) - 1;
            if cells.last() != Some(&(cell as u32)) {
                cells.push(cell as u32);
            }
        }
        for &c in cells.iter() {
            let cell = &mut self.cells[c as usize];
            let (mut min, mut max, mut reach) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY), 0.0f32);
            for i in cell.start..cell.start + cell.count {
                let [x, y, z, r] = spheres[i as usize];
                let c = Vec3::new(x, y, z);
                min = min.min(c - r);
                max = max.max(c + r);
                if self.legacy_distance {
                    reach = reach.max(r);
                } else {
                    let [ox, oy, oz, _] = self.instances[i as usize].model[3];
                    let origin = Vec3::new(ox, oy, oz);
                    min = min.min(origin);
                    max = max.max(origin);
                    reach = reach.max(c.distance(origin) + r);
                }
            }
            (cell.min, cell.max, cell.reach) = (min, max, reach);
        }
        (self.min, self.max) = self.cells.iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(min, max), c| (min.min(c.min), max.max(c.max)),
        );
    }
}

/// An instance's transform, without the data its w components carry.
fn affine(instance: &Instance3D) -> Mat4 {
    let mut model = instance.model;
    for column in &mut model {
        column[3] = 0.0;
    }
    model[3][3] = 1.0;
    Mat4::from_cols_array_2d(&model)
}

/// # Instances and crowds
///
/// Many copies of one mesh in one draw.
impl Graphics {
    /// Uploads transforms once; the mesh retains its normal materials.
    /// See [`InstanceBatch`] for an example. Empty batches are valid. For
    /// skinned meshes use model entities with `Skeleton`/`SkinOf` instead.
    ///
    /// # Panics
    ///
    /// For a freed mesh or a skinned one, an `options.cell_size` that is not
    /// finite and positive, a negative `options.max_distance`, more than
    /// 16 777 216 transforms, or a transform that is not finite and affine.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::render::{InstanceBatchOptions, MaterialDesc, MeshData};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let mat = ctx.gfx.create_material(MaterialDesc::default());
    ///     let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), mat);
    ///     // A grove: three trees, culled cell by cell.
    ///     let trees: Vec<Mat4> = (0..3).map(|i| Mat4::from_translation(vec3(i as f32 * 10.0, 0.0, 0.0))).collect();
    ///     let batch = ctx.gfx.create_instance_batch(mesh, &trees, InstanceBatchOptions::default());
    ///     assert_eq!(ctx.gfx.instance_batch_len(batch), Some(3));
    /// });
    /// ```
    pub fn create_instance_batch(
        &mut self,
        mesh: Mesh,
        transforms: &[Mat4],
        options: InstanceBatchOptions,
    ) -> InstanceBatch {
        self.check_static_instance_mesh(mesh);
        let bounds = self
            .assets3d
            .live_bounds(mesh.id)
            .expect("instance batch: mesh is freed or foreign; create a live mesh in this game");
        let batch = Batch::new(mesh, transforms, options, bounds);
        self.add_instance_batch(batch)
    }
    /// Hands a new batch to the renderer and keeps it: its handle.
    pub(crate) fn add_instance_batch(&mut self, batch: Batch) -> InstanceBatch {
        let id = self.assets3d.instance_batches.len() as u32;
        if let Some(r) = self.renderer.as_mut() {
            r.set_instance_batch(id, Some(&batch));
        }
        self.assets3d.instance_batches.push(Some(batch));
        self.assets3d.instance_batch_revision = self.assets3d.instance_batch_revision.wrapping_add(1);
        InstanceBatch { id }
    }
    /// Creates levels sharing one transform/colour population. Bands use origin
    /// distance, independently of `options.max_distance` (legacy API only).
    /// Empty colours use `options.tint`; otherwise one sRGB colour is required
    /// per transform. Cell width and `cast_shadows` apply to every level.
    ///
    /// # Panics
    ///
    /// For no levels, a level whose mesh is freed or skinned, or a distance
    /// band that is not finite, nonnegative and ordered; for colours that are
    /// neither empty nor one per transform; and for the invalid options and
    /// transforms of [`create_instance_batch`](Self::create_instance_batch).
    ///
    /// See [`InstanceLevel`] for an example.
    pub fn create_instance_batch_levels(
        &mut self,
        levels: &[InstanceLevel],
        transforms: &[Mat4],
        colors: &[Color],
        options: InstanceBatchOptions,
    ) -> InstanceBatch {
        let bounds = self
            .instance_level_bounds(levels)
            .expect("instance level: mesh is freed or foreign; create a live mesh in this game");
        let batch = Batch::levels(levels, transforms, colors, &[], &[], options, bounds, false);
        let id = self.assets3d.instance_batches.len() as u32;
        if let Some(r) = self.renderer.as_mut() {
            r.set_instance_batch(id, Some(&batch));
        }
        self.assets3d.instance_batches.push(Some(batch));
        self.assets3d.instance_batch_revision = self.assets3d.instance_batch_revision.wrapping_add(1);
        InstanceBatch { id }
    }
    pub(crate) fn check_static_instance_mesh(&self, mesh: Mesh) {
        assert!(
            self.assets3d
                .skins
                .get(mesh.slot() as usize)
                .is_none_or(Option::is_none),
            "skinned meshes cannot use persistent instance batches: spawn Model entities with Skeleton or SkinOf so each pose is evaluated"
        );
    }
    pub(crate) fn instance_level_bounds(&self, levels: &[InstanceLevel]) -> Option<(Vec3, f32)> {
        assert!(!levels.is_empty(), "instance batch requires at least one level");
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = Vec3::splat(f32::NEG_INFINITY);
        for level in levels {
            assert!(
                level.min_distance.is_finite() && level.min_distance >= 0.0 && level.max_distance > level.min_distance,
                "instance level: use finite min_distance >= 0 and max_distance > min_distance"
            );
            self.check_static_instance_mesh(level.mesh);
            let (center, radius) = self.assets3d.live_bounds(level.mesh.id)?;
            lo = lo.min(center - radius);
            hi = hi.max(center + radius);
        }
        // A sphere around the boxes' centre holding every level's sphere:
        // a level's own when they are alike (the box's corners would be
        // farther by up to the square root of 3).
        let center = (lo + hi) * 0.5;
        let radius = levels
            .iter()
            .filter_map(|l| self.assets3d.live_bounds(l.mesh.id))
            .map(|(c, r)| c.distance(center) + r)
            .fold(0.0, f32::max);
        Some((center, radius))
    }
    /// Changes a live batch's culling preference and immediately reselects its
    /// path using the current materials. Returns false for a freed batch.
    /// Device capability and size limits still apply to `PreferGpu`.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::render::{InstanceBatchOptions, MaterialDesc, MeshData};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let mat = ctx.gfx.create_material(MaterialDesc::default());
    ///     let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), mat);
    ///     let batch = ctx.gfx.create_instance_batch(mesh, &[Mat4::IDENTITY], InstanceBatchOptions::default());
    ///     assert!(ctx.gfx.set_instance_batch_culling(batch, ponko::render::BatchCulling::PreferCpu));
    ///     ctx.gfx.free(batch);
    ///     assert!(!ctx.gfx.set_instance_batch_culling(batch, ponko::render::BatchCulling::PreferGpu), "freed");
    /// });
    /// ```
    pub fn set_instance_batch_culling(&mut self, batch: InstanceBatch, culling: BatchCulling) -> bool {
        let Some(Some(data)) = self.assets3d.instance_batches.get_mut(batch.id as usize) else {
            return false;
        };
        data.options.culling = culling;
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.set_instance_batch(batch.id, Some(data));
        }
        self.assets3d.instance_batch_revision = self.assets3d.instance_batch_revision.wrapping_add(1);
        self.set_instance_cells_culling(batch.id, culling);
        true
    }
    /// Replaces transforms and rebuilds cells. Returns false for a freed handle.
    /// See [`InstanceBatch`].
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::render::{InstanceBatchOptions, MaterialDesc, MeshData};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let mat = ctx.gfx.create_material(MaterialDesc::default());
    ///     let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), mat);
    ///     let batch = ctx.gfx.create_instance_batch(mesh, &[Mat4::IDENTITY], InstanceBatchOptions::default());
    ///     assert!(ctx.gfx.update_instance_batch(batch, &[Mat4::IDENTITY, Mat4::from_translation(Vec3::X)]));
    ///     assert_eq!(ctx.gfx.instance_batch_len(batch), Some(2));
    /// });
    /// ```
    pub fn update_instance_batch(&mut self, batch: InstanceBatch, transforms: &[Mat4]) -> bool {
        self.update_instance_batch_colors(batch, transforms, &[])
    }
    /// Replaces transforms and sRGB colours, rebuilding cells. Empty colours
    /// restore the uniform tint, as does `update_instance_batch`.
    /// Returns false for a freed batch or mesh.
    ///
    /// # Panics
    ///
    /// For colours that are neither empty nor one per transform, or a
    /// transform that is not finite and affine.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::render::{InstanceBatchOptions, MaterialDesc, MeshData};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let mat = ctx.gfx.create_material(MaterialDesc::default());
    ///     let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), mat);
    ///     let batch = ctx.gfx.create_instance_batch(mesh, &[Mat4::IDENTITY; 2], InstanceBatchOptions::default());
    ///     // One sRGB colour per transform.
    ///     assert!(ctx.gfx.update_instance_batch_colors(batch, &[Mat4::IDENTITY; 2], &[Color::RED, Color::BLUE]));
    ///     // Empty colours restore the batch's tint.
    ///     assert!(ctx.gfx.update_instance_batch_colors(batch, &[Mat4::IDENTITY; 2], &[]));
    /// });
    /// ```
    pub fn update_instance_batch_colors(
        &mut self,
        batch: InstanceBatch,
        transforms: &[Mat4],
        colors: &[Color],
    ) -> bool {
        let Some(Some(old)) = self.assets3d.instance_batches.get(batch.id as usize) else {
            return false;
        };
        let bounds = if old.legacy_distance {
            self.assets3d.live_bounds(old.levels[0].mesh.id)
        } else {
            self.instance_level_bounds(&old.levels)
        };
        let Some(bounds) = bounds else {
            return false;
        };
        let mut new = Batch::levels(
            &old.levels,
            transforms,
            colors,
            &[],
            &[],
            old.options,
            bounds,
            old.legacy_distance,
        );
        // Its instance cells stay as they are.
        new.members = old.members.clone();
        new.members_len = old.members_len;
        if let Some(r) = self.renderer.as_mut() {
            r.set_instance_batch(batch.id, Some(&new));
        }
        self.assets3d.instance_batches[batch.id as usize] = Some(new);
        self.assets3d.instance_batch_revision = self.assets3d.instance_batch_revision.wrapping_add(1);
        true
    }
    /// Sets how strongly instances of `batch` glow: `emissive[i]` for the
    /// instance at index `first + i`, in the order the transforms were given
    /// when the batch was made or last updated. Each copy multiplies its
    /// material's [`emissive`](crate::render::MaterialDesc::emissive) color
    /// and [`emissive_map`](crate::render::MaterialDesc::emissive_map) by
    /// it: 0 is dark, 1 (every instance's strength until set) glows as the
    /// material says, and more is brighter. So one mesh and one material
    /// draw lit and unlit copies (windows lit in some houses, street lamps
    /// that come on at dusk) in the batch's draws, with no more of them.
    ///
    /// Only the instances whose strength changed are uploaded again, each
    /// as one record where it is: setting one copy uploads one instance, not
    /// the batch. It costs no more instance data than a batch without it.
    /// Emission lights the picture's bloom and global illumination as a
    /// material's does, and casts no shadow. A material shader's `surface`
    /// gets `emissive` already multiplied, and reads the strength with
    /// `ponko_instance_emissive()`.
    ///
    /// Replacing the transforms ([`update_instance_batch`](Self::update_instance_batch),
    /// [`update_instance_batch_colors`](Self::update_instance_batch_colors))
    /// sets every strength back to 1. The batch's [instance cells](crate::render::InstanceCell)
    /// have their own ([`set_instance_cell_emissive`](Self::set_instance_cell_emissive)).
    /// Returns false for a freed batch.
    ///
    /// # Panics
    ///
    /// If `first + emissive.len()` is more than the batch's instances, or a
    /// strength is negative or not finite.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::render::{InstanceBatchOptions, MaterialDesc, MeshData};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     // A window that glows warm where it is lit.
    ///     let glass = MaterialDesc::default().with_emissive(Color::rgb(1.0, 0.8, 0.4));
    ///     let glass_material = ctx.gfx.create_material(glass);
    ///     let window = ctx.gfx.create_mesh(&MeshData::cube(1.0), glass_material);
    ///     let at: Vec<Mat4> = (0..4).map(|i| Mat4::from_translation(vec3(i as f32 * 3.0, 0.0, 0.0))).collect();
    ///     let windows = ctx.gfx.create_instance_batch(window, &at, InstanceBatchOptions::default());
    ///     // Dusk: the first two are lit, the others dark.
    ///     assert!(ctx.gfx.set_instance_emissive(windows, 0, &[1.0, 1.0, 0.0, 0.0]));
    ///     // Later, the last one comes on too: only it is uploaded again.
    ///     assert!(ctx.gfx.set_instance_emissive(windows, 3, &[1.0]));
    ///     assert_eq!(ctx.gfx.instance_emissive(windows, 2), Some(0.0));
    /// });
    /// ```
    pub fn set_instance_emissive(&mut self, batch: InstanceBatch, first: usize, emissive: &[f32]) -> bool {
        match self.assets3d.instance_batches.get(batch.id as usize) {
            Some(Some(b)) if b.parent.is_none() => self.set_row_emissive(batch.id, first, emissive),
            _ => false,
        }
    }

    /// The emissive strength of `batch`'s instance at `index` (in the order
    /// its transforms were given), as
    /// [`set_instance_emissive`](Self::set_instance_emissive) set it: 1
    /// unless set. `None` for a freed batch or an index past its instances.
    #[must_use]
    pub fn instance_emissive(&self, batch: InstanceBatch, index: usize) -> Option<f32> {
        match self.assets3d.instance_batches.get(batch.id as usize) {
            Some(Some(b)) if b.parent.is_none() => b.emissive(index),
            _ => None,
        }
    }

    /// Sets the emissive strengths of `row` of `instance_batches` (a batch,
    /// or an instance cell's row) from `first` on, and writes the instances
    /// that changed to the renderer. False for a freed row.
    pub(crate) fn set_row_emissive(&mut self, row: u32, first: usize, emissive: &[f32]) -> bool {
        let mut changed = std::mem::take(&mut self.assets3d.emissive_changed);
        let Some(Some(batch)) = self.assets3d.instance_batches.get_mut(row as usize) else {
            self.assets3d.emissive_changed = changed;
            return false;
        };
        batch.set_emissive(first, emissive, &mut changed);
        if !changed.is_empty() {
            // A suspended batch is handed over whole when it comes back.
            if !batch.suspended
                && let Some(r) = self.renderer.as_mut()
            {
                r.write_instance_records(row, batch, &changed);
            }
            self.assets3d.instance_batch_revision = self.assets3d.instance_batch_revision.wrapping_add(1);
        }
        self.assets3d.emissive_changed = changed;
        true
    }

    /// Moves instances of `batch` without rebuilding it: `transforms[i]`
    /// becomes the transform of the instance at index `first + i`, in the
    /// order the transforms were given when the batch was made or last
    /// updated. Indices are stable: an instance keeps its index, its colour,
    /// emissive strength and custom value, and its place in its cell, so
    /// nothing is sorted again and only the moved instances' records and
    /// their cells' boxes are uploaded, once a frame however many calls
    /// moved them (moving 1,000 of a 100,000-instance batch uploads about
    /// 100 KB, where [`update_instance_batch`](Self::update_instance_batch)
    /// uploads the whole batch).
    ///
    /// Culling stays exact: each cell an instance moved in is worked out
    /// again from its instances, so it grows to follow an instance that
    /// leaves it and shrinks when it comes back. An instance that moves
    /// far from the others of its cell keeps that cell's box large, and
    /// with it the cost of drawing that cell; `update_instance_batch`
    /// regroups the instances by where they are now.
    ///
    /// Call it as often as needed: scattered single instances cost about
    /// what one call for all of them does. A batch's
    /// [instance cells](crate::render::InstanceCell) have their own
    /// ([`set_instance_cell_transforms`](Self::set_instance_cell_transforms)).
    /// Returns false for a freed batch, and for a
    /// [path batch](Self::create_path_batch), whose instances move as their
    /// [motions](Self::set_instance_path_motion) say.
    ///
    /// # Panics
    ///
    /// If `first + transforms.len()` is more than the batch's instances, or
    /// a transform isn't finite and affine.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::render::{InstanceBatchOptions, MaterialDesc, MeshData};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let mat = ctx.gfx.create_material(MaterialDesc::default());
    ///     let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), mat);
    ///     let at: Vec<Mat4> = (0..1000).map(|i| Mat4::from_translation(vec3(i as f32, 0.0, 0.0))).collect();
    ///     let drones = ctx.gfx.create_instance_batch(mesh, &at, InstanceBatchOptions::default());
    ///     // Each frame a few of them move: only those are uploaded.
    ///     let moved = Mat4::from_translation(vec3(10.0, 0.0, 5.0));
    ///     assert!(ctx.gfx.set_instance_transforms(drones, 10, &[moved]));
    ///     assert_eq!(ctx.gfx.instance_transform(drones, 10), Some(moved));
    /// });
    /// ```
    pub fn set_instance_transforms(&mut self, batch: InstanceBatch, first: usize, transforms: &[Mat4]) -> bool {
        match self.assets3d.instance_batches.get(batch.id as usize) {
            Some(Some(b)) if b.parent.is_none() && b.paths.is_none() => {
                self.set_row_transforms(batch.id, first, transforms)
            }
            _ => false,
        }
    }

    /// The transform of `batch`'s instance at `index` (in the order its
    /// transforms were given), as made or last moved; for a
    /// [path batch](Self::create_path_batch), where it is on its path now,
    /// as the next frame draws it (the GPU places it with the same
    /// arithmetic). `None` for a freed batch or an index past its instances.
    #[must_use]
    pub fn instance_transform(&self, batch: InstanceBatch, index: usize) -> Option<Mat4> {
        match self.assets3d.instance_batches.get(batch.id as usize) {
            Some(Some(b)) if b.parent.is_none() => b.transform_at(index),
            _ => None,
        }
    }

    /// Gives instances of `batch` a value of the game's own for material
    /// shaders: `values[i]` for the instance at index `first + i`, in the
    /// order the transforms were given. A shader reads it with
    /// `ponko_instance_custom()` (a `vec4<f32>`) in `vertex` and in
    /// `surface`, so one mesh and one material draw many variants in the
    /// batch's draws: team colours on several parts, a palette index, how
    /// wet or damaged each copy is, an animation phase. An instance nobody
    /// set one for, and every model that isn't an instance of such a
    /// batch, reads zero.
    ///
    /// A batch keeps no room for them until the first value that isn't
    /// zero is set (that call uploads the batch again); then 16 bytes an
    /// instance more, and only the instances whose value changed are
    /// uploaded again. Values must be finite: integers (a palette index,
    /// or a colour as `r * 65536 + g * 256 + b`) are exact up to
    /// 16,777,216 as floats. Replacing the transforms
    /// ([`update_instance_batch`](Self::update_instance_batch)) sets every
    /// value back to zero; [`set_instance_transforms`](Self::set_instance_transforms)
    /// keeps them. The batch's [instance cells](crate::render::InstanceCell)
    /// have their own ([`set_instance_cell_custom`](Self::set_instance_cell_custom)).
    /// Returns false for a freed batch.
    ///
    /// # Panics
    ///
    /// If `first + values.len()` is more than the batch's instances, or a
    /// value is not finite.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::render::{InstanceBatchOptions, MaterialDesc, MeshData};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let mat = ctx.gfx.create_material(MaterialDesc::default());
    ///     let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), mat);
    ///     let at = [Mat4::IDENTITY, Mat4::from_translation(Vec3::X * 3.0)];
    ///     let crates = ctx.gfx.create_instance_batch(mesh, &at, InstanceBatchOptions::default());
    ///     // The second crate is half wet; its shader reads ponko_instance_custom().x.
    ///     assert!(ctx.gfx.set_instance_custom(crates, 1, &[vec4(0.5, 0.0, 0.0, 0.0)]));
    ///     assert_eq!(ctx.gfx.instance_custom(crates, 0), Some(Vec4::ZERO));
    /// });
    /// ```
    pub fn set_instance_custom(&mut self, batch: InstanceBatch, first: usize, values: &[Vec4]) -> bool {
        match self.assets3d.instance_batches.get(batch.id as usize) {
            Some(Some(b)) if b.parent.is_none() => self.set_row_custom(batch.id, first, values),
            _ => false,
        }
    }

    /// The custom value of `batch`'s instance at `index` (in the order its
    /// transforms were given), as [`set_instance_custom`](Self::set_instance_custom)
    /// set it: zero unless set. `None` for a freed batch or an index past
    /// its instances.
    #[must_use]
    pub fn instance_custom(&self, batch: InstanceBatch, index: usize) -> Option<Vec4> {
        match self.assets3d.instance_batches.get(batch.id as usize) {
            Some(Some(b)) if b.parent.is_none() => b.custom_at(index),
            _ => None,
        }
    }

    /// Sets the custom values of `row` of `instance_batches` (a batch, or
    /// an instance cell's row) from `first` on: the first values a row
    /// gets hand it to the renderer again, later ones write the instances
    /// that changed. False for a freed row.
    pub(crate) fn set_row_custom(&mut self, row: u32, first: usize, values: &[Vec4]) -> bool {
        let mut changed = std::mem::take(&mut self.assets3d.emissive_changed);
        let Some(Some(batch)) = self.assets3d.instance_batches.get_mut(row as usize) else {
            self.assets3d.emissive_changed = changed;
            return false;
        };
        let added = batch.set_custom(first, values, &mut changed);
        if added || !changed.is_empty() {
            // A suspended batch is handed over whole when it comes back.
            if !batch.suspended
                && let Some(r) = self.renderer.as_mut()
            {
                if added {
                    r.set_instance_batch(row, Some(batch));
                } else {
                    r.write_instance_records(row, batch, &changed);
                }
            }
            self.assets3d.instance_batch_revision = self.assets3d.instance_batch_revision.wrapping_add(1);
        }
        self.assets3d.emissive_changed = changed;
        true
    }

    /// Moves instances of `row` (a batch, or an instance cell's row) from
    /// `first` on; the renderer hears of it in the frame's
    /// [`flush_instance_moves`](Self::flush_instance_moves). False for a
    /// freed row.
    pub(crate) fn set_row_transforms(&mut self, row: u32, first: usize, transforms: &[Mat4]) -> bool {
        let a = &mut self.assets3d;
        let Some(Some(batch)) = a.instance_batches.get_mut(row as usize) else {
            return false;
        };
        let pending = !batch.moved.is_empty();
        batch.move_instances(first, transforms);
        if batch.moved.is_empty() {
            return true;
        }
        // Moved again and again with no frame between (a headless run
        // without frames): each instance listed once keeps it bounded.
        if batch.moved.len() > 2 * batch.instances.len() + 1024 {
            batch.moved.sort_unstable();
            batch.moved.dedup();
        }
        if !pending {
            a.moved_rows.push(row);
        }
        a.instance_batch_revision = a.instance_batch_revision.wrapping_add(1);
        true
    }

    /// Hands the instances moved since the last frame to the renderer:
    /// their spheres and cells worked out, then their records and their
    /// cells' boxes written where the renderer keeps them. Runs before each
    /// frame's 3D scene is collected; nothing to do allocates nothing.
    pub(crate) fn flush_instance_moves(&mut self) {
        let assets = &mut self.assets3d;
        if assets.moved_rows.is_empty() {
            return;
        }
        match self.renderer.as_mut() {
            Some(r) => {
                // Batches that now draw other levels first, whole.
                assets.flush_turned_batches(|row, batch| r.set_instance_batch(row, Some(batch)));
                r.move_instances(|send| assets.flush_instance_moves(send));
            }
            None => {
                assets.flush_turned_batches(|_, _| {});
                assets.flush_instance_moves(|_, _| {});
            }
        }
    }

    /// Frees instance batch `id`: the engine side of [`Graphics::free`](crate::gfx::Graphics::free).
    pub(crate) fn free_instance_batch_id(&mut self, id: u32) {
        let batch = InstanceBatch { id };
        self.free_instance_cells_of(id);
        if let Some(slot) = self.assets3d.instance_batches.get_mut(batch.id as usize) {
            *slot = None;
            self.assets3d.instance_batch_revision = self.assets3d.instance_batch_revision.wrapping_add(1);
            if let Some(r) = self.renderer.as_mut() {
                r.set_instance_batch(batch.id, None);
            }
        }
    }
    /// Withdraws batches whose level meshes were freed from the renderer,
    /// and hands back those whose meshes are live again (see
    /// [`InstanceBatch`]). Runs before each frame's 3D scene is collected.
    pub(crate) fn validate_instance_batches(&mut self) {
        let renderer = &mut self.renderer;
        self.assets3d.validate_instance_batches(|id, batch| {
            if let Some(r) = renderer.as_mut() {
                r.set_instance_batch(id, batch);
            }
        });
    }
    /// Returns the instance count, its [instance cells](crate::render::InstanceCell)'
    /// included, or None for a freed handle. See [`InstanceBatch`].
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::render::{InstanceBatchOptions, MaterialDesc, MeshData};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let mat = ctx.gfx.create_material(MaterialDesc::default());
    ///     let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), mat);
    ///     let batch = ctx.gfx.create_instance_batch(mesh, &[], InstanceBatchOptions::default());
    ///     assert_eq!(ctx.gfx.instance_batch_len(batch), Some(0), "empty batches are valid");
    ///     ctx.gfx.free(batch);
    ///     assert_eq!(ctx.gfx.instance_batch_len(batch), None);
    /// });
    /// ```
    pub fn instance_batch_len(&self, batch: InstanceBatch) -> Option<usize> {
        let data = self.assets3d.instance_batches.get(batch.id as usize)?.as_ref()?;
        Some(data.instances.len() + self.instance_cells_len(data))
    }
}
/// What [`Assets3D::flush_instance_moves`](super::Assets3D::flush_instance_moves)
/// tells the renderer of one row.
pub(crate) enum Moved<'a> {
    /// Its instances are about to move: let go of the spheres it shares
    /// with the engine's batch, which change in place.
    Releasing,
    /// They moved: the batch as it is now, and the cells they are in
    /// (ascending; the positions are the batch's `moved`).
    Moved(&'a Batch, &'a [u32]),
}

impl super::Assets3D {
    /// Works out the moved rows whose [`Batch::facing`] changed (their
    /// first instance was mirrored, their last one turned back) and hands
    /// each live one to `send` whole.
    pub(crate) fn flush_turned_batches(&mut self, mut send: impl FnMut(u32, &Batch)) {
        for &row in &self.moved_rows {
            let Some(Some(batch)) = self.instance_batches.get_mut(row as usize) else {
                continue;
            };
            if !std::mem::take(&mut batch.turned) {
                continue;
            }
            batch.finish_moves(&mut self.moved_cells);
            batch.moved.clear();
            if !batch.suspended {
                send(row, batch);
            }
        }
    }

    /// Works out every row's moved instances (see
    /// [`Batch::finish_moves`]) and tells `send` of each live row, in
    /// order: `Releasing` before its spheres change, `Moved` after. Rows
    /// withdrawn from the renderer are worked out, not sent (they are
    /// handed over whole when they come back).
    pub(crate) fn flush_instance_moves(&mut self, mut send: impl FnMut(u32, Moved<'_>)) {
        if self.moved_rows.is_empty() {
            return;
        }
        let mut cells = std::mem::take(&mut self.moved_cells);
        for &row in &self.moved_rows {
            let Some(Some(batch)) = self.instance_batches.get_mut(row as usize) else {
                continue;
            };
            if batch.moved.is_empty() {
                continue;
            }
            let live = !batch.suspended;
            if live {
                send(row, Moved::Releasing);
            }
            batch.finish_moves(&mut cells);
            if live {
                send(row, Moved::Moved(batch, &cells));
            }
            batch.moved.clear();
        }
        self.moved_rows.clear();
        self.moved_cells = cells;
        self.instance_batch_revision = self.instance_batch_revision.wrapping_add(1);
    }

    /// Checks every batch's level meshes against the mesh table: a batch
    /// with a freed one is withdrawn (`send(id, None)`), because the
    /// renderer finds meshes by slot and the slot may hold a newer mesh; a
    /// withdrawn batch whose meshes are all live again is handed back
    /// (`send(id, Some(batch))`). A few lookups per batch, no allocation.
    pub(crate) fn validate_instance_batches(&mut self, mut send: impl FnMut(u32, Option<&Batch>)) {
        let mut changed = false;
        for id in 0..self.instance_batches.len() {
            let Some(batch) = &self.instance_batches[id] else {
                continue;
            };
            let live = batch.levels.iter().all(|l| self.live_bounds(l.mesh.id).is_some());
            if live != batch.suspended {
                continue;
            }
            let Some(batch) = self.instance_batches[id].as_mut() else {
                continue;
            };
            batch.suspended = !live;
            send(id as u32, live.then_some(&*batch));
            changed = true;
        }
        if changed {
            self.instance_batch_revision = self.instance_batch_revision.wrapping_add(1);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Quat, vec3};
    /// A cell as `rebound` works it out: box, reach, first instance, count.
    type CellExtent = (Vec3, Vec3, f32, u32, u32);

    /// Every field `rebound` works out: the boxes, reaches and spheres.
    fn extent(b: &Batch) -> (Vec3, Vec3, Vec<CellExtent>, Vec<[f32; 4]>) {
        let cells = b
            .cells
            .iter()
            .map(|c| (c.min, c.max, c.reach, c.start, c.count))
            .collect();
        (b.min, b.max, cells, b.spheres.to_vec())
    }

    #[test]
    fn rebounding_a_batch_matches_building_it_with_the_new_bounds() {
        let transforms: Vec<Mat4> = (0..600)
            .map(|i| {
                let f = i as f32;
                Mat4::from_scale_rotation_translation(
                    Vec3::splat(0.5 + (i % 3) as f32),
                    glam::Quat::from_rotation_y(f),
                    Vec3::new((f * 7.3) % 90.0, (i % 5) as f32, (f * 3.1) % 70.0),
                )
            })
            .collect();
        let options = InstanceBatchOptions::default().with_cell_size(16.0);
        for legacy in [true, false] {
            let level = InstanceLevel {
                mesh: Mesh { id: 0 },
                min_distance: 0.0,
                max_distance: 0.0,
                camera: true,
                shadows: true,
            };
            let build = |bounds| Batch::levels(&[level], &transforms, &[], &[], &[], options, bounds, legacy);
            // Same centre, other radius: every instance stays in its cell,
            // so the rebound batch is the one built with the new bounds.
            let (old, new) = ((Vec3::new(0.0, 0.5, 0.0), 1.0), (Vec3::new(0.0, 0.5, 0.0), 4.0));
            let mut rebound = build(old);
            rebound.rebound(new);
            assert_eq!(extent(&rebound), extent(&build(new)), "legacy {legacy}");
            assert_eq!(rebound.bounds, new);
            // A moved centre: each cell still holds each of its spheres.
            let moved = (Vec3::new(5.0, -2.0, 3.0), 2.0);
            rebound.rebound(moved);
            let reference = build(moved);
            for cell in &rebound.cells {
                for at in cell.start..cell.start + cell.count {
                    let [x, y, z, r] = rebound.spheres[at as usize];
                    let (c, r) = (Vec3::new(x, y, z), Vec3::splat(r));
                    assert!(cell.min.cmple(c - r + 1e-3).all() && cell.max.cmpge(c + r - 1e-3).all());
                }
            }
            let mut spheres = rebound.spheres.to_vec();
            let mut want = reference.spheres.to_vec();
            let key = |s: &[f32; 4]| s.map(f32::to_bits);
            spheres.sort_by_key(key);
            want.sort_by_key(key);
            assert_eq!(spheres, want, "the same spheres, legacy {legacy}");
        }
    }

    #[test]
    fn dense_cells_split_into_bounded_clusters() {
        let b = Batch::new(
            Mesh { id: 0 },
            &vec![Mat4::IDENTITY; 1000],
            Default::default(),
            (Vec3::ZERO, 1.0),
        );
        assert_eq!(b.cells.len(), 4);
        assert!(b.cells.iter().all(|c| c.count <= 256));
        assert_eq!(b.cells.iter().map(|c| c.count).sum::<u32>(), 1000);
    }
    #[test]
    fn cells_contain_transformed_bounds_and_partition_instances() {
        let matrices = [-33.0, -1.0, 0.0, 2.0, 40.0].map(|x| Mat4::from_translation(Vec3::new(x, 0.0, 0.0)));
        let b = Batch::new(Mesh { id: 0 }, &matrices, Default::default(), (Vec3::ZERO, 1.0));
        assert_eq!(b.cells.len(), 4);
        assert_eq!(b.cells.iter().map(|c| c.count).sum::<u32>(), 5);
        for c in &b.cells {
            for s in &b.spheres[c.start as usize..(c.start + c.count) as usize] {
                let p = Vec3::from_slice(s);
                assert!((p - s[3]).cmpge(c.min).all() && (p + s[3]).cmple(c.max).all());
            }
        }
    }

    /// Two clusters of rotated, scaled instances given out of cell order.
    fn scattered() -> Vec<Mat4> {
        (0..40)
            .map(|i| {
                let x = if i % 2 == 0 { 100.0 } else { -50.0 } + i as f32 * 0.7;
                Mat4::from_scale_rotation_translation(
                    Vec3::splat(1.0 + (i % 3) as f32),
                    Quat::from_rotation_y(i as f32),
                    vec3(x, (i % 5) as f32, i as f32 * 0.3),
                )
            })
            .collect()
    }

    fn build(at: &[Mat4], emissive: &[f32], legacy: bool) -> Batch {
        let level = InstanceLevel {
            mesh: Mesh { id: 0 },
            min_distance: 0.0,
            max_distance: 100.0,
            camera: true,
            shadows: true,
        };
        let bounds = (vec3(0.1, 0.5, 0.0), 0.9);
        Batch::levels(&[level], at, &[], emissive, &[], Default::default(), bounds, legacy)
    }

    fn cells_of(b: &Batch) -> Vec<(Vec3, Vec3, u32)> {
        b.cells.iter().map(|c| (c.min, c.max, c.reach.to_bits())).collect()
    }

    #[test]
    fn moving_instances_where_they_are_matches_the_built_batch() {
        for legacy in [false, true] {
            let at = scattered();
            let built = build(&at, &[], legacy);
            let mut moved = build(&at, &[], legacy);
            moved.move_instances(0, &at);
            let mut cells = Vec::new();
            moved.finish_moves(&mut cells);
            assert_eq!(
                cells,
                (0..built.cells.len() as u32).collect::<Vec<_>>(),
                "every cell touched"
            );
            assert_eq!(moved.spheres, built.spheres, "the constructor's spheres");
            assert_eq!(cells_of(&moved), cells_of(&built), "and cells");
            assert_eq!((moved.min, moved.max), (built.min, built.max));
            assert!(moved.moved.windows(2).all(|w| w[0] < w[1]), "each once, ascending");
        }
    }

    #[test]
    fn moved_instances_keep_their_cell_whose_box_follows_them_and_shrinks_back() {
        let at = scattered();
        let mut b = build(&at, &[], false);
        let before = (cells_of(&b), b.min, b.max);
        let slot = b.order[7];
        let cell = b.cells.partition_point(|c| c.start <= slot) - 1;
        let far = Mat4::from_translation(vec3(0.0, 400.0, 0.0));
        b.move_instances(7, &[far]);
        let mut cells = Vec::new();
        b.finish_moves(&mut cells);
        assert_eq!(cells, [cell as u32], "only its own cell");
        assert_eq!(b.order[7], slot, "the instance stays where it is");
        assert!(b.cells[cell].max.y >= 401.0 && b.max.y >= 401.0, "the box reaches it");
        assert_eq!(b.spheres[slot as usize], [0.1, 400.5, 0.0, 0.9 * 3f32.sqrt()]);
        assert_eq!(b.transform_at(7), Some(far));
        b.moved.clear();
        b.move_instances(7, &at[7..8]);
        b.finish_moves(&mut cells);
        assert_eq!((cells_of(&b), b.min, b.max), before, "back where it was: as built");
    }

    #[test]
    fn moves_keep_what_the_matrices_w_components_carry() {
        let at = scattered();
        let emissive: Vec<f32> = (0..at.len()).map(|i| i as f32 * 0.25).collect();
        let mut b = build(&at, &emissive, false);
        let w = |b: &Batch| {
            b.instances
                .iter()
                .map(|i| i.model.map(|c| c[3].to_bits()))
                .collect::<Vec<_>>()
        };
        let kept = w(&b);
        let shifted: Vec<Mat4> = at.iter().map(|m| Mat4::from_translation(Vec3::X) * *m).collect();
        b.move_instances(0, &shifted);
        assert_eq!(w(&b), kept);
        assert_eq!(b.transform_at(3), Some(shifted[3]));
    }

    #[test]
    fn custom_values_take_no_room_until_one_is_not_zero() {
        let mut b = build(&scattered(), &[], false);
        let mut changed = Vec::new();
        assert!(!b.set_custom(0, &[Vec4::ZERO; 40], &mut changed));
        assert!(b.custom.is_none() && changed.is_empty(), "zero: nothing kept");
        assert!(b.set_custom(5, &[Vec4::ONE], &mut changed), "the first value adds them");
        assert_eq!(changed, [b.order[5]]);
        assert!(!b.set_custom(5, &[Vec4::ONE, Vec4::ZERO], &mut changed));
        assert!(changed.is_empty(), "unchanged values aren't written again");
        assert_eq!(b.custom_at(5), Some(Vec4::ONE));
        assert_eq!(b.custom_at(6), Some(Vec4::ZERO));
        assert_eq!(b.custom_at(40), None);
    }
}

#[cfg(test)]
mod lifetime_tests {
    use super::*;
    use crate::render::MeshData;

    /// What `validate_instance_batches` sent: (batch id, handed back).
    fn validate(ctx: &mut crate::ctx::Ctx) -> Vec<(u32, bool)> {
        let mut sent = Vec::new();
        ctx.gfx
            .assets3d
            .validate_instance_batches(|id, b| sent.push((id, b.is_some())));
        sent
    }

    #[test]
    fn a_batch_whose_mesh_was_freed_is_withdrawn_and_never_shows_the_next_mesh() {
        crate::game::Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let material = ctx.gfx.default_material();
            let kept = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
            let old = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
            let other = ctx
                .gfx
                .create_instance_batch(kept, &[Mat4::IDENTITY], Default::default());
            let batch = ctx
                .gfx
                .create_instance_batch(old, &[Mat4::IDENTITY], Default::default());
            assert!(validate(ctx).is_empty(), "live meshes: nothing to do");
            let revision = ctx.gfx.assets3d.instance_batch_revision;
            ctx.free(old);
            let new = ctx.gfx.create_mesh(&MeshData::sphere(1.0, 8), material);
            assert_eq!(new.slot(), old.slot(), "the freed slot holds the new mesh");
            assert_eq!(validate(ctx), [(batch.id, false)], "withdrawn, the other batch kept");
            assert_ne!(ctx.gfx.assets3d.instance_batch_revision, revision, "frames rebuild");
            assert!(validate(ctx).is_empty(), "withdrawn once");
            assert!(ctx.is_live(batch) && ctx.is_live(other), "the handles stay live");
            assert!(
                !ctx.gfx.update_instance_batch(batch, &[Mat4::IDENTITY]),
                "it can't be updated onto the new mesh"
            );
            ctx.free(batch);
            assert!(validate(ctx).is_empty(), "a freed batch is left alone");
        });
    }

    #[test]
    fn a_withdrawn_batch_comes_back_with_its_mesh_id() {
        crate::game::Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let material = ctx.gfx.default_material();
            let near = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
            let far = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
            let level = |mesh, min_distance, max_distance| InstanceLevel {
                mesh,
                min_distance,
                max_distance,
                camera: true,
                shadows: true,
            };
            let batch = ctx.gfx.create_instance_batch_levels(
                &[level(near, 0.0, 10.0), level(far, 10.0, f32::INFINITY)],
                &[Mat4::IDENTITY],
                &[],
                Default::default(),
            );
            // An evicted resident mesh: freed, its id kept for its reload.
            ctx.gfx.free(far);
            assert_eq!(validate(ctx), [(batch.id, false)], "one dead level withdraws it");
            ctx.gfx.assets3d.mesh_ids.keep(far.id);
            ctx.gfx.assets3d.reuse_mesh_id = Some(far.id);
            let back = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
            assert_eq!(back, far);
            assert_eq!(validate(ctx), [(batch.id, true)], "handed back");
            assert!(validate(ctx).is_empty());
        });
    }
}

#[cfg(test)]
mod level_tests {
    use super::*;
    #[test]
    fn half_open_bands_partition_overlap_and_leave_gaps() {
        let level = |min_distance, max_distance| InstanceLevel {
            mesh: Mesh { id: 0 },
            min_distance,
            max_distance,
            camera: true,
            shadows: true,
        };
        let levels = [level(0.0, 10.0), level(10.0, 20.0), level(15.0, 30.0)];
        for (distance, expected) in [
            (0.0, vec![0]),
            (9.999, vec![0]),
            (10.0, vec![1]),
            (15.0, vec![1, 2]),
            (20.0, vec![2]),
            (30.0, vec![]),
        ] {
            assert_eq!(
                levels
                    .iter()
                    .enumerate()
                    .filter_map(|(i, l)| l.contains(distance).then_some(i))
                    .collect::<Vec<_>>(),
                expected
            );
        }
    }
    #[test]
    fn batch_bounds_include_origins_and_every_transformed_proxy() {
        let levels = [InstanceLevel {
            mesh: Mesh { id: 0 },
            min_distance: 0.0,
            max_distance: 100.0,
            camera: true,
            shadows: true,
        }];
        let transform = Mat4::from_scale_rotation_translation(
            Vec3::new(2.0, 3.0, 1.0),
            glam::Quat::IDENTITY,
            Vec3::new(-20.0, 3.0, 8.0),
        );
        let b = Batch::levels(
            &levels,
            &[transform],
            &[Color::RED],
            &[],
            &[],
            Default::default(),
            (Vec3::new(10.0, 0.0, 0.0), 2.0),
            false,
        );
        let origin = transform.w_axis.truncate();
        assert!(origin.cmpge(b.min).all() && origin.cmple(b.max).all());
        let sphere = b.spheres[0];
        let center = Vec3::from_slice(&sphere);
        assert!((center - sphere[3]).cmpge(b.min).all() && (center + sphere[3]).cmple(b.max).all());
        assert_eq!(b.instances[0].color, super::super::linear(Color::RED));
    }
}
