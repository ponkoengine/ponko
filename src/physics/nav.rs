//! The level's walls as a [`NavGrid`]: [`NavGrid::bake_level`].

use glam::Vec2;
use ponko_ecs::Entity;

use super::{BodyKind, Collider, Physics, QueryFilter, RigidBody, Velocity};
use crate::ctx::Ctx;
use crate::ecs::Transform2D;
use crate::flow::NavGrid;
use ponko_base::rect::Rect;

impl NavGrid {
    /// The grid of the level that is in the world: its cells cover `area`,
    /// and one is a [`WALL`](Self::WALL) where somebody `radius` wide each
    /// way would touch something solid that stands still (a
    /// [`d2::Collider`](crate::d2::Collider) with a
    /// [`RigidBody::fixed`](crate::d2::RigidBody::fixed), the walls of a tile
    /// map among them). Sensors, one-way platforms and moving bodies are left
    /// out. The 2D form of
    /// [`NavMesh::bake_level`](crate::d3::NavMesh::bake_level): call it after
    /// the level was loaded, and again when a door opened.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::flow::{FlowField, NavGrid};
    ///
    /// // A wall, and a hunter on its left.
    /// Game::new("t", 1, 1).physics(Vec2::ZERO).run_headless_with(0, |ctx| {
    ///     let wall = d2::Collider::rect(vec2(16.0, 120.0));
    ///     ctx.world.spawn((d2::Transform::at(vec2(100.0, 60.0)), d2::RigidBody::fixed(), wall));
    ///     let area = Rect::new(0.0, 0.0, 200.0, 200.0);
    ///     let nav = NavGrid::bake_level(ctx, area, 8.0, 5.0);
    ///     let mut to_player = FlowField::new();
    ///     to_player.compute(&nav, &[vec2(150.0, 20.0)]);
    ///     assert!(to_player.direction_at(vec2(50.0, 20.0)).y > 0.0, "round the lower end");
    /// });
    /// ```
    ///
    /// # Panics
    /// Like [`new`](Self::new), for an empty `area` or too many cells.
    #[track_caller]
    #[must_use]
    pub fn bake_level(ctx: &mut Ctx, area: Rect, cell_size: f32, radius: f32) -> Self {
        let cells = (area.size() / cell_size).ceil().max(Vec2::ZERO);
        let mut grid = Self::new(cells.x as u32, cells.y as u32, cell_size);
        grid.origin = area.min;
        // A physics world with only what stands still, so that it is right
        // before the first step of a new level too.
        let mut standing = Physics::default();
        ctx.world
            .query::<(Entity, &Transform2D, &RigidBody, &Collider)>()
            .for_each(|(e, t, body, shape)| {
                if body.kind == BodyKind::Fixed && !shape.sensor && shape.one_way.is_none() {
                    let shape = shape.at_scale(t.scale);
                    standing.insert(e, t, *body, shape, false, Velocity::default());
                }
            });
        // Sorts them for the queries.
        standing.world.step();
        let mut touched = Vec::new();
        for y in 0..grid.size().y {
            for x in 0..grid.size().x {
                let center = grid.center_of(glam::UVec2::new(x, y));
                standing.overlap_circle(center, radius, QueryFilter::default(), &mut touched);
                if !touched.is_empty() {
                    grid.set_cost(x, y, Self::WALL);
                }
            }
        }
        grid
    }
}
