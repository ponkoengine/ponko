//! Fog of war: what each team can see, what it has seen before, and the
//! picture of it.
//!
//! See [Fog of war](https://ponko.dev/guide/fog.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `fog.md`. Game: none. Tests: `tests/fog.rs`,
//! `crates/ponko_ffi/tests/fog.rs`. Platforms: macOS, headless. Graphics: the picture was looked at
//! on Metal; no picture test. Missing: a reference game that uses it, and the picture on Windows,
//! Linux and the web.
//!
//! A [`FogOfWar`] in the world is all it takes: whoever has [`Sight`] sees,
//! around walls and up to higher ground, and the rest of the map is dark on
//! the screen.
//!
//! ```
//! use ponko::fog::{FogOfWar, HiddenInFog, Sight, Team};
//! use ponko::prelude::*;
//! Game::new("Raid", 800, 600)
//!     .setup(|ctx| {
//!         let mut fog = FogOfWar::new(uvec2(64, 64), 16.0);
//!         fog.block_where(|at| at.x > 200.0 && at.x < 216.0); // a wall
//!         ctx.world.insert_resource(fog);
//!         ctx.world.spawn((d2::Transform::at(vec2(100.0, 100.0)), Sight::new(160.0)));
//!         ctx.world.spawn((d2::Transform::at(vec2(300.0, 100.0)), Team(1), HiddenInFog));
//!     })
//!     .sim_system(|ctx: &mut Ctx| {
//!         let fog = ctx.world.resource::<FogOfWar>();
//!         assert!(!fog.visible(Team(0), vec2(300.0, 100.0)), "behind the wall");
//!     })
//!     .run_headless(5);
//! ```

mod memory;
mod picture;
mod saved;
mod sight;

use glam::{IVec2, UVec2, Vec2, Vec3};
use ponko_ecs::{Component, Entity, World};
use std::collections::HashMap;

pub use memory::Remembered;
pub use picture::{FogLook, FogPicture};
pub(crate) use picture::{hides, show, shown, without_hidden};

use crate::ctx::Ctx;
use crate::ecs::Transform2D;
use crate::tilemap::{TileMap, TileShape};
use sight::{BLOCK, Eye, FURTHEST, Ground, Mask, Row};

/// Cells along each side of a tile whose changes are noted together.
const TILE: i32 = 32;
/// Teams there can be.
const TEAMS: usize = 32;

/// Sees for its [`Team`]: what is around its entity's `Transform` isn't in the
/// [`FogOfWar`].
///
/// ```
/// use ponko::fog::Sight;
/// let scout = Sight::new(160.0);
/// let guard = Sight::new(240.0).cone(90.0);
/// let tower = Sight::new(300.0).above(2);
/// # let _ = (scout, guard, tower);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, Component)]
#[component(name = "FogSight")]
#[serde(default)]
pub struct Sight {
    /// How far it sees, in world units, from the middle of its cell to the
    /// middle of another, give or take half a cell. At most 255 cells.
    /// Default 10.
    #[field(range = 0.0..=1000.0, handle = "radius")]
    pub range: f32,
    /// How wide it sees, in degrees, around where the entity faces: +x of a
    /// 2D transform, -Z of a 3D one. Default 360, all around.
    #[field(range = 0.0..=360.0)]
    pub cone: f32,
    /// How many [levels](FogOfWar::set_level) above the ground its eyes are:
    /// a tower's or a flyer's look over higher ground. Default 0.
    pub above: u8,
}

impl Default for Sight {
    fn default() -> Self {
        Self {
            range: 10.0,
            cone: 360.0,
            above: 0,
        }
    }
}

impl Sight {
    /// Sees `range` world units far, all around.
    #[must_use]
    pub fn new(range: f32) -> Self {
        Self {
            range,
            ..Self::default()
        }
    }

    /// The same, only `degrees` wide around where it faces.
    #[must_use]
    pub fn cone(self, degrees: f32) -> Self {
        Self { cone: degrees, ..self }
    }

