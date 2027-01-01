//! Flow fields: one shortest-path computation that every agent shares. A
//! [`FlowField`] holds, for every cell of a [`NavGrid`], the way to the
//! nearest goal.

use glam::{IVec2, UVec2, Vec2};
use ponko_ecs::Entity;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use ponko_base::rect::Rect;
use ponko_base::tile_shape::TileShape;

/// A map of tiles, for [`NavGrid::of_map`]: the engine's `TileMap`.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` is no map of tiles",
    note = "`NavGrid::of_map` takes a `TileMap`"
)]
pub trait TileLayer {
    /// What a grid needs of it.
    fn tiles(&self) -> Tiles<'_>;
}

/// The tiles of a [`TileLayer`].
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct Tiles<'a> {
    /// Columns and rows.
    pub size: UVec2,
    /// How large a cell is.
    pub tile_size: Vec2,
    /// How the cells lie.
    pub shape: TileShape,
    /// The tile of each cell, row by row.
    pub tiles: &'a [u16],
    /// The tile that is none.
    pub empty: u16,
}

/// A level with solid things in it, for [`NavGrid::bake_level`]: the engine's
/// `Ctx`.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` has no 2D colliders to bake",
    note = "`NavGrid::bake_level` takes the `Ctx` and needs ponko's feature `physics`"
)]
pub trait Walls2D {
    /// The cells of `grid`, by their middles, where a circle of `radius`
    /// touches something solid that stands still.
    fn walls(&mut self, grid: &NavGrid, radius: f32) -> Vec<UVec2>;
}

/// A grid of walking costs: how hard each cell is to enter.
///
/// `1` is normal ground, higher is slower (mud, forest: up to 255), and
/// [`NavGrid::WALL`] can't be entered. Cell `(0, 0)`'s top-left corner is at
/// `origin` in world units.
///
/// ```
/// use ponko::prelude::*;
/// let mut nav = ponko::flow::NavGrid::new(64, 64, 16.0); // 64 × 64 cells of 16 units
/// nav.set_cost(10, 3, ponko::flow::NavGrid::WALL);
/// nav.set_cost(11, 3, 4); // mud: 4 times slower
/// assert_eq!(nav.cost(10, 3), Some(ponko::flow::NavGrid::WALL));
/// assert_eq!(nav.cell_at(vec2(170.0, 50.0)), Some(uvec2(10, 3)));
/// ```
///
/// As a resource of the world it is what the [`d2::NavAgent`](crate::nav2d::NavAgent2D)s
/// walk on.
#[derive(Debug, Clone)]
pub struct NavGrid {
    size: UVec2,
    cell: Vec2,
    shape: TileShape,
    /// World position of cell (0, 0)'s top-left corner. Default (0, 0).
    pub origin: Vec2,
    costs: Vec<u8>,
    /// Another number after every change of the costs, for whoever keeps
    /// something that was worked out from them.
    stamp: u64,
    /// The world's links as of the last step, both ways of those that go
    /// both ways.
    links: Vec<GridLink>,
}

/// One way of a [`NavLink2D`](crate::nav2d::NavLink2D) over a grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GridLink {
    pub link: Entity,
    pub from: Vec2,
    pub to: Vec2,
    /// How long a way it counts as, in world units.
    pub length: f32,
    pub seconds: Option<f32>,
    pub by_game: bool,
}

impl PartialEq for NavGrid {
    fn eq(&self, other: &Self) -> bool {
        self.size == other.size
            && self.cell == other.cell
            && self.shape == other.shape
            && self.origin == other.origin
            && self.costs == other.costs
    }
}

