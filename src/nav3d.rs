//! The systems that walk the agents of [`ponko_nav::nav3d`], and what baking
//! takes from the engine.

#[cfg(fuzzing)]
pub use ponko_nav::nav3d::fuzz_navmesh;
pub(crate) use ponko_nav::nav3d::keep_in_snapshots;
pub use ponko_nav::nav3d::{
    NavAgent3D, NavAgentState, NavAgentStatus, NavArea, NavBakeError, NavBakeSettings, NavConvexPolygon, NavCrossing,
    NavCrowdStats, NavLink, NavLinkKind, NavMesh3D, NavObstacle3D, NavObstacleShape, NavPathError, NavRules, NavSource,
    NavZone,
};

use crate::ctx::Ctx;
use crate::d3::Transform as Transform3D;
use crate::error::Error;
use ponko_nav::nav3d::{Files, step_world};

impl Files for Ctx {
    fn read(&self, path: &str) -> Result<Vec<u8>, Error> {
        let file = self.assets.asset_sources.find(path)?;
        file.into_bytes().map_err(|e| e.with_path(path))
    }
}

#[cfg(feature = "physics3d")]
impl ponko_nav::nav3d::Level3D for Ctx {
    fn nav_sources(&mut self) -> Vec<NavSource> {
        crate::physics3d_impl::nav::level_sources(self)
    }
}

#[cfg(feature = "physics3d")]
impl ponko_nav::nav3d::Walker for crate::d3::Character {
    fn size(&self) -> ponko_nav::nav3d::WalkerSize {
        ponko_nav::nav3d::WalkerSize {
            radius: self.radius,
            height: self.height,
            step_height: self.step_height,
            max_slope: self.max_slope,
        }
    }
}

/// Moves the navigation agents. The game runs it every tick at the end of
/// [`Phase::AfterPhysics`](crate::game::Phase::AfterPhysics)
/// ([`Systems::STEP_NAVMESH3D`](crate::game::Systems::STEP_NAVMESH3D)), so a
/// destination set by a simulation system counts in the same tick. Add it
/// where you want it instead, or call it from a system of yours in every
/// tick, and the game doesn't run its own. The game's own step holds while
/// the 3D physics is paused (`ctx.physics3d.pause()`).
///
/// Without a [`NavMesh`](NavMesh3D) resource the agents stand still, with the
/// status [`NoNavMesh`](NavAgentStatus::NoNavMesh), and a warning says so once.
/// Each tick gathers the obstacle components, plans
/// for the agents that need it, then moves them all. An agent plans when its
/// destination changes, after a teleport or a new mesh, and when an obstacle
/// closed its route or opened what may be a shorter one; it keeps its speed.
/// Agents with no route retry when something opens. No window/GPU is required.
/// ```
/// use ponko::prelude::*;
/// Game::new("server", 1, 1).run_headless_with(1, |ctx| {
///     let source = ponko::nav::NavSource::from_mesh(&ponko::render::MeshData::plane(20.0), ponko::d3::Transform::default());
///     ctx.world.insert_resource(ponko::d3::NavMesh::bake(&[source], ponko::nav::NavBakeSettings::default()).unwrap());
///     ctx.world.spawn((ponko::d3::Transform::default(), ponko::d3::NavAgent::default()));
/// });
/// ```
pub fn step_navmesh3d(ctx: &mut Ctx) {
    let dt = ctx.time.dt();
    step_world(&mut ctx.world, dt);
    if let Some(nav) = ctx.world.get_resource_mut::<NavMesh3D>() {
        nav.set_stepped();
    }
}

/// The engine's own step: not in a tick in which one of the game's systems
/// called [`step_navmesh3d`], and not while the 3D physics is paused.
pub(crate) fn step_unless_the_game_did(ctx: &mut Ctx) {
    #[cfg(feature = "physics3d")]
    let held = ctx.physics3d.is_paused();
    #[cfg(not(feature = "physics3d"))]
    let held = false;
    let stepped = match ctx.world.get_resource_mut::<NavMesh3D>() {
        Some(nav) => nav.take_stepped(),
        None => false,
    };
    if !stepped && !held {
        let dt = ctx.time.dt();
        step_world(&mut ctx.world, dt);
    }
}

/// What [`step_navmesh3d`] uses, as a declaration: it writes the
/// [`NavMesh3D`] resource (obstacles, carving and the crowd live in it),
/// reads the timestep ([`Service::Time`](crate::access::Service::Time)),
/// reads [`NavObstacle3D`] and [`NavLink`], and writes [`d3::Transform`](crate::d3::Transform) and
/// [`NavAgent3D`].
/// Nothing else: no events, commands, physics or drawing.
///
/// Add the step with it to have
/// [`Game::access_report`](crate::game::Game::access_report) list what it touches
/// and debug builds check that it stays inside it. The step keeps `&mut Ctx`
/// and its place in the order; see [`access`](crate::access).
///
/// ```
/// use ponko::prelude::*;
/// use ponko::systems;
///
/// let game = Game::new("server", 1, 1).add(
///     Phase::AfterPhysics,
///     systems::step_navmesh3d.access(systems::step_navmesh3d_access()),
/// );
/// # let _ = game;
/// ```
///
/// The [`Service`](crate::access::Service) entries of the declaration are
/// documentation: they appear in the report, but services are not recorded,
/// so nothing checks them at run time. Components, resources and events are
/// checked in debug builds.
#[must_use]
pub fn step_navmesh3d_access() -> crate::access::SystemAccess {
    use crate::access::{Service, SystemAccess};
    SystemAccess::new()
        .read_service(Service::Time)
        .write_resource::<NavMesh3D>()
        .read::<NavObstacle3D>()
        .read::<NavLink>()
        .write::<Transform3D>()
        .write::<NavAgent3D>()
}
