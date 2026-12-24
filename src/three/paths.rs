//! What `src/three/paths.rs` in `crates/ponko_render` leaves to the engine.

#[allow(unused_imports)]
pub use ponko_render::three::paths::*;

use super::Mesh;
use super::instances::{Batch, InstanceBatch, InstanceBatchOptions, InstanceLevel};
use crate::color::Color;
use crate::gfx::Graphics;
use crate::path::Path;
use ponko_base::curve::PathEnd;

/// The same line that followers of the path go along.
impl From<&Path> for InstancePath {
    fn from(path: &Path) -> Self {
        Self::polyline(path.line()).with_closed(path.is_closed())
    }
}

/// Panics unless `index`'s instances, from `first`, fit `len` instances.
fn check_range(what: &str, first: usize, given: usize, len: usize) {
    assert!(
        first.checked_add(given).is_some_and(|end| end <= len),
        "{what}: first {first} + {given} is past the {len} instances; set the ones the batch has"
    );
}

/// # Instances and crowds: along paths
///
/// Copies the GPU moves along paths.
impl Graphics {
    /// Makes an instance batch whose instances travel along `paths`:
    /// instance `i` moves as `motion[i]` says, from the batch's clock,
    /// which runs with the game's frames from 0 (see
    /// [`set_instance_path_time_scale`](Self::set_instance_path_time_scale)
    /// and [`set_instance_paths_paused`](Self::set_instance_paths_paused)).
    /// Empty `colors` use `options.tint`; otherwise one sRGB colour an
    /// instance.
    ///
    /// Nothing is done per instance on the CPU in a frame: where the device
    /// has compute culling, a compute pass places every instance before the
    /// batch is culled, from the paths and motions uploaded once (32 bytes
    /// an instance); each frame only the clock is sent. The batch is culled
    /// as other batches are: each cell's box is worked out every frame from
    /// where its instances are, and it casts shadows and, for temporal
    /// antialiasing, draws its own motion. On WebGL2, and for a batch on
    /// the CPU path ([`BatchCulling::PreferCpu`](crate::render::BatchCulling)),
    /// the engine places the instances on the CPU each frame instead, with
    /// the same arithmetic, and moves them as
    /// [`set_instance_transforms`](Self::set_instance_transforms) would
    /// (there they draw no motion vectors of their own).
    ///
    /// A path batch is GPU-driven wherever the device allows, whatever its
    /// size, unless `options.culling` says otherwise. Its instances' other
    /// setters work as on any batch ([`set_instance_emissive`](Self::set_instance_emissive),
    /// [`set_instance_custom`](Self::set_instance_custom));
    /// [`instance_transform`](Self::instance_transform) reads where one is
    /// now, as it is drawn. [`set_instance_transforms`](Self::set_instance_transforms)
    /// does nothing to it (change [`set_instance_path_motion`](Self::set_instance_path_motion)
    /// instead), and [`update_instance_batch`](Self::update_instance_batch)
    /// makes it a batch of instances that stand still.
    ///
    /// # Panics
    ///
    /// For a freed or skinned mesh, a path with no points or a point that
    /// isn't finite, a motion whose path isn't one of `paths` or whose
    /// numbers aren't finite, colours that are neither empty nor one per
    /// motion, more than 16,777,216 instances or paths, or the invalid
    /// options of [`create_instance_batch`](Self::create_instance_batch).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::render::{InstanceBatchOptions, InstancePath, MaterialDesc, MeshData, PathMotion};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let mat = ctx.gfx.create_material(MaterialDesc::default());
    ///     let car = ctx.gfx.create_mesh(&MeshData::cube(1.0), mat);
    ///     let ring = InstancePath::polyline(vec![
    ///         vec3(0.0, 0.0, 0.0), vec3(100.0, 0.0, 0.0), vec3(100.0, 0.0, 100.0), vec3(0.0, 0.0, 100.0),
    ///     ])
    ///     .with_closed(true);
    ///     // Twenty cars spread round the ring, at 10 to 14 units a second.
    ///     let cars: Vec<PathMotion> =
    ///         (0..20).map(|i| PathMotion::new(0, i as f32 * 20.0, 10.0 + (i % 5) as f32)).collect();
    ///     let traffic = ctx.gfx.create_path_batch(car, &[ring], &cars, &[], InstanceBatchOptions::default());
    ///     assert_eq!(ctx.gfx.instance_batch_len(traffic), Some(20));
    ///     // Where the second car is now (20 units along the first side).
    ///     let at = ctx.gfx.instance_transform(traffic, 1).unwrap().w_axis;
    ///     assert!((at.truncate() - vec3(20.0, 0.0, 0.0)).length() < 1e-4);
    /// });
    /// ```
    pub fn create_path_batch(
        &mut self,
        mesh: Mesh,
        paths: &[InstancePath],
        motion: &[PathMotion],
        colors: &[Color],
        options: InstanceBatchOptions,
    ) -> InstanceBatch {
        self.check_static_instance_mesh(mesh);
        let bounds = self
            .assets3d
            .live_bounds(mesh.id)
            .expect("path batch: mesh is freed or foreign; create a live mesh in this game");
        let level = InstanceLevel {
            mesh,
            min_distance: 0.0,
            max_distance: options.max_distance,
            camera: true,
            shadows: true,
        };
        let batch = Batch::paths(&[level], true, paths, motion, colors, options, bounds);
        self.add_instance_batch(batch)
    }