/// A number no grid had before. Never 0.
fn next_stamp() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl NavGrid {
    /// A cell that can't be entered.
    pub const WALL: u8 = 0;

    /// `width` × `height` cells of normal ground (cost 1), each `cell_size`
    /// world units wide.
    ///
    /// # Panics
    /// If a side is 0, the grid has more than 2^28 cells, or `cell_size`
    /// isn't positive.
    #[track_caller]
    #[must_use]
    pub fn new(width: u32, height: u32, cell_size: f32) -> Self {
        assert!(
            width > 0 && height > 0 && (width as u64) * (height as u64) <= 1 << 28,
            "NavGrid::new: {width} x {height} cells (each side at least 1, at most 2^28 cells)"
        );
        assert!(
            cell_size > 0.0 && cell_size.is_finite(),
            "NavGrid::new: cell_size must be positive, got {cell_size}"
        );
        Self {
            size: UVec2::new(width, height),
            cell: Vec2::splat(cell_size),
            shape: TileShape::Square,
            origin: Vec2::ZERO,
            costs: vec![1; width as usize * height as usize],
            stamp: next_stamp(),
            links: Vec::new(),
        }
    }

    /// The cells of a tile map whose top-left is at `origin`, square,
    /// isometric or hexagonal, each as hard to enter as `cost` says for its
    /// tile. Units step over the 6 sides of a hexagon, and else over sides and
    /// around corners.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(map: &ponko::tilemap::TileMap, unit: Vec2, mouse: Vec2) {
    /// use ponko::flow::{FlowField, NavGrid};
    /// // Water can't be walked on, and forest is slow.
    /// let nav = NavGrid::of_map(map, Vec2::ZERO, |tile| match tile {
    ///     None | Some(3) => NavGrid::WALL,
    ///     Some(2) => 2,
    ///     Some(_) => 1,
    /// });
    /// let mut ways = FlowField::new();
    /// ways.compute_exact(&nav, &[unit]);
    /// let near = ways.steps_at(mouse).is_some_and(|steps| steps <= 4.0);
    /// # }
    /// ```
    ///
    /// # Panics
    /// If the map has no cells, cells without a size, or more than 2^28 of
    /// them (on the straight axes of [`TileShape::straight`]).
    #[track_caller]
    #[must_use]
    pub fn of_map(map: &impl TileLayer, origin: Vec2, cost: impl Fn(Option<u16>) -> u8) -> Self {
        let map = map.tiles();
        assert!(
            map.tile_size.is_finite() && map.tile_size.min_element() > 0.0,
            "NavGrid::of_map: cells must have a size, got {}",
            map.tile_size
        );
        let mut nav = Self::new(map.size.x, map.size.y, map.tile_size.x);
        (nav.cell, nav.shape, nav.origin) = (map.tile_size, map.shape, origin);
        let (_, straight) = nav.straight_box();
        assert!(
            straight.element_product() <= 1 << 28,
            "NavGrid::of_map: {} x {} cells are too many for this shape",
            map.size.x,
            map.size.y
        );
        for (to, &tile) in nav.costs.iter_mut().zip(map.tiles) {
            *to = cost((tile != map.empty).then_some(tile));
        }
        nav
    }

    /// The grid of the level that is in the world: its cells cover `area`,
    /// and one is a [`WALL`](Self::WALL) where somebody `radius` wide each
    /// way would touch something solid that stands still (a
    /// `d2::Collider` with a
    /// `RigidBody::fixed`, the walls of a tile
    /// map among them). Sensors, one-way platforms and moving bodies are left
    /// out. The 2D form of
    /// `NavMesh::bake_level`: call it after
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
    pub fn bake_level(level: &mut impl Walls2D, area: Rect, cell_size: f32, radius: f32) -> Self {
        let cells = (area.size() / cell_size).ceil().max(Vec2::ZERO);
        let mut grid = Self::new(cells.x as u32, cells.y as u32, cell_size);
        grid.origin = area.min;
        for cell in level.walls(&grid, radius) {
            grid.set_cost(cell.x, cell.y, Self::WALL);
        }
        grid
    }

    /// The first cell on straight axes ([`TileShape::straight`]), and how many
    /// there are each way.
    fn straight_box(&self) -> (IVec2, glam::U64Vec2) {
        let last = self.size.as_ivec2() - 1;
        let (mut lo, mut hi) = (IVec2::MAX, IVec2::MIN);
        for x in [0, 1.min(last.x), (last.x - 1).max(0), last.x] {
            for y in [0, 1.min(last.y), (last.y - 1).max(0), last.y] {
                let at = self.shape.straight(IVec2::new(x, y));
                (lo, hi) = (lo.min(at), hi.max(at));
            }
        }
        (lo, (hi.as_i64vec2() - lo.as_i64vec2() + 1).as_u64vec2())
    }

    /// Stands in for a grid that is out of the world for a moment.
    pub(crate) fn nothing() -> Self {
        Self {
            size: UVec2::ZERO,
            cell: Vec2::ONE,
            shape: TileShape::Square,
            origin: Vec2::ZERO,
            costs: Vec::new(),
            stamp: 0,
            links: Vec::new(),
        }
    }

    pub(crate) fn stamp(&self) -> u64 {
        self.stamp
    }

    pub(crate) fn has_links(&self) -> bool {
        !self.links.is_empty()
    }

    /// Fields computed from now on lead over `links`.
    pub(crate) fn set_links(&mut self, links: &[GridLink]) {
        if self.links != links {
            self.links.clear();
            self.links.extend_from_slice(links);
            self.stamp = next_stamp();
        }
    }

    /// Where someone stands who is at the end `at` of a link: there, or in
    /// the open cell next to it if that is on a wall, as a door in a house's
    /// front is.
    fn end_of_link(&self, at: Vec2) -> Option<(UVec2, Vec2)> {
        const FAR: i32 = 2;
        if let Some(cell) = self.cell_at(at).filter(|_| self.walkable(at)) {
            return Some((cell, at));
        }
        let middle = self.cell_around(at);
        let mut best: Option<(f32, UVec2, Vec2)> = None;
        for y in -FAR..=FAR {
            for x in -FAR..=FAR {
                let center = self.middle_of(middle + IVec2::new(x, y));
                let far = center.distance_squared(at);
                if let Some(cell) = self.cell_at(center).filter(|_| self.walkable(center))
                    && best.is_none_or(|(least, ..)| far < least)
                {
                    best = Some((far, cell, center));
                }
            }
        }
        best.map(|(_, cell, center)| (cell, center))
    }

    /// Width and height in cells.
    #[must_use]
    pub fn size(&self) -> UVec2 {
        self.size
    }

    /// Side of one cell in world units; the width of its box, if it isn't
    /// square.
    #[must_use]
    pub fn cell_size(&self) -> f32 {
        self.cell.x
    }

    /// Sets the cost of entering cell (x, y); cells outside the grid are ignored.
    pub fn set_cost(&mut self, x: u32, y: u32, cost: u8) {
        if x < self.size.x && y < self.size.y {
            self.costs[(y * self.size.x + x) as usize] = cost;
            self.stamp = next_stamp();
        }
    }

    /// The cost of cell (x, y), or `None` outside the grid.
    #[must_use]
    pub fn cost(&self, x: u32, y: u32) -> Option<u8> {
        (x < self.size.x && y < self.size.y).then(|| self.costs[(y * self.size.x + x) as usize])
    }

    /// Every cell's cost, row by row, for filling a map at once.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let mut nav = ponko::flow::NavGrid::new(4, 4, 1.0);
    /// nav.costs_mut()[..4].fill(ponko::flow::NavGrid::WALL); // top row
    /// assert_eq!(nav.cost(2, 0), Some(ponko::flow::NavGrid::WALL));
    /// ```
    pub fn costs_mut(&mut self) -> &mut [u8] {
        self.stamp = next_stamp();
        &mut self.costs
    }

    /// Whether a world point is inside the grid on a cell that isn't a wall.
    #[must_use]
    pub fn walkable(&self, world: Vec2) -> bool {
        self.cell_at(world)
            .is_some_and(|c| self.costs[self.index(c)] != Self::WALL)
    }

    /// Where a unit at `from` that wants to be at `to` gets: there, or along
    /// the wall that is in the way. One that stands on a wall (it was pushed
    /// there) goes where it wants, so it gets out again.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let mut nav = ponko::flow::NavGrid::new(2, 2, 1.0);
    /// nav.set_cost(1, 0, ponko::flow::NavGrid::WALL);
    /// assert_eq!(nav.slide(vec2(0.9, 0.2), vec2(1.1, 0.4)), vec2(0.9, 0.4));
    /// ```
    #[must_use]
    pub fn slide(&self, from: Vec2, to: Vec2) -> Vec2 {
        if !self.walkable(from) {
            return to;
        }
        [to, Vec2::new(to.x, from.y), Vec2::new(from.x, to.y)]
            .into_iter()
            .find(|&p| self.walkable(p))
            .unwrap_or(from)
    }

    /// The cell under a world point, or `None` outside the grid.
    #[must_use]
    pub fn cell_at(&self, world: Vec2) -> Option<UVec2> {
        cell_in(self.shape, self.size, self.cell, world - self.origin)
    }

    /// The world position of a cell's center.
    #[must_use]
    pub fn center_of(&self, cell: UVec2) -> Vec2 {
        self.origin + self.shape.center(cell.as_ivec2(), self.cell)
    }

    /// The cell a point would be in if the grid had no end.
    pub(crate) fn cell_around(&self, world: Vec2) -> IVec2 {
        self.shape.cell_at(world - self.origin, self.cell)
    }

    /// The world position of the center of such a cell.
    pub(crate) fn middle_of(&self, cell: IVec2) -> Vec2 {
        self.origin + self.shape.center(cell, self.cell)
    }

    /// Whether the straight way between two points leads over no wall, and no
    /// ground that is slower than where it starts.
    pub(crate) fn sees(&self, from: Vec2, to: Vec2) -> bool {
        let (Some(start), Some(end)) = (self.cell_at(from), self.cell_at(to)) else {
            return false;
        };
        let slowest = self.costs[self.index(start)];
        if slowest == Self::WALL {
            return false;
        }
        let way = to - from;
        if !self.shape.is_square() {
            let steps = (way.length() / (self.cell.min_element() * 0.25)).ceil().max(1.0) as u32;
            return (0..=steps).all(|i| {
                let cell = self.cell_at(from + way * (i as f32 / steps as f32));
                cell.is_some_and(|cell| (1..=slowest).contains(&self.costs[self.index(cell)]))
            });
        }
        let (mut cell, end) = (start.as_ivec2(), end.as_ivec2());
        let step = IVec2::new(if way.x > 0.0 { 1 } else { -1 }, if way.y > 0.0 { 1 } else { -1 });
        // How much of the way it is to the next cell, and from one to another.
        let within = (from - self.origin) / self.cell - cell.as_vec2();
        let first = |within: f32, way: f32, size: f32| {
            let edge = if way > 0.0 { 1.0 - within } else { within };
            if way == 0.0 {
                f32::INFINITY
            } else {
                edge * size / way.abs()
            }
        };
        let mut next = Vec2::new(first(within.x, way.x, self.cell.x), first(within.y, way.y, self.cell.y));
        let each = self.cell / way.abs();
        // Never more steps than cells between them, whatever the rounding.
        let most = (end - cell).abs().element_sum();
        for _ in 0..=most {
            let cost = self.costs[self.index(cell.as_uvec2())];
            if cost == Self::WALL || cost > slowest {
                return false;
            }
            if cell == end {
                return true;
            }
            let across = cell.y == end.y || (cell.x != end.x && next.x < next.y);
            if across {
                cell.x += step.x;
                next.x += each.x;
            } else {
                cell.y += step.y;
                next.y += each.y;
            }
            if cell.cmplt(IVec2::ZERO).any() || cell.cmpge(self.size.as_ivec2()).any() {
                return false;
            }
        }
        false
    }

    fn index(&self, cell: UVec2) -> usize {
        (cell.y * self.size.x + cell.x) as usize
    }
}

