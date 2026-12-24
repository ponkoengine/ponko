//! How the cells of a map lie: squares, diamonds or hexagons.

use glam::{IVec2, UVec2, Vec2, Vec2Swizzles, ivec2, vec2};

use crate::camera::Rect;

/// How the cells of a [`TileMap`](super::TileMap) lie, as Tiled's map
/// orientations. Set it with [`TileMap::with_shape`](super::TileMap::with_shape).
///
/// In every shape cell (0, 0) has its box, [`tile_size`](super::TileMap::tile_size)
/// large, at the map's place, and the others go on from there.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::tilemap::TileShape;
/// let hexes = TileShape::hexagon(true);
/// let size = vec2(32.0, 36.0);
/// let cell = hexes.cell_at(vec2(40.0, 60.0), size);
/// assert_eq!(cell, ivec2(1, 2));
/// assert_eq!(hexes.neighbours(cell).count(), 6);
/// assert_eq!(hexes.distance(cell, ivec2(4, 2)), 3);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum TileShape {
    /// Rows and columns of rectangles.
    #[default]
    Square,
    /// Diamonds, for a view from a corner: X goes down to the right, Y down to
    /// the left. Cells are usually twice as wide as they are high. The left
    /// corner of a map reaches out to the left of cell (0, 0).
    Isometric,
    /// Diamonds in rows, every other row half a cell to the right: an
    /// isometric view of a map that is a rectangle on the screen.
    Staggered {
        /// In columns, every other one half a cell further down.
        columns: bool,
        /// Those that are moved are 0, 2, 4 and so on, not 1, 3, 5.
        even: bool,
    },
    /// Hexagons, as [`hexagon`](Self::hexagon) makes them.
    Hexagon {
        /// A corner is at the top, and every other row is half a cell to the
        /// right. Else a side is at the top, and every other column is half
        /// a cell further down.
        pointy: bool,
        /// The rows or columns that are moved are 0, 2, 4 and so on, not 1,
        /// 3, 5.
        even: bool,
        /// How long the upright sides are (or the flat ones, if it isn't
        /// `pointy`), from 0 to 1, as a part of the cell's height (or width).
        side: f32,
    },
}

/// Cells whose middles are at one height on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Line {
    pub from: IVec2,
    pub step: IVec2,
    pub count: i32,
}

impl TileShape {
    /// Hexagons with a corner at the top (`pointy`) or a side, all sides
    /// alike if the cells are about 0.87 times as wide as high (or the other
    /// way round).
    #[must_use]
    pub const fn hexagon(pointy: bool) -> Self {
        Self::Hexagon {
            pointy,
            even: false,
            side: 0.5,
        }
    }

    /// Diamonds in rows, every second one half a cell to the right.
    #[must_use]
    pub const fn staggered() -> Self {
        Self::Staggered {
            columns: false,
            even: false,
        }
    }

    /// Whether it is [`Square`](Self::Square).
    #[must_use]
    pub const fn is_square(self) -> bool {
        matches!(self, Self::Square)
    }

    /// Of rows or columns that are moved: whether it is columns, whether the
    /// even ones, and how long a side is.
    fn moved(self) -> Option<(bool, bool, f32)> {
        match self {
            Self::Square | Self::Isometric => None,
            Self::Staggered { columns, even } => Some((columns, even, 0.0)),
            Self::Hexagon { pointy, even, side } => Some((!pointy, even, side.clamp(0.0, 1.0))),
        }
    }

    /// The top-left corner of `cell`'s box, from that of cell (0, 0), with
    /// cells of `size`.
    #[must_use]
    pub fn corner(self, cell: IVec2, size: Vec2) -> Vec2 {
        let at = cell.as_vec2();
        match self.moved() {
            None if self.is_square() => at * size,
            None => vec2(at.x - at.y, at.x + at.y) * size * 0.5,
            Some((columns, even, side)) => {
                let (at, size) = (flip(at, columns), flip(size, columns));
                let row = flip(cell, columns).y;
                let p = vec2(at.x + 0.5 * half(row, even) as f32, at.y * (1.0 + side) * 0.5) * size;
                // Row 0 is where the others would begin.
                let first = if even { 0.5 * size.x } else { 0.0 };
                flip(p - vec2(first, 0.0), columns)
            }
        }
    }

