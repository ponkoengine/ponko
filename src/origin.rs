//! The world origin: where the game's 3D coordinates sit in a larger world.
//!
//! See [Large worlds](https://ponko.dev/guide/terrain.html#large-worlds) in the guide.
//!
//! **Maturity: tested**, no guide chapter. "Large worlds" in the chapter `terrain.md` shows it.
//! Game: none. Tests: `tests/origin.rs`, the unit tests at the bottom of this file and
//! `crates/ponko_ffi/tests/origin.rs`. Platforms: macOS, headless. Graphics: not involved. Missing:
//! a reference game that shifts the origin.
//!
//! 3D positions are `f32`, whose spacing grows with the distance from zero:
//!
//! | Distance from the origin | Spacing between `f32` values |
//! |---|---|
//! | 4–8 km | 0.5 mm |
//! | 16–33 km | 2 mm |
//! | 33–66 km | 4 mm |
//! | 131–262 km | 1.6 cm |
//! | 524–1,048 km | 6.25 cm |
//!
//! A world much larger than a few kilometres keeps the player near zero by
//! moving zero instead: [`origin::shift`](shift) (or
//! [`origin::keep_near`](keep_near) each tick) moves the game's coordinates in one step, and every 3D world
//! position the engine holds moves with them, in the same call:
//!
//! - every entity's [`Transform`](crate::d3::Transform) (each holds its
//!   world position; attachments then work out the same result), the
//!   scene camera, target cameras and split-screen views;
//! - 3D physics: every body's and collider's pose and the poses physics
//!   draws between (moved, not made again: contacts, velocities and sleep
//!   carry on);
//! - sounds playing at a fixed place;
//! - a [`FogOfWar`](crate::fog::FogOfWar) over the ground;
//! - with the `navmesh` feature, the `d3::NavMesh` resource (its queries
//!   and obstacles turn positions by the shift, with nothing baked again),
//!   every `d3::NavAgent`'s destination and path, and every
//!   `d3::NavObstacle` and `d3::NavLink`;
//! - the renderer: instance batches and instance cells, crowds (their
//!   clips play on), 3D particles,
//!   [`Trail3D`](crate::d3::Trail) points, the sky kit's clouds, the
//!   terrain height map, baked lighting's probes, far
//!   terrain's meshes, and what the renderer keeps from the last frame.
//!   A [`LargeTerrain`](crate::terrain::LargeTerrain)'s tiles are entities,
//!   so they move with the transforms, and its next update reads the new
//!   origin; a [`FarTerrain`](crate::terrain::FarTerrain)'s next update
//!   does the same, and so does a [`Water`](crate::water::Water) body's
//!   (its waves, ripples and detail patterns stay where they were on the
//!   ground; it builds its shaders again).
//!
//! The rule for engine types: one whose update takes the [`Ctx`] follows
//! the origin by itself, with no call. One that never sees the `Ctx` has a
//! `set_origin(DVec3)` that always takes the absolute position of the
//! origin, [`WorldOrigin::position`]: a
//! [`CellStreamer`](crate::streaming::CellStreamer) is the one such type.
//!
//! What the game keeps itself (positions in its own resources, a
//! [`CellStreamer`](crate::streaming::CellStreamer)'s origin) is the game's
//! to move: [`OriginShifted`] says when, and by how much. Absolute positions
//! are [`DVec3`]s: [`WorldOrigin::to_local`] and [`WorldOrigin::to_absolute`]
//! convert. A game that never shifts the origin pays nothing for any of this.
//!
//! Shift by whole steps (a power of two of metres, as `keep_near`
//! does): a position minus such a step loses nothing.
//!
//! # Camera-relative rendering
//!
//! Shifting keeps the game's numbers small. Camera-relative rendering
//! ([`Graphics::set_camera_relative`](crate::gfx::Graphics::set_camera_relative))
//! keeps the picture steady while they are large, between shifts or with
//! none. The main view is measured from a render origin near the camera
//! (its x and z on a 1,024 m grid, height zero), so the GPU multiplies no
//! large numbers. Each vertex shader subtracts that origin from the
//! model's translation, and the frame's matrices, lights, decals, probes,
//! shadow views, volumetric clouds and temporal history are restated
//! from it on the CPU, in `f64` where they were built from absolute
//! positions. Particles, ribbons, trails and 3D text are built measured
//! from it, debug lines take it off their ends, and screen-space
//! reflections and ambient occlusion rebuild positions from the depth
//! measured from it.
//!
//! Target cameras and window views are measured the same way from render
//! origins near their own cameras, and global illumination's probe views
//! from the main view's. Only item icons, which draw a small world of their
//! own near zero, keep absolute coordinates. A material shader sees
//! positions measured from `ponko_render_origin()` (its view's) and adds it
//! back for a pattern fixed to the world.
//!
//! A `d3::NavMesh` (with the `navmesh` feature) is baked measured from
//! the middle of its sources on the same 1,024 m grid, so its queries and
//! its crowd's avoidance keep `f32`'s precision far from zero too.
//!
//! ```
//! use ponko::prelude::*;
//! use ponko::math::DVec3;
//! use ponko::origin::OriginShifted;
//! Game::new("far", 1, 1).run_headless_with(0, |ctx| {
//!     let tree = ctx.world.spawn((d3::Transform::at(vec3(9000.0, 0.0, 5.0)),));
//!     ctx.scene3d.camera.position = vec3(9000.0, 2.0, 0.0);
//!     ponko::origin::shift(ctx, vec3(8192.0, 0.0, 0.0));
//!     assert_eq!(ctx.world.get::<d3::Transform>(tree).unwrap().position, vec3(808.0, 0.0, 5.0));
//!     assert_eq!(ctx.scene3d.camera.position, vec3(808.0, 2.0, 0.0));
//!     assert_eq!(ctx.gfx.world_origin().position(), DVec3::new(8192.0, 0.0, 0.0));
//!     assert_eq!(ctx.gfx.world_origin().to_absolute(vec3(808.0, 0.0, 5.0)), DVec3::new(9000.0, 0.0, 5.0));
//!     assert_eq!(ctx.events.read::<OriginShifted>().len(), 1);
//! });
//! ```
use crate::ctx::Ctx;
use glam::{DVec3, Vec3};

