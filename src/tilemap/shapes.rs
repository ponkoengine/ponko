//! Colliders from the shapes drawn in a level editor: any polygon, ellipse or
//! line as convex pieces small enough for a [`Collider`].

use glam::{Affine2, Vec2};

use super::{LevelObject, ObjectShape};
use crate::camera::Rect;
use crate::d2::Transform;
use crate::physics::{Collider, MAX_POLYGON_POINTS};

/// The most corners a drawn polygon or line may have.
const MAX_CORNERS: usize = 256;

/// How many corners a stretched ellipse gets: its edge is less than 1 % of
/// its radius away from the drawn one.
const ELLIPSE_CORNERS: usize = 24;

/// Half the thickness of a drawn line, in level pixels.
const LINE_RADIUS: f32 = 0.5;

/// A drawn shape cut into what colliders can be. Cut once, then placed for
/// every tile that has it.
#[derive(Clone, Debug)]
pub(super) enum Piece {
    /// Four corners in order.
    Quad([Vec2; 4]),
    /// The center and the two half axes.
    Ellipse(Vec2, Vec2, Vec2),
    /// A convex polygon with at most [`MAX_POLYGON_POINTS`] corners.
    Convex(Vec<Vec2>),
    /// A piece of a line.
    Line(Vec2, Vec2),
}

/// A piece where it is in the level.
pub(super) enum Placed {
    /// An upright rectangle: those side by side can be joined.
    Rect(Rect),
    Other(Transform, Collider),
}

impl Placed {
    pub(super) fn body(self) -> (Transform, Collider) {
        match self {
            Self::Rect(r) => (Transform::at((r.min + r.max) * 0.5), Collider::rect(r.max - r.min)),
            Self::Other(transform, collider) => (transform, collider),
        }
    }
}

/// Cuts `shape` into pieces, in the pixels its position is in. Says why it
/// can't be a collider if it can't. A point has no pieces.
pub(super) fn cut(shape: &LevelObject) -> Result<Vec<Piece>, String> {
    let place = Affine2::from_angle_translation(shape.rotation, shape.position);
    if !place.is_finite() || !shape.size.is_finite() {
        return Err("its numbers are too large".into());
    }
    let half = shape.size * 0.5;
    let corners = |points: &[Vec2], least: usize| -> Result<Vec<Vec2>, String> {
        if points.len() > MAX_CORNERS {
            return Err(format!(
                "it has {} corners, more than {MAX_CORNERS}; draw it as several",
                points.len()
            ));
        }
        let mut out: Vec<Vec2> = points.iter().map(|&p| place.transform_point2(p)).collect();
        if out.iter().any(|p| !p.is_finite()) {
            return Err("its numbers are too large".into());
        }
        out.dedup_by(|a, b| a.distance_squared(*b) < 1e-6);
        if out.len() < least {
            return Err(format!("it has fewer than {least} corners"));
        }
        Ok(out)
    };
    match &shape.shape {
        ObjectShape::Point => Ok(Vec::new()),
        ObjectShape::Rect | ObjectShape::Ellipse if half.min_element() <= 0.0 => Err("it has no size".into()),
        ObjectShape::Rect => {
            let corner = |x: f32, y: f32| place.transform_point2(Vec2::new(x, y) * half);
            let quad = [
                corner(-1.0, -1.0),
                corner(1.0, -1.0),
                corner(1.0, 1.0),
                corner(-1.0, 1.0),
            ];
            Ok(vec![Piece::Quad(quad)])
        }
        ObjectShape::Ellipse => Ok(vec![Piece::Ellipse(
            place.translation,
            place.matrix2.x_axis * half.x,
            place.matrix2.y_axis * half.y,
        )]),
        ObjectShape::Polygon(points) => Ok(convex_pieces(corners(points, 3)?)?
            .into_iter()
            .map(Piece::Convex)
            .collect()),
        ObjectShape::Polyline(points) => Ok(corners(points, 2)?
            .windows(2)
            .map(|w| Piece::Line(w[0], w[1]))
            .collect()),
    }
}