/// The cell of a map of `size` cells that `point` is in, from its top-left.
#[inline]
fn cell_in(shape: TileShape, size: UVec2, cell: Vec2, point: Vec2) -> Option<UVec2> {
    if shape.is_square() {
        let c = (point / cell).floor();
        return (c.x >= 0.0 && c.y >= 0.0 && c.x < size.x as f32 && c.y < size.y as f32)
            .then(|| UVec2::new(c.x as u32, c.y as u32));
    }
    let c = shape.cell_at(point, cell);
    (c.min_element() >= 0 && c.as_uvec2().cmplt(size).all()).then(|| c.as_uvec2())
}

/// Neighbor offsets and unit directions, clockwise from east. Odd ones are diagonal.
const STEPS: [(i32, i32); 8] = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];
const S: f32 = std::f32::consts::FRAC_1_SQRT_2;
const DIRS: [Vec2; 10] = [
    Vec2::new(1.0, 0.0),
    Vec2::new(S, S),
    Vec2::new(0.0, 1.0),
    Vec2::new(-S, S),
    Vec2::new(-1.0, 0.0),
    Vec2::new(-S, -S),
    Vec2::new(0.0, -1.0),
    Vec2::new(S, -S),
    Vec2::ZERO,
    Vec2::ZERO,
];
/// Direction index meaning "stay": at a goal, unreachable, or a wall.
const NONE: u8 = 8;
/// The way leads over a link that starts in this cell.
const OVER_LINK: u8 = 9;
/// The steps over a side: straight ones, or on the straight axes of
/// hexagons all but 1 and 5.
const OVER_SIDES: [&[usize]; 2] = [&[0, 2, 4, 6], &[0, 2, 3, 4, 6, 7]];
/// Distance units per cell: straight steps cost 10, diagonal 14 (≈ 10·√2).
const STRAIGHT: u32 = 10;
const DIAGONAL: u32 = 14;
const UNREACHED: u32 = u32::MAX;