    /// The same with its eyes `levels` above the ground.
    #[must_use]
    pub fn above(self, levels: u8) -> Self {
        Self { above: levels, ..self }
    }
}

/// Whose eyes an entity's [`Sight`] is, 0 to 31 (larger numbers wrap). Without
/// one it is team 0's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize, Component)]
#[component(name = "FogTeam")]
pub struct Team(pub u8);

impl Team {
    /// Its bit among those of all teams.
    pub(crate) fn bit(self) -> u32 {
        1 << (usize::from(self.0) % TEAMS)
    }
}

/// Drawn only while the team on the screen sees it, with everything that
/// hangs off it: an enemy. It can't be clicked and isn't heard then either.
/// Its own team always sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize, Component)]
pub struct HiddenInFog;

/// Drawn as the team on the screen saw it last: a building. Whoever never saw
/// it doesn't see it, and whoever saw it sees it as it was, also when it is
/// long gone, until they look there again.
///
/// What is kept is its sprites and models, in entities of their own with a
/// [`Remembered`] component. Skinned models aren't kept.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize, Component)]
#[serde(default)]
pub struct RememberedInFog {
    /// How far it reaches around its middle, in world units: whoever sees any
    /// of it sees it. Default 0, the cell of its middle.
    pub radius: f32,
    /// Teams that see it.
    #[serde(skip_serializing_if = "none")]
    pub(crate) seen_by: u32,
}

fn none(teams: &u32) -> bool {
    *teams == 0
}

impl RememberedInFog {
    /// For something that reaches `radius` world units around its middle.
    #[must_use]
    pub fn new(radius: f32) -> Self {
        Self { radius, seen_by: 0 }
    }
}

/// A place in the fog: a [`Vec2`], or the x and z of a [`Vec3`].
pub trait FogPlace: Copy {
    #[doc(hidden)]
    fn flat(self) -> Vec2;
}

impl FogPlace for Vec2 {
    fn flat(self) -> Vec2 {
        self
    }
}

impl FogPlace for Vec3 {
    fn flat(self) -> Vec2 {
        Vec2::new(self.x, self.z)
    }
}

/// What each team sees of a map, and what it has seen: a resource. The game
/// works it out at the end of every tick from who has [`Sight`]; units that
/// stayed in their cell cost nothing.
///
/// ```
/// use ponko::fog::{FogOfWar, Team};
/// use ponko::prelude::*;
/// let mut fog = FogOfWar::new(uvec2(256, 256), 1.0);
/// fog.set_blocked(uvec2(10, 4), true);
/// assert!(!fog.visible(Team(1), vec2(3.5, 3.5)));
/// ```
///
/// It is the same for everybody in lockstep, goes back with a rollback, and is
/// saved with the world. How it looks is the [`FogPicture`]'s business.
#[derive(Clone)]
pub struct FogOfWar {
    size: UVec2,
    cell: Vec2,
    shape: TileShape,
    /// Where the map begins, in world units: the top left corner of cell
    /// (0, 0), or its least x and z. Default (0, 0).
    pub origin: Vec2,
    on_ground: bool,
    /// The first of the cells on straight axes ([`TileShape::straight`]).
    first: IVec2,
    cells: Cells,
    /// The blocks' highest cells, as [`Ground::tops`].
    tops: Vec<u8>,
    /// Who sees, and from where.
    viewers: HashMap<Entity, Viewer>,
    /// Counts the steps, to find those that are gone.
    round: u32,
    /// Cells that became a wall, or none, since the last step.
    changed: Vec<IVec2>,
    /// Everyone looks anew: nothing is known of who sees what.
    anew: bool,
    /// Room to work in.
    rows: Vec<Row>,
}

/// What is known of each cell, on straight axes.
#[derive(Clone)]
struct Cells {
    size: IVec2,
    levels: Vec<u8>,
    tall: Vec<u8>,
    /// Teams that see it, and that have seen it.
    now: Vec<u32>,
    seen: Vec<u32>,
    /// How many see it, for each team that has eyes.
    counts: Vec<Vec<u16>>,
    /// A new number for each tile whose `now` or `seen` changed.
    stamps: Vec<u64>,
}

