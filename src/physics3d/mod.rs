//! 3D physics with rapier (feature `physics3d`): rigid bodies, colliders
//! (heightfield terrain and triangle meshes too), a character controller
//! and raycast-wheel vehicles as components, stepped inside the simulation
//! clock.
//!
//! See [3D physics](https://ponko.dev/guide/physics3d.html) in the guide.
//!
//! [`d3::Transform`](crate::d3::Transform) stays the source of truth: set it and the body teleports
//! (a kinematic one moves there);
//! moving bodies write their new pose back after every step, and between
//! steps (in windowed games) a pose blended between the last two steps, so
//! motion looks smooth at any frame rate.

#![deny(missing_docs)]

mod files;
#[cfg(feature = "navmesh")]
pub(crate) mod nav;
pub(crate) mod of_models;
mod ragdoll;
pub use files::CollisionMeshOptions;
pub(crate) use files::collect as collider_files;

use ponko_physics::physics3d::{self, Drawn3D};
#[allow(unused_imports)] // some only with a window or `bench-internals`
pub(crate) use ponko_physics::physics3d::{
    CHARACTERS_PARALLEL_FROM, Floating, Outline, Surfaces, blend_back, level, pose_ragdolls, ragdoll_leaving,
};
pub use ponko_physics::physics3d::{
    Car, CarInput, CarState, Character3D, Collider3D, ColliderFocus, CollisionMesh, CollisionMeshData,
    ContactModifier3D, ContactPair3D, DrivenWheels, FrictionCurve, Ground3D, Hit3D, HitZone, HitZones, Joint3D,
    JointAxis3D, Penetration3D, Physics3D, Physics3DState, PointHit3D, QueryFilter3D, Ragdoll3D, RagdollBone,
    RigidBody3D, Shape3D, SquareColliderFocus, TerrainCollider, Vehicle3D, Velocity3D, Wheel3D, WheelModel, ZoneShape,
};

use crate::collision::{CollisionLayers, CollisionStarted, CollisionStopped, Surface, SurfaceAt, SurfaceId};
use crate::ctx::Ctx;
use crate::d3::Transform as Transform3D;
use crate::hierarchy::Disabled;
use glam::Vec3;
use ponko_ecs::World;

impl SurfaceAt for Hit3D {
    fn surface_in(&self, ctx: &Ctx) -> SurfaceId {
        ctx.physics3d.surface_at(self.entity, self.point, self.triangle)
    }
}

impl physics3d::Zoned for Ctx {
    fn physics3d(&self) -> &Physics3D {
        &self.physics3d
    }
}

/// Before a tick: finds the wheels among what hangs from the cars that got
/// more of it.
pub(crate) fn find_wheels(ctx: &mut Ctx) {
    physics3d::find_wheels(&mut ctx.physics3d, &mut ctx.world, |world, e| {
        world.get::<crate::d3::GltfNode>(e).map(|node| node.name.as_str())
    });
}

impl Ctx {
    /// Where nothing plays the animations, because no frames are drawn, a
    /// shot still has to find characters as they move: plays them for one
    /// tick, if anybody has zones.
    pub(crate) fn play_for_hit_zones(&mut self) {
        if self.world.query::<&HitZones>().is_empty() {
            return;
        }
        self.advance_animators(crate::time::Passed::all(self.time.fixed_dt()));
        self.physics3d.zones.ahead = 0.0;
    }
}

#[cfg(feature = "bench-internals")]
impl Ctx {
    /// Plans and applies every character's move for a step of `dt`, as the
    /// physics step does before it steps the bodies (which this doesn't),
    /// for the web threads fixture's threshold sweep. The characters'
    /// bodies must exist: the game has stepped once since they were
    /// spawned. Unstable (`bench-internals`).
    #[doc(hidden)]
    pub fn bench_characters3d_move(&mut self, dt: f32) {
        physics3d::move_characters(&mut self.physics3d, &mut self.world, dt);
    }
}

/// Makes the components visible to the inspector, saves and agents, also in
/// a game that doesn't turn physics on: its levels load all the same.
pub(crate) fn reflect(world: &mut World) {
    use crate::reflect::WorldReflect;
    world.reflect::<RigidBody3D>();
    crate::reflect::reflect_collider(world);
    world.reflect::<Velocity3D>();
    world.reflect::<Surface>();
    world.reflect::<HitZones>();
    world.reflect::<Car>();
    world.reflect::<WheelModel>();
    world.reflect::<Character3D>();
    world.reflect::<Vehicle3D>();
    world.reflect::<ColliderFocus>();
    world.reflect::<SquareColliderFocus>();
    world.reflect::<TerrainCollider>();
    world.reflect::<Joint3D>();
    world.reflect::<ContactModifier3D>();
    world.reflect::<crate::water::Buoyancy>();
}