/// Where the game's 3D coordinates sit in a larger world: the absolute
/// position (`f64`) of local zero. Read it with
/// [`ctx.gfx.world_origin()`](crate::gfx::Graphics::world_origin); it moves
/// only with [`origin::shift`](shift). See the
/// [module](self) for what moves with it.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::math::DVec3;
/// let origin = ponko::origin::WorldOrigin::default();
/// assert_eq!(origin.position(), DVec3::ZERO);
/// assert_eq!(origin.to_local(DVec3::new(1.5, 0.0, 0.0)), vec3(1.5, 0.0, 0.0));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WorldOrigin {
    position: DVec3,
    shifts: u64,
}

impl WorldOrigin {
    /// The absolute position of the local origin, in 64-bit world units.
    /// It changes when the game shifts its origin.
    ///
    /// ```
    /// use ponko::{math::DVec3, origin::WorldOrigin};
    ///
    /// assert_eq!(WorldOrigin::default().position(), DVec3::ZERO);
    /// ```
    #[must_use]
    pub fn position(&self) -> DVec3 {
        self.position
    }

    /// `absolute` in the game's coordinates (rounded to `f32`).
    #[must_use]
    pub fn to_local(&self, absolute: DVec3) -> Vec3 {
        (absolute - self.position).as_vec3()
    }

    /// `local` (the game's coordinates) as an absolute position.
    #[must_use]
    pub fn to_absolute(&self, local: Vec3) -> DVec3 {
        self.position + local.as_dvec3()
    }

    /// How many times the origin has moved: a cache of local positions made
    /// at one count is stale at another.
    #[must_use]
    pub fn shifts(&self) -> u64 {
        self.shifts
    }

    pub(crate) fn moved(&mut self, delta: Vec3) {
        self.position += delta.as_dvec3();
        self.shifts += 1;
    }
}

/// Sent (to [`ctx.events`](crate::events::Events)) each time the origin
/// moves, after everything the engine holds has moved: a position the game
/// keeps on its own becomes `position - delta`.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::math::DVec3;
/// use ponko::origin::OriginShifted;
/// Game::new("far", 1, 1).run_headless_with(0, |ctx| {
///     ponko::origin::shift(ctx, vec3(0.0, 0.0, 4096.0));
///     let shift = ctx.events.read::<OriginShifted>()[0];
///     assert_eq!(shift.delta, vec3(0.0, 0.0, 4096.0));
///     assert_eq!(shift.origin, DVec3::new(0.0, 0.0, 4096.0));
/// });
/// ```
///
/// Only the engine sends it, and it can gain fields in a minor release (it
/// is `#[non_exhaustive]`): read its fields, don't build one.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct OriginShifted {
    /// How far local zero moved, in the old coordinates.
    pub delta: Vec3,
    /// The new origin's absolute position.
    pub origin: DVec3,
}

