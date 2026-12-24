//! Lining a moved sprite up with the others in view: edges, middles, and
//! equal gaps in a row.

use ponko::prelude::*;

/// A box in the 2D world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub min: Vec2,
    pub max: Vec2,
}

impl Area {
    pub fn middle(&self) -> Vec2 {
        (self.min + self.max) / 2.0
    }

    pub fn moved(&self, by: Vec2) -> Self {
        Self {
            min: self.min + by,
            max: self.max + by,
        }
    }

    /// Whether it is beside `other` in a row along `axis`.
    fn is_beside(&self, other: &Self, axis: usize) -> bool {
        let across = 1 - axis;
        self.min[across] < other.max[across] && self.max[across] > other.min[across]
    }
}

/// What a moved area lines up with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Guide {
    /// A line across `axis` at `at`, from one area to the other.
    Line { axis: usize, at: f32, from: f32, to: f32 },
    /// Two equal gaps along `axis`, each from and to, at `across`.
    Gaps {
        axis: usize,
        gaps: [[f32; 2]; 2],
        across: f32,
    },
}

/// How far to move `area` on so that it lines up with some of `others`,
/// along each axis that is `free`: `None` where nothing is within `reach`.
/// The guides show with what.
pub fn line_up(area: Area, others: &[Area], reach: f32, free: [bool; 2]) -> ([Option<f32>; 2], Vec<Guide>) {
    let mut by = [None, None];
    for axis in (0..2).filter(|&i| free[i]) {
        by[axis] = nearest(&area, others, reach, axis);
    }
    // The guides are of where it ends up along both axes.
    let there = area.moved(vec2(by[0].unwrap_or(0.0), by[1].unwrap_or(0.0)));
    let mut guides = Vec::new();
    for axis in (0..2).filter(|&i| by[i].is_some()) {
        guides.extend(line(&there, others, axis).or_else(|| gaps(&there, others, axis)));
    }
    (by, guides)
}

fn stops(area: &Area, axis: usize) -> [f32; 3] {
    [area.min[axis], area.middle()[axis], area.max[axis]]
}

fn nearest(area: &Area, others: &[Area], reach: f32, axis: usize) -> Option<f32> {
    let mut best: Option<f32> = None;
    let mut offer = |by: f32| {
        if by.abs() <= reach && best.is_none_or(|b| by.abs() < b.abs() - 1e-4) {
            best = Some(by);
        }
    };
    for other in others {
        let to = stops(other, axis);
        let from = stops(area, axis);
        // Middles to middles, edges to edges: more would catch everywhere.
        offer(to[1] - from[1]);
        for (a, b) in [(0, 0), (0, 2), (2, 0), (2, 2)] {
            offer(to[a] - from[b]);
        }
    }
    for by in gap_offers(area, others, axis) {
        offer(by);
    }
    best
}

/// The two nearest in the row of `area` on one side of it, nearest first.
fn row(area: &Area, others: &[Area], axis: usize, after: bool) -> [Option<Area>; 2] {
    let mut near: [Option<Area>; 2] = [None, None];
    let distance = |other: &Area| {
        if after {
            other.min[axis] - area.max[axis]
        } else {
            area.min[axis] - other.max[axis]
        }
    };
    let half = (area.max[axis] - area.min[axis]) / 2.0;
    for other in others.iter().filter(|o| o.is_beside(area, axis)) {
        if distance(other) < -half {
            continue;
        }
        if near[0].is_none_or(|n| distance(other) < distance(&n)) {
            near = [Some(*other), near[0]];
        } else if near[1].is_none_or(|n| distance(other) < distance(&n)) {
            near[1] = Some(*other);
        }
    }
    near
}

