//! 2D physics with rapier (feature `physics`): rigid bodies and colliders as
//! components, stepped inside the simulation clock.
//!
//! [`d2::Transform`](crate::d2::Transform) stays the source of truth: set it and the body teleports;
//! dynamic bodies write their new position back after every step.
//! Physics is opt-in per entity, so the million-entity paths (spatial grid,
//! flow fields) stay as fast as before.

#![deny(missing_docs)]

mod nav;

pub(crate) use ponko_physics::physics2d::MAX_POLYGON_POINTS;
pub(crate) use ponko_physics::physics2d::level;
use ponko_physics::physics2d::{self, Drawn2D};
pub use ponko_physics::physics2d::{
    Character2D, Collider, Ground2D, Joint2D, JointAxis2D, Penetration, Physics, PhysicsState, PointHit, QueryFilter,
    RayHit, RigidBody, Shape, Velocity,
};

use crate::collision::{CollisionLayers, CollisionStarted, CollisionStopped, Surface, SurfaceAt, SurfaceId};
use crate::ctx::Ctx;
use crate::d2::Transform as Transform2D;
use crate::hierarchy::{self, Disabled};
use glam::Vec2;
use ponko_ecs::World;

impl SurfaceAt for RayHit {
    fn surface_in(&self, ctx: &Ctx) -> SurfaceId {
        ctx.physics.surface(self.entity)
    }
}

/// Makes the components visible to the inspector, saves and agents, also in
/// a game that doesn't turn physics on: its levels load all the same.
pub(crate) fn reflect(world: &mut World) {
    use crate::reflect::WorldReflect;
    world.reflect::<RigidBody>();
    world.reflect::<Collider>();
    world.reflect::<Surface>();
    world.reflect::<Velocity>();
    world.reflect::<Character2D>();
    world.reflect::<Joint2D>();
}

/// Sets up `ctx.physics` for a game that uses physics.
pub(crate) fn start(ctx: &mut Ctx, gravity: Vec2) {
    ctx.physics = physics2d::start(&mut ctx.world, gravity);
}

/// Says so, once, if the level just loaded from `path` has 2D bodies and nothing
/// moves them: the game never called [`Game::physics`](crate::game::Game::physics).
pub(crate) fn warn_if_off(ctx: &mut Ctx, path: &str) {
    static SAID: std::sync::Once = std::sync::Once::new();
    if ctx.world.get_resource::<Drawn2D>().is_none() && !ctx.world.query::<&RigidBody>().is_empty() {
        SAID.call_once(|| {
            ponko_base::say!(
                Warn,
                "warning: {path} has 2D bodies, but the game doesn't turn physics on, so they stay where they \
                 are: add `.physics(vec2(0.0, 980.0))` after `Game::new(..)`"
            )
        });
    }
}

/// Steps the physics world one simulation tick: picks up new, changed and
/// removed bodies, simulates, writes positions and velocities back, and
/// sends [`CollisionStarted`] / [`CollisionStopped`] events. Added by
/// [`Game::physics`](crate::game::Game::physics); remove or reorder it like any
/// other system. Does nothing while
/// [`ctx.physics.pause()`](Physics::pause) holds it.
pub fn step_physics(ctx: &mut Ctx) {
    let dt = ctx.time.dt();
    physics2d::step_world(&mut ctx.physics, &mut ctx.world, &mut ctx.events, dt);
}

