//! The engine feeding the camera rigs: [`CameraTarget`] and the built-in
//! system [`systems::update_camera_rigs`](crate::systems::update_camera_rigs).

use ponko_ecs::{Component, Entity, With};

/// Marks the entity the camera rigs follow: the hero, the player's car.
///
/// Keep a rig as a resource ([`d2::FollowCamera`](crate::d2::FollowCamera),
/// `d3::ThirdPersonCamera`, `d3::FirstPersonCamera` or `d3::OrbitCamera`)
/// and put this on the entity it should follow. Every frame, after the
/// frame and animation systems placed everything (and before
/// [`Phase::Late`](crate::game::Phase::Late)), the engine reads the
/// entity's `Transform` and updates each rig resource with it: the 2D rig
/// moves `ctx.camera`, the 3D ones `ctx.scene3d.camera`. The game writes no
/// camera code; it only changes the rig's settings (its yaw, its bounds) when
/// it wants to.
///
/// - The first frame with a target, and whenever the target becomes
///   another entity (a respawn, a new level, another character), the
///   camera cuts to it instead of easing there.
/// - The third-person rig comes round behind the target if its `behind` is
///   set.
/// - The third-person rig stays in front of walls, floors and doors.
///   Characters, dynamic bodies and what hangs on the target don't move it
///   (its `walls` and `stopped_by_bodies` say otherwise).
/// - Where a low ceiling leaves the third-person rig no room but inside the
///   target's head, the target isn't drawn (its `hide_within`).
/// - While no entity has it, the rigs are left alone: a title screen
///   can move the camera itself.
/// - With several, the first one found is followed.
/// - The 2D rig stays in the [`d2::CameraArea`](crate::d2::CameraArea) its
///   target is in, if the level has some: its rooms.
/// - A `MapCamera` ([2D](crate::d2::MapCamera) or 3D) follows no entity: as
///   a resource the engine runs it with the player's input.
/// - A rig that isn't a resource (a field of your own, a second camera)
///   is yours to update, as before.
///
/// It is saved with the world and kept by prefabs, like `Transform`. The 3D
/// rigs are saved as well, without what is in motion: after a load the player
/// looks where they looked. Give a rig its `yaw` after the load to turn it
/// yourself. In a game that is played together a loaded world leaves each
/// player's rig alone.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::camera::CameraTarget;
/// use ponko::d2::FollowCamera;
///
/// let mut game = Game::new("Platformer", 640, 360).headless_frames(true);
/// let world = game.run_headless_with(2, |ctx| {
///     ctx.world.insert_resource(FollowCamera::default());
///     ctx.world.spawn((d2::Transform::at(vec2(500.0, 200.0)), CameraTarget));
/// });
/// # let _ = world;
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, Component)]
pub struct CameraTarget;

/// Which entity the rigs followed at the last update, so a new one is cut
/// to (the engine keeps it as a resource).
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct FedTarget {
    entity2d: Option<Entity>,
    /// The room it is in for the 2D rig.
    area: super::area2d::InArea,
    #[cfg(feature = "3d")]
    entity3d: Option<Entity>,
    /// Where it was then, for how fast it moves.
    #[cfg(feature = "3d")]
    at3d: glam::Vec3,
}

/// The system behind [`systems::update_camera_rigs`](crate::systems::update_camera_rigs).
pub(crate) fn update_camera_rigs(ctx: &mut crate::ctx::Ctx) {
    feed_rigs(ctx);
    crate::timeline::lay_over(ctx);
    super::shake::lay_over(ctx);
    // Held items in front of the camera where the rigs put it (and again
    // just before the frame is drawn, after later systems).
    #[cfg(feature = "3d")]
    crate::three::held_item::place_held_items(&mut ctx.world, &ctx.scene3d.camera, ctx.scene3d.view_model.as_ref());
}