/// Sets up `ctx.physics3d` for a game that uses 3D physics.
pub(crate) fn start(ctx: &mut Ctx, gravity: Vec3) {
    ctx.physics3d = physics3d::start(&mut ctx.world, gravity);
}

/// Says so, once, if the level just loaded from `path` has 3D bodies and nothing
/// moves them: the game never called [`Game::physics3d`](crate::game::Game::physics3d).
pub(crate) fn warn_if_off(ctx: &mut Ctx, path: &str) {
    static SAID: std::sync::Once = std::sync::Once::new();
    if ctx.world.get_resource::<Drawn3D>().is_none() && !ctx.world.query::<&RigidBody3D>().is_empty() {
        SAID.call_once(|| {
            ponko_base::say!(
                Warn,
                "warning: {path} has 3D bodies, but the game doesn't turn physics on, so they stay where they \
                 are: add `.physics3d(vec3(0.0, -9.81, 0.0))` after `Game::new(..)`"
            )
        });
    }
}

/// Steps the 3D physics world one simulation tick: picks up new, changed
/// and removed bodies, moves characters, simulates, writes poses and
/// velocities back, and sends [`CollisionStarted`] / [`CollisionStopped`]
/// events. Added by [`Game::physics3d`](crate::game::Game::physics3d); remove or
/// reorder it like any other system.
///
/// Does nothing while [`ctx.physics3d.pause()`](Physics3D::pause)
/// holds it.
pub fn step_physics3d(ctx: &mut Ctx) {
    let dt = ctx.time.dt();
    physics3d::step_world(&mut ctx.physics3d, &mut ctx.world, &mut ctx.events, dt);
}

/// What [`step_physics3d`] uses, as a declaration: it writes the 3D physics
/// service ([`Service::Physics3D`](crate::access::Service::Physics3D)), reads
/// the timestep ([`Service::Time`](crate::access::Service::Time)), reads the
/// body, collider, contact-modifier, terrain and streaming-focus
/// components and the count of world loads (a load drops every body), writes
/// [`d3::Transform`](crate::d3::Transform), [`Velocity3D`], [`Character3D`], [`Vehicle3D`],
/// [`Car`] with the body, the collider and the attached wheels of one,
/// [`Joint3D`] (where a new joint holds), [`Ragdoll3D`] and the ragdolls' skeletons, and sends [`CollisionStarted`]
/// and [`CollisionStopped`]. Nothing else: no other resources, commands,
/// drawing or input.
///
/// [`Game::physics3d`](crate::game::Game::physics3d) registers the step with this
/// declaration, so [`Game::access_report`](crate::game::Game::access_report) lists
/// what the step touches and debug builds check that it stays inside it.
/// Declare it ([`IntoSystem::access`](crate::game::IntoSystem::access)) when you
/// place the step yourself. The step keeps `&mut Ctx` and its place in
/// the order; see [`access`](crate::access).
///
/// The [`Service`](crate::access::Service) entries of the declaration are
/// documentation: they appear in the report, but services are not recorded,
/// so nothing checks them at run time. Components, resources and events are
/// checked in debug builds.
#[must_use]
pub fn step_physics3d_access() -> crate::access::SystemAccess {
    use crate::access::{Service, SystemAccess};
    SystemAccess::new()
        .write_service(Service::Physics3D)
        .read_service(Service::Time)
        .write::<Transform3D>()
        .write::<Car>()
        .read::<WheelModel>()
        .write::<RigidBody3D>()
        .write::<Collider3D>()
        .read::<Surface>()
        .read::<crate::attach::Attached>()
        .write::<crate::attach::Attached3D>()
        .read_resource::<CollisionLayers>()
        .write::<Velocity3D>()
        .write::<Character3D>()
        .write::<Vehicle3D>()
        .write::<Joint3D>()
        .read::<ContactModifier3D>()
        .read::<TerrainCollider>()
        .read::<ColliderFocus>()
        .read::<SquareColliderFocus>()
        .read::<Disabled>()
        .read_resource::<crate::reflect::WorldLoads>()
        .write::<Ragdoll3D>()
        .read::<HitZones>()
        .read::<crate::hierarchy::Hidden>()
        .read::<crate::hierarchy::Children>()
        .write::<crate::anim::Skeleton>()
        .send_events::<CollisionStarted>()
        .send_events::<CollisionStopped>()
}

