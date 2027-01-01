//! Where a blend by two values puts its points: split into triangles, so that
//! a value is mixed from the three points around it and from no other.

use glam::{DVec2, Vec2};

/// The triangles between points, and the edge around them.
#[derive(Debug, Clone, Default)]
#[doc(hidden)]
pub struct Field {
    points: Vec<DVec2>,
    /// Corners in the order of the points, which poses are mixed in.
    triangles: Vec<[usize; 3]>,
    /// The sides with nothing beyond them. Without triangles, the pieces of
    /// the line that the points lie on.
    edges: Vec<[usize; 2]>,
}

/// How much `c` lies to the left of the way from `a` to `b`: the sine of the
/// angle there, so that it means the same for small and large numbers.
fn left(a: DVec2, b: DVec2, c: DVec2) -> f64 {
    let (ab, ac) = (b - a, c - a);
    let long = ab.length() * ac.length();
    if long > 0.0 { ab.perp_dot(ac) / long } else { 0.0 }
}

/// Points off a line by less than this are on it. Typed numbers are rounded.
const STRAIGHT: f64 = 1e-6;

impl Field {
    /// The field of `points`. Of several in one place the first counts.
    #[must_use]
    pub fn new(points: &[Vec2]) -> Self {
        let points: Vec<DVec2> = points.iter().map(|p| p.as_dvec2()).collect();
        let mut order: Vec<usize> = (0..points.len()).collect();
        let by_place = |&a: &usize, &b: &usize| {
            let (a, b) = (points[a], points[b]);
            a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y))
        };
        order.sort_by(by_place);
        order.dedup_by(|b, a| points[*a] == points[*b]);
        let (triangles, edges) = match order[..] {
            [] => (Vec::new(), Vec::new()),
            [one] => (Vec::new(), vec![[one, one]]),
            _ => split(&points, &order),
        };
        let triangles = flipped(&points, triangles).into_iter().map(|mut t| {
            t.sort_unstable();
            t
        });
        Self {
            triangles: triangles.collect(),
            edges,
            points,
        }
    }

    /// The triangles, as the numbers of their corners.
    #[must_use]
    pub fn triangles(&self) -> &[[usize; 3]] {
        &self.triangles
    }

    /// The edge around them, or the line that the points lie on.
    #[must_use]
    pub fn edges(&self) -> &[[usize; 2]] {
        &self.edges
    }

    /// How much of which point `at` is mixed from: of the corners of the
    /// triangle it is in, and outside of all of the ends of the nearest edge.
    /// The shares add up to 1, and change without a jump.
    pub fn shares(&self, at: Vec2, mut with: impl FnMut(usize, f32)) {
        let at = at.as_dvec2();
        for t in &self.triangles {
            let [a, b, c] = t.map(|i| self.points[i]);
            let whole = (b - a).perp_dot(c - a);
            let of = [
                (b - at).perp_dot(c - at),
                (c - at).perp_dot(a - at),
                (a - at).perp_dot(b - at),
            ];
            let of = of.map(|part| part / whole);
            if of.iter().all(|&share| share >= 0.0) {
                let sum: f64 = of.iter().sum();
                for (&i, share) in t.iter().zip(of) {
                    if share > 0.0 {
                        with(i, (share / sum) as f32);
                    }
                }
                return;
            }
        }
        let mut best: Option<(f64, [usize; 2], f64)> = None;
        for &[i, k] in &self.edges {
            let (a, b) = (self.points[i], self.points[k]);
            let along = (b - a).length_squared();
            let part = if along > 0.0 {
                ((at - a).dot(b - a) / along).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let far = at.distance_squared(a + (b - a) * part);
            if best.is_none_or(|(least, ..)| far < least) {
                best = Some((far, [i, k], part));
            }
        }
        let Some((_, [i, k], part)) = best else { return };
        for (i, share) in
            [(i.min(k), i < k), (i.max(k), i >= k)].map(|(n, first)| (n, if first { 1.0 - part } else { part }))
        {
            if share > 0.0 {
                with(i, share as f32);
            }
        }
    }
}