    /// [`create_path_batch`](Self::create_path_batch) with distance levels:
    /// each instance draws the level whose band holds its distance from
    /// the camera, as in a batch made with
    /// [`create_instance_batch_levels`](Self::create_instance_batch_levels)
    /// (the bands, `camera` and `shadows` mean the same, and
    /// `options.max_distance` isn't used). [`MeshLevels`](crate::render::MeshLevels)
    /// and [`LodGroup::instance_levels`](crate::render::LodGroup::instance_levels)
    /// make the bands from a mesh's levels:
    /// `levels.lod_group().instance_levels(1.0, fov, &ctx.scene3d.lod)`.
    ///
    /// Where the device has compute culling, the level is picked for each
    /// instance on the GPU, in the culling pass that follows the one that
    /// places it, so a frame still uploads no instance data and the CPU does
    /// nothing per instance. Levels switch at once at their band's edge.
    /// On WebGL2, or with [`BatchCulling::PreferCpu`](crate::render::BatchCulling),
    /// the engine places the instances on the CPU and picks their levels
    /// there, as for a batch of standing instances.
    ///
    /// # Panics
    ///
    /// Those of [`create_path_batch`](Self::create_path_batch), and those of
    /// `create_instance_batch_levels` for the levels.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::render::{InstanceBatchOptions, InstanceLevel, InstancePath, MaterialDesc, MeshData, PathMotion};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let mat = ctx.gfx.create_material(MaterialDesc::default());
    ///     let detailed = ctx.gfx.create_mesh(&MeshData::sphere(1.0, 32), mat);
    ///     let cheap = ctx.gfx.create_mesh(&MeshData::cube(2.0), mat);
    ///     let levels = [
    ///         InstanceLevel { mesh: detailed, min_distance: 0.0, max_distance: 80.0, camera: true, shadows: true },
    ///         InstanceLevel { mesh: cheap, min_distance: 80.0, max_distance: f32::INFINITY, camera: true, shadows: true },
    ///     ];
    ///     let road = InstancePath::polyline(vec![Vec3::ZERO, vec3(1000.0, 0.0, 0.0)]).with_closed(true);
    ///     let cars: Vec<PathMotion> = (0..50).map(|i| PathMotion::new(0, i as f32 * 40.0, 15.0)).collect();
    ///     let traffic = ctx.gfx.create_path_batch_levels(&levels, &[road], &cars, &[], InstanceBatchOptions::default());
    ///     assert_eq!(ctx.gfx.instance_batch_len(traffic), Some(50));
    /// });
    /// ```
    pub fn create_path_batch_levels(
        &mut self,
        levels: &[InstanceLevel],
        paths: &[InstancePath],
        motion: &[PathMotion],
        colors: &[Color],
        options: InstanceBatchOptions,
    ) -> InstanceBatch {
        let bounds = self
            .instance_level_bounds(levels)
            .expect("path batch: a level's mesh is freed or foreign; create live meshes in this game");
        let batch = Batch::paths(levels, false, paths, motion, colors, options, bounds);
        self.add_instance_batch(batch)
    }