impl Piece {
    /// The piece moved, flipped and stretched by `to`: one collider, or a
    /// few for a stretched ellipse.
    pub(super) fn place(&self, to: &Affine2, out: &mut Vec<Placed>) {
        match self {
            Piece::Quad(corners) => {
                let c = corners.map(|p| to.transform_point2(p));
                let (min, max) = c[1..].iter().fold((c[0], c[0]), |(lo, hi), &p| (lo.min(p), hi.max(p)));
                // Upright: every corner is one of the rectangle's own.
                let near = |v: f32, a: f32, b: f32| (v - a).abs().min((v - b).abs()) < 1e-3;
                if c.iter().all(|p| near(p.x, min.x, max.x) && near(p.y, min.y, max.y)) {
                    out.push(Placed::Rect(Rect { min, max }));
                } else {
                    out.extend(polygon(&c));
                }
            }
            Piece::Ellipse(center, a, b) => {
                let center = to.transform_point2(*center);
                let (a, b) = (to.transform_vector2(*a), to.transform_vector2(*b));
                let r = a.length();
                if (r - b.length()).abs() < 0.01 * r && a.dot(b).abs() < 0.01 * r * r {
                    out.push(Placed::Other(Transform::at(center), Collider::circle(r)));
                    return;
                }
                let corners: Vec<Vec2> = (0..ELLIPSE_CORNERS)
                    .map(|i| {
                        let (sin, cos) =
                            ponko_base::same_maths::sin_cos(i as f32 / ELLIPSE_CORNERS as f32 * std::f32::consts::TAU);
                        center + a * cos + b * sin
                    })
                    .collect();
                out.extend(split_convex(&corners).iter().filter_map(|p| polygon(p)));
            }
            Piece::Convex(points) => {
                let points: Vec<Vec2> = points.iter().map(|&p| to.transform_point2(p)).collect();
                out.extend(polygon(&points));
            }
            Piece::Line(a, b) => {
                let (a, b) = (to.transform_point2(*a), to.transform_point2(*b));
                // A capsule stands upright; its round ends leave no edge
                // where two pieces of the line meet.
                let transform = Transform::at((a + b) * 0.5).rotated(Vec2::Y.angle_to(b - a));
                out.push(Placed::Other(
                    transform,
                    Collider::capsule(a.distance(b) + 2.0 * LINE_RADIUS, LINE_RADIUS),
                ));
            }
        }
    }
}

/// A collider with these corners, in the middle of them; none where the
/// numbers got too large.
fn polygon(corners: &[Vec2]) -> Option<Placed> {
    let center = corners.iter().sum::<Vec2>() / corners.len() as f32;
    if !center.is_finite() {
        return None;
    }
    let around: Vec<Vec2> = corners.iter().map(|&p| p - center).collect();
    Some(Placed::Other(Transform::at(center), Collider::polygon(&around)))
}

/// Twice the area of the triangle `a`, `b`, `c`: positive if they turn the
/// way x turns to y.
fn turn(a: Vec2, b: Vec2, c: Vec2) -> f32 {
    (b - a).perp_dot(c - a)
}

/// A convex polygon with any number of corners in slices small enough for a
/// collider, all from its first corner.
fn split_convex(points: &[Vec2]) -> Vec<Vec<Vec2>> {
    let last = points.len() - 1;
    let mut slices = Vec::new();
    let mut from = 1;
    while from < last {
        let to = (from + MAX_POLYGON_POINTS - 2).min(last);
        let mut slice = vec![points[0]];
        slice.extend_from_slice(&points[from..=to]);
        slices.push(slice);
        from = to;
    }
    slices
}