/// Splits `points`, taken in `order` from left to right, into triangles that
/// turn left. Also the edge around them.
fn split(points: &[DVec2], order: &[usize]) -> (Vec<[usize; 3]>, Vec<[usize; 2]>) {
    let side = |a: usize, b: usize, c: usize| left(points[a], points[b], points[c]);
    let (first, last) = (order[0], order[1]);
    let Some(off) = (2..order.len()).find(|&i| side(first, last, order[i]).abs() > STRAIGHT) else {
        return (Vec::new(), order.windows(2).map(|w| [w[0], w[1]]).collect());
    };
    // Those before lie on a line: a fan from the first one beside it.
    let (line, tip) = (&order[..off], order[off]);
    let mut around = line.to_vec();
    if side(first, last, tip) < 0.0 {
        around.reverse();
    }
    let mut triangles: Vec<[usize; 3]> = around.windows(2).map(|w| [w[0], w[1], tip]).collect();
    around.push(tip);
    for &new in &order[off + 1..] {
        // It lies outside. The sides it sees follow each other.
        let n = around.len();
        let of = |i: usize| side(around[i % n], around[(i + 1) % n], new);
        let sees = |i: usize| of(i) < -STRAIGHT;
        let some = (0..n)
            .find(|&i| sees(i) && !sees(i + n - 1))
            .or_else(|| (0..n).min_by(|&a, &b| of(a).total_cmp(&of(b))))
            .unwrap_or(0);
        let mut count = 1;
        while count < n - 1 && sees(some + count) {
            count += 1;
        }
        for i in some..some + count {
            triangles.push([around[(i + 1) % n], around[i % n], new]);
        }
        // From the far end of what it sees round to the near one.
        let mut next: Vec<usize> = (some + count..=some + n).map(|i| around[i % n]).collect();
        next.push(new);
        around = next;
    }
    let edges = (0..around.len()).map(|i| [around[i], around[(i + 1) % around.len()]]);
    (triangles, edges.collect())
}

