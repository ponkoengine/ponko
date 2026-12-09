//! Snapping a 2D move to other entities: the moved selection's centre or
//! sprite edges line up with another entity's when they come within reach.
//!
//! The lines an entity offers are its position and, with a sprite, the
//! sprite's left, right, bottom and top edges. While a move is dragged,
//! the primary entity's lines are compared with every other entity's,
//! axis by axis, and the nearest pair within reach moves the whole
//! selection so the two coincide. No egui and no world: the panels gather
//! the shapes and draw the guides.
// The editor's panels are its only user.
#![cfg_attr(not(feature = "inspector"), allow(dead_code))]

use glam::Vec2;

/// Where an entity's lines are: its position, and its box (a sprite's
/// rectangle, or the position alone).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Shape {
    pub position: Vec2,
    pub min: Vec2,
    pub max: Vec2,
}

impl Shape {
    /// An entity without a sprite: a point.
    pub fn point(position: Vec2) -> Self {
        Self {
            position,
            min: position,
            max: position,
        }
    }

    /// Its lines along axis `i` (0: x, 1: y): position, then the edges.
    fn lines(&self, i: usize) -> [f32; 3] {
        [self.position[i], self.min[i], self.max[i]]
    }
}

impl Shape {
    /// Whether it touches the box between corners `a` and `b` (any two
    /// opposite corners): its rectangle overlaps it, or, as a point, is in
    /// it. Edges count.
    pub fn touches(&self, a: Vec2, b: Vec2) -> bool {
        let (min, max) = (a.min(b), a.max(b));
        self.min.x <= max.x && self.max.x >= min.x && self.min.y <= max.y && self.max.y >= min.y
    }
}

/// What lining up found: how far to move the selection, and the line on
/// each axis it lines up with (a guide to draw), if any.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Aligned {
    pub shift: Vec2,
    /// The x of a vertical guide, the y of a horizontal one.
    pub guides: [Option<f32>; 2],
}

/// Lines `moving` (the primary entity where the move put it) up with the
/// nearest line of `others` along the axes in `axes`, within `reach`
/// world units. The nearest pair wins; ties go to the first found.
pub(crate) fn align(moving: Shape, others: &[Shape], reach: f32, axes: [bool; 2]) -> Aligned {
    let mut out = Aligned::default();
    for (i, &on) in axes.iter().enumerate() {
        if !on {
            continue;
        }
        let mut best: Option<(f32, f32)> = None;
        for other in others {
            for to in other.lines(i) {
                for from in moving.lines(i) {
                    let d = to - from;
                    if d.abs() <= reach && best.is_none_or(|(b, _)| d.abs() < b.abs()) {
                        best = Some((d, to));
                    }
                }
            }
        }
        if let Some((d, to)) = best {
            out.shift[i] = d;
            out.guides[i] = Some(to);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::vec2;

    fn tile(at: Vec2) -> Shape {
        Shape {
            position: at,
            min: at - vec2(8.0, 8.0),
            max: at + vec2(8.0, 8.0),
        }
    }

    #[test]
    fn a_centre_within_reach_lines_up_with_another_centre() {
        let a = align(
            Shape::point(vec2(103.0, 40.0)),
            &[Shape::point(vec2(100.0, 0.0))],
            5.0,
            [true; 2],
        );
        assert_eq!(a.shift, vec2(-3.0, 0.0));
        assert_eq!(a.guides, [Some(100.0), None]);
    }

    #[test]
    fn edges_meet_so_tiles_sit_flush() {
        // A tile dragged to just right of another: its left edge meets the
        // other's right edge.
        let a = align(tile(vec2(18.0, 1.0)), &[tile(vec2(0.0, 0.0))], 4.0, [true; 2]);
        assert_eq!(a.shift, vec2(-2.0, -1.0));
        assert_eq!(a.guides, [Some(8.0), Some(0.0)]);
    }

    #[test]
    fn nothing_moves_out_of_reach_or_along_a_locked_axis() {
        let far = align(
            Shape::point(vec2(50.0, 50.0)),
            &[Shape::point(vec2(0.0, 0.0))],
            5.0,
            [true; 2],
        );
        assert_eq!(far, Aligned::default());
        let locked = align(
            Shape::point(vec2(1.0, 1.0)),
            &[Shape::point(vec2(0.0, 0.0))],
            5.0,
            [true, false],
        );
        assert_eq!(locked.shift, vec2(-1.0, 0.0));
        assert_eq!(locked.guides[1], None);
    }

    #[test]
    fn a_shape_touches_a_box_it_overlaps_from_either_corner() {
        let t = tile(vec2(0.0, 0.0));
        assert!(t.touches(vec2(6.0, 6.0), vec2(30.0, 30.0)), "a corner in the box");
        assert!(t.touches(vec2(30.0, 30.0), vec2(6.0, 6.0)), "dragged up and left");
        assert!(t.touches(vec2(-20.0, -20.0), vec2(20.0, 20.0)), "inside");
        assert!(!t.touches(vec2(9.0, -20.0), vec2(30.0, 20.0)), "beside");
        let p = Shape::point(vec2(5.0, 5.0));
        assert!(p.touches(vec2(0.0, 0.0), vec2(5.0, 5.0)), "on the edge");
        assert!(!p.touches(vec2(0.0, 0.0), vec2(4.0, 4.0)));
    }

    #[test]
    fn the_nearest_line_wins() {
        let others = [Shape::point(vec2(10.0, 0.0)), Shape::point(vec2(13.0, 0.0))];
        let a = align(Shape::point(vec2(12.0, 99.0)), &others, 5.0, [true; 2]);
        assert_eq!(a.shift.x, 1.0);
    }
}