    /// The middle of `cell`, from the top-left corner of cell (0, 0)'s box.
    #[must_use]
    pub fn center(self, cell: IVec2, size: Vec2) -> Vec2 {
        self.corner(cell, size) + size * 0.5
    }

    /// The cell that `point` is in, from the top-left corner of cell (0, 0)'s
    /// box. There are cells in every direction, also before the first.
    #[must_use]
    pub fn cell_at(self, point: Vec2, size: Vec2) -> IVec2 {
        let Some((columns, even, side)) = self.moved() else {
            let p = point / size;
            return if self.is_square() {
                p.floor().as_ivec2()
            } else {
                vec2(p.y + p.x - 0.5, p.y - p.x + 0.5).floor().as_ivec2()
            };
        };
        let mut p = flip(point / size, columns);
        p.x += if even { 0.5 } else { 0.0 };
        let (high, slope) = ((1.0 + side) * 0.5, (1.0 - side) * 0.5);
        let mut row = (p.y / high).floor() as i32;
        let across = |row: i32| p.x - 0.5 * half(row, even) as f32;
        // Above the slanted sides it is in the row before.
        let from_middle = (across(row) - across(row).floor() - 0.5).abs();
        if p.y - row as f32 * high < from_middle * 2.0 * slope {
            row -= 1;
        }
        flip(ivec2(across(row).floor() as i32, row), columns)
    }

    /// The corners of a cell of `size`, clockwise, from the top-left corner of
    /// its box: 4, or 6 of a hexagon.
    pub fn outline(self, size: Vec2) -> impl Iterator<Item = Vec2> + Clone {
        const SQUARE: [Vec2; 6] = [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y, Vec2::ZERO, Vec2::ZERO];
        let (corners, count) = match self {
            Self::Square => (SQUARE, 4),
            Self::Isometric | Self::Staggered { .. } => {
                let (x, y) = (vec2(0.5, 0.0), vec2(0.0, 0.5));
                ([x, y + Vec2::X, x + Vec2::Y, y, x, x], 4)
            }
            Self::Hexagon { pointy, side, .. } => {
                let (lo, hi) = (0.5 - side.clamp(0.0, 1.0) * 0.5, 0.5 + side.clamp(0.0, 1.0) * 0.5);
                let corners = if pointy {
                    [
                        vec2(0.5, 0.0),
                        vec2(1.0, lo),
                        vec2(1.0, hi),
                        vec2(0.5, 1.0),
                        vec2(0.0, hi),
                        vec2(0.0, lo),
                    ]
                } else {
                    [
                        vec2(lo, 0.0),
                        vec2(hi, 0.0),
                        vec2(1.0, 0.5),
                        vec2(hi, 1.0),
                        vec2(lo, 1.0),
                        vec2(0.0, 0.5),
                    ]
                };
                (corners, 6)
            }
        };
        corners.into_iter().take(count).map(move |corner| corner * size)
    }

    /// The box around a map of `count` cells, from the top-left corner of cell
    /// (0, 0)'s box.
    #[must_use]
    pub fn bounds(self, count: UVec2, size: Vec2) -> Rect {
        let last = count.as_ivec2() - 1;
        let ends = |last: i32| [0, 1, last - 1, last].map(|i| i.clamp(0, last.max(0)));
        let mut all = Rect {
            min: Vec2::ZERO,
            max: Vec2::ZERO,
        };
        if last.min_element() >= 0 {
            for (x, y) in ends(last.x).into_iter().flat_map(|x| ends(last.y).map(|y| (x, y))) {
                let corner = self.corner(ivec2(x, y), size);
                (all.min, all.max) = (all.min.min(corner), all.max.max(corner + size));
            }
        }
        all
    }

