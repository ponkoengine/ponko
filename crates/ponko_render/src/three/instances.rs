//! Persistent static geometry, partitioned into bounded spatial cells.

use super::{Mesh, collect::Instance3D};
use crate::color::Color;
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
    #[doc(hidden)]
    pub id: u32,
}

/// One cell of an [`InstanceBatch`]: instances an open world adds, replaces
/// and removes on their own, without uploading the batch's other instances
/// again. Add one with `Graphics::add_instance_cell` (instances at hand)
/// or `Graphics::stream_instance_cell` (instances built by a
/// `Job`, uploaded within the per-frame upload
/// budget); remove it with `Ctx::free`.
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
    #[doc(hidden)]
    pub id: u32,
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
/// shadow draws. `bounced_light` is on; off, the batch costs nothing in
/// global illumination's probes.
#[derive(Clone, Copy, Debug)]
pub struct InstanceBatchOptions {
    /// Width of each spatial cell in world units. Must be finite and positive.
    pub cell_size: f32,
    /// Maximum distance from this view's camera or shadow-casting light to
    /// an instance's bounding sphere. Sun cascades use the main camera.
    /// Positive infinity disables distance culling.
    pub max_distance: f32,
    /// Whether the batch casts sun, point-light and spot-light shadows.
    pub cast_shadows: bool,
    /// Whether global illumination sees the batch: light bounces off it
    /// and it keeps light from what is behind. Turn it off for small things
    /// that cover ground of much the same color (grass, pebbles): every
    /// probe would draw them.
    pub bounced_light: bool,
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

    /// The same, with [`bounced_light`](Self::bounced_light) set to `on`.
    #[must_use]
    pub const fn with_bounced_light(mut self, on: bool) -> Self {
        self.bounced_light = on;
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
            bounced_light: true,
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
#[cfg(any(test, feature = "test-support"))]
impl InstanceLevel {
    #[doc(hidden)]
    pub fn contains(&self, distance: f32) -> bool {
        distance >= self.min_distance && distance < self.max_distance
    }
}
#[derive(Clone, Debug)]
#[doc(hidden)]
pub struct Cell {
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
#[doc(hidden)]
pub struct Batch {
    pub levels: Vec<InstanceLevel>,
    pub legacy_distance: bool,
    pub min: Vec3,
    pub max: Vec3,
    pub options: InstanceBatchOptions,
    pub instances: Vec<Instance3D>,
    /// Where each instance went in `instances`, in the order the game gave
    /// them (sorted by cell there), for setting one by its index (see
    /// `Graphics::set_instance_emissive`). Engine side only: 4 bytes an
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
    /// (`Graphics::set_instance_custom`), in the order of `instances`;
    /// `None` until one is set, and then the renderer keeps a buffer (or
    /// a wider record) for them: a batch that never sets one keeps none.
    pub custom: Option<Vec<[f32; 4]>>,
    /// Where in `instances` the instances moved since the renderer last
    /// heard of it are (`Graphics::set_instance_transforms`), in the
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
    /// (`Graphics::create_path_batch`): the paths, each instance's motion
    /// and the batch's clock (see `paths.rs`). Its `instances` hold where
    /// they were last placed on the CPU (or made).
    pub paths: Option<Box<super::paths::PathState>>,
}
/// Which of a batch's instances mirror the mesh: the renderer draws those
/// with other pipelines than the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[doc(hidden)]
pub enum BatchFacing {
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
    #[doc(hidden)]
    pub fn facing(&self) -> BatchFacing {
        match self.mirrored as usize {
            0 => BatchFacing::Plain,
            n if n == self.instances.len() => BatchFacing::Mirrored,
            _ => BatchFacing::Mixed,
        }
    }
    /// Moves every instance, sphere and box by `-delta` (see
    /// `Graphics::shift_origin`).
    #[doc(hidden)]
    pub fn shift_origin(&mut self, delta: Vec3) {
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
    #[doc(hidden)]
    pub fn new(mesh: Mesh, transforms: &[Mat4], options: InstanceBatchOptions, bounds: (Vec3, f32)) -> Self {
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
    #[doc(hidden)]
    pub fn levels(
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
    #[doc(hidden)]
    pub fn keyed(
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
    #[doc(hidden)]
    pub fn rebound(&mut self, bounds: (Vec3, f32)) {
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
    #[doc(hidden)]
    pub fn set_emissive(&mut self, first: usize, emissive: &[f32], changed: &mut Vec<u32>) {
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
    #[doc(hidden)]
    pub fn emissive(&self, index: usize) -> Option<f32> {
        let at = *self.order.get(index)?;
        Some(self.instances[at as usize].emissive())
    }

    /// Sets the custom values of the instances the game gave from `first`
    /// on to `values`, and lists where the ones that changed are in
    /// `instances` in `changed`, ascending. True when the batch had none
    /// until now (every other instance's is then zero, and the renderer
    /// makes room for them all); setting only zeros on such a batch
    /// changes nothing.
    #[doc(hidden)]
    pub fn set_custom(&mut self, first: usize, values: &[Vec4], changed: &mut Vec<u32>) -> bool {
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
    #[doc(hidden)]
    pub fn custom_at(&self, index: usize) -> Option<Vec4> {
        let at = *self.order.get(index)? as usize;
        Some(self.custom.as_ref().map_or(Vec4::ZERO, |c| Vec4::from_array(c[at])))
    }

    /// The transform of the instance the game gave at `index`.
    #[doc(hidden)]
    pub fn transform_at(&self, index: usize) -> Option<Mat4> {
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
    #[doc(hidden)]
    pub fn move_instances(&mut self, first: usize, transforms: &[Mat4]) {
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
/// What [`Assets3D::flush_instance_moves`](super::Assets3D::flush_instance_moves)
/// tells the renderer of one row.
#[doc(hidden)]
pub enum Moved<'a> {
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
    #[doc(hidden)]
    pub fn flush_turned_batches(&mut self, mut send: impl FnMut(u32, &Batch)) {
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
    #[doc(hidden)]
    pub fn flush_instance_moves(&mut self, mut send: impl FnMut(u32, Moved<'_>)) {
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
    #[doc(hidden)]
    pub fn validate_instance_batches(&mut self, mut send: impl FnMut(u32, Option<&Batch>)) {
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