/// The way to the nearest goal from every cell of a [`NavGrid`].
///
/// Compute it when goals or the map change, then ask it from anywhere,
/// including `par_for_each`. Agents move diagonally around corners but never
/// cut through them.
///
/// ```
/// use ponko::prelude::*;
/// let mut nav = ponko::flow::NavGrid::new(32, 32, 10.0);
/// for y in 0..30 { nav.set_cost(16, y, ponko::flow::NavGrid::WALL); } // a wall with a gap at the bottom
///
/// let mut flow = ponko::flow::FlowField::new();
/// flow.compute(&nav, &[vec2(300.0, 15.0)]); // goal on the right
///
/// let dir = flow.direction_at(vec2(100.0, 15.0)); // left of the wall
/// assert!(dir.y > 0.0, "heads down toward the gap first");
/// assert!(flow.distance_at(vec2(100.0, 15.0)).unwrap() > 200.0);
/// ```
#[derive(Debug, Clone, Default)]
pub struct FlowField {
    /// Size of the arrays below, without their border: the map's, or its
    /// cells' on the straight axes of its shape.
    size: UVec2,
    /// The map's.
    cells: UVec2,
    cell: Vec2,
    shape: TileShape,
    /// The first cell on the straight axes.
    first: IVec2,
    /// What the directions are on the screen.
    directions: [Vec2; 10],
    origin: Vec2,
    /// Row length of the padded arrays: `size.x + 2` (a wall border all
    /// around, so neighbor lookups need no bounds checks).
    stride: usize,
    /// Padded copy of the grid's costs.
    costs: Vec<u8>,
    /// Distance to the nearest goal in tenths of a cell; `UNREACHED` if none. Padded.
    dist: Vec<u32>,
    /// Index into `DIRS` per cell. Padded.
    dir: Vec<u8>,
    /// Dial's bucket queue, kept between computes.
    buckets: Vec<Vec<u32>>,
    /// Whether the way leads only to the nearest place to a goal. Padded;
    /// empty when every way leads to a goal.
    near: Vec<bool>,
    /// How far a wall cell is from the nearest open one, in tenths of a
    /// cell. Padded; empty when walls don't lead out.
    out: Vec<u32>,
    /// The region each open cell is in, 0 for walls. Padded; empty until
    /// needed.
    region: Vec<u32>,
    regions: usize,
    /// The grid's links.
    ways: Vec<Way>,
    /// Where one of them ends. Padded; empty without links.
    exits: Vec<bool>,
}

/// A link of the grid in a field's padded arrays.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Way {
    from: usize,
    to: usize,
    /// In tenths of a cell.
    cost: u32,
    /// The link, its ends where one can stand.
    pub link: GridLink,
}

/// How a unit stands to its goal, from [`FlowField::status_at`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FlowStatus {
    /// No way leads on from here: outside the grid, or the field has no goal
    /// (or, with [`compute_exact`](FlowField::compute_exact), none that can
    /// be reached).
    NoWay,
    /// On its way, or on a wall it is led out of.
    Moving,
    /// In a goal's cell.
    Arrived,
    /// In the cell nearest to a goal: that one is on a wall, outside the
    /// grid or behind walls.
    AsNearAsPossible,
}

/// Neighbor offsets in a padded array with rows of `stride`, and for the
/// diagonal ones the two cells beside them.
fn steps(stride: usize) -> ([isize; 8], [(isize, isize); 8]) {
    let s = stride as isize;
    (
        STEPS.map(|(dx, dy)| dy as isize * s + dx as isize),
        STEPS.map(|(dx, dy)| (dx as isize, dy as isize * s)),
    )
}

/// [`DIRS`] on the screen, for cells of `size`: steps are along the straight
/// axes of `shape`.
fn directions(shape: TileShape, size: Vec2) -> [Vec2; 10] {
    if shape.is_square() && size.x == size.y {
        return DIRS;
    }
    let from = shape.center(shape.bent(IVec2::ZERO), size);
    let mut all = [Vec2::ZERO; 10];
    for (to, (x, y)) in all.iter_mut().zip(STEPS) {
        *to = (shape.center(shape.bent(IVec2::new(x, y)), size) - from).normalize_or_zero();
    }
    all
}

impl FlowField {
    /// An empty field: every direction is zero until [`compute`](Self::compute).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Recomputes the field for `goals` (world points). Reuses its memory, so
    /// recomputing every few ticks allocates nothing once the sizes settle.
    ///
    /// Every cell gets a way, so nobody stops for good: a goal on a wall or
    /// outside the grid means the nearest open cell to it, and where walls
    /// close the way to every goal, the nearest cell to one on this side of
    /// them. [`status_at`](Self::status_at) tells such a place from the goal
    /// itself. A wall cell leads out to the nearest open one, for whoever was
    /// pushed onto it. [`compute_exact`](Self::compute_exact) does none of
    /// that.
    ///
    /// Costs O(cells); see the guide's pathfinding chapter for timings.
    ///
    /// ```
    /// use ponko::flow::{FlowField, FlowStatus, NavGrid};
    /// use ponko::prelude::*;
    /// let mut nav = NavGrid::new(10, 1, 1.0);
    /// nav.set_cost(9, 0, NavGrid::WALL);
    /// let mut flow = FlowField::new();
    /// flow.compute(&nav, &[vec2(9.2, 0.5)]); // the player leans on the wall
    /// assert_eq!(flow.direction_at(vec2(2.5, 0.5)), Vec2::X);
    /// assert_eq!(flow.status_at(vec2(8.5, 0.5)), FlowStatus::AsNearAsPossible);
    /// ```
    pub fn compute(&mut self, nav: &NavGrid, goals: &[Vec2]) {
        self.begin(nav);
        let mut elsewhere = false;
        for &g in goals {
            elsewhere |= !self.seed_goal(nav, g);
        }
        self.flood(false);
        self.lead_out();
        if goals.iter().any(|g| g.is_finite()) && (elsewhere || self.has_unreached()) {
            self.seed_nearest(nav, goals);
            self.flood(true);
        }
        self.point();
    }