#[derive(Clone)]
struct Viewer {
    from: IVec2,
    eye: Eye,
    team: usize,
    round: u32,
    mask: Mask,
}

/// A number no tile had before.
fn next_stamp() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// How many tiles of `side` cells there are each way.
fn tiles(size: IVec2, side: i32) -> IVec2 {
    (size + side - 1) / side
}

impl Cells {
    fn new(size: IVec2) -> Self {
        let count = (size.x * size.y) as usize;
        Self {
            size,
            levels: vec![0; count],
            tall: vec![0; count],
            now: vec![0; count],
            seen: vec![0; count],
            counts: vec![Vec::new(); TEAMS],
            stamps: vec![next_stamp(); tiles(size, TILE).element_product() as usize],
        }
    }

    fn index(&self, at: IVec2) -> Option<usize> {
        let inside = at.x >= 0 && at.y >= 0 && at.x < self.size.x && at.y < self.size.y;
        inside.then(|| (at.y * self.size.x + at.x) as usize)
    }

    /// The teams' bits of what is at `at`.
    fn of(&self, cells: &[u32], at: Option<IVec2>) -> u32 {
        at.and_then(|at| self.index(at)).map_or(0, |i| cells[i])
    }

    fn touch(&mut self, at: IVec2) {
        let tile = at / TILE;
        let across = tiles(self.size, TILE).x;
        self.stamps[(tile.y * across + tile.x) as usize] = next_stamp();
    }

    /// Adds what a viewer sees, or takes it away.
    fn count(&mut self, viewer: &Viewer, add: bool) {
        let bit = 1 << viewer.team;
        let mut counts = std::mem::take(&mut self.counts[viewer.team]);
        counts.resize(self.now.len(), 0);
        let mut touched = IVec2::splat(-1);
        for by in viewer.mask.cells() {
            let at = viewer.from + by;
            let Some(i) = self.index(at) else { continue };
            // Never more than the count's room, however many see a cell.
            counts[i] = if add {
                counts[i].saturating_add(1)
            } else {
                counts[i].saturating_sub(1)
            };
            let sees = counts[i] > 0;
            if sees == (self.now[i] & bit != 0) {
                continue;
            }
            self.now[i] ^= bit;
            self.seen[i] |= self.now[i] & bit;
            if touched != at / TILE {
                touched = at / TILE;
                self.touch(at);
            }
        }
        self.counts[viewer.team] = counts;
    }
}

impl PartialEq for FogOfWar {
    fn eq(&self, other: &Self) -> bool {
        let known = |fog: &Self| (fog.size, fog.cell, fog.shape, fog.origin, fog.on_ground);
        let (a, b) = (&self.cells, &other.cells);
        known(self) == known(other) && a.levels == b.levels && a.tall == b.tall && a.now == b.now && a.seen == b.seen
    }
}

impl std::fmt::Debug for FogOfWar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FogOfWar")
            .field("size", &self.size)
            .field("cell_size", &self.cell.x)
            .field("origin", &self.origin)
            .field("on_ground", &self.on_ground)
            .field("viewers", &self.viewers.len())
            .finish_non_exhaustive()
    }
}

/// # Making one
impl FogOfWar {
    /// Fog over a 2D map of `size` cells, each `cell_size` world units wide,
    /// with nothing in the way. Nobody has seen any of it.
    ///
    /// # Panics
    /// If a side is 0, there are more than 2^26 cells, or `cell_size` isn't
    /// positive.
    #[track_caller]
    #[must_use]
    pub fn new(size: UVec2, cell_size: f32) -> Self {
        Self::made(size, Vec2::splat(cell_size), TileShape::Square)
    }

