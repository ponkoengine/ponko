//! The way round walls: a grid over the level, and for each of its cells the
//! direction that leads to the player. It goes into the `way` of every enemy.

use ponko::flow::{FlowField, NavGrid};
use ponko::prelude::*;

use crate::{Enemy, Level, player};

/// How wide a cell is, in pixels: as wide as a tile.
const CELL: f32 = 16.0;
/// Room for somebody this wide each way.
const RADIUS: f32 = 6.0;

#[derive(Default)]
struct Ways {
    grid: Option<NavGrid>,
    to_player: FlowField,
    /// The cell the player was in when `to_player` was made.
    player: Option<UVec2>,
}

pub struct WaysPlugin;

impl Plugin for WaysPlugin {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::BeforePhysics, find)
    }

    fn setup(&self, ctx: &mut Ctx) {
        ctx.world.insert_resource(Ways::default());
    }
}

fn find(ctx: &mut Ctx) {
    if ctx.world.query::<&Level>().filter::<Added<Level>>().iter().next().is_some() {
        let area = ctx.world.get_resource::<LevelLook>().and_then(|look| look.camera_2d.bounds);
        let grid = area.map(|area| NavGrid::bake_level(ctx, area, CELL, RADIUS));
        ctx.world.insert_resource(Ways { grid, ..Ways::default() });
    }
    let Some((_, at)) = player::find(ctx) else { return };
    let physics = &ctx.physics;
    ctx.world.resource_scope(|world, ways: &mut Ways| {
        let Some(grid) = &ways.grid else { return };
        let cell = grid.cell_at(at);
        if cell != ways.player {
            ways.player = cell;
            ways.to_player.compute(grid, &[at]);
        }
        for (t, collider, enemy) in world.query::<(&d2::Transform, &d2::Collider, &mut Enemy)>().iter() {
            // Straight on, unless a wall is in between. As wide as an enemy
            // is, or it would get caught on the corner of a wall it sees past.
            let from = t.position + collider.offset;
            let to = at - from;
            let walls = d2::QueryFilter::default().layers(["default"]);
            let free = physics.cast_circle(from, RADIUS, to, to.length(), walls).is_none();
            let round = ways.to_player.direction_at(from);
            enemy.way = match grid.cell_at(from) {
                // To the middle of the next cell, clear of the ends of walls.
                Some(cell) if !free && round != Vec2::ZERO => grid.center_of(cell) + round * CELL - from,
                _ => to,
            }
            .normalize_or_zero();
        }
    });
}
