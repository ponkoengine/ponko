//! Align and distribute: where each of several 2D shapes goes so their
//! edges or centres line up, or so the gaps between them are equal. No
//! egui and no world: the panels gather the shapes (see
//! [`super::align::Shape`]) and move the entities.
// The editor's Arrange menu is its only user.
#![cfg_attr(not(feature = "editor"), allow(dead_code))]

use glam::Vec2;

use super::align::Shape;

/// What Arrange does. Y grows downwards, as on screen: the top is the
/// smallest y.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Arrange {
    Left,
    Centre,
    Right,
    Top,
    Middle,
    Bottom,
    /// Equal gaps between the edges along x; the leftmost and rightmost
    /// stay.
    SpreadX,
    /// Equal gaps along y; the topmost and bottommost stay.
    SpreadY,
}

impl Arrange {
    /// Every one, in the menu's order.
    pub const ALL: [Arrange; 8] = [
        Arrange::Left,
        Arrange::Centre,
        Arrange::Right,
        Arrange::Top,
        Arrange::Middle,
        Arrange::Bottom,
        Arrange::SpreadX,
        Arrange::SpreadY,
    ];

    /// Its menu entry.
    pub fn label(self) -> &'static str {
        match self {
            Arrange::Left => "Align left",
            Arrange::Centre => "Align centres",
            Arrange::Right => "Align right",
            Arrange::Top => "Align tops",
            Arrange::Middle => "Align middles",
            Arrange::Bottom => "Align bottoms",
            Arrange::SpreadX => "Distribute horizontally",
            Arrange::SpreadY => "Distribute vertically",
        }
    }

    /// How many shapes it needs to do anything.
    pub fn needs(self) -> usize {
        match self {
            Arrange::SpreadX | Arrange::SpreadY => 3,
            _ => 2,
        }
    }
}

/// How far to move each of `shapes` (same order) to arrange them as
/// `how` says. All zero with fewer shapes than [`Arrange::needs`].
pub(crate) fn arrange(shapes: &[Shape], how: Arrange) -> Vec<Vec2> {
    let mut shifts = vec![Vec2::ZERO; shapes.len()];
    if shapes.len() < how.needs() {
        return shifts;
    }
    let min = shapes.iter().map(|s| s.min).reduce(Vec2::min).unwrap_or_default();
    let max = shapes.iter().map(|s| s.max).reduce(Vec2::max).unwrap_or_default();
    let middle = (min + max) * 0.5;
    let centre = |s: &Shape| (s.min + s.max) * 0.5;
    match how {
        Arrange::Left | Arrange::Centre | Arrange::Right | Arrange::Top | Arrange::Middle | Arrange::Bottom => {
            let axis = usize::from(matches!(how, Arrange::Top | Arrange::Middle | Arrange::Bottom));
            for (shift, s) in shifts.iter_mut().zip(shapes) {
                shift[axis] = match how {
                    Arrange::Left | Arrange::Top => min[axis] - s.min[axis],
                    Arrange::Right | Arrange::Bottom => max[axis] - s.max[axis],
                    _ => middle[axis] - centre(s)[axis],
                };
            }
        }
        Arrange::SpreadX | Arrange::SpreadY => {
            let axis = usize::from(how == Arrange::SpreadY);
            // By where each starts; the first and the last stay.
            let mut order: Vec<usize> = (0..shapes.len()).collect();
            order.sort_by(|&a, &b| {
                centre(&shapes[a])[axis]
                    .total_cmp(&centre(&shapes[b])[axis])
                    .then(a.cmp(&b))
            });
            let size = |s: &Shape| s.max[axis] - s.min[axis];
            let first = &shapes[order[0]];
            let last = &shapes[order[order.len() - 1]];
            let inner: f32 = order[1..order.len() - 1].iter().map(|&i| size(&shapes[i])).sum();
            let gap = (last.min[axis] - first.max[axis] - inner) / (order.len() - 1) as f32;
            let mut at = first.max[axis] + gap;
            for &i in &order[1..order.len() - 1] {
                shifts[i][axis] = at - shapes[i].min[axis];
                at += size(&shapes[i]) + gap;
            }
        }
    }
    shifts
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::vec2;

    /// A box of `size` with its top-left corner at `at`.
    fn boxed(at: Vec2, size: Vec2) -> Shape {
        Shape {
            position: at + size * 0.5,
            min: at,
            max: at + size,
        }
    }

    fn row() -> Vec<Shape> {
        vec![
            boxed(vec2(0.0, 10.0), vec2(10.0, 10.0)),
            boxed(vec2(50.0, 0.0), vec2(20.0, 40.0)),
            boxed(vec2(30.0, 5.0), vec2(4.0, 4.0)),
        ]
    }

    #[test]
    fn aligning_moves_each_to_the_selections_outer_edge_or_middle() {
        let shapes = row();
        assert_eq!(
            arrange(&shapes, Arrange::Left),
            [vec2(0.0, 0.0), vec2(-50.0, 0.0), vec2(-30.0, 0.0)]
        );
        assert_eq!(
            arrange(&shapes, Arrange::Right),
            [vec2(60.0, 0.0), vec2(0.0, 0.0), vec2(36.0, 0.0)]
        );
        assert_eq!(
            arrange(&shapes, Arrange::Top),
            [vec2(0.0, -10.0), vec2(0.0, 0.0), vec2(0.0, -5.0)]
        );
        assert_eq!(
            arrange(&shapes, Arrange::Bottom),
            [vec2(0.0, 20.0), vec2(0.0, 0.0), vec2(0.0, 31.0)]
        );
        // The selection spans x 0..70 and y 0..40: middles at 35 and 20.
        assert_eq!(
            arrange(&shapes, Arrange::Centre),
            [vec2(30.0, 0.0), vec2(-25.0, 0.0), vec2(3.0, 0.0)]
        );
        assert_eq!(
            arrange(&shapes, Arrange::Middle),
            [vec2(0.0, 5.0), vec2(0.0, 0.0), vec2(0.0, 13.0)]
        );
    }

    #[test]
    fn distributing_leaves_equal_gaps_and_keeps_the_outer_two() {
        let shapes = row();
        let shifts = arrange(&shapes, Arrange::SpreadX);
        // Edges 0..10, then 4 wide, then 50..70: 36 of room, gaps of 18.
        assert_eq!(shifts[0], Vec2::ZERO);
        assert_eq!(shifts[1], Vec2::ZERO);
        assert_eq!(shifts[2], vec2(-2.0, 0.0), "from 30 to 28");
        let points: Vec<Shape> = [0.0, 7.0, 30.0, 12.0].map(|x| Shape::point(vec2(x, 0.0))).to_vec();
        let shifts = arrange(&points, Arrange::SpreadX);
        let placed: Vec<f32> = points.iter().zip(&shifts).map(|(p, s)| p.position.x + s.x).collect();
        assert_eq!(placed, [0.0, 10.0, 30.0, 20.0], "by where each was");
    }

    #[test]
    fn too_few_shapes_move_nothing() {
        let shapes = row();
        assert_eq!(arrange(&shapes[..1], Arrange::Left), [Vec2::ZERO]);
        assert_eq!(arrange(&shapes[..2], Arrange::SpreadX), [Vec2::ZERO; 2]);
    }
}
