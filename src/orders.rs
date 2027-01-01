//! Orders to a group of agents: what [`ponko_nav::orders`] does for a world,
//! on [`Ctx`].

use crate::ctx::Ctx;
use crate::flow::{Arrangement, GroupOrder, OrderId};
use glam::Vec2;
#[cfg(feature = "navmesh")]
use glam::Vec3;
use ponko_ecs::Entity;

/// # Orders to units
#[cfg(feature = "navmesh")]
impl Ctx {
    /// Sends a group of [`NavAgent`](crate::d3::NavAgent)s to `target`: each gets a
    /// place of its own, on ground that leads to the target, and takes one it
    /// reaches without crossing the others.
    ///
    /// Sets their [`destination`](crate::d3::NavAgent::destination), so a new order, or
    /// a destination of your own, takes an agent out of this one. A single
    /// agent goes to the target itself. One that stands on its place, or can't
    /// get closer in the crowd, stays there and stops pushing.
    ///
    /// `None`, and nobody moves, when `target` is more than 5 m from the
    /// [`NavMesh`](crate::d3::NavMesh), or none of `units` is an agent with a
    /// transform.
    /// ```
    /// use ponko::d3::{NavAgent, NavMesh, Transform};
    /// use ponko::flow::Formation;
    /// use ponko::prelude::*;
    /// # let floor = ponko::nav::NavSource::from_mesh(&ponko::render::MeshData::plane(20.0), Transform::default());
    /// # Game::new("orders", 1, 1).run_headless_with(1, |ctx| {
    /// # ctx.world.insert_resource(NavMesh::bake(&[floor], Default::default()).unwrap());
    /// let squad: Vec<Entity> = (0..5)
    ///     .map(|i| ctx.world.spawn((Transform::at(Vec3::X * i as f32), NavAgent::default())))
    ///     .collect();
    /// let order = ctx.order_move(&squad, vec3(0.0, 0.0, 6.0), Formation::Loose).unwrap();
    /// assert_eq!(order.places().len(), 5);
    /// assert!(!ctx.order_done(order.id));
    /// # });
    /// ```
    pub fn order_move(
        &mut self,
        units: &[Entity],
        target: Vec3,
        arrangement: impl Into<Arrangement>,
    ) -> Option<GroupOrder<Vec3>> {
        ponko_nav::nav3d::order_move(
            &mut self.world,
            self.time.sim_tick(),
            units,
            target,
            &arrangement.into(),
        )
    }
}

/// # Orders to units
impl Ctx {
    /// Sends a group of [`d2::NavAgent`](crate::d2::NavAgent)s to `target`:
    /// each gets a place of its own that it can stand on and reach, and takes
    /// one it gets to without crossing the others. The 2D form of
    /// `ctx.order_move`.
    ///
    /// Sets their [`destination`](crate::d2::NavAgent::destination), so a new order, or
    /// a destination of your own, takes an agent out of this one. A single
    /// agent goes to the target itself. One that stands on its place, or can't
    /// get closer in the crowd, stays there and makes nobody room. A target
    /// they can't reach means the nearest place they can.
    ///
    /// `None`, and nobody moves, without a [`NavGrid`](crate::flow::NavGrid) in the world or when
    /// none of `units` is an agent with a transform.
    /// ```
    /// use ponko::d2::{NavAgent, Transform};
    /// use ponko::flow::{Formation, NavGrid};
    /// use ponko::prelude::*;
    /// # Game::new("orders", 1, 1).run_headless_with(1, |ctx| {
    /// ctx.world.insert_resource(NavGrid::new(40, 40, 16.0));
    /// let squad: Vec<Entity> = (0..5)
    ///     .map(|i| ctx.world.spawn((Transform::at(vec2(20.0 * i as f32, 50.0)), NavAgent::default())))
    ///     .collect();
    /// let order = ctx.order_move_2d(&squad, vec2(300.0, 300.0), Formation::Loose).unwrap();
    /// assert_eq!(order.places().len(), 5);
    /// assert!(!ctx.order_done(order.id));
    /// # });
    /// ```
    pub fn order_move_2d(
        &mut self,
        units: &[Entity],
        target: Vec2,
        arrangement: impl Into<Arrangement>,
    ) -> Option<GroupOrder<Vec2>> {
        ponko_nav::nav2d::order_move(
            &mut self.world,
            self.time.sim_tick(),
            units,
            target,
            &arrangement.into(),
        )
    }

    /// Whether everyone in an order (`ctx.order_move`,
    /// [`ctx.order_move_2d`](Self::order_move_2d)) is at their place, or as
    /// near to it as they can get. Agents that were sent elsewhere since, or
    /// are gone, don't count.
    #[must_use]
    pub fn order_done(&mut self, order: OrderId) -> bool {
        ponko_nav::orders::is_done(&mut self.world, order)
    }
}
