//! How the cells of a map lie: in rows and columns, as diamonds or as
//! hexagons, and where that puts them.

use std::sync::Arc;

use glam::{IVec2, Vec2, ivec2};
use ponko::tilemap::TileShape;
use serde_json::{Value, json};

use super::{Map, cells};

/// The shapes to choose from, as they are called.
pub const ALL: [(&str, TileShape); 4] = [
    ("Squares", TileShape::Square),
    ("Isometric", TileShape::Isometric),
    ("Staggered", TileShape::staggered()),
    ("Hexagons", TileShape::hexagon(true)),
];

/// The cells of a map: their shape, their size and where the first one is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lay {
    pub shape: TileShape,
    pub cell: Vec2,
    /// The corner of cell 0, 0's box.
    pub first: Vec2,
}

impl Lay {
    /// The corner of `cell`'s box.
    pub fn corner(&self, cell: IVec2) -> Vec2 {
        self.first + self.shape.corner(cell, self.cell)
    }

    pub fn middle(&self, cell: IVec2) -> Vec2 {
        self.first + self.shape.center(cell, self.cell)
    }

    pub fn cell_at(&self, at: Vec2) -> IVec2 {
        self.shape.cell_at(at - self.first, self.cell)
    }

    /// The corners of `cell`, clockwise.
    pub fn outline(&self, cell: IVec2) -> impl Iterator<Item = Vec2> + Clone + use<> {
        let corner = self.corner(cell);
        self.shape.outline(self.cell).map(move |at| corner + at)
    }

    /// The cell over side `side` of `cell`, which goes from that corner of the
    /// outline to the next one.
    pub fn over(&self, cell: IVec2, side: usize) -> IVec2 {
        let mut corners = self.outline(cell).cycle().skip(side);
        let (a, b) = (corners.next().unwrap_or_default(), corners.next().unwrap_or_default());
        let middle = self.middle(cell);
        self.cell_at(middle + ((a + b) * 0.5 - middle) * 1.1)
    }

    pub fn hexagons(&self) -> bool {
        matches!(self.shape, TileShape::Hexagon { .. })
    }

    /// The box around the cells from `lo` to `hi`.
    pub fn bounds(&self, lo: IVec2, hi: IVec2) -> [Vec2; 2] {
        let ends = |lo: i32, hi: i32| [lo, (lo + 1).min(hi), (hi - 1).max(lo), hi];
        let (mut min, mut max) = (Vec2::MAX, Vec2::MIN);
        for x in ends(lo.x, hi.x) {
            for y in ends(lo.y, hi.y) {
                let corner = self.corner(ivec2(x, y));
                (min, max) = (min.min(corner), max.max(corner + self.cell));
            }
        }
        [min, max]
    }

    /// `cell`, or the one before it, so that what is put down from there on
    /// has the same rows or columns moved as where it was taken.
    pub fn even(&self, cell: IVec2) -> IVec2 {
        match self.shape {
            TileShape::Staggered { columns: false, .. } | TileShape::Hexagon { pointy: true, .. } => {
                ivec2(cell.x, cell.y & !1)
            }
            TileShape::Staggered { .. } | TileShape::Hexagon { .. } => ivec2(cell.x & !1, cell.y),
            _ => cell,
        }
    }

    /// Where `cell` gets when all is moved as far as from `from` to `to`.
    pub fn moved(&self, cell: IVec2, [from, to]: [IVec2; 2]) -> IVec2 {
        let on = |cell| self.shape.straight(cell);
        self.shape.bent(on(cell) + on(to) - on(from))
    }

    /// The cells of a line from `a` to `b`, both included, without gaps.
    pub fn line(&self, a: IVec2, b: IVec2) -> Vec<IVec2> {
        if matches!(self.shape, TileShape::Square | TileShape::Isometric) {
            return cells::line(a, b);
        }
        let steps = self.shape.distance(a, b).max(1);
        // A little beside the middle, never on the line between two cells.
        let beside = self.cell * Vec2::new(1e-3, 2e-3);
        let (from, to) = (self.middle(a) + beside, self.middle(b) + beside);
        let mut out: Vec<IVec2> = (0..=steps)
            .map(|i| self.cell_at(from.lerp(to, i as f32 / steps as f32)))
            .collect();
        out.dedup();
        out
    }
}

impl Map {
    pub fn lay(&self) -> Lay {
        let (shape, cell, first) =
            ponko::tilemap::tiled_cells(&self.head).unwrap_or((TileShape::Square, Vec2::splat(16.0), Vec2::ZERO));
        Lay { shape, cell, first }
    }