    /// Fog over the ground of a 3D world: cells lie along x and z.
    ///
    /// ```
    /// use ponko::fog::{FogOfWar, Team};
    /// use ponko::prelude::*;
    /// // 200 by 200 metres around the middle of the world, hills in steps of 2 m.
    /// let mut fog = FogOfWar::on_ground(uvec2(200, 200), 1.0).with_origin(vec2(-100.0, -100.0));
    /// fog.levels_from(2.0, |at| (at.x * 0.1).sin() * 6.0);
    /// assert!(!fog.explored(Team(0), vec3(4.0, 1.0, -30.0)));
    /// ```
    ///
    /// # Panics
    /// Like [`new`](Self::new).
    #[track_caller]
    #[must_use]
    pub fn on_ground(size: UVec2, cell_size: f32) -> Self {
        Self {
            on_ground: true,
            ..Self::new(size, cell_size)
        }
    }

    /// Fog over a tile map whose top left is at `origin`: its cells are the
    /// map's, square, isometric or hexagonal, and those whose tile `blocks`
    /// are walls. In a map that isn't square, a cell is as wide as a tile for
    /// [`Sight::range`].
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, map: &ponko::tilemap::TileMap) {
    /// use ponko::fog::FogOfWar;
    /// let fog = FogOfWar::of_map(map, Vec2::ZERO, |tile| tile == Some(7));
    /// ctx.world.insert_resource(fog);
    /// # }
    /// ```
    ///
    /// # Panics
    /// Like [`new`](Self::new), for the size of the map and its tiles.
    #[track_caller]
    #[must_use]
    pub fn of_map(map: &TileMap, origin: Vec2, blocks: impl Fn(Option<u16>) -> bool) -> Self {
        let mut fog = Self::made(map.size, map.tile_size, map.shape).with_origin(origin);
        for (i, &tile) in map.tiles.iter().enumerate() {
            if blocks((tile != TileMap::EMPTY).then_some(tile)) {
                let i = i as u32;
                fog.set_blocked(UVec2::new(i % map.size.x, i / map.size.x), true);
            }
        }
        fog
    }

    #[track_caller]
    fn made(size: UVec2, cell: Vec2, shape: TileShape) -> Self {
        assert!(
            cell.is_finite() && cell.min_element() > 0.0,
            "FogOfWar: a cell must have a size, got {cell}"
        );
        assert!(
            size.min_element() > 0 && u64::from(size.x) * u64::from(size.y) <= 1 << 26,
            "FogOfWar: {} x {} cells (each side at least 1, at most 2^26 cells)",
            size.x,
            size.y
        );
        // The box around the map on straight axes.
        let last = size.as_ivec2() - 1;
        let (mut lo, mut hi) = (IVec2::MAX, IVec2::MIN);
        for x in [0, 1.min(last.x), (last.x - 1).max(0), last.x] {
            for y in [0, 1.min(last.y), (last.y - 1).max(0), last.y] {
                let at = shape.straight(IVec2::new(x, y));
                (lo, hi) = (lo.min(at), hi.max(at));
            }
        }
        let long = hi - lo + 1;
        assert!(
            i64::from(long.x) * i64::from(long.y) <= 1 << 28,
            "FogOfWar: {} x {} cells are too many for this shape",
            size.x,
            size.y
        );
        let mut fog = Self {
            size,
            cell,
            shape,
            origin: Vec2::ZERO,
            on_ground: false,
            first: lo,
            cells: Cells::new(long),
            tops: vec![0; tiles(long, BLOCK).element_product() as usize],
            viewers: HashMap::new(),
            round: 0,
            changed: Vec::new(),
            anew: false,
            rows: Vec::new(),
        };
        if long != size.as_ivec2() {
            // What isn't of the map is nowhere.
            for (i, at) in fog.each_straight().enumerate() {
                if !fog.is_on_map(shape.bent(at + lo)) {
                    (fog.cells.tall[i], fog.cells.levels[i]) = (u8::MAX, u8::MAX);
                }
            }
            fog.find_tops();
        }
        fog
    }

    /// The same, beginning at `origin` in the world: the top left corner of
    /// the map, or its least x and z.
    #[must_use]
    pub fn with_origin(self, origin: Vec2) -> Self {
        Self { origin, ..self }
    }

    fn each_straight(&self) -> impl Iterator<Item = IVec2> + use<> {
        let size = self.cells.size;
        (0..size.y).flat_map(move |y| (0..size.x).map(move |x| IVec2::new(x, y)))
    }

    fn is_on_map(&self, cell: IVec2) -> bool {
        cell.min_element() >= 0 && cell.x < self.size.x as i32 && cell.y < self.size.y as i32
    }

    fn find_tops(&mut self) {
        self.tops.fill(0);
        let across = tiles(self.cells.size, BLOCK).x;
        for (i, at) in self.each_straight().enumerate() {
            let block = at / BLOCK;
            let top = &mut self.tops[(block.y * across + block.x) as usize];
            *top = (*top).max(self.cells.tall[i]);
        }
    }

    /// Changes one cell, and notes it for whoever looks there.
    fn change(&mut self, cell: UVec2, to: impl FnOnce(&mut u8, &mut u8)) {
        if !self.is_on_map(cell.as_ivec2()) {
            return;
        }
        let at = self.shape.straight(cell.as_ivec2()) - self.first;
        let Some(i) = self.cells.index(at) else { return };
        let before = (self.cells.tall[i], self.cells.levels[i]);
        to(&mut self.cells.tall[i], &mut self.cells.levels[i]);
        if before == (self.cells.tall[i], self.cells.levels[i]) {
            return;
        }
        if self.changed.len() < 64 {
            self.changed.push(at);
        } else {
            self.anew = true;
        }
        // The highest of its block.
        let block = at / BLOCK;
        let (lo, hi) = (block * BLOCK, ((block + 1) * BLOCK).min(self.cells.size));
        let top = (lo.y..hi.y)
            .flat_map(|y| (lo.x..hi.x).map(move |x| (y, x)))
            .map(|(y, x)| self.cells.tall[(y * self.cells.size.x + x) as usize])
            .max();
        self.tops[(block.y * tiles(self.cells.size, BLOCK).x + block.x) as usize] = top.unwrap_or(0);
    }

    /// Makes a cell a wall nobody sees past, or not: a door. Those who look
    /// there look again in the next step. Cells outside the map are ignored.
    pub fn set_blocked(&mut self, cell: UVec2, blocked: bool) {
        self.change(cell, |tall, level| *tall = if blocked { u8::MAX } else { *level });
    }

    /// Whether a cell is a wall; so is what is outside the map.
    #[must_use]
    pub fn is_blocked(&self, cell: UVec2) -> bool {
        self.straight(cell).is_none_or(|i| self.cells.tall[i] == u8::MAX)
    }

    /// Sets how high the ground of a cell is, 0 (the default) to 254: it is
    /// seen from the same level or above, and hides what is behind it from
    /// below.
    pub fn set_level(&mut self, cell: UVec2, level: u8) {
        self.change(cell, |tall, own| {
            *own = level.min(u8::MAX - 1);
            if *tall != u8::MAX {
                *tall = *own;
            }
        });
    }

    /// The level of a cell's ground; 0 outside the map.
    #[must_use]
    pub fn level(&self, cell: UVec2) -> u8 {
        self.straight(cell).map_or(0, |i| self.cells.levels[i])
    }

    /// Makes walls of the cells whose middle `blocks`, in world units (x and z
    /// on the ground), and of no others.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::fog::FogOfWar;
    /// # let mut fog = FogOfWar::new(uvec2(8, 8), 16.0);
    /// # let nav = ponko::flow::NavGrid::new(8, 8, 16.0);
    /// // Where nobody can walk, nobody sees through.
    /// fog.block_where(|at| !nav.walkable(at));
    /// ```
    pub fn block_where(&mut self, blocks: impl Fn(Vec2) -> bool) {
        for i in 0..self.size.element_product() {
            let cell = UVec2::new(i % self.size.x, i / self.size.x);
            self.change_later(cell, |tall, level, at| {
                *tall = if blocks(at) { u8::MAX } else { *level };
            });
        }
        self.find_tops();
        self.anew = true;
    }

    /// Takes the ground's level everywhere from its `height` at the middle of
    /// each cell: a level for every `step` world units, from the lowest.
    /// Slopes gentler than that are in sight.
    ///
    /// # Panics
    /// If `step` isn't positive.
    #[track_caller]
    pub fn levels_from(&mut self, step: f32, height: impl Fn(Vec2) -> f32) {
        assert!(step > 0.0, "FogOfWar::levels_from: a step must be positive, got {step}");
        let count = self.size.element_product();
        let cell = |i: u32| UVec2::new(i % self.size.x, i / self.size.x);
        let heights: Vec<f32> = (0..count).map(|i| height(self.center_of(cell(i)))).collect();
        let lowest = heights.iter().copied().fold(f32::INFINITY, f32::min);
        for i in 0..count {
            let cell = UVec2::new(i % self.size.x, i / self.size.x);
            let level = ((heights[i as usize] - lowest) / step).clamp(0.0, 254.0) as u8;
            self.change_later(cell, |tall, own, _| {
                *own = level;
                if *tall != u8::MAX {
                    *tall = level;
                }
            });
        }
        self.find_tops();
        self.anew = true;
    }

    /// Changes a cell of the map; the caller does the rest.
    fn change_later(&mut self, cell: UVec2, to: impl FnOnce(&mut u8, &mut u8, Vec2)) {
        let at = self.center_of(cell);
        if let Some(i) = self.straight(cell) {
            to(&mut self.cells.tall[i], &mut self.cells.levels[i], at);
        }
    }
}

