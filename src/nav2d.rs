//! [`step_nav2d`]: the system that walks the agents of [`ponko_nav::nav2d`].

pub use ponko_nav::nav2d::{NavAgent2D, NavAgent2DState, NavCrossing2D, NavLink2D};

use crate::ctx::Ctx;

/// Moves the [`d2::NavAgent`](crate::d2::NavAgent)s over the world's
/// [`NavGrid`](crate::flow::NavGrid). The game runs it every tick at the end of
/// [`Phase::AfterPhysics`](crate::game::Phase::AfterPhysics)
/// ([`Systems::STEP_NAV2D`](crate::game::Systems::STEP_NAV2D)), so a
/// destination set by a simulation system counts in the same tick; add it
/// where you want it instead. It holds while the 2D physics is paused.
pub fn step_nav2d(ctx: &mut Ctx) {
    #[cfg(feature = "physics")]
    if ctx.physics.is_paused() {
        return;
    }
    ponko_nav::nav2d::step_world(&mut ctx.world, ctx.time.dt());
}