    /// [`compute`](Self::compute) for the goals as they are: ones on walls or
    /// outside the grid are skipped, and a cell from which none can be
    /// reached, or that is a wall, has no direction and no distance. For
    /// asking whether there is a way at all.
    ///
    /// ```
    /// use ponko::flow::{FlowField, NavGrid};
    /// use ponko::prelude::*;
    /// let mut nav = NavGrid::new(10, 1, 1.0);
    /// nav.set_cost(5, 0, NavGrid::WALL);
    /// let mut flow = FlowField::new();
    /// flow.compute_exact(&nav, &[vec2(9.5, 0.5)]);
    /// assert_eq!(flow.distance_at(vec2(0.5, 0.5)), None, "the wall cuts it off");
    /// ```
    pub fn compute_exact(&mut self, nav: &NavGrid, goals: &[Vec2]) {
        self.begin(nav);
        self.out.clear();
        for &g in goals {
            self.seed_goal(nav, g);
        }
        self.flood(false);
        self.point();
    }

    /// Takes over the grid, with nothing reached yet.
    fn begin(&mut self, nav: &NavGrid) {
        let (first, size) = nav.straight_box();
        let size = size.as_uvec2();
        let (w, h) = (size.x as usize, size.y as usize);
        let stride = w + 2;
        let n = stride * (h + 2);
        let mut same = (self.size, self.cells, self.shape) == (size, nav.size, nav.shape) && self.costs.len() == n;
        (self.size, self.cells, self.shape, self.first) = (size, nav.size, nav.shape, first);
        self.cell = nav.cell;
        self.origin = nav.origin;
        self.stride = stride;
        self.directions = directions(nav.shape, nav.cell);
        self.costs.resize(n, NavGrid::WALL);
        if !same {
            self.costs.fill(NavGrid::WALL);
        }
        if first == IVec2::ZERO && size == nav.size {
            for (row, src) in self.costs[stride..].chunks_mut(stride).zip(nav.costs.chunks(w)) {
                if same && row[1..=w] != *src {
                    same = false;
                }
                row[1..=w].copy_from_slice(src);
            }
        } else {
            for (i, &cost) in nav.costs.iter().enumerate() {
                let i = i as u32;
                let at = self.padded(UVec2::new(i % nav.size.x, i / nav.size.x));
                same &= self.costs[at] == cost;
                self.costs[at] = cost;
            }
        }
        if !same {
            // Both are of the walls only, so they last while those do.
            self.out.clear();
            self.region.clear();
        }
        self.dist.clear();
        self.dist.resize(n, UNREACHED);
        self.dir.clear();
        self.dir.resize(n, NONE);
        self.near.clear();
        // A power of two above the largest step (14 · 255, or a longer link),
        // so slots are a mask.
        self.find_ways(nav);
        let longest = self.ways.iter().map(|w| w.cost).max().unwrap_or(0);
        let ring = (longest.max(DIAGONAL * 255) + 1).next_power_of_two() as usize;
        if self.buckets.len() < ring {
            self.buckets = (0..ring).map(|_| Vec::new()).collect();
        }
    }

    /// Takes over the grid's links.
    fn find_ways(&mut self, nav: &NavGrid) {
        /// In tenths of a cell: a link counts as no longer than this.
        const LONGEST: f32 = 60_000.0;
        self.ways.clear();
        self.exits.clear();
        for link in &nav.links {
            let ends = nav.end_of_link(link.from).zip(nav.end_of_link(link.to));
            let Some(((start, from), (end, to))) = ends.filter(|(a, b)| a.0 != b.0) else {
                continue;
            };
            let cost = link.length / self.cell.x * STRAIGHT as f32;
            let way = Way {
                from: self.padded(start),
                to: self.padded(end),
                cost: cost.clamp(STRAIGHT as f32, LONGEST) as u32,
                link: GridLink { from, to, ..*link },
            };
            self.exits.resize(self.costs.len(), false);
            self.exits[way.to] = true;
            self.ways.push(way);
        }
    }

    /// The link that the way from cell `i` leads over.
    fn way_from(&self, i: usize) -> Option<&Way> {
        if self.dir[i] != OVER_LINK {
            return None;
        }
        let ways = self.ways.iter().filter(|w| w.from == i);
        ways.min_by_key(|w| self.dist[w.to].saturating_add(w.cost))
    }

    /// Starts the search at cell `i`.
    fn seed(&mut self, i: usize) {
        if self.dist[i] != 0 {
            self.dist[i] = 0;
            self.buckets[0].push(i as u32);
        }
    }

    /// Starts the search at a goal. False if nobody can stand on it.
    fn seed_goal(&mut self, nav: &NavGrid, goal: Vec2) -> bool {
        let Some(c) = nav.cell_at(goal) else { return false };
        let i = self.padded(c);
        let open = self.costs[i] != NavGrid::WALL;
        if open {
            self.seed(i);
        }
        open
    }

    fn padded(&self, cell: UVec2) -> usize {
        let cell = if self.shape.is_square() {
            cell
        } else {
            (self.shape.straight(cell.as_ivec2()) - self.first).as_uvec2()
        };
        (cell.y as usize + 1) * self.stride + cell.x as usize + 1
    }

    /// Whether an open cell has no way to a goal.
    fn has_unreached(&self) -> bool {
        self.costs
            .iter()
            .zip(&self.dist)
            .any(|(&cost, &d)| cost != NavGrid::WALL && d == UNREACHED)
    }

    /// The distances from the seeds outward. `near`: the seeds are only the
    /// nearest places to goals, which is noted for all that lead there.
    fn flood(&mut self, near: bool) {
        if self.on_hexagons() {
            self.flood_over::<true>(near);
        } else {
            self.flood_over::<false>(near);
        }
    }

    fn on_hexagons(&self) -> bool {
        matches!(self.shape, TileShape::Hexagon { .. })
    }