    /// The cells that share a side with `cell`: 4, or 6 of a hexagon.
    pub fn neighbours(self, cell: IVec2) -> impl Iterator<Item = IVec2> + Clone {
        const AROUND: [IVec2; 6] = [
            IVec2::X,
            IVec2::Y,
            IVec2::NEG_X,
            IVec2::NEG_Y,
            ivec2(1, -1),
            ivec2(-1, 1),
        ];
        let count = if matches!(self, Self::Hexagon { .. }) { 6 } else { 4 };
        let at = self.straight(cell);
        AROUND.into_iter().take(count).map(move |by| self.bent(at + by))
    }

    /// How many steps it is from `a` to `b`, each over a side.
    #[must_use]
    pub fn distance(self, a: IVec2, b: IVec2) -> u32 {
        let by = (self.straight(b) - self.straight(a)).as_i64vec2();
        let steps = if matches!(self, Self::Hexagon { .. }) {
            by.x.abs().max(by.y.abs()).max((by.x + by.y).abs())
        } else {
            by.x.abs() + by.y.abs()
        };
        u32::try_from(steps).unwrap_or(u32::MAX)
    }

    /// The cells at most `steps` away from `cell`, that one included.
    pub fn cells_within(self, cell: IVec2, steps: u32) -> impl Iterator<Item = IVec2> {
        let n = i32::try_from(steps).unwrap_or(i32::MAX / 4).min(i32::MAX / 4);
        let hex = matches!(self, Self::Hexagon { .. });
        let at = self.straight(cell);
        (-n..=n).flat_map(move |y| {
            let xs = if hex {
                (-n).max(-n - y)..=n.min(n - y)
            } else {
                y.abs() - n..=n - y.abs()
            };
            xs.map(move |x| self.bent(at + ivec2(x, y)))
        })
    }

    /// The same cell counted on two straight axes, one down to the right and
    /// one down to the left, also where rows or columns are moved: for your
    /// own maths. It is `cell` itself in square and isometric maps.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::tilemap::TileShape;
    /// let shape = TileShape::staggered();
    /// assert_eq!(shape.straight(ivec2(0, 2)), ivec2(1, 1)); // two rows down
    /// assert_eq!(shape.bent(ivec2(1, 1)), ivec2(0, 2));
    /// ```
    #[must_use]
    pub fn straight(self, cell: IVec2) -> IVec2 {
        let Some((columns, even, _)) = self.moved() else {
            return cell;
        };
        let cell = flip(cell, columns);
        let across = 2 * cell.x + half(cell.y, even) - i32::from(even);
        ivec2((cell.y + across) >> 1, (cell.y - across) >> 1)
    }

    /// The cell that [`straight`](Self::straight) gave `at` for.
    #[must_use]
    pub fn bent(self, at: IVec2) -> IVec2 {
        let Some((columns, even, _)) = self.moved() else {
            return at;
        };
        let (row, across) = (at.x + at.y, at.x - at.y);
        flip(ivec2((across + i32::from(even) - half(row, even)) >> 1, row), columns)
    }