/// # Asking it
impl FogOfWar {
    /// Whether `team` sees this place now, as of the end of the last tick.
    /// Nobody sees anything outside the map.
    ///
    /// For the server of a replicated game this is the test for what to send
    /// to a player at all.
    #[must_use]
    pub fn visible(&self, team: Team, at: impl FogPlace) -> bool {
        self.now_at(at.flat()) & team.bit() != 0
    }

    /// Whether `team` sees this place or has seen it.
    #[must_use]
    pub fn explored(&self, team: Team, at: impl FogPlace) -> bool {
        self.cells.of(&self.cells.seen, self.straight_at(at.flat())) & team.bit() != 0
    }

    /// The cell a place is in, or `None` outside the map.
    #[must_use]
    pub fn cell_at(&self, at: impl FogPlace) -> Option<UVec2> {
        let cell = self.shape.cell_at(at.flat() - self.origin, self.cell);
        self.is_on_map(cell).then(|| cell.as_uvec2())
    }

    /// The middle of a cell in the world: x and y, or x and z on the ground.
    #[must_use]
    pub fn center_of(&self, cell: UVec2) -> Vec2 {
        self.origin + self.shape.center(cell.as_ivec2(), self.cell)
    }

    /// How many cells there are each way.
    #[must_use]
    pub fn size(&self) -> UVec2 {
        self.size
    }