    /// Replaces the paths of `batch` (made by [`create_path_batch`](Self::create_path_batch)):
    /// its instances keep their motions, and follow the new shapes from the
    /// next frame. Only the paths are uploaded. False for a freed batch or
    /// one that isn't a path batch.
    ///
    /// # Panics
    ///
    /// For a path with no points or a point that isn't finite, or fewer
    /// paths than an instance's path index needs.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::render::{InstanceBatchOptions, InstancePath, MaterialDesc, MeshData, PathMotion};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    /// #   let mat = ctx.gfx.create_material(MaterialDesc::default());
    /// #   let boat = ctx.gfx.create_mesh(&MeshData::cube(1.0), mat);
    ///     let lane = InstancePath::polyline(vec![Vec3::ZERO, vec3(50.0, 0.0, 0.0)]);
    ///     let boats = ctx.gfx.create_path_batch(boat, &[lane], &[PathMotion::new(0, 10.0, 0.0)], &[], InstanceBatchOptions::default());
    ///     // The channel is dug further: the boat stays 10 units along it.
    ///     let longer = InstancePath::polyline(vec![vec3(0.0, 0.0, 5.0), vec3(80.0, 0.0, 5.0)]);
    ///     assert!(ctx.gfx.set_instance_paths(boats, &[longer]));
    ///     assert_eq!(ctx.gfx.instance_transform(boats, 0).unwrap().w_axis, vec4(10.0, 0.0, 5.0, 1.0));
    /// });
    /// ```
    pub fn set_instance_paths(&mut self, batch: InstanceBatch, paths: &[InstancePath]) -> bool {
        let Some(Some(b)) = self.assets3d.instance_batches.get_mut(batch.id as usize) else {
            return false;
        };
        let Some(state) = b.paths.as_deref_mut() else {
            return false;
        };
        let baked = BakedPaths::bake(paths);
        let needed = state.motion.iter().map(|[m0, _]| m0[0].to_bits() & 0x00ff_ffff).max();
        assert!(
            needed.is_none_or(|p| (p as usize) < baked.count),
            "set_instance_paths: an instance follows path {}, but {} paths were given; give every path the instances follow",
            needed.unwrap_or(0),
            baked.count
        );
        state.baked = baked;
        state.paths_changed = true;
        b.path_cells(None);
        self.bump_instance_revision();
        true
    }