fn gap_offers(area: &Area, others: &[Area], axis: usize) -> Vec<f32> {
    let (before, after) = (row(area, others, axis, false), row(area, others, axis, true));
    let mut offers = Vec::new();
    if let (Some(a), Some(b)) = (before[0], after[0]) {
        // In the middle between its neighbours.
        offers.push((a.max[axis] + b.min[axis]) / 2.0 - area.middle()[axis]);
    }
    if let [Some(a), Some(b)] = before {
        let gap = a.min[axis] - b.max[axis];
        if gap > 0.0 {
            offers.push(a.max[axis] + gap - area.min[axis]);
        }
    }
    if let [Some(a), Some(b)] = after {
        let gap = b.min[axis] - a.max[axis];
        if gap > 0.0 {
            offers.push(a.min[axis] - gap - area.max[axis]);
        }
    }
    offers
}

/// Close enough to be the same place, whatever the size of the level.
fn same(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3 * (1.0 + a.abs() * 1e-3)
}

fn line(area: &Area, others: &[Area], axis: usize) -> Option<Guide> {
    let across = 1 - axis;
    for (i, from) in [(1, 1), (0, 0), (2, 2), (0, 2), (2, 0)] {
        let at = stops(area, axis)[from];
        let mut on = others.iter().filter(|o| same(stops(o, axis)[i], at)).peekable();
        if on.peek().is_some() {
            let (mut low, mut high) = (area.min[across], area.max[across]);
            for other in on {
                low = low.min(other.min[across]);
                high = high.max(other.max[across]);
            }
            return Some(Guide::Line {
                axis,
                at,
                from: low,
                to: high,
            });
        }
    }
    None
}

fn gaps(area: &Area, others: &[Area], axis: usize) -> Option<Guide> {
    let (before, after) = (row(area, others, axis, false), row(area, others, axis, true));
    let between = |a: &Area, b: &Area| [a.max[axis], b.min[axis]];
    let mut pairs = Vec::new();
    if let (Some(a), Some(b)) = (before[0], after[0]) {
        pairs.push([between(&a, area), between(area, &b)]);
    }
    if let [Some(a), Some(b)] = before {
        pairs.push([between(&b, &a), between(&a, area)]);
    }
    if let [Some(a), Some(b)] = after {
        pairs.push([between(area, &a), between(&a, &b)]);
    }
    let gaps = pairs.into_iter().find(|[a, b]| same(a[1] - a[0], b[1] - b[0]))?;
    Some(Guide::Gaps {
        axis,
        gaps,
        across: area.middle()[1 - axis],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(x: f32, y: f32) -> Area {
        Area {
            min: vec2(x, y),
            max: vec2(x + 10.0, y + 10.0),
        }
    }

    #[test]
    fn edges_meet_and_middles_line_up_within_reach_only() {
        let others = [tile(0.0, 0.0)];
        let (by, guides) = line_up(tile(12.0, 1.0), &others, 3.0, [true; 2]);
        assert_eq!(by, [Some(-2.0), Some(-1.0)], "flush beside it, tops level");
        assert_eq!(guides.len(), 2);
        assert_eq!(
            line_up(tile(12.0, 1.0), &others, 3.0, [false, true]).0,
            [None, Some(-1.0)]
        );
        assert_eq!(
            line_up(tile(30.0, 40.0), &others, 3.0, [true; 2]),
            ([None, None], Vec::new())
        );
    }

    #[test]
    fn a_third_tile_keeps_the_gap_of_the_first_two() {
        let others = [tile(0.0, 0.0), tile(24.0, 0.0)];
        let (by, guides) = line_up(tile(47.0, 5.0), &others, 2.0, [true, false]);
        assert_eq!(by, [Some(1.0), None], "14 apart, as they are");
        let gaps = [[10.0, 24.0], [34.0, 48.0]];
        assert!(matches!(guides[..], [Guide::Gaps { axis: 0, gaps: g, .. }] if g == gaps));
        let far = [tile(0.0, 0.0), tile(61.0, 0.0)];
        let (by, _) = line_up(tile(30.0, 5.0), &far, 1.0, [true, false]);
        assert_eq!(by, [Some(0.5), None], "in the middle of two");
    }
}