/// Any polygon that doesn't cross itself as convex ones.
fn convex_pieces(mut points: Vec<Vec2>) -> Result<Vec<Vec<Vec2>>, String> {
    const CROSSES: &str = "its edges cross or touch each other";
    if points[0].distance_squared(points[points.len() - 1]) < 1e-6 {
        points.pop();
    }
    let area: f32 = (1..points.len().saturating_sub(1))
        .map(|i| turn(points[0], points[i], points[i + 1]))
        .sum();
    let extent = points.iter().fold(0.0f32, |m, p| m.max(p.distance_squared(points[0])));
    // Below this a corner lies on the line through its neighbours.
    let flat = extent * 1e-6;
    if area.abs() <= flat {
        return Err("it has no area".into());
    }
    if area < 0.0 {
        points.reverse();
    }
    let n = points.len();
    for i in 0..n {
        for j in i + 2..n {
            if (j + 1) % n == i {
                continue;
            }
            let (a, b, c, d) = (points[i], points[i + 1], points[j], points[(j + 1) % n]);
            if turn(a, b, c) * turn(a, b, d) < 0.0 && turn(c, d, a) * turn(c, d, b) < 0.0 {
                return Err(CROSSES.into());
            }
        }
    }
    let convex = |list: &[Vec2]| {
        let n = list.len();
        (0..n).all(|i| turn(list[i], list[(i + 1) % n], list[(i + 2) % n]) >= -flat)
    };
    if convex(&points) {
        return Ok(split_convex(&points));
    }
    // Cut off one ear after the other: a corner with nothing inside it.
    let mut left = points;
    let mut pieces: Vec<Vec<Vec2>> = Vec::new();
    while left.len() > 2 {
        let n = left.len();
        let ear = (0..n).find(|&i| {
            let (a, b, c) = (left[(i + n - 1) % n], left[i], left[(i + 1) % n]);
            let size = turn(a, b, c);
            size.abs() <= flat
                || size > 0.0
                    && !left.iter().any(|&p| {
                        p != a
                            && p != b
                            && p != c
                            && turn(a, b, p) >= 0.0
                            && turn(b, c, p) >= 0.0
                            && turn(c, a, p) >= 0.0
                    })
        });
        let Some(i) = ear else {
            return Err(CROSSES.into());
        };
        let triangle = [left[(i + n - 1) % n], left[i], left[(i + 1) % n]];
        if turn(triangle[0], triangle[1], triangle[2]) > flat {
            pieces.push(triangle.to_vec());
        }
        left.remove(i);
    }
    // Join pieces that share an edge while they stay convex and small.
    let mut i = 0;
    while i < pieces.len() {
        let joined = (i + 1..pieces.len()).find_map(|j| {
            let both = join(&pieces[i], &pieces[j])?;
            (both.len() <= MAX_POLYGON_POINTS && convex(&both)).then_some((j, both))
        });
        match joined {
            Some((j, both)) => {
                pieces[i] = both;
                pieces.remove(j);
            }
            None => i += 1,
        }
    }
    Ok(pieces)
}

/// Two polygons as one if they share an edge.
fn join(a: &[Vec2], b: &[Vec2]) -> Option<Vec<Vec2>> {
    let (n, m) = (a.len(), b.len());
    for i in 0..n {
        for j in 0..m {
            // Both turn the same way, so they pass the edge in opposite ones.
            if a[i] == b[(j + 1) % m] && a[(i + 1) % n] == b[j] {
                let mut out: Vec<Vec2> = (0..n).map(|k| a[(i + 1 + k) % n]).collect();
                out.extend((2..m).map(|k| b[(j + k) % m]));
                return Some(out);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(points: &[Vec2]) -> f32 {
        (1..points.len() - 1)
            .map(|i| turn(points[0], points[i], points[i + 1]))
            .sum::<f32>()
            * 0.5
    }

    fn checked(points: &[[f32; 2]], pieces: usize) {
        let points: Vec<Vec2> = points.iter().map(|&p| p.into()).collect();
        let whole = area(&points).abs();
        let cut = convex_pieces(points).unwrap();
        assert_eq!(cut.len(), pieces, "{cut:?}");
        assert!(cut.iter().all(|p| p.len() <= MAX_POLYGON_POINTS && area(p) > 0.0));
        let sum: f32 = cut.iter().map(|p| area(p)).sum();
        assert!((sum - whole).abs() < 1e-3 * whole, "{sum} of {whole}");
    }

    #[test]
    fn polygons_are_cut_into_few_convex_pieces_that_cover_them() {
        checked(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]], 1);
        // An L, both ways round.
        let mut l = [
            [0.0, 0.0],
            [20.0, 0.0],
            [20.0, 10.0],
            [10.0, 10.0],
            [10.0, 20.0],
            [0.0, 20.0],
        ];
        checked(&l, 2);
        l.reverse();
        checked(&l, 2);
        let round: Vec<[f32; 2]> = (0..20)
            .map(|i| (Vec2::from_angle(i as f32 / 20.0 * std::f32::consts::TAU) * 50.0).into())
            .collect();
        checked(&round, 3);
    }

    #[test]
    fn a_polygon_that_crosses_itself_or_is_flat_says_so() {
        let bow = [[0.0, 0.0], [10.0, 10.0], [10.0, 0.0], [0.0, 12.0]].map(Vec2::from);
        assert!(convex_pieces(bow.to_vec()).unwrap_err().contains("cross"));
        let line = [[0.0, 0.0], [10.0, 0.0], [20.0, 0.0]].map(Vec2::from);
        assert!(convex_pieces(line.to_vec()).unwrap_err().contains("area"));
    }
}