/// The shift [`keep_near`]
/// makes for `focus` and `radius`: none while each axis of `focus` is within
/// `radius` of zero, else `focus` rounded to whole steps (the largest power
/// of two of metres not above `radius`, at least 1) on the axes beyond it.
pub(crate) fn step_toward(focus: Vec3, radius: f32) -> Option<Vec3> {
    if !(focus.is_finite() && radius.is_finite() && radius > 0.0) {
        return None;
    }
    let step = 2f32.powi(radius.max(1.0).log2().floor() as i32);
    let axis = |v: f32| {
        if v.abs() > radius {
            (v / step).round() * step
        } else {
            0.0
        }
    };
    let delta = Vec3::new(axis(focus.x), axis(focus.y), axis(focus.z));
    (delta != Vec3::ZERO).then_some(delta)
}

/// Moves local zero by `delta` (in the current coordinates): every 3D
/// position the engine holds becomes `position - delta` now, in this call,
/// so the systems after this one see the new coordinates. Then
/// [`OriginShifted`] is sent and
/// [`ctx.gfx.world_origin()`](crate::gfx::Graphics::world_origin) gives the
/// new origin. See the [module](self) for what moves; the game moves what
/// it keeps itself.
///
/// The cost is one pass over the 3D transforms and physics bodies, plus
/// what the renderer moves (see the module); a game that never calls it
/// pays nothing. A zero or non-finite `delta` does nothing.
///
/// ```
/// use ponko::prelude::*;
/// Game::new("far", 1, 1).run_headless_with(0, |ctx| {
///     let e = ctx.world.spawn((d3::Transform::at(vec3(5000.0, 0.0, 0.0)),));
///     ponko::origin::shift(ctx, vec3(4096.0, 0.0, 0.0));
///     assert_eq!(ctx.world.get::<d3::Transform>(e).unwrap().position.x, 904.0);
/// });
/// ```
pub fn shift(ctx: &mut Ctx, delta: Vec3) {
    if delta == Vec3::ZERO || !delta.is_finite() {
        return;
    }
    crate::profile_scope!("shift_origin");
    ctx.world
        .query::<&mut crate::d3::Transform>()
        .include_disabled()
        .for_each(|t| t.position -= delta);
    ctx.world
        .query::<&mut crate::d3::ParticleEmitter>()
        .include_disabled()
        .for_each(|e| e.shift_origin(delta));
    ctx.world
        .query::<&mut crate::d3::Trail>()
        .include_disabled()
        .for_each(|t| t.shift_origin(delta));
    crate::timeline::shift_origin(&mut ctx.world, delta);
    if let Some(rig) = ctx.world.get_resource_mut::<crate::d3::OrbitCamera>() {
        rig.shift_origin(delta);
    }
    if let Some(rig) = ctx.world.get_resource_mut::<crate::d3::ThirdPersonCamera>() {
        rig.shift_origin(delta);
    }
    if let Some(rig) = ctx.world.get_resource_mut::<crate::d3::MapCamera>() {
        rig.shift_origin(delta);
    }
    ctx.debug.shift_origin(delta);
    let scene = &mut ctx.scene3d;
    scene.camera.position -= delta;
    if let Some(p) = &mut scene.precipitation {
        p.shift_origin(delta);
    }
    for view in &mut scene.views {
        view.camera.position -= delta;
    }
    for target in &mut scene.passes.target_cameras {
        target.camera.position -= delta;
        if let Some(plane) = &mut target.clip_plane {
            plane.w += plane.truncate().dot(delta);
        }
        if let Some((lo, hi)) = &mut target.cull_box {
            *lo -= delta;
            *hi -= delta;
        }
    }
    #[cfg(feature = "physics3d")]
    {
        ctx.physics3d.shift_origin(delta);
        ctx.roofs.clear(); // looked for again from the new origin
        ctx.scene3d.roofs.clear();
        ctx.scene3d.shelters.clear();
    }
    crate::hierarchy::shift_drawn(&mut ctx.world, delta);
    crate::smooth::shift_origin(&mut ctx.world, delta);
    if let Some(fog) = ctx.world.get_resource_mut::<crate::fog::FogOfWar>() {
        fog.shift_origin(delta);
    }
    #[cfg(feature = "navmesh")]
    {
        if let Some(nav) = ctx.world.get_resource_mut::<crate::d3::NavMesh>() {
            nav.shift_origin(delta);
        }
        ctx.world
            .query::<&mut crate::d3::NavAgent>()
            .include_disabled()
            .for_each(|a| a.shift_origin(delta));
        ctx.world
            .query::<&mut crate::d3::NavObstacle>()
            .include_disabled()
            .for_each(|o| o.shift_origin(delta));
        ctx.world
            .query::<&mut crate::d3::NavLink>()
            .include_disabled()
            .for_each(|link| link.shift_origin(delta));
    }
    ctx.audio.shift_origin(delta);
    ctx.gfx.shift_origin(delta);
    let origin = ctx.gfx.world_origin().position();
    ctx.events.send(OriginShifted { delta, origin });
}