/// What [`step_physics`] uses, as a declaration: it writes the 2D physics
/// service ([`Service::Physics`](crate::access::Service::Physics)), reads
/// the timestep ([`Service::Time`](crate::access::Service::Time)), reads
/// [`RigidBody`], [`Collider`] and the count of world loads (a load drops
/// every body), writes [`d2::Transform`](crate::d2::Transform), [`Velocity`], [`Character2D`]
/// and [`Joint2D`] (where a new joint holds), and sends
/// [`CollisionStarted`] and [`CollisionStopped`]. Nothing else: no other
/// resources, commands, drawing or input.
///
/// [`Game::physics`](crate::game::Game::physics) registers the step with this
/// declaration, so [`Game::access_report`](crate::game::Game::access_report) lists
/// what the step touches and debug builds check that it stays inside it.
/// Declare it ([`IntoSystem::access`](crate::game::IntoSystem::access)) when you
/// place the step yourself. The step keeps `&mut Ctx` and its place in
/// the order; see [`access`](crate::access).
///
/// ```
/// use ponko::prelude::*;
/// use ponko::{systems, prelude::Systems};
///
/// let game = Game::new("Order", 800, 600)
///     .physics(vec2(0.0, 980.0))
///     .remove(Systems::PHYSICS)
///     .add(Phase::BeforePhysics, systems::step_physics.access(systems::step_physics_access()));
/// # let _ = game;
/// ```
///
/// The [`Service`](crate::access::Service) entries of the declaration are
/// documentation: they appear in the report, but services are not recorded,
/// so nothing checks them at run time. Components, resources and events are
/// checked in debug builds.
#[must_use]
pub fn step_physics_access() -> crate::access::SystemAccess {
    use crate::access::{Service, SystemAccess};
    let access = SystemAccess::new();
    // Who carries whom, for `exclude_tree`.
    #[cfg(feature = "3d")]
    let access = access.read::<crate::attach::Attached3D>();
    access
        .write_service(Service::Physics)
        .read_service(Service::Time)
        .write::<Transform2D>()
        .read::<RigidBody>()
        .read::<Collider>()
        .read::<Surface>()
        .read::<crate::attach::Attached>()
        .read_resource::<CollisionLayers>()
        .write::<Character2D>()
        .write::<Joint2D>()
        .write::<Velocity>()
        .read::<Disabled>()
        .read_resource::<crate::reflect::WorldLoads>()
        .send_events::<CollisionStarted>()
        .send_events::<CollisionStopped>()
}

/// Draws moving 2D bodies smoothly: from here to the next simulation tick,
/// the [`d2::Transform`](crate::d2::Transform) of each moving body is a blend
/// of its last two poses, by how far the frame is between them
/// ([`Time::fixed_alpha`](crate::time::Time::fixed_alpha)), and what is
/// attached to it ([`Attached`](crate::attach::Attached)) goes with it. Added
/// as the first frame system by [`Game::physics`](crate::game::Game::physics),
/// so sprites, camera code and your frame systems all see the drawn pose.
///
/// The blend is only for frames: before each tick every transform is back at
/// the pose of the last step, so simulation systems see exact steps, and so
/// do world saves, also one made in a frame system. A position you set (a
/// teleport) isn't blended, but that of a kinematic body is: it moves there
/// ([`BodyKind::Kinematic`](crate::collision::BodyKind::Kinematic)). A rotation you set is drawn as you set it, and the body
/// still moves smoothly. While [`pause`](Physics::pause) holds the
/// step, bodies are drawn where the last step left them. Does nothing in
/// headless runs, where frames and ticks line up, but for those with a
/// [`headless_frame_rate`](crate::game::Game::headless_frame_rate).
///
/// To draw 2D bodies at their last step instead, take it out:
///
/// ```
/// use ponko::prelude::*;
/// let game = Game::new("Steps", 320, 180)
///     .physics(vec2(0.0, 980.0))
///     .remove(Systems::INTERPOLATE_PHYSICS);
/// # let _ = game;
/// ```
pub fn interpolate_physics(ctx: &mut Ctx) {
    if ctx.draws_between_ticks() {
        physics2d::interpolate(&mut ctx.physics, &mut ctx.world, ctx.time.fixed_alpha());
    }
}