    /// Has its cells lie another way. How far what is painted moves by that:
    /// the first cell's corner.
    pub fn set_shape(&mut self, shape: TileShape, cell: IVec2) {
        let head = Arc::make_mut(&mut self.head);
        let mut say = |key: &str, value: Option<Value>| match (value, head.as_object_mut()) {
            (Some(value), Some(head)) => drop(head.insert(key.into(), value)),
            (None, Some(head)) => drop(head.remove(key)),
            _ => {}
        };
        let cell = cell.max(IVec2::ONE);
        say("tilewidth", Some(json!(cell.x)));
        say("tileheight", Some(json!(cell.y)));
        let (name, moved, side) = match shape {
            TileShape::Square => ("orthogonal", None, None),
            TileShape::Isometric => ("isometric", None, None),
            TileShape::Staggered { columns, even } => ("staggered", Some((columns, even)), None),
            TileShape::Hexagon { pointy, even, side } => {
                let along = if pointy { cell.y } else { cell.x };
                let side = (side * along as f32).round() as i32;
                ("hexagonal", Some((!pointy, even)), Some(side))
            }
        };
        say("orientation", Some(json!(name)));
        say(
            "staggeraxis",
            moved.map(|(columns, _)| json!(if columns { "x" } else { "y" })),
        );
        say(
            "staggerindex",
            moved.map(|(_, even)| json!(if even { "even" } else { "odd" })),
        );
        say("hexsidelength", side.map(|side| json!(side)));
    }
}

/// The size of the cells that pictures of `tile` pixels stand on: a diamond is
/// half as high as it is wide, and what is above that stands up from it.
pub fn cell_for(shape: TileShape, tile: IVec2) -> IVec2 {
    match shape {
        TileShape::Isometric | TileShape::Staggered { .. } => ivec2(tile.x, (tile.x / 2).clamp(1, tile.y.max(1))),
        _ => tile,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every() -> Vec<Map> {
        let shapes = ALL.map(|(_, shape)| shape).into_iter().chain([
            TileShape::hexagon(false),
            TileShape::Staggered {
                columns: true,
                even: true,
            },
        ]);
        let made = |shape| {
            let mut map = Map::new(ivec2(32, 20));
            map.set_shape(shape, ivec2(32, 20));
            map
        };
        shapes.map(made).collect()
    }

    #[test]
    fn a_map_keeps_the_shape_it_is_given() {
        for ((name, shape), map) in ALL.into_iter().zip(every()) {
            assert_eq!(map.lay().shape, shape, "{name}");
            assert_eq!(map.lay().cell, Vec2::new(32.0, 20.0));
        }
        let mut map = every().remove(3);
        map.set_shape(TileShape::Square, ivec2(16, 16));
        assert_eq!(map.head, Map::new(ivec2(16, 16)).head.clone(), "nothing is left of it");
    }

    #[test]
    fn lines_go_from_cell_to_cell_over_their_sides() {
        for map in every() {
            let lay = map.lay();
            for to in [ivec2(6, 3), ivec2(-5, 4), ivec2(0, -7), ivec2(3, 0), IVec2::ZERO] {
                let line = lay.line(IVec2::ZERO, to);
                assert_eq!((line[0], line[line.len() - 1]), (IVec2::ZERO, to), "{:?}", lay.shape);
                if lay.hexagons() {
                    let steps = line.windows(2).map(|w| lay.shape.distance(w[0], w[1]));
                    assert!(steps.into_iter().all(|steps| steps == 1), "{line:?}");
                    assert_eq!(line.len() as u32, lay.shape.distance(IVec2::ZERO, to) + 1);
                }
            }
        }
    }

    #[test]
    fn what_is_moved_keeps_its_form() {
        for map in every() {
            let lay = map.lay();
            for (from, to) in [(IVec2::ZERO, ivec2(2, 3)), (ivec2(1, 1), ivec2(-3, 2))] {
                let far = |cell| lay.middle(lay.moved(cell, [from, to])) - lay.middle(cell);
                let by = far(IVec2::ZERO);
                for cell in cells::area(ivec2(-3, -3), ivec2(3, 3)) {
                    assert!(far(cell).distance(by) < 0.01, "{:?} {cell}", lay.shape);
                }
            }
        }
    }

    #[test]
    fn an_edge_leaves_everything_where_it_is() {
        for mut map in every() {
            let id = map.layers()[0].id;
            let there = |map: &Map| -> Vec<Vec2> {
                let grid = &map.grids[&id];
                let mut all: Vec<Vec2> = grid.tiles().map(|(cell, _)| map.lay().corner(cell)).collect();
                all.sort_by(|a, b| (a.y, a.x).partial_cmp(&(b.y, b.x)).unwrap());
                all
            };
            let grid = Arc::make_mut(map.grids.get_mut(&id).unwrap());
            for cell in [ivec2(-3, -5), ivec2(0, 0), ivec2(4, 1)] {
                grid.reach(cell, cell);
                grid.set(cell, 1);
            }
            let was = there(&map);
            let by = map.set_infinite(false);
            assert_eq!(was, there(&map).iter().map(|at| *at + by).collect::<Vec<_>>());
            assert_eq!(was.len(), 3);
        }
    }
}