/// Keeps `focus` (the player, the camera) within `radius` of local zero:
/// once an axis of it is farther than that, shifts the origin by whole
/// steps (the largest power of two of metres not above `radius`) toward it
/// with [`shift`], and returns the shift. Call it once a tick; with a
/// `radius` of a few kilometres a game never sees coordinates beyond
/// `1.5 * radius`.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::origin;
/// Game::new("far", 1, 1).run_headless_with(0, |ctx| {
///     assert_eq!(origin::keep_near(ctx, vec3(3000.0, 0.0, 0.0), 4000.0), None);
///     assert_eq!(origin::keep_near(ctx, vec3(5000.0, 0.0, 0.0), 4000.0), Some(vec3(4096.0, 0.0, 0.0)));
///     assert_eq!(ctx.gfx.world_origin().position().x, 4096.0);
/// });
/// ```
pub fn keep_near(ctx: &mut Ctx, focus: Vec3, radius: f32) -> Option<Vec3> {
    let delta = step_toward(focus, radius)?;
    shift(ctx, delta);
    Some(delta)
}

/// # Large worlds
///
/// Where the 3D coordinates sit in a larger world. See [`ponko::origin`](crate::origin).
impl crate::gfx::Graphics {
    /// Where the game's 3D coordinates sit in a larger world; it moves only
    /// with [`origin::shift`](shift). See [`ponko::origin`](crate::origin).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("far", 1, 1).run_headless_with(0, |ctx| {
    ///     assert_eq!(ctx.gfx.world_origin().shifts(), 0);
    /// });
    /// ```
    #[must_use]
    pub fn world_origin(&self) -> WorldOrigin {
        self.world_origin
    }

    /// Draws the main camera's view camera-relative: the renderer measures
    /// every position from a render origin near the camera (its x and z on
    /// a 1,024 m grid, computed each frame) instead of from zero, so a scene
    /// far from zero draws as steadily as the same scene at zero, with no
    /// shimmer or wobble from `f32` products. Off by default; game
    /// coordinates don't change either way. The trade-offs and what it
    /// covers are in the [module docs](self#camera-relative-rendering).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("far", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.gfx.set_camera_relative(true);
    ///     assert!(ctx.gfx.camera_relative());
    ///     ctx.scene3d.camera.position = vec3(200_000.0, 2.0, 0.0);
    /// });
    /// ```
    pub fn set_camera_relative(&mut self, on: bool) {
        self.camera_relative = on;
    }

