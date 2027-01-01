//! The level's walls, for [`NavGrid::bake_level`].

use glam::UVec2;
use ponko_nav::flow::Walls2D;

use super::{Physics, QueryFilter};
use crate::ctx::Ctx;
use crate::flow::NavGrid;

impl Walls2D for Ctx {
    fn walls(&mut self, grid: &NavGrid, radius: f32) -> Vec<UVec2> {
        let standing = Physics::standing_in(&mut self.world);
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