/// The rigs' part of [`update_camera_rigs`].
fn feed_rigs(ctx: &mut crate::ctx::Ctx) {
    #[cfg(feature = "3d")]
    {
        ctx.scene3d.around_camera.clear();
        ctx.gfx.files3d.scatters.sight = None;
    }
    steer_map_cameras(ctx);
    let rig2d = ctx.world.get_resource::<super::follow2d::FollowCamera2D>().is_some();
    #[cfg(feature = "3d")]
    let rig3d = ctx.world.get_resource::<super::rigs3d::ThirdPersonCamera>().is_some()
        || ctx.world.get_resource::<super::rigs3d::FirstPersonCamera>().is_some()
        || ctx.world.get_resource::<super::rigs3d::OrbitCamera>().is_some();
    #[cfg(not(feature = "3d"))]
    let rig3d = false;
    if !rig2d && !rig3d {
        return; // no rig resource: nothing to do, not even a query
    }
    if ctx.world.get_resource::<FedTarget>().is_none() {
        ctx.world.insert_resource(FedTarget::default());
    }
    let dt = ctx.time.frame_dt();
    if rig2d {
        let target = ctx
            .world
            .query::<(Entity, &crate::d2::Transform)>()
            .filter::<With<CameraTarget>>()
            .iter()
            .next()
            .map(|(e, t)| (e, t.position));
        let fed = ctx.world.resource_mut::<FedTarget>();
        let cut = target.map(|(e, _)| e) != fed.entity2d;
        fed.entity2d = target.map(|(e, _)| e);
        let mut area = fed.area;
        if let Some((_, at)) = target {
            // A copy, put back below: the areas are asked of the world.
            let mut rig = *ctx.world.resource::<super::follow2d::FollowCamera2D>();
            // The level's edges, unless the game gave the camera its own.
            let own = rig.bounds;
            rig.bounds = own.or(ctx.look.bounds);
            let before = rig.last_target;
            area.follow(&ctx.world, &mut rig, &mut ctx.camera, [at, before], cut, dt);
            rig.bounds = own;
            *ctx.world.resource_mut::<super::follow2d::FollowCamera2D>() = rig;
            ctx.world.resource_mut::<FedTarget>().area = area;
        }
    }
    #[cfg(feature = "3d")]
    if rig3d {
        feed_3d(ctx, dt);
    }
}

/// The map cameras, which the player steers: they follow nothing.
fn steer_map_cameras(ctx: &mut crate::ctx::Ctx) {
    let dt = ctx.time.frame_dt();
    if let Some(rig) = ctx.world.get_resource_mut::<super::map::MapCamera2D>() {
        rig.controls(&ctx.input, &ctx.ui, dt);
        // The level's edges, unless the game gave the camera its own.
        let own = rig.bounds;
        rig.bounds = own.or(ctx.look.bounds);
        rig.update(&mut ctx.camera, dt);
        rig.bounds = own;
    }
    #[cfg(feature = "3d")]
    if let Some(rig) = ctx.world.get_resource_mut::<super::map::MapCamera3D>() {
        rig.controls(&ctx.input, &ctx.ui, dt);
        rig.update(&mut ctx.scene3d.camera, dt);
    }
}