    /// Whether the main view is drawn camera-relative (see
    /// [`set_camera_relative`](Self::set_camera_relative)).
    #[must_use]
    pub fn camera_relative(&self) -> bool {
        self.camera_relative
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_whole_powers_of_two_and_only_past_the_radius() {
        assert_eq!(step_toward(Vec3::new(5000.0, 10.0, -100.0), 6000.0), None);
        assert_eq!(
            step_toward(Vec3::new(9000.0, 10.0, -100.0), 6000.0),
            Some(Vec3::new(8192.0, 0.0, 0.0))
        );
        assert_eq!(
            step_toward(Vec3::new(0.0, 0.0, -13000.0), 6000.0),
            Some(Vec3::new(0.0, 0.0, -12288.0))
        );
        assert_eq!(step_toward(Vec3::new(f32::NAN, 0.0, 0.0), 10.0), None);
        assert_eq!(step_toward(Vec3::X * 10.0, 0.0), None);
    }

    #[test]
    fn local_and_absolute_round_trip_across_shifts() {
        let mut origin = WorldOrigin::default();
        origin.moved(Vec3::new(4096.0, 0.0, 0.0));
        origin.moved(Vec3::new(4096.0, 0.0, -2048.0));
        assert_eq!(origin.position(), DVec3::new(8192.0, 0.0, -2048.0));
        assert_eq!(origin.shifts(), 2);
        let p = Vec3::new(1.25, 2.0, -3.5);
        assert_eq!(origin.to_local(origin.to_absolute(p)), p);
    }

    use crate::prelude::*;
    use crate::render::{InstanceBatchOptions, InstanceCellData, MaterialDesc, MeshData};

    const SHIFT: Vec3 = Vec3::new(8192.0, 0.0, -4096.0);
    const OLD: Vec3 = Vec3::new(9000.0, 0.0, -4000.0);
    const NEW: Vec3 = Vec3::new(808.0, 0.0, 96.0);

    fn near(p: Vec3) -> bool {
        (p - NEW).length() < 50.0
    }

    #[test]
    fn world_space_particles_and_trail_points_move_with_the_origin() {
        // Particles and trails simulate in frame systems, so drive them by hand.
        Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let settings = crate::d3::ParticleSettings::default().with_max_particles(64);
            let mut emitter = crate::d3::ParticleEmitter::new(settings);
            let mut trail = crate::d3::Trail::new(10.0, 0.0);
            let at = crate::d3::Transform::at(OLD);
            for _ in 0..30 {
                emitter.update(1.0 / 30.0, &at);
            }
            trail.update(0.1, OLD);
            trail.update(0.1, OLD + Vec3::X);
            let e = ctx.world.spawn((at, emitter, trail));
            shift(ctx, SHIFT);
            let emitter = ctx.world.get::<crate::d3::ParticleEmitter>(e).unwrap();
            assert!(
                emitter.live_count() > 0 && emitter.positions().all(near),
                "particles moved"
            );
            let t = ctx.world.get::<crate::d3::Trail>(e).unwrap();
            assert!(t.point_count() >= 2 && t.positions().all(near), "trail points moved");
        });
    }

    #[test]
    fn instance_batches_cells_and_their_bounds_move_with_the_origin() {
        Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let material = ctx.gfx.create_material(MaterialDesc::default());
            let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
            let at = Mat4::from_translation(OLD);
            let batch = ctx
                .gfx
                .create_instance_batch(mesh, &[at], InstanceBatchOptions::default());
            ctx.gfx.add_instance_cell(batch, &[at, at], &[]);
            shift(ctx, SHIFT);
            let rows: Vec<_> = ctx.gfx.assets3d.instance_batches.iter().flatten().collect();
            assert_eq!(rows.len(), 2, "the batch and its cell");
            for row in rows {
                assert!(row.instances.iter().all(|i| Vec3::from_slice(&i.model[3][..3]) == NEW));
                assert!(row.spheres.iter().all(|s| near(Vec3::from_slice(&s[..3]))));
                assert!(row.cells.iter().all(|c| near((c.min + c.max) * 0.5)));
                assert!(near((row.min + row.max) * 0.5));
            }
        });
    }

    #[test]
    fn a_streamed_cell_built_before_a_shift_lands_where_it_belongs() {
        Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let material = ctx.gfx.create_material(MaterialDesc::default());
            let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
            let b = ctx
                .gfx
                .create_instance_batch(mesh, &[], InstanceBatchOptions::default());
            // Built in the coordinates of before the shift.
            let job = crate::streaming::Job::spawn(|| InstanceCellData::new(vec![Mat4::from_translation(OLD)]));
            ctx.gfx.stream_instance_cell(b, job);
            shift(ctx, SHIFT);
            ctx.finish_uploads();
            let rows: Vec<_> = ctx.gfx.assets3d.instance_batches.iter().flatten().collect();
            let cell = rows.iter().find(|r| r.parent.is_some()).expect("uploaded");
            assert_eq!(Vec3::from_slice(&cell.instances[0].model[3][..3]), NEW);
        });
    }

    #[test]
    fn the_terrain_height_map_moves_its_corner_and_heights() {
        Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let desc = crate::terrain::TerrainHeightMapDesc::new(vec2(8000.0, -4100.0), vec2(2000.0, 200.0), [16, 16]);
            ctx.gfx.create_terrain_height_map(&desc).unwrap();
            shift(ctx, vec3(8192.0, 10.0, -4096.0));
            let map = ctx.gfx.terrain_height_map().unwrap();
            assert_eq!(map.corner, vec2(-192.0, -4.0));
            assert_eq!(map.outside, -10.0);
        });
    }

    #[test]
    fn sounds_playing_at_a_place_keep_playing_there() {
        Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let sound = ctx.audio.create(100, &[0.0; 100]);
            ctx.audio.play_at(sound, OLD, crate::d3::AudioSettings::default());
            shift(ctx, SHIFT);
            assert_eq!(ctx.audio.spatial.voice_positions(), vec![NEW]);
        });
    }
}
