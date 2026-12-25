//! Walls of tile maps that block 2D light, and stop doing so when they break:
//! [`TileShadows`].

use glam::Vec2;
use ponko_ecs::{Changed, Component, Entity, Or, Tick, With, World};

use super::Occluder2D;
use crate::ecs::Transform2D;
use crate::tilemap::{TileMap, TileShape};

/// On an entity with a [`TileMap`]: which of its tiles block 2D light. Lights
/// with `shadows` on cast them from the walls these tiles make; the walls
/// themselves stay lit.
///
/// ```
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx, map: ponko::tilemap::TileMap) {
/// const WALL: u16 = 3;
/// const ROCK: u16 = 4;
/// let cave = ctx.world.spawn((d2::Transform::default(), map, d2::TileShadows::of([WALL, ROCK])));
/// // The wall breaks, and light comes through.
/// if let Some(map) = ctx.world.get_mut::<ponko::tilemap::TileMap>(cave) {
///     map.set(4, 7, None);
/// }
/// # }
/// ```
///
/// They follow the map: a tile set or taken away counts in the next frame. A
/// map that didn't change costs nothing more, one that did a look at each of
/// its tiles. Like a map's colliders they don't follow its
/// [`parallax`](TileMap::parallax). A level's come from
/// [`LevelOptions::shadows`](crate::tilemap::LevelOptions::shadows).
#[derive(Debug, Clone, Default, PartialEq, Component)]
pub struct TileShadows {
    /// Every tile.
    all: bool,
    /// These, sorted.
    tiles: Vec<u16>,
    /// And whatever is in these cells, counted row by row, sorted.
    cells: Vec<u32>,
    /// Around them, as the map was last.
    pub(super) around: Occluder2D,
}

impl TileShadows {
    /// These tiles block light.
    #[must_use]
    pub fn of(tiles: impl IntoIterator<Item = u16>) -> Self {
        let mut tiles: Vec<u16> = tiles.into_iter().collect();
        tiles.sort_unstable();
        tiles.dedup();
        Self {
            tiles,
            ..Self::default()
        }
    }

    /// Every tile of the map does.
    #[must_use]
    pub fn all() -> Self {
        Self {
            all: true,
            ..Self::default()
        }
    }

    /// And any tile in these cells, counted row by row.
    pub(crate) fn and_cells(mut self, cells: impl IntoIterator<Item = u32>) -> Self {
        self.cells = cells.into_iter().collect();
        self.cells.sort_unstable();
        self
    }

    /// Whether `tile` in a map's cell number `cell` blocks light.
    fn blocks(&self, cell: usize, tile: u16) -> bool {
        self.all
            || self.tiles.binary_search(&tile).is_ok()
            || (!self.cells.is_empty() && self.cells.binary_search(&(cell as u32)).is_ok())
    }
}

/// When a world's maps were last looked at. It is the world's own, so that
/// one that takes its place is looked at whole.
struct Seen(Tick);

/// Hands `add` the outline of every map that is shown and where it is, for
/// [`LightFrame2D::collect`](super::LightFrame2D::collect).
pub(crate) fn gather(world: &mut World, add: &mut dyn FnMut(Vec2, &Occluder2D)) {
    follow(world);
    world
        .query::<(&Transform2D, &TileShadows)>()
        .filter::<super::Shown>()
        .for_each(|(t, tiles)| add(t.position, &tiles.around));
}

/// Outlines again the maps that changed.
fn follow(world: &mut World) {
    if world.query::<Entity>().filter::<With<TileShadows>>().count() == 0 {
        return;
    }
    let outline = |(map, shadows): (&TileMap, &mut TileShadows)| {
        let mut around = std::mem::take(&mut shadows.around);
        let shown = &*shadows;
        outline_cells(&mut around, map.shape, map.size, map.tile_size, |cell| {
            let tile = map.tiles.get(cell).copied().unwrap_or(TileMap::EMPTY);
            tile != TileMap::EMPTY && shown.blocks(cell, tile)
        });
        shadows.around = around;
    };
    // All of them if the world went back in time since.
    let seen = world.get_resource::<Seen>().map(|seen| seen.0);
    match seen.filter(|&seen| seen >= world.restored_at()) {
        None => {
            world.track_changes::<TileMap>();
            world.track_changes::<TileShadows>();
            world.query::<(&TileMap, &mut TileShadows)>().for_each(outline);
        }
        Some(tick) => world
            .query::<(&TileMap, &mut TileShadows)>()
            .filter::<Or<(Changed<TileMap>, Changed<TileShadows>)>>()
            .since(tick)
            .for_each(outline),
    }
    // What was written here isn't a change.
    let now = Seen(world.advance_change_tick());
    match world.get_resource_mut::<Seen>() {
        Some(seen) => *seen = now,
        None => world.insert_resource(now),
    }
}

/// Makes `out` the outline of the cells of a map `size` big that `picked`
/// picks by their number, row by row, without the sides between two of them.
/// `cell` is the size of one.
fn outline_cells(
    out: &mut Occluder2D,
    shape: TileShape,
    size: glam::UVec2,
    cell: Vec2,
    picked: impl Fn(usize) -> bool,
) {
    match shape {
        TileShape::Square => out.outline_cells(size, |at| at * cell, picked),
        TileShape::Isometric => {
            let at = |at: Vec2| Vec2::new((at.x - at.y + 1.0) * 0.5, (at.x + at.y) * 0.5) * cell;
            out.outline_cells(size, at, picked);
        }
        TileShape::Staggered { .. } | TileShape::Hexagon { .. } => {
            let is = |at: glam::IVec2| {
                at.min_element() >= 0
                    && at.as_uvec2().cmplt(size).all()
                    && picked((at.y as u32 * size.x + at.x as u32) as usize)
            };
            let corners: Vec<Vec2> = shape.outline(cell).collect();
            let (corners, is) = (&corners, &is);
            let cells = (0..size.y as i32).flat_map(|y| (0..size.x as i32).map(move |x| glam::ivec2(x, y)));
            out.set_edges(cells.filter(|at| is(*at)).flat_map(|at| {
                let corner = shape.corner(at, cell);
                let sides = (0..corners.len()).map(|i| [corners[i], corners[(i + 1) % corners.len()]]);
                sides.filter_map(move |[a, b]| {
                    // A little over the side is the next one.
                    let over = cell * 0.5 + ((a + b) * 0.5 - cell * 0.5) * 1.1;
                    let open = a != b && !is(shape.cell_at(corner + over, cell));
                    open.then_some([corner + a, corner + b])
                })
            }));
        }
    }
}

/// The outline of the cells of a grid of `shape`, `size` big, that `is` picks,
/// with `cell` as the size of one.
pub(crate) fn around_cells(shape: TileShape, size: glam::UVec2, cell: Vec2, is: impl Fn(usize) -> bool) -> Occluder2D {
    let mut out = Occluder2D::default();
    outline_cells(&mut out, shape, size, cell, is);
    out
}