    fn flood_over<const HEXAGONS: bool>(&mut self, near: bool) {
        // Neighbor offsets in the padded arrays, and for diagonals the two
        // side cells that must be open (no corner cutting).
        let (off, sides) = steps(self.stride);
        // Dial's algorithm: edge weights are small integers, so a ring of
        // buckets indexed by distance replaces a heap.
        let mask = self.buckets.len() - 1;
        let costs = &self.costs;
        let dist = &mut self.dist;
        if near {
            self.near.resize(dist.len(), false);
            for &i in &self.buckets[0] {
                self.near[i as usize] = true;
            }
        }
        let mut pending = self.buckets[0].len();
        let mut d = 0u32;
        while pending > 0 {
            let slot = d as usize & mask;
            while let Some(i) = self.buckets[slot].pop() {
                pending -= 1;
                let i = i as usize;
                if dist[i] != d {
                    continue; // a shorter way was found after this entry was queued
                }
                if !self.exits.is_empty() && self.exits[i] {
                    for way in self.ways.iter().filter(|w| w.to == i) {
                        let nd = d + way.cost;
                        if nd < dist[way.from] {
                            dist[way.from] = nd;
                            if near {
                                self.near[way.from] = true;
                            }
                            self.buckets[nd as usize & mask].push(way.from as u32);
                            pending += 1;
                        }
                    }
                }
                for k in 0..8 {
                    // In bounds: `i` is an inner cell, so every neighbor is in the padding at worst.
                    let j = (i as isize + off[k]) as usize;
                    let cost = costs[j] as u32;
                    if cost == 0 {
                        continue;
                    }
                    let step = if HEXAGONS {
                        if k % 4 == 1 {
                            continue;
                        }
                        STRAIGHT
                    } else if k % 2 == 1 {
                        let (sx, sy) = sides[k];
                        if costs[(i as isize + sx) as usize] == 0 || costs[(i as isize + sy) as usize] == 0 {
                            continue;
                        }
                        DIAGONAL
                    } else {
                        STRAIGHT
                    };
                    let nd = d + step * cost;
                    if nd < dist[j] {
                        dist[j] = nd;
                        if near {
                            self.near[j] = true;
                        }
                        self.buckets[nd as usize & mask].push(j as u32);
                        pending += 1;
                    }
                }
            }
            d += 1;
        }
    }

    /// How far each wall cell is from the open ones, straight through the
    /// walls: one pass down and one back up give the exact 10/14 distance.
    fn lead_out(&mut self) {
        if !self.out.is_empty() {
            return;
        }
        let (off, _) = steps(self.stride);
        let (w, stride) = (self.size.x as usize, self.stride);
        let (hexagons, shape) = (self.on_hexagons(), self.shape);
        // Places on the straight axes that the map has no cell for lead
        // nowhere.
        let (all, first, cells) = (self.costs.len(), self.first, self.cells);
        let full = self.size == cells;
        let is_cell = |x: usize, y: usize| {
            let at = || shape.bent(IVec2::new(x as i32 - 1, y as i32 - 1) + first);
            full || (at().min_element() >= 0 && at().as_uvec2().cmplt(cells).all())
        };
        self.out.reserve(all);
        self.out.extend(
            self.costs
                .iter()
                .map(|&c| if c == NavGrid::WALL { UNREACHED } else { 0 }),
        );
        let out = &mut self.out;
        let mut pass = |i: usize, from: [usize; 4]| {
            if out[i] != 0 {
                for k in from {
                    if hexagons && k % 4 == 1 {
                        continue;
                    }
                    let step = if k % 2 == 1 && !hexagons { DIAGONAL } else { STRAIGHT };
                    let there = out[(i as isize + off[k]) as usize].saturating_add(step);
                    out[i] = out[i].min(there);
                }
            }
        };
        let rows = 1..=self.size.y as usize;
        for y in rows.clone() {
            for x in 1..=w {
                if is_cell(x, y) {
                    pass(y * stride + x, [4, 5, 6, 7]);
                }
            }
        }
        for y in rows.rev() {
            for x in (1..=w).rev() {
                if is_cell(x, y) {
                    pass(y * stride + x, [0, 1, 2, 3]);
                }
            }
        }
    }

    /// Numbers the regions that walls keep apart, from 1; walls are 0.
    /// Returns how many there are.
    fn find_regions(&mut self) -> usize {
        if self.region.is_empty() {
            self.region.resize(self.costs.len(), 0);
            let (off, _) = steps(self.stride);
            let sides = OVER_SIDES[usize::from(self.on_hexagons())];
            let mut next = 0;
            let mut open = Vec::new();
            for start in 0..self.costs.len() {
                if self.costs[start] == NavGrid::WALL || self.region[start] != 0 {
                    continue;
                }
                next += 1;
                self.region[start] = next;
                open.push(start);
                while let Some(i) = open.pop() {
                    // Straight steps are enough: a diagonal one needs both.
                    for &k in sides {
                        let j = (i as isize + off[k]) as usize;
                        if self.costs[j] != NavGrid::WALL && self.region[j] == 0 {
                            self.region[j] = next;
                            open.push(j);
                        }
                    }
                }
            }
            self.regions = next as usize;
        }
        self.regions
    }