/// What [`interpolate_physics`] uses, as a declaration: it reads the 2D
/// physics service ([`Service::Physics`](crate::access::Service::Physics)),
/// the frame's place between two steps
/// ([`Service::Time`](crate::access::Service::Time)) and what is attached to
/// the bodies, and writes [`d2::Transform`](crate::d2::Transform) and its own
/// notes. [`Game::physics`](crate::game::Game::physics) registers the blend
/// with it.
#[must_use]
pub fn interpolate_physics_access() -> crate::access::SystemAccess {
    use crate::access::{Service, SystemAccess};
    SystemAccess::new()
        .read_service(Service::Physics)
        .read_service(Service::Time)
        .write::<Transform2D>()
        .read::<hierarchy::Children>()
        .read::<crate::attach::Attached>()
        .write_resource::<Drawn2D>()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frames between two steps draw a body, what hangs off it and the camera
    /// that follows it at the blend; ticks and saves have the exact steps.
    #[test]
    fn frames_draw_a_blend_that_neither_ticks_nor_saves_see() {
        use crate::hierarchy::WorldHierarchy;
        use crate::reflect::WorldReflect;
        let mut ctx = Ctx::new(0.02, Vec2::new(200.0, 100.0));
        start(&mut ctx, Vec2::ZERO);
        ctx.world.reflect::<Transform2D>();
        ctx.world.insert_resource(crate::d2::FollowCamera::default());
        let ball = ctx.world.spawn((
            Transform2D::default(),
            RigidBody::dynamic(),
            Collider::circle(5.0),
            Velocity::linear(Vec2::new(500.0, 0.0)),
            crate::camera::CameraTarget,
        ));
        let hat = crate::attach::Attached::to(ball).offset(Vec2::NEG_Y);
        let hat = ctx.world.spawn((Transform2D::default(), hat));
        let tick = |ctx: &mut Ctx| {
            Drawn2D::undraw(&mut ctx.world);
            ctx.set_in_sim(true);
            step_physics(ctx);
            ctx.set_in_sim(false);
            ctx.world.update_hierarchy();
        };
        let frame = |ctx: &mut Ctx, alpha| {
            ctx.begin_frame(crate::time::FrameTiming {
                dt: 0.01,
                seconds: 0.01,
                fixed_steps: 0,
                alpha,
                game: 0.01,
            });
            Drawn2D::undraw(&mut ctx.world);
            interpolate_physics(ctx);
        };
        let x = |ctx: &Ctx, e| ctx.world.get::<Transform2D>(e).unwrap().position.x;
        tick(&mut ctx);
        tick(&mut ctx);
        let (exact, save) = (x(&ctx, ball), ctx.world.save());
        for alpha in [0.5, 0.25] {
            frame(&mut ctx, alpha);
            let drawn = exact - 10.0 * (1.0 - alpha);
            assert!((x(&ctx, ball) - drawn).abs() < 1e-3);
            assert_eq!(x(&ctx, hat), x(&ctx, ball));
            assert_eq!(ctx.world.save(), save, "a save has the step");
        }
        // Paused it is drawn where the step left it, and after the pause too
        // until the next step: no hop back between the two poses.
        ctx.physics.pause();
        frame(&mut ctx, 0.5);
        assert_eq!(x(&ctx, ball), exact);
        ctx.physics.resume();
        frame(&mut ctx, 0.6);
        assert_eq!(x(&ctx, ball), exact);
        tick(&mut ctx);
        let exact = x(&ctx, ball);
        frame(&mut ctx, 0.25);
        assert!((x(&ctx, ball) - (exact - 7.5)).abs() < 1e-3);
        crate::systems::update_camera_rigs(&mut ctx);
        let on_screen = ctx.camera.visible_rect().center().x;
        assert!((on_screen - x(&ctx, ball)).abs() < 1e-3, "followed where it is drawn");
        Drawn2D::undraw(&mut ctx.world);
        assert_eq!((x(&ctx, ball), x(&ctx, hat)), (exact, exact));
        // Turned by the game each frame, it still moves smoothly.
        for (alpha, angle) in [(0.5, 1.0), (0.75, 2.0)] {
            ctx.world.get_mut::<Transform2D>(ball).unwrap().rotation = angle;
            frame(&mut ctx, alpha);
            assert!((x(&ctx, ball) - (exact - 10.0 * (1.0 - alpha))).abs() < 1e-3);
            assert_eq!(ctx.world.get::<Transform2D>(ball).unwrap().rotation, angle);
        }
        // A teleport is where you put it, at once.
        ctx.world.get_mut::<Transform2D>(ball).unwrap().position.x = 900.0;
        ctx.world.insert(ball, Velocity::default());
        tick(&mut ctx);
        frame(&mut ctx, 0.5);
        assert_eq!(x(&ctx, ball), 900.0);
    }
}
