//! The level's walls, for [`NavGrid::bake_level`].

use glam::UVec2;
use ponko_ecs::Entity;
use ponko_nav::flow::Walls2D;

use super::{BodyKind, Collider, Physics, QueryFilter, RigidBody, Velocity};
use crate::ctx::Ctx;
use crate::ecs::Transform2D;
use crate::flow::NavGrid;

impl Walls2D for Ctx {
    fn walls(&mut self, grid: &NavGrid, radius: f32) -> Vec<UVec2> {
        // A physics world with only what stands still, so that it is right
        // before the first step of a new level too.
        let mut standing = Physics::default();
        self.world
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
        let (columns, rows) = (grid.size().x, grid.size().y);
        let cells = (0..rows).flat_map(|y| (0..columns).map(move |x| UVec2::new(x, y)));
        cells
            .filter(|&cell| {
                standing.overlap_circle(grid.center_of(cell), radius, QueryFilter::default(), &mut touched);
                !touched.is_empty()
            })
            .collect()
    }
}