/// What [`interpolate_physics3d`] uses, as a declaration: it reads the 3D
/// physics service, the frame's place between two steps
/// ([`Service::Time`](crate::access::Service::Time)) and what is attached to
/// the bodies, and writes [`d3::Transform`](crate::d3::Transform) and its own
/// notes. [`Game::physics3d`](crate::game::Game::physics3d)
/// registers the blend with it.
///
/// The [`Service`](crate::access::Service) entries of the declaration are
/// documentation: they appear in the report, but services are not recorded,
/// so nothing checks them at run time. Components, resources and events are
/// checked in debug builds.
#[must_use]
pub fn interpolate_physics3d_access() -> crate::access::SystemAccess {
    use crate::access::{Service, SystemAccess};
    SystemAccess::new()
        .read_service(Service::Physics3D)
        .read_service(Service::Time)
        .write::<Transform3D>()
        .read::<crate::hierarchy::Children>()
        .read::<crate::attach::Attached>()
        .read::<crate::attach::Attached3D>()
        .write_resource::<Drawn3D>()
}

/// Draws moving bodies smoothly: from here to the next simulation tick, each
/// moving body's [`d3::Transform`](crate::d3::Transform) is a blend of its
/// last two poses, by how far the frame is between them
/// ([`Time::fixed_alpha`](crate::time::Time::fixed_alpha)). Added as the first
/// frame system by [`Game::physics3d`](crate::game::Game::physics3d), so camera
/// code sees the blended pose too.
///
/// What is attached to a body ([`Attached3D`](crate::attach::Attached3D), at
/// any depth) and kept in place by
/// [`follow_attachments`](crate::systems::follow_attachments) is placed from
/// the blended pose with it.
///
/// The blend is only for frames: before each tick every transform is back at
/// the pose of the last step, so simulation systems see exact steps, and so
/// do world saves, also one made in a frame system. A position you set (a
/// teleport) isn't blended. A rotation you set is drawn as you set it, and
/// the body still moves smoothly. While
/// [`pause`](Physics3D::pause) holds the step, bodies are drawn
/// where the last step left them, so they don't sway between two poses. Does
/// nothing in headless runs, where frames and ticks line up, but for those
/// with a [`headless_frame_rate`](crate::game::Game::headless_frame_rate).
pub fn interpolate_physics3d(ctx: &mut Ctx) {
    if ctx.draws_between_ticks() {
        physics3d::interpolate(&mut ctx.physics3d, &mut ctx.world, ctx.time.fixed_alpha());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::FrameTiming;
    use glam::{Vec2, vec3};

    /// What changed since a step is there for the next one, whichever systems
    /// a game has: without it the step looks at every entity.
    #[test]
    fn the_world_keeps_what_changed_for_the_next_step() {
        let mut last = None;
        let looked = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = looked.clone();
        crate::game::Game::new("t", 1, 1)
            .physics3d(Vec3::ZERO)
            .add(crate::game::Phase::AfterPhysics, move |ctx: &mut Ctx| {
                let before = last.replace(ctx.physics3d.changes_seen().expect("a step has run"));
                if let Some(before) = before {
                    assert!(before >= ctx.world.history_start(), "the step's history is gone");
                    count.set(count.get() + 1);
                }
            })
            .run_headless(5);
        assert_eq!(looked.get(), 4);
    }

    #[test]
    fn headless_runs_draw_the_stepped_pose() {
        let mut ctx = Ctx::new(0.02, Vec2::ZERO);
        ctx.set_headless(true);
        start(&mut ctx, Vec3::ZERO);
        let ball = ctx.world.spawn((
            Transform3D::default(),
            RigidBody3D::dynamic(),
            Collider3D::sphere(0.5),
            Velocity3D::linear(vec3(10.0, 0.0, 0.0)),
        ));
        ctx.set_in_sim(true);
        step_physics3d(&mut ctx);
        ctx.set_in_sim(false);
        ctx.begin_frame(FrameTiming {
            dt: 0.01,
            seconds: 0.01,
            fixed_steps: 0,
            alpha: 0.5,
            game: 0.01,
        });
        interpolate_physics3d(&mut ctx);
        assert!((ctx.world.get::<Transform3D>(ball).unwrap().position.x - 0.2).abs() < 1e-4);
    }
}