    /// How wide a cell is, in world units.
    #[must_use]
    pub fn cell_size(&self) -> f32 {
        self.cell.x
    }

    /// The part of the map that `team` has explored, 0 to 1, without its
    /// walls: "map 73 %".
    #[must_use]
    pub fn explored_part(&self, team: Team) -> f32 {
        let floor = |(_, tall): &(&u32, &u8)| **tall != u8::MAX;
        let cells = || self.cells.seen.iter().zip(&self.cells.tall).filter(floor);
        let known = cells().filter(|(seen, _)| **seen & team.bit() != 0).count();
        known as f32 / cells().count().max(1) as f32
    }

    /// Shows `team` everything within `radius` world units of a place, for
    /// good and through walls: a map that fills in as one goes, a scroll with
    /// a map on it. It counts as explored, not as visible.
    pub fn reveal(&mut self, team: Team, at: impl FogPlace, radius: f32) {
        let (at, bit) = (at.flat(), team.bit());
        let far = self.cells_in(radius);
        let hex = self.is_hex();
        let Some(middle) = self.straight_anywhere(at) else {
            return;
        };
        let reach = sight::root(if hex { far * 4 / 3 } else { far });
        for y in -reach..=reach {
            for x in -reach..=reach {
                let by = IVec2::new(x, y);
                let far2 = x * x + y * y + if hex { x * y } else { 0 };
                let Some(i) = self.cells.index(middle + by).filter(|_| far2 <= far) else {
                    continue;
                };
                if self.cells.levels[i] != u8::MAX && self.cells.seen[i] & bit == 0 {
                    self.cells.seen[i] |= bit;
                    self.cells.touch(middle + by);
                }
            }
        }
    }