    /// Starts the search at the open cells nearest to the goals nobody can
    /// stand on, on every side of the walls around them, and in every region
    /// without a goal at the cell nearest to one.
    fn seed_nearest(&mut self, nav: &NavGrid, goals: &[Vec2]) {
        const NOWHERE: (f32, usize) = (f32::INFINITY, 0);
        let regions = self.find_regions();
        let mut has_goal = vec![false; regions + 1];
        // Over links a region is reached without a goal of its own.
        for (&region, &d) in self.region.iter().zip(&self.dist) {
            has_goal[region as usize] |= d != UNREACHED;
        }
        let mut best = vec![NOWHERE; regions + 1];
        let size = self.cells.as_ivec2();
        let mut found = Vec::new();
        for &goal in goals.iter().filter(|g| g.is_finite()) {
            if nav.walkable(goal) {
                continue;
            }
            // Ring after ring around the goal, a little further than the
            // first open cell: the other side of a wall counts too.
            let middle = self
                .shape
                .cell_at(goal - self.origin, self.cell)
                .clamp(IVec2::ZERO, size - 1);
            let mut last = size.max_element();
            let mut ring = 0;
            while ring <= last {
                let mut look = |c: IVec2| {
                    if c.cmplt(IVec2::ZERO).any() || c.cmpge(size).any() {
                        return;
                    }
                    let i = self.padded(c.as_uvec2());
                    let region = self.region[i] as usize;
                    if region != 0 {
                        last = last.min(ring * 2 + 2);
                        let far = nav.center_of(c.as_uvec2()).distance_squared(goal);
                        if best[region] == NOWHERE {
                            found.push(region);
                        }
                        if far < best[region].0 {
                            best[region] = (far, i);
                        }
                    }
                };
                for x in -ring..=ring {
                    look(middle + IVec2::new(x, -ring));
                    if ring > 0 {
                        look(middle + IVec2::new(x, ring));
                    }
                }
                for y in 1 - ring..ring {
                    look(middle + IVec2::new(-ring, y));
                    look(middle + IVec2::new(ring, y));
                }
                ring += 1;
            }
            for region in found.drain(..) {
                has_goal[region] = true;
                self.seed(std::mem::replace(&mut best[region], NOWHERE).1);
            }
        }
        // Those with a link to one that leads there do, too.
        let over = |w: &Way| (self.region[w.from] as usize, self.region[w.to] as usize);
        while let Some((from, _)) = self.ways.iter().map(over).find(|&(a, b)| has_goal[b] && !has_goal[a]) {
            has_goal[from] = true;
        }
        if has_goal[1..].iter().all(|&has| has) {
            return;
        }
        for y in 0..self.cells.y {
            for x in 0..self.cells.x {
                let cell = UVec2::new(x, y);
                let i = self.padded(cell);
                let region = self.region[i] as usize;
                if region == 0 || has_goal[region] {
                    continue;
                }
                let at = nav.center_of(cell);
                for goal in goals.iter().filter(|g| g.is_finite()) {
                    let far = at.distance_squared(*goal);
                    if far < best[region].0 {
                        best[region] = (far, i);
                    }
                }
            }
        }
        for (_, i) in best.into_iter().filter(|b| *b != NOWHERE) {
            self.seed(i);
        }
    }

    /// Directions: each reached cell points at its closest neighbor, and
    /// each wall at the one that leads out, in parallel.
    fn point(&mut self) {
        let stride = self.stride;
        let (off, sides) = steps(stride);
        let (w, n) = (self.size.x as usize, self.dir.len());
        let hexagons = self.on_hexagons();
        let costs = &self.costs;
        let dist = &self.dist;
        let out = &self.out;
        let dir = &mut self.dir;
        // On the frame pool (on the web, its workers, not the page's
        // thread), as parallel queries run.
        crate::frame_pool::run(|| {
            ponko_base::profile_scope!("flow/shared_directions");
            dir[stride..n - stride]
                .par_chunks_mut(stride)
                .enumerate()
                .for_each(|(y, row)| {
                    let base = (y + 1) * stride;
                    for (x, cell) in row.iter_mut().enumerate().take(w + 1).skip(1) {
                        let i = base + x;
                        let here = dist[i];
                        if costs[i] == NavGrid::WALL {
                            if !out.is_empty() && out[i] != UNREACHED {
                                let mut best = ((UNREACHED, UNREACHED), NONE);
                                for (k, off) in off.iter().enumerate() {
                                    if hexagons && k % 4 == 1 {
                                        continue;
                                    }
                                    let j = (i as isize + off) as usize;
                                    if (out[j], dist[j]) < best.0 {
                                        best = ((out[j], dist[j]), k as u8);
                                    }
                                }
                                *cell = best.1;
                            }
                            continue;
                        }
                        if here == 0 || here == UNREACHED {
                            continue;
                        }
                        let mut best = (here, NONE);
                        for k in 0..8 {
                            if hexagons {
                                if k % 4 == 1 {
                                    continue;
                                }
                            } else if k % 2 == 1 {
                                let (sx, sy) = sides[k];
                                if costs[(i as isize + sx) as usize] == 0 || costs[(i as isize + sy) as usize] == 0 {
                                    continue;
                                }
                            }
                            let there = dist[(i as isize + off[k]) as usize];
                            if there < best.0 {
                                best = (there, k as u8);
                            }
                        }
                        *cell = best.1;
                    }
                });
        });
        for way in &self.ways {
            let there = self.dist[way.to].saturating_add(way.cost);
            if there != UNREACHED && there == self.dist[way.from] {
                self.dir[way.from] = OVER_LINK;
            }
        }
    }

