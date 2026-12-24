//! What `src/three/instances.rs` in `crates/ponko_render` leaves to the engine.

use super::Mesh;
use crate::color::Color;
use crate::gfx::Graphics;
use glam::{Mat4, Vec3, Vec4};
#[allow(unused_imports)]
pub use ponko_render::three::instances::*;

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