/// The 3D rigs' part of [`update_camera_rigs`].
#[cfg(feature = "3d")]
fn feed_3d(ctx: &mut crate::ctx::Ctx, dt: f32) {
    use super::rigs3d::{FirstPersonCamera, OrbitCamera, ThirdPersonCamera};
    let target = ctx
        .world
        .query::<(Entity, &crate::d3::Transform)>()
        .filter::<With<CameraTarget>>()
        .iter()
        .next()
        .map(|(e, t)| (e, *t));
    let fed = ctx.world.resource_mut::<FedTarget>();
    let cut = target.map(|(e, _)| e) != fed.entity3d;
    fed.entity3d = target.map(|(e, _)| e);
    let Some((entity, target)) = target else {
        return;
    };
    let at = target.position;
    let moved = at - std::mem::replace(&mut fed.at3d, at);
    // As it is seen to move, whatever moves it: a body, a character, a rail.
    let velocity = if cut || dt <= 0.0 { glam::Vec3::ZERO } else { moved / dt };
    let camera = &mut ctx.scene3d.camera;
    if let Some(rig) = ctx.world.get_resource_mut::<OrbitCamera>() {
        if cut {
            rig.snap();
        }
        rig.target = at;
        rig.update(camera, dt);
    }
    if let Some(rig) = ctx.world.get_resource_mut::<FirstPersonCamera>() {
        if cut {
            rig.snap();
        }
        rig.update(camera, at + glam::Vec3::Y * rig.height, dt);
    }
    // A copy, put back below: what counts as a wall is asked of the world.
    if let Some(mut rig) = ctx.world.get_resource::<ThirdPersonCamera>().copied() {
        if cut {
            rig.snap();
        }
        #[cfg(feature = "physics3d")]
        {
            let (world, physics, radius) = (&ctx.world, &ctx.physics3d, rig.collision_radius.max(0.0));
            let filter = crate::d3::QueryFilter::default().layers(rig.walls);
            let bodies = rig.stopped_by_bodies;
            let is_wall = |e| is_wall(world, e, entity, bodies);
            rig.follow_with(camera, &target, velocity, dt, |from, dir, max| {
                physics.sphere_reach(from, radius, dir, max, filter, &is_wall)
            });
        }
        #[cfg(not(feature = "physics3d"))]
        rig.follow(camera, &target, velocity, dt);
        ctx.gfx.files3d.scatters.sight = Some(crate::three::LineOfSight {
            from: camera.position,
            to: rig.current_pivot,
            leaves: rig.fade_between,
        });
        if rig.hides_target(camera.position, at) {
            with_all_on_it(&ctx.world, entity, &mut ctx.scene3d.around_camera);
        }
        if let Some(kept) = ctx.world.get_resource_mut::<ThirdPersonCamera>() {
            *kept = rig;
        }
    }
}

/// Lists `target` in `all`, and everything that hangs on it: its children,
/// what its joints hold, and the parts of its body.
#[cfg(feature = "3d")]
fn with_all_on_it(world: &ponko_ecs::World, target: Entity, all: &mut Vec<Entity>) {
    use crate::anim::{AttachToJoint, SkinOf};
    use crate::hierarchy::WorldHierarchy;
    all.push(target);
    let mut next = 0;
    while let Some(&on) = all.get(next) {
        next += 1;
        let held = world.query_ref::<(Entity, &AttachToJoint)>();
        let worn = world.query_ref::<(Entity, &SkinOf)>();
        let found = (world.children(on))
            .chain(held.iter().filter(|(_, a)| a.skeleton == on).map(|(e, _)| e))
            .chain(worn.iter().filter(|(_, s)| s.0 == on).map(|(e, _)| e));
        for e in found {
            if !all.contains(&e) {
                all.push(e);
            }
        }
    }
}

/// Whether the third-person camera following `target` stops at `e`: not at
/// the target and what hangs on it, and unless `bodies`, not at a character,
/// a dynamic body or what hangs on one.
#[cfg(all(feature = "3d", feature = "physics3d"))]
fn is_wall(world: &ponko_ecs::World, mut e: Entity, target: Entity, bodies: bool) -> bool {
    use crate::collision::BodyKind;
    use crate::hierarchy::WorldHierarchy;
    // Links may loop until the hierarchy is next brought up to date.
    for _ in 0..32 {
        let moves = |e| {
            world.get::<crate::d3::Character>(e).is_some()
                || world
                    .get::<crate::d3::RigidBody>(e)
                    .is_some_and(|b| b.kind == BodyKind::Dynamic)
        };
        if e == target || (!bodies && moves(e)) {
            return false;
        }
        match world.parent(e) {
            Some(parent) => e = parent,
            None => break,
        }
    }
    true
}