    /// Changes how instances of a path batch move: `motion[i]` for the
    /// instance at index `first + i`, from where it says, now. Only those
    /// instances' motions are uploaded (32 bytes each); their cells' boxes
    /// follow a change of path. Speed one up and it goes on from where it
    /// is: set [`PathMotion::offset`] from [`instance_path_motion`](Self::instance_path_motion).
    /// False for a freed batch or one that isn't a path batch.
    ///
    /// # Panics
    ///
    /// If `first + motion.len()` is more than the batch's instances, or a
    /// motion's path isn't one of the batch's or its numbers aren't finite.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::render::{InstanceBatchOptions, InstancePath, MaterialDesc, MeshData, PathMotion};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    /// #   let mat = ctx.gfx.create_material(MaterialDesc::default());
    /// #   let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), mat);
    ///     let road = InstancePath::polyline(vec![Vec3::ZERO, vec3(200.0, 0.0, 0.0)]);
    ///     let motion = vec![PathMotion::new(0, 0.0, 10.0); 100];
    ///     let cars = ctx.gfx.create_path_batch(mesh, &[road], &motion, &[], InstanceBatchOptions::default());
    ///     // Car 7 brakes to a stop where it is.
    ///     let now = ctx.gfx.instance_path_motion(cars, 7).unwrap();
    ///     assert!(ctx.gfx.set_instance_path_motion(cars, 7, &[now.with_speed(0.0).with_end(PathEnd::Stop)]));
    /// });
    /// ```
    pub fn set_instance_path_motion(&mut self, batch: InstanceBatch, first: usize, motion: &[PathMotion]) -> bool {
        let Some(Some(b)) = self.assets3d.instance_batches.get_mut(batch.id as usize) else {
            return false;
        };
        let Some(state) = b.paths.as_deref_mut() else {
            return false;
        };
        check_range("set_instance_path_motion", first, motion.len(), b.order.len());
        let mut cells = std::mem::take(&mut self.assets3d.moved_cells);
        cells.clear();
        for (i, m) in motion.iter().enumerate() {
            m.check(state.baked.count);
            let at = b.order[first + i] as usize;
            let words = state.words(m, first + i);
            let old_path = state.motion[at][0][0].to_bits() & 0x00ff_ffff;
            let reach = |w: &MotionWords| (w[1][0].abs(), w[1][1].abs());
            if old_path != m.path || reach(&state.motion[at]) != reach(&words) {
                let cell = b.cells.partition_point(|c| c.start <= at as u32) - 1;
                cells.push(cell as u32);
            }
            state.motion[at] = words;
            if !state.all {
                state.changed.push(at as u32);
            }
        }
        // More changes than instances before a flush (none runs headless):
        // all of them go.
        if state.changed.len() > state.motion.len() {
            state.changed.clear();
            state.all = true;
        }
        if !cells.is_empty() {
            cells.sort_unstable();
            cells.dedup();
            b.path_cells(Some(&cells));
        }
        self.assets3d.moved_cells = cells;
        self.bump_instance_revision();
        true
    }

    /// How the instance at `index` of a path batch moves now: its
    /// [`offset`](PathMotion::offset) is how far along its path it is now
    /// (for [`PathEnd::PingPong`], past the path's length it is on its way
    /// back: up to twice the length). Setting it again keeps the instance
    /// where it is. `None` for a freed batch, one that isn't a path batch
    /// or an index past its instances.
    #[must_use]
    pub fn instance_path_motion(&self, batch: InstanceBatch, index: usize) -> Option<PathMotion> {
        let b = self.assets3d.instance_batches.get(batch.id as usize)?.as_ref()?;
        let state = b.paths.as_deref()?;
        let words = &state.motion[*b.order.get(index)? as usize];
        let [m0, m1] = *words;
        let bits = m0[0].to_bits();
        let offset = state.baked.offset_now(words, state.since_epoch());
        Some(
            PathMotion::new(bits & 0x00ff_ffff, offset, m0[2])
                .with_end(PathEnd::of(bits >> 24))
                .with_lane(m1[0])
                .with_bob(m1[1], m1[2])
                .with_bank(m1[3]),
        )
    }

    /// Sets the clock of a path batch to `seconds` (it starts at 0 when
    /// the batch is made): every instance is where its motion puts it then,
    /// from the next frame, without anything uploaded but the clock. A
    /// game that runs its own simulation clock sets it each frame.
    /// False for a freed batch or one that isn't a path batch.
    ///
    /// # Panics
    ///
    /// If `seconds` isn't finite.
    pub fn set_instance_path_time(&mut self, batch: InstanceBatch, seconds: f64) -> bool {
        assert!(
            seconds.is_finite(),
            "set_instance_path_time: seconds must be finite (got {seconds}); give a finite time"
        );
        let Some(state) = self.path_state_mut(batch) else {
            return false;
        };
        state.time = seconds;
        if (state.time - state.epoch).abs() >= REBASE_SECONDS {
            state.rebase();
        }
        true
    }