    /// The field's raw arrays, for the C API's inline lookups.
    #[doc(hidden)]
    #[must_use]
    pub fn raw_view(&self) -> RawFlowView<'_> {
        RawFlowView {
            dir: &self.dir,
            directions: &self.directions,
            size: self.size,
            stride: self.stride,
            origin: self.origin,
            cell_size: self.cell.x,
        }
    }

    fn cell(&self, world: Vec2) -> Option<usize> {
        if self.dir.is_empty() {
            return None;
        }
        cell_in(self.shape, self.cells, self.cell, world - self.origin).map(|c| self.padded(c))
    }

    /// Unit direction toward the nearest goal from `world` (one of 8, or of 6
    /// on hexagons), or out
    /// of a wall. Zero at a goal or the nearest place to it
    /// ([`status_at`](Self::status_at) says which) and outside the grid.
    #[inline]
    #[must_use]
    pub fn direction_at(&self, world: Vec2) -> Vec2 {
        self.cell(world)
            .map_or(Vec2::ZERO, |i| self.directions[self.dir[i] as usize])
    }

    /// Where the [`NavLink`](crate::nav2d::NavLink2D) ends that the way from
    /// `world` leads over next, once it is in the cell in which that starts.
    /// [`direction_at`](Self::direction_at) is zero there, so a unit that
    /// isn't a [`d2::NavAgent`](crate::nav2d::NavAgent2D) has to be put to the
    /// other end by the game.
    #[must_use]
    pub fn link_at(&self, world: Vec2) -> Option<Vec2> {
        self.way_at(world).map(|way| way.link.to)
    }

    pub(crate) fn way_at(&self, world: Vec2) -> Option<&Way> {
        self.way_from(self.cell(world)?)
    }

    /// How a unit at `world` stands to its goal: on its way, there, or as
    /// near as it can get.
    #[must_use]
    pub fn status_at(&self, world: Vec2) -> FlowStatus {
        let Some(i) = self.cell(world) else {
            return FlowStatus::NoWay;
        };
        match self.dist[i] {
            0 if self.near.get(i) == Some(&true) => FlowStatus::AsNearAsPossible,
            0 => FlowStatus::Arrived,
            _ if self.dir[i] != NONE => FlowStatus::Moving,
            _ => FlowStatus::NoWay,
        }
    }

    /// Whether this field lies over the grid where it is now.
    pub(crate) fn is_over(&self, nav: &NavGrid) -> bool {
        self.cells == nav.size && self.origin == nav.origin && self.cell == nav.cell && self.shape == nav.shape
    }

    /// Whether the way from `world` leads to a goal, and not only near one.
    pub(crate) fn leads_to_goal(&self, world: Vec2) -> bool {
        self.cell(world)
            .is_some_and(|i| self.dist[i] != UNREACHED && self.near.get(i) != Some(&true))
    }

    /// The cell in which the way from `world` ends.
    pub(crate) fn end_of_way(&self, world: Vec2) -> Option<UVec2> {
        if self.dir.is_empty() {
            return None;
        }
        let start = self.shape.cell_at(world - self.origin, self.cell);
        let start = start.clamp(IVec2::ZERO, self.cells.as_ivec2() - 1);
        let mut i = self.padded(start.as_uvec2());
        let (off, _) = steps(self.stride);
        // Every step is nearer to the end; the bound is for a field of a grid
        // that is all wall.
        for _ in 0..self.dir.len() {
            match self.dir[i] {
                NONE => break,
                OVER_LINK => match self.way_from(i) {
                    Some(way) => i = way.to,
                    None => break,
                },
                k => i = (i as isize + off[k as usize]) as usize,
            }
        }
        let at = IVec2::new((i % self.stride) as i32, (i / self.stride) as i32) - 1;
        let cell = if self.shape.is_square() {
            at
        } else {
            self.shape.bent(at + self.first)
        };
        (self.costs[i] != NavGrid::WALL).then(|| cell.as_uvec2())
    }

    /// Length of the shortest way from `world` to a goal, or the nearest place
    /// to one, in world units. `None` on a wall and outside the grid.
    /// Slow ground counts as longer: a cell of cost 4 counts 4 times.
    #[inline]
    #[must_use]
    pub fn distance_at(&self, world: Vec2) -> Option<f32> {
        Some(self.steps_at(world)? * self.cell.x)
    }

    /// The same counted in cells: a step over a side is 1 and one around a
    /// corner 1.4, times what the cell costs. The move points a unit needs.
    #[inline]
    #[must_use]
    pub fn steps_at(&self, world: Vec2) -> Option<f32> {
        let d = self.dist[self.cell(world)?];
        (d != UNREACHED).then_some(d as f32 / STRAIGHT as f32)
    }
}

/// See [`FlowField::raw_view`]. `dir` is padded: cell (x, y) is at
/// `(y + 1) * stride + x + 1`, and indexes `directions`.
#[doc(hidden)]
pub struct RawFlowView<'a> {
    pub dir: &'a [u8],
    pub directions: &'a [Vec2; 10],
    pub size: UVec2,
    pub stride: usize,
    pub origin: Vec2,
    pub cell_size: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagonal_steps_cost_about_root_two() {
        let nav = NavGrid::new(11, 11, 1.0);
        let mut f = FlowField::new();
        f.compute(&nav, &[vec(0.5, 0.5)]);
        let at = |x: usize, y: usize| (y + 1) * f.stride + x + 1;
        assert_eq!(f.dist[at(10, 10)], 10 * DIAGONAL);
        assert_eq!(f.dist[at(10, 0)], 10 * STRAIGHT);
        assert_eq!(f.dir[at(1, 1)], 5, "(1, 1) points north-west, at the goal");
    }

    #[test]
    fn diagonals_never_cut_corners() {
        // . #
        // G .   from (1, 1) the goal is diagonal, but (1, 0) is a wall... and
        //       (0, 1) is the goal itself, so the path is straight left.
        let mut nav = NavGrid::new(2, 2, 1.0);
        nav.set_cost(1, 0, NavGrid::WALL);
        nav.set_cost(0, 0, NavGrid::WALL);
        let mut f = FlowField::new();
        f.compute(&nav, &[vec(0.5, 1.5)]);
        // (1, 1) → goal at (0, 1) is straight; no route through (0, 0).
        let at = (1 + 1) * f.stride + 1 + 1;
        assert_eq!(f.dir[at], 4);
        assert_eq!(f.dist[at], STRAIGHT);
    }

    #[test]
    fn recomputing_reuses_memory() {
        let nav = NavGrid::new(64, 64, 1.0);
        let mut f = FlowField::new();
        f.compute(&nav, &[vec(1.0, 1.0)]);
        let ptrs = (f.dist.as_ptr(), f.dir.as_ptr(), f.buckets[0].capacity());
        f.compute(&nav, &[vec(60.0, 60.0)]);
        assert_eq!((f.dist.as_ptr(), f.dir.as_ptr()), (ptrs.0, ptrs.1));
        assert!(f.buckets[0].capacity() >= ptrs.2);
    }

    fn vec(x: f32, y: f32) -> Vec2 {
        Vec2::new(x, y)
    }
}