/// The same triangles with sides turned until none is longer and thinner than
/// it has to be: no point lies in the circle around another triangle.
fn flipped(points: &[DVec2], mut triangles: Vec<[usize; 3]>) -> Vec<[usize; 3]> {
    use std::collections::BTreeMap;
    let most = points.len() * points.len();
    let mut turns = 0;
    loop {
        let mut beside: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        for (i, t) in triangles.iter().enumerate() {
            for k in 0..3 {
                beside.insert((t[k], t[(k + 1) % 3]), i);
            }
        }
        let mut changed = vec![false; triangles.len()];
        let before = turns;
        for (&(a, b), &i) in &beside {
            let Some(&j) = beside.get(&(b, a)) else { continue };
            if a > b || changed[i] || changed[j] || turns >= most {
                continue;
            }
            let over = |t: [usize; 3]| t.into_iter().find(|&p| p != a && p != b);
            let (Some(c), Some(d)) = (over(triangles[i]), over(triangles[j])) else {
                continue;
            };
            let [pa, pb, pc, pd] = [a, b, c, d].map(|i| points[i]);
            // The other way round both have to be triangles still.
            if left(pc, pd, pb) <= STRAIGHT || left(pd, pc, pa) <= STRAIGHT {
                continue;
            }
            // Two angles over the side of more than half a turn together.
            let angle = |at: DVec2| (pa - at).angle_to(pb - at).abs();
            if angle(pc) + angle(pd) > std::f64::consts::PI + 1e-6 {
                (triangles[i], triangles[j]) = ([c, d, b], [d, c, a]);
                (changed[i], changed[j]) = (true, true);
                turns += 1;
            }
        }
        if turns == before {
            return triangles;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::vec2;

    fn shares(field: &Field, at: Vec2) -> Vec<(usize, f32)> {
        let mut out = Vec::new();
        field.shares(at, |i, share| out.push((i, share)));
        out
    }

    const WALKS: [Vec2; 5] = [Vec2::ZERO, Vec2::Y, Vec2::NEG_Y, Vec2::NEG_X, Vec2::X];

    #[test]
    fn only_the_points_around_a_value_count() {
        let field = Field::new(&WALKS);
        assert_eq!(field.triangles().len(), 4);
        assert_eq!(field.edges().len(), 4);
        assert_eq!(shares(&field, vec2(0.0, 0.5)), [(0, 0.5), (1, 0.5)]);
        assert_eq!(shares(&field, vec2(0.25, 0.25)), [(0, 0.5), (1, 0.25), (4, 0.25)]);
        for (i, at) in WALKS.into_iter().enumerate() {
            assert_eq!(shares(&field, at), [(i, 1.0)]);
        }
        // Outside: the nearest spot of the edge.
        assert_eq!(shares(&field, vec2(0.0, 7.0)), [(1, 1.0)]);
        assert_eq!(shares(&field, vec2(3.0, 3.0)), [(1, 0.5), (4, 0.5)]);
    }

    #[test]
    fn points_on_a_line_mix_along_it_and_one_is_itself() {
        let line = Field::new(&[vec2(2.0, 4.0), vec2(0.0, 0.0), vec2(1.0, 2.0), vec2(1.0, 2.0)]);
        assert!(line.triangles().is_empty());
        assert_eq!(shares(&line, vec2(0.5, 1.0)), [(1, 0.5), (2, 0.5)]);
        assert_eq!(shares(&line, vec2(9.0, 9.0)), [(0, 1.0)]);
        assert_eq!(shares(&Field::new(&[Vec2::ONE]), Vec2::ZERO), [(0, 1.0)]);
        assert_eq!(shares(&Field::new(&[Vec2::ONE; 3]), Vec2::ZERO), [(0, 1.0)]);
        assert!(shares(&Field::default(), Vec2::ZERO).is_empty());
    }

    /// Fields of every kind, and steps across all of them: the shares never
    /// jump, never leave a gap and add up to one.
    #[test]
    fn shares_change_without_a_jump() {
        let mut seed = 7u32;
        let mut random = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as f32 / 65_536.0 * 2.0 - 1.0
        };
        let mut all = vec![
            WALKS.to_vec(),
            // A walk and a run each way, and a grid: many on one line.
            WALKS.into_iter().chain(WALKS[1..].iter().map(|p| *p * 2.0)).collect(),
            (0..9)
                .map(|i| vec2((i % 3) as f32, (i / 3) as f32) * 0.5 - 0.5)
                .collect(),
        ];
        all.extend((3..12).map(|n| (0..n).map(|_| vec2(random(), random())).collect()));
        for points in all {
            let field = Field::new(&points);
            let n = points.len();
            // Every point is a corner, and the triangles fill what is inside
            // the edge exactly once.
            let corner = |i: &usize| points[*i].as_dvec2();
            let filled: f64 = field
                .triangles()
                .iter()
                .map(|t| {
                    let [a, b, c] = [0, 1, 2].map(|k| corner(&t[k]));
                    (b - a).perp_dot(c - a).abs()
                })
                .sum();
            let inside: f64 = field.edges().iter().map(|[a, b]| corner(a).perp_dot(corner(b))).sum();
            assert!((filled - inside).abs() < 1e-9, "{points:?}: {filled} of {inside}");
            assert!(
                (0..n).all(|i| field.triangles().iter().any(|t| t.contains(&i))),
                "{points:?}"
            );
            // A share goes from 0 to 1 over the height of a triangle, or along
            // an edge: no step may change one by more than that.
            let heights = field.triangles().iter().map(|t| {
                let [a, b, c] = [0, 1, 2].map(|k| corner(&t[k]));
                let long = (b - a).length().max((c - b).length()).max((a - c).length());
                (b - a).perp_dot(c - a).abs() / long
            });
            let edges = field.edges().iter().map(|[a, b]| corner(a).distance(corner(b)));
            let thinnest = heights.chain(edges).fold(f64::INFINITY, f64::min) as f32;
            let mut before: Option<(Vec2, Vec<f32>)> = None;
            for step in 0..40_000 {
                // A way that crosses everything many times.
                let t = step as f32 * 0.001;
                let at = vec2((t * 1.3).sin(), (t * 0.9).cos()) * 2.2;
                let mut now = vec![0.0; n];
                field.shares(at, |i, share| now[i] += share);
                assert!((now.iter().sum::<f32>() - 1.0).abs() < 1e-5);
                if let Some((from, before)) = before {
                    let most = (0..n).map(|i| (now[i] - before[i]).abs()).fold(0.0, f32::max);
                    let may = at.distance(from) / thinnest * 1.01 + 1e-4;
                    assert!(most <= may, "{points:?} at {at}: {most}, not {may}");
                }
                before = Some((at, now));
            }
        }
    }
}