    /// Shows `team` the whole map, as explored.
    pub fn reveal_all(&mut self, team: Team) {
        for (seen, &level) in self.cells.seen.iter_mut().zip(&self.cells.levels) {
            *seen |= if level == u8::MAX { 0 } else { team.bit() };
        }
        self.cells.stamps.fill_with(next_stamp);
    }

    /// Makes `team` forget what it has seen and doesn't see now.
    pub fn forget(&mut self, team: Team) {
        for (seen, &now) in self.cells.seen.iter_mut().zip(&self.cells.now) {
            *seen &= !team.bit() | now;
        }
        self.cells.stamps.fill_with(next_stamp);
    }

    /// The teams that see a place.
    fn now_at(&self, at: Vec2) -> u32 {
        self.cells.of(&self.cells.now, self.straight_at(at))
    }

    /// The teams that see any of what is within `radius` of a place.
    fn now_around(&self, at: Vec2, radius: f32) -> u32 {
        if radius <= 0.0 {
            return self.now_at(at);
        }
        let mut teams = self.now_at(at);
        let steps = (radius / self.cell.min_element()).ceil().min(64.0) as i32;
        for y in -steps..=steps {
            for x in -steps..=steps {
                let by = Vec2::new(x as f32, y as f32) / steps as f32 * radius;
                if by.length_squared() <= radius * radius {
                    teams |= self.now_at(at + by);
                }
            }
        }
        teams
    }

    /// The square of how many cells `range` world units are, with half a cell
    /// to spare.
    fn cells_in(&self, range: f32) -> i32 {
        let cells = (range.max(0.0) / self.cell.x + 0.5).min(FURTHEST as f32);
        (cells * cells) as i32
    }

    fn is_hex(&self) -> bool {
        matches!(self.shape, TileShape::Hexagon { .. })
    }

    /// Where a cell of the map is among the cells on straight axes.
    fn straight(&self, cell: UVec2) -> Option<usize> {
        if !self.is_on_map(cell.as_ivec2()) {
            return None;
        }
        self.cells.index(self.shape.straight(cell.as_ivec2()) - self.first)
    }

    /// The cell of a place on straight axes, if it is on the map.
    fn straight_at(&self, at: Vec2) -> Option<IVec2> {
        let cell = self.cell_at(at)?;
        Some(self.shape.straight(cell.as_ivec2()) - self.first)
    }

    /// The same for places beside the map too; `None` for no place at all.
    fn straight_anywhere(&self, at: Vec2) -> Option<IVec2> {
        let from = at - self.origin;
        let near = from.is_finite() && (from / self.cell).abs().max_element() < 1e6;
        near.then(|| self.shape.straight(self.shape.cell_at(from, self.cell)) - self.first)
    }

    /// Where cells on straight axes lie: the place of the middle of the first,
    /// and the way to the next on each axis.
    fn axes(&self) -> [Vec2; 3] {
        let at = |x, y| {
            self.shape
                .center(self.shape.bent(self.first + IVec2::new(x, y)), self.cell)
        };
        let zero = at(0, 0);
        [self.origin + zero, at(1, 0) - zero, at(0, 1) - zero]
    }

    /// A direction in the world as one among the cells.
    fn direction(&self, facing: Vec2) -> IVec2 {
        let [_, x, y] = self.axes();
        let all = x.perp_dot(y);
        let by = Vec2::new(facing.perp_dot(y), x.perp_dot(facing)) / all;
        // Turning by less than a degree changes nothing.
        let long = by.abs().max_element();
        if long > 0.0 && long.is_finite() {
            (by / long * 64.0).round().as_ivec2()
        } else {
            IVec2::X
        }
    }

    /// Moves the map with the world's origin.
    #[cfg(feature = "3d")]
    pub(crate) fn shift_origin(&mut self, delta: Vec3) {
        if self.on_ground {
            self.origin -= delta.flat();
        }
    }
}