    /// The lines of cells whose boxes, made larger by `reach` (the picture of
    /// a tile from its cell's corner), touch `view`, for a map of `size` cells:
    /// from the top of the screen down, so that a later one covers those
    /// before it. `None` of them for a square map, which has rows.
    pub(crate) fn lines(self, view: Rect, cell: Vec2, reach: Rect, size: IVec2) -> impl Iterator<Item = Line> {
        // Where a box's corner may be.
        let (lo, hi) = ((view.min - reach.max) / cell, (view.max - reach.min) / cell);
        let whole = |v: f32| v as i32; // saturates
        let (first, last) = match self.moved() {
            None => (whole((lo.y * 2.0).floor()), whole((hi.y * 2.0).ceil())),
            Some((false, _, side)) => {
                let high = (1.0 + side) * 0.5;
                (whole((lo.y / high).floor()), whole((hi.y / high).ceil()))
            }
            // Half rows: the columns that aren't moved, then those that are.
            Some((true, ..)) => (whole((lo.y * 2.0).floor()), whole((hi.y * 2.0).ceil())),
        };
        let end = match self.moved() {
            None => size.x.saturating_add(size.y) - 2,
            Some((false, ..)) => size.y - 1,
            Some((true, ..)) => size.y.saturating_mul(2),
        };
        let lines = if size.min_element() > 0 && !self.is_square() {
            // Of columns that aren't moved, some may be half a row above.
            first.max(if matches!(self.moved(), Some((true, ..))) {
                -1
            } else {
                0
            })..=last.min(end)
        } else {
            #[allow(clippy::reversed_empty_ranges)]
            {
                1..=0
            }
        };
        lines.filter_map(move |n| {
            let (from, step, last) = match self.moved() {
                None => {
                    // x + y = n, and x - y is where it is across.
                    let least = whole(((n as f32 + (lo.x * 2.0).floor()) * 0.5).floor());
                    let most = whole(((n as f32 + (hi.x * 2.0).ceil()) * 0.5).ceil());
                    let x = least.max(0).max(n - size.y + 1);
                    (ivec2(x, n - x), ivec2(1, -1), most.min(size.x - 1).min(n))
                }
                Some((false, even, _)) => {
                    let by = 0.5 * (half(n, even) - i32::from(even)) as f32;
                    let x = whole((lo.x - by).floor()).max(0);
                    (ivec2(x, n), IVec2::X, whole((hi.x - by).ceil()).min(size.x - 1))
                }
                Some((true, even, side)) => {
                    // Row y is at 2 y, its moved columns are one later, or the
                    // others one earlier: either way those of n's kind.
                    let odd = n & 1;
                    let y = (n + if even { odd } else { -odd }) / 2;
                    if !(0..size.y).contains(&y) {
                        return None;
                    }
                    let high = (1.0 + side) * 0.5;
                    let x = whole((lo.x / high).floor()).max(0);
                    let x = x + ((x ^ odd) & 1);
                    (ivec2(x, y), ivec2(2, 0), whole((hi.x / high).ceil()).min(size.x - 1))
                }
            };
            let count = (last - from.x).div_euclid(step.x) + 1;
            (count > 0).then_some(Line { from, step, count })
        })
    }
}

/// How many halves of a cell row `row` is moved.
fn half(row: i32, even: bool) -> i32 {
    (row & 1) ^ i32::from(even)
}