    /// The clock of a path batch, in seconds: what its instances are
    /// drawn at in the next frame (and were read back at by
    /// [`instance_transform`](Self::instance_transform)). `None` for a
    /// freed batch or one that isn't a path batch.
    #[must_use]
    pub fn instance_path_time(&self, batch: InstanceBatch) -> Option<f64> {
        let b = self.assets3d.instance_batches.get(batch.id as usize)?.as_ref()?;
        Some(b.paths.as_deref()?.time)
    }

    /// How fast the clock of a path batch runs: 1 (the default) with the
    /// game's frames, 2 twice as fast (a game's fast-forward), 0 stands
    /// still. False for a freed batch or one that isn't a path batch.
    ///
    /// # Panics
    ///
    /// If `scale` isn't finite.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::render::{InstanceBatchOptions, InstancePath, MaterialDesc, MeshData, PathMotion};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    /// #   let mat = ctx.gfx.create_material(MaterialDesc::default());
    /// #   let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), mat);
    /// #   let road = InstancePath::polyline(vec![Vec3::ZERO, vec3(200.0, 0.0, 0.0)]);
    ///     let cars = ctx.gfx.create_path_batch(mesh, &[road], &[PathMotion::new(0, 0.0, 10.0)], &[], InstanceBatchOptions::default());
    ///     // The game runs at triple speed; then the player pauses it.
    ///     assert!(ctx.gfx.set_instance_path_time_scale(cars, 3.0));
    ///     assert!(ctx.gfx.set_instance_paths_paused(cars, true));
    /// });
    /// ```
    pub fn set_instance_path_time_scale(&mut self, batch: InstanceBatch, scale: f32) -> bool {
        assert!(
            scale.is_finite(),
            "set_instance_path_time_scale: scale must be finite (got {scale}); use 0 to stop the clock"
        );
        let Some(state) = self.path_state_mut(batch) else {
            return false;
        };
        state.scale = scale;
        true
    }

    /// Stops (`true`) or restarts the clock of a path batch, keeping its
    /// time scale: its instances stand where they are, and a paused
    /// batch's shadows aren't drawn again. False for a freed batch or one
    /// that isn't a path batch.
    pub fn set_instance_paths_paused(&mut self, batch: InstanceBatch, paused: bool) -> bool {
        let Some(state) = self.path_state_mut(batch) else {
            return false;
        };
        state.paused = paused;
        true
    }

    fn path_state_mut(&mut self, batch: InstanceBatch) -> Option<&mut PathState> {
        let b = self.assets3d.instance_batches.get_mut(batch.id as usize)?.as_mut()?;
        b.paths.as_deref_mut()
    }

    /// Notes that a batch has something for the renderer.
    fn bump_instance_revision(&mut self) {
        let a = &mut self.assets3d;
        a.instance_batch_revision = a.instance_batch_revision.wrapping_add(1);
    }

    /// Moves every path batch's clock on by `seconds` (the frame's), at its
    /// time scale, unless it is paused. Called as a frame begins, so the
    /// game's systems read the instances where this frame draws them.
    pub(crate) fn advance_instance_paths(&mut self, seconds: f64) {
        for batch in self.assets3d.instance_batches.iter_mut().flatten() {
            if let Some(state) = batch.paths.as_deref_mut()
                && !state.paused
            {
                state.time += seconds * f64::from(state.scale);
                // Kept exact without a renderer's flush too (headless).
                if (state.time - state.epoch).abs() >= REBASE_SECONDS {
                    state.rebase();
                }
            }
        }
    }

    /// Hands each path batch's frame to the renderer, before the moved
    /// instances are (see [`Assets3D::flush_instance_paths`]).
    pub(crate) fn flush_instance_paths(&mut self) {
        match self.renderer.as_mut() {
            Some(r) => self.assets3d.flush_instance_paths(Some(&mut |call| match call {
                PathCall::OnGpu(row) => r.instance_paths_on_gpu(row),
                PathCall::Frame(row, batch, frame) => {
                    r.advance_instance_paths(row, batch, frame);
                    true
                }
            })),
            None => self.assets3d.flush_instance_paths(None),
        }
    }
}