/// # The step
impl FogOfWar {
    /// Works out who sees what now.
    fn step(&mut self, world: &mut World) {
        self.round = self.round.wrapping_add(1);
        if std::mem::take(&mut self.anew) {
            // Every tile whose teams were known changes, or stays as it was.
            self.viewers.clear();
            self.cells.counts.iter_mut().for_each(|counts| counts.fill(0));
            self.cells.now.fill(0);
            self.cells.stamps.fill_with(next_stamp);
        }
        let mut here = 0;
        if self.on_ground {
            #[cfg(feature = "3d")]
            world
                .query::<(Entity, &crate::d3::Transform, &Sight, Option<&Team>)>()
                .for_each(|(e, t, sight, team)| {
                    let facing = || (t.rotation * Vec3::NEG_Z).flat();
                    here += usize::from(self.look(e, t.position.flat(), facing, sight, team));
                });
        } else {
            world
                .query::<(Entity, &Transform2D, &Sight, Option<&Team>)>()
                .for_each(|(e, t, sight, team)| {
                    let facing = || Vec2::from(sight::cos_sin(t.rotation));
                    here += usize::from(self.look(e, t.position, facing, sight, team));
                });
        }
        if here < self.viewers.len() {
            let (round, cells) = (self.round, &mut self.cells);
            self.viewers.retain(|_, viewer| {
                let stays = viewer.round == round;
                if !stays {
                    cells.count(viewer, false);
                }
                stays
            });
        }
        self.changed.clear();
        self.remember(world);
    }

    /// One unit's eyes; whether they are on the map.
    fn look(&mut self, e: Entity, at: Vec2, facing: impl FnOnce() -> Vec2, sight: &Sight, team: Option<&Team>) -> bool {
        let Some(from) = self.straight_at(at) else {
            return false;
        };
        let ground = self.cells.index(from).map_or(0, |i| self.cells.levels[i]);
        let eye = Eye {
            far2: self.cells_in(sight.range),
            level: ground.saturating_add(sight.above).min(u8::MAX - 1),
            cone: (sight.cone < 360.0).then(|| {
                let half = sight.cone.max(0.0).to_radians() / 2.0;
                let (cos, _) = sight::cos_sin(half);
                (self.direction(facing()), (cos * 1024.0).round() as i32)
            }),
        };
        let team = usize::from(team.copied().unwrap_or_default().0) % TEAMS;
        let mut viewer = match self.viewers.get_mut(&e) {
            Some(viewer) => {
                viewer.round = self.round;
                let reach = viewer.mask.reach;
                let same = viewer.from == from && viewer.eye == eye && viewer.team == team;
                if same
                    && self
                        .changed
                        .iter()
                        .all(|&cell| (cell - from).abs().max_element() > reach)
                {
                    return true;
                }
                self.cells.count(viewer, false);
                Viewer {
                    from,
                    eye,
                    team,
                    round: self.round,
                    mask: std::mem::take(&mut viewer.mask),
                }
            }
            None => Viewer {
                from,
                eye,
                team,
                round: self.round,
                mask: Mask::default(),
            },
        };
        let ground = Ground {
            size: self.cells.size,
            tall: &self.cells.tall,
            levels: &self.cells.levels,
            tops: &self.tops,
            hex: matches!(self.shape, TileShape::Hexagon { .. }),
        };
        ground.look(from, eye, &mut viewer.mask, &mut self.rows);
        self.cells.count(&viewer, true);
        self.viewers.insert(e, viewer);
        true
    }
}

/// Works out who sees what, for the world's [`FogOfWar`]. The game runs it
/// last in [`Phase::SimLast`](crate::game::Phase::SimLast), when everybody is
/// where the tick took them. Without the resource it does nothing.
pub fn step_fog(ctx: &mut Ctx) {
    if ctx.world.get_resource::<FogOfWar>().is_some() {
        ctx.world.resource_scope::<FogOfWar, _>(|world, fog| fog.step(world));
    }
}