/// Swaps the axes if `columns`: what holds for rows holds for columns then.
fn flip<T: Vec2Swizzles>(v: T, columns: bool) -> T {
    if columns { v.yx() } else { v }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every() -> Vec<TileShape> {
        let mut all = vec![TileShape::Square, TileShape::Isometric];
        for (columns, even) in [(false, false), (false, true), (true, false), (true, true)] {
            all.push(TileShape::Staggered { columns, even });
            let pointy = !columns;
            all.extend([0.5, 0.3].map(|side| TileShape::Hexagon { pointy, even, side }));
        }
        all
    }

    fn cells(from: i32, to: i32) -> impl Iterator<Item = IVec2> {
        (from..to).flat_map(move |y| (from..to).map(move |x| ivec2(x, y)))
    }

    const SIZE: Vec2 = vec2(32.0, 20.0);

    #[test]
    fn a_point_is_in_the_cell_whose_outline_is_around_it() {
        for shape in every() {
            assert_eq!(shape.corner(IVec2::ZERO, SIZE), Vec2::ZERO, "{shape:?}");
            for cell in cells(-4, 5) {
                let (corner, middle) = (shape.corner(cell, SIZE), shape.center(cell, SIZE));
                assert_eq!(shape.cell_at(middle, SIZE), cell, "{shape:?}");
                for at in shape.outline(SIZE) {
                    let inside = middle.lerp(corner + at, 0.98);
                    let outside = middle.lerp(corner + at, 1.02);
                    assert_eq!(shape.cell_at(inside, SIZE), cell, "{shape:?} {at}");
                    assert_ne!(shape.cell_at(outside, SIZE), cell, "{shape:?} {at}");
                }
            }
        }
    }

    #[test]
    fn neighbours_are_the_cells_over_each_side() {
        for shape in every() {
            for cell in cells(-3, 4) {
                let corners: Vec<Vec2> = shape.outline(SIZE).collect();
                let over = (0..corners.len()).map(|i| {
                    let side = (corners[i] + corners[(i + 1) % corners.len()]) * 0.5;
                    let out = SIZE * 0.5 + (side - SIZE * 0.5) * 1.05;
                    shape.cell_at(shape.corner(cell, SIZE) + out, SIZE)
                });
                let sorted = |mut all: Vec<IVec2>| {
                    all.sort_by_key(|c| (c.y, c.x));
                    all
                };
                let near = sorted(shape.neighbours(cell).collect());
                assert_eq!(near, sorted(over.collect()), "{shape:?} {cell}");
                assert!(near.iter().all(|to| shape.distance(cell, *to) == 1));
            }
        }
    }

    #[test]
    fn cells_within_are_those_that_many_steps_away() {
        for shape in every() {
            for cell in [IVec2::ZERO, ivec2(1, 0), ivec2(0, 1), ivec2(-3, 5)] {
                // Step by step over the sides.
                let mut reached = vec![cell];
                for steps in 0..4 {
                    let mut within: Vec<IVec2> = shape.cells_within(cell, steps).collect();
                    assert_eq!(within.len(), reached.len(), "{shape:?}");
                    within.retain(|c| !reached.contains(c));
                    assert!(within.is_empty(), "{shape:?} {cell}: {within:?}");
                    for at in reached.clone() {
                        for next in shape.neighbours(at) {
                            if !reached.contains(&next) {
                                assert_eq!(shape.distance(cell, next), steps + 1, "{shape:?}");
                                reached.push(next);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_bounds_are_around_every_cell() {
        for shape in every() {
            for count in [UVec2::new(1, 1), UVec2::new(1, 4), UVec2::new(7, 2), UVec2::new(5, 6)] {
                let all = (0..count.y as i32).flat_map(|y| (0..count.x as i32).map(move |x| ivec2(x, y)));
                let corners: Vec<Vec2> = all.map(|cell| shape.corner(cell, SIZE)).collect();
                let min = corners.iter().fold(Vec2::MAX, |a, b| a.min(*b));
                let max = corners.iter().fold(Vec2::MIN, |a, b| a.max(*b)) + SIZE;
                assert_eq!(shape.bounds(count, SIZE), Rect { min, max }, "{shape:?} {count}");
            }
            assert_eq!(shape.bounds(UVec2::ZERO, SIZE).size(), Vec2::ZERO);
        }
    }

    #[test]
    fn lines_have_every_cell_in_view_once_and_go_down_the_screen() {
        let size = ivec2(9, 7);
        // Pictures that stand up out of their cells.
        let reach = Rect::new(-3.0, -24.0, 40.0, 44.0);
        for shape in every().into_iter().filter(|shape| !shape.is_square()) {
            for view in [
                Rect::new(-500.0, -500.0, 1200.0, 1200.0),
                Rect::new(10.0, 15.0, 50.0, 30.0),
                Rect::new(-70.0, 60.0, 20.0, 5.0),
                Rect::new(900.0, 0.0, 20.0, 5.0),
            ] {
                let mut seen = Vec::new();
                let mut last = f32::MIN;
                for line in shape.lines(view, SIZE, reach, size) {
                    let y = shape.corner(line.from, SIZE).y;
                    assert!(y > last, "{shape:?}");
                    last = y;
                    for i in 0..line.count {
                        let cell = line.from + line.step * i;
                        assert_eq!(shape.corner(cell, SIZE).y, y, "{shape:?}");
                        assert!(cell.cmpge(IVec2::ZERO).all() && cell.cmplt(size).all());
                        assert!(!seen.contains(&cell), "{shape:?} {cell}");
                        seen.push(cell);
                    }
                }
                for cell in cells(0, 9).filter(|c| c.y < size.y) {
                    let at = shape.corner(cell, SIZE);
                    let (min, max) = (at + reach.min, at + reach.max);
                    let there = min.cmplt(view.max).all() && max.cmpgt(view.min).all();
                    assert!(!there || seen.contains(&cell), "{shape:?} {cell} in {view:?}");
                }
            }
        }
    }
}
