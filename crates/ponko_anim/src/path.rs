//! Lines and curves through points: [`Path`]. What goes along one in a game
//! (`PathFollower`) is in the engine's `src/path.rs`.

use std::sync::OnceLock;

use glam::{Vec2, Vec3};
use ponko_ecs::Component;
use serde::{Deserialize, Serialize};

use ponko_base::curve::smooth_line;

pub use ponko_base::curve::PathEnd;

/// Straight pieces that stand for the curve between two points.
const PIECES: u32 = 24;

/// How a [`Path`] goes from one point to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PathCurve {
    /// Straight, with corners at the points.
    Straight,
    /// In a smooth curve through all points.
    #[default]
    Smooth,
    /// As the handles of the points say (a Bézier curve): it leaves a point
    /// towards the second one and comes to it from the first. Without
    /// handles, a point is a corner.
    Handles,
}

/// A place in 2D or 3D: a [`Vec2`] or a [`Vec3`], for the functions of
/// [`Path`].
pub trait PathPlace {
    /// The place, with `z` 0 in 2D.
    fn place(self) -> Vec3;
}

impl PathPlace for Vec2 {
    fn place(self) -> Vec3 {
        self.extend(0.0)
    }
}

impl PathPlace for Vec3 {
    fn place(self) -> Vec3 {
        self
    }
}

/// A place on a [`Path`]: what [`Path::at`] and [`Path::nearest`] give.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PathSpot {
    /// Where it is. In 2D, `z` is 0: `spot.position.truncate()`.
    pub position: Vec3,
    /// Which way the path goes there, 1 long; zero for a path of one point.
    pub direction: Vec3,
    /// How far along the path it is.
    pub distance: f32,
}

/// The path as it is walked: many short straight pieces.
#[derive(Clone, Debug, Default)]
struct Line {
    points: Vec<Vec3>,
    /// The way the path goes at each point.
    directions: Vec<Vec3>,
    /// How far along each is.
    distances: Vec<f32>,
    /// Which of them each point of the path is.
    own: Vec<usize>,
}

/// A line or a curve through points, in 2D or 3D: a patrol, a lane, a
/// racing line, a camera's ride. Distances along it are true lengths, so
/// whatever goes along it goes at an even speed.
///
/// ```
/// # use ponko_anim::ponko;
/// use ponko::prelude::*;
/// let path = Path::straight([vec2(0.0, 0.0), vec2(100.0, 0.0), vec2(100.0, 50.0)]);
/// assert_eq!(path.length(), 150.0);
/// let spot = path.at(120.0);
/// assert_eq!(spot.position.truncate(), vec2(100.0, 20.0));
/// assert_eq!(spot.direction.truncate(), vec2(0.0, 1.0));
/// // How far somebody has come along it.
/// assert_eq!(path.nearest(vec2(40.0, 8.0)).distance, 40.0);
/// ```
///
/// On an entity its points are relative to the entity's transform, and a
/// `PathFollower` has others go along it. The editor draws them: **Add >
/// Path**. A line of a Tiled map becomes one too.
///
/// Reflected as `Path`, so levels, prefabs and saves can have it.
#[derive(Clone, Debug, Default, Component, Serialize, Deserialize)]
#[serde(default)]
pub struct Path {
    /// The points it goes through.
    points: Vec<Vec3>,
    /// How it goes from one to the next.
    curve: PathCurve,
    /// For [`PathCurve::Handles`], two for each point, relative to it:
    /// towards the point before, and towards the next. A point past the end
    /// of this list has some that make it smooth.
    handles: Vec<[Vec3; 2]>,
    /// Whether it goes on from the last point to the first.
    closed: bool,
    #[serde(skip)]
    line: OnceLock<Line>,
}

impl PartialEq for Path {
    fn eq(&self, other: &Self) -> bool {
        let of = |path: &Self| (path.curve, path.closed);
        self.points == other.points && self.handles == other.handles && of(self) == of(other)
    }
}

impl Path {
    /// Straight lines through `points`.
    pub fn straight<P: PathPlace>(points: impl IntoIterator<Item = P>) -> Self {
        Self::new(points, PathCurve::Straight)
    }

    /// A smooth curve through `points`.
    pub fn smooth<P: PathPlace>(points: impl IntoIterator<Item = P>) -> Self {
        Self::new(points, PathCurve::Smooth)
    }

    /// A curve through points with two handles each, relative to the point:
    /// `[before, point, after]`. It is what drawing programs call a Bézier
    /// curve.
    pub fn with_handles<P: PathPlace>(points: impl IntoIterator<Item = [P; 3]>) -> Self {
        let mut path = Self::new::<Vec3>([], PathCurve::Handles);
        for [before, point, after] in points {
            path.points.push(point.place());
            path.handles.push([before.place(), after.place()]);
        }
        path
    }

    fn new<P: PathPlace>(points: impl IntoIterator<Item = P>, curve: PathCurve) -> Self {
        Self {
            points: points.into_iter().map(PathPlace::place).collect(),
            curve,
            ..Self::default()
        }
    }

    /// The same path, going on from its last point to the first.
    #[must_use]
    pub fn closed(mut self) -> Self {
        self.closed = true;
        self.line = OnceLock::new();
        self
    }

    /// Whether it goes on from its last point to the first.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// The points it goes through.
    #[must_use]
    pub fn points(&self) -> &[Vec3] {
        &self.points
    }

    /// Has it go through other points; those with handles lose them.
    pub fn set_points<P: PathPlace>(&mut self, points: impl IntoIterator<Item = P>) {
        self.points = points.into_iter().map(PathPlace::place).collect();
        self.handles.clear();
        self.line = OnceLock::new();
    }

    /// The handles of point `i`, relative to it: towards the point before and
    /// towards the next. Those of a path that was made without are what
    /// would make it smooth.
    #[must_use]
    pub fn handles(&self, i: usize) -> [Vec3; 2] {
        if let Some(&handles) = self.handles.get(i) {
            return handles;
        }
        let Some(&here) = self.points.get(i) else {
            return [Vec3::ZERO; 2];
        };
        let n = self.points.len();
        let next = |by: usize| {
            let open = if by == 1 { i + 1 < n } else { i > 0 };
            (self.closed || open).then(|| self.points[(i + by) % n])
        };
        let (before, after) = (next(n - 1), next(1));
        let along = (after.unwrap_or(here) - before.unwrap_or(here)).normalize_or_zero();
        let far = |to: Option<Vec3>| to.map_or(0.0, |to| to.distance(here) / 3.0);
        [-along * far(before), along * far(after)]
    }

    /// How it goes from one point to the next.
    #[must_use]
    pub fn curve(&self) -> PathCurve {
        self.curve
    }

    /// How long it is.
    #[must_use]
    pub fn length(&self) -> f32 {
        self.walked().distances.last().copied().unwrap_or(0.0)
    }

    /// How far along it its point number `i` is: a station of a train line,
    /// a camera's stop. `None` if there is no such point.
    ///
    /// ```
    /// # use ponko_anim::ponko;
    /// use ponko::prelude::*;
    /// let line = Path::straight([vec2(0.0, 0.0), vec2(30.0, 0.0), vec2(30.0, 80.0)]);
    /// assert_eq!(line.distance_of(1), Some(30.0));
    /// assert_eq!(line.distance_of(3), None);
    /// ```
    #[must_use]
    pub fn distance_of(&self, i: usize) -> Option<f32> {
        let line = self.walked();
        line.distances.get(*line.own.get(i)?).copied()
    }

    /// The place `distance` along it. Before its start and past its end a
    /// closed path goes on round, an open one stays at the end.
    #[must_use]
    pub fn at(&self, distance: f32) -> PathSpot {
        let line = self.walked();
        let (Some(&first), length) = (line.points.first(), self.length()) else {
            return PathSpot::default();
        };
        if length <= 0.0 || !distance.is_finite() {
            return PathSpot {
                position: first,
                ..PathSpot::default()
            };
        }
        let distance = if self.closed {
            distance.rem_euclid(length)
        } else {
            distance.clamp(0.0, length)
        };
        let next = line
            .distances
            .partition_point(|&d| d <= distance)
            .clamp(1, line.points.len() - 1);
        self.between(line, next - 1, distance)
    }

    /// The place `distance` along it, on the piece that begins at `i`.
    fn between(&self, line: &Line, i: usize, distance: f32) -> PathSpot {
        let (a, b) = (line.distances[i], line.distances[i + 1]);
        let part = if b > a { (distance - a) / (b - a) } else { 0.0 };
        let direction = if self.curve == PathCurve::Straight {
            line.points[i + 1] - line.points[i]
        } else {
            line.directions[i].lerp(line.directions[i + 1], part)
        };
        PathSpot {
            position: line.points[i].lerp(line.points[i + 1], part),
            direction: direction.normalize_or_zero(),
            distance,
        }
    }

    /// The place on it that is nearest to `to`: how far a racer has come, or
    /// where a guard gets back on its round.
    #[must_use]
    pub fn nearest(&self, to: impl PathPlace) -> PathSpot {
        let (to, line) = (to.place(), self.walked());
        let mut best = (f32::INFINITY, PathSpot::default());
        for (i, w) in line.points.windows(2).enumerate() {
            let along = w[1] - w[0];
            let part = ((to - w[0]).dot(along) / along.length_squared()).clamp(0.0, 1.0);
            let far = to.distance_squared(w[0] + along * part);
            if far < best.0 {
                let (a, b) = (line.distances[i], line.distances[i + 1]);
                best = (far, self.between(line, i, a + (b - a) * part));
            }
        }
        if best.0.is_finite() { best.1 } else { self.at(0.0) }
    }

    /// The path as a line of short straight pieces: for
    /// `MeshData::sweep`, which makes a
    /// road of it, for the lanes of instances, or to draw it. A closed path
    /// doesn't come back to its first point here.
    #[must_use]
    pub fn line(&self) -> Vec<Vec3> {
        let mut points = self.walked().points.clone();
        if self.closed && points.len() > 1 {
            points.pop();
        }
        points
    }

    /// The path with each of its points put where `to` says: the path of an
    /// entity as it is in the world, or one turned or made bigger.
    ///
    /// ```
    /// # use ponko_anim::ponko;
    /// use ponko::prelude::*;
    /// let path = Path::straight([vec2(0.0, 0.0), vec2(10.0, 0.0)]);
    /// let above = path.map(|p| p + vec3(0.0, -5.0, 0.0));
    /// assert_eq!(above.at(4.0).position, vec3(4.0, -5.0, 0.0));
    /// ```
    #[must_use]
    pub fn map(&self, to: impl Fn(Vec3) -> Vec3) -> Self {
        let points: Vec<Vec3> = self.points.iter().map(|&p| to(p)).collect();
        let handles = self.handles.iter().zip(&self.points).zip(&points);
        Self {
            handles: handles
                .map(|((around, &was), &is)| around.map(|h| to(was + h) - is))
                .collect(),
            points,
            curve: self.curve,
            closed: self.closed,
            line: OnceLock::new(),
        }
    }

    fn walked(&self) -> &Line {
        self.line.get_or_init(|| self.walk())
    }

    fn walk(&self) -> Line {
        let mut own: Vec<(Vec3, [Vec3; 2])> = Vec::with_capacity(self.points.len() + 1);
        // Which of these each point is: twice the same place has no
        // direction, and one that is nowhere is passed by.
        let mut which = Vec::with_capacity(self.points.len());
        for (i, &point) in self.points.iter().enumerate() {
            let handles = self.handles(i);
            let new = own.last().is_none_or(|last: &(Vec3, _)| last.0 != point);
            if point.is_finite() && new {
                own.push((point, handles));
            }
            which.push(own.len().saturating_sub(1));
        }
        if self.closed && own.len() > 2 && own[0].0 == own[own.len() - 1].0 {
            own.pop();
        }
        let spans = if own.len() < 2 {
            0
        } else {
            own.len() - usize::from(!self.closed)
        };
        let mut points: Vec<Vec3> = Vec::new();
        let mut starts = Vec::with_capacity(own.len() + 1);
        let smooth = if self.curve == PathCurve::Smooth && own.len() > 2 {
            let through: Vec<Vec3> = own.iter().map(|(point, _)| *point).collect();
            smooth_line(&through, self.closed, PIECES)
        } else {
            Vec::new()
        };
        for i in 0..spans {
            let ((a, [_, after]), (b, [before, _])) = (own[i], own[(i + 1) % own.len()]);
            starts.push(points.len());
            points.push(a);
            let straight = after == Vec3::ZERO && before == Vec3::ZERO;
            for n in 1..PIECES as usize {
                let next = match self.curve {
                    PathCurve::Smooth if !smooth.is_empty() => smooth[i * PIECES as usize + n],
                    PathCurve::Handles if !straight => bezier([a, a + after, b + before, b], n as f32 / PIECES as f32),
                    _ => break,
                };
                if points.last() != Some(&next) {
                    points.push(next);
                }
            }
        }
        starts.push(points.len());
        points.extend(
            own.get(if self.closed { 0 } else { own.len().saturating_sub(1) })
                .map(|(p, _)| *p),
        );
        // Around and around, the last point is the first again.
        let own = which.iter().map(|&i| starts[i.min(starts.len() - 1)]).collect();
        let mut distances = vec![0.0; points.len()];
        for i in 1..points.len() {
            distances[i] = distances[i - 1] + points[i].distance(points[i - 1]);
        }
        let way = |i: usize| (points[i + 1] - points[i]).normalize_or_zero();
        let last = points.len().saturating_sub(1);
        let directions = (0..points.len())
            .map(|i| match i {
                _ if last == 0 => Vec3::ZERO,
                0 if !self.closed => way(0),
                _ if i == last && !self.closed => way(last - 1),
                0 => (way(0) + way(last - 1)).normalize_or_zero(),
                _ if i == last => (way(0) + way(last - 1)).normalize_or_zero(),
                _ => (way(i) + way(i - 1)).normalize_or_zero(),
            })
            .collect();
        Line {
            points,
            directions,
            distances,
            own,
        }
    }
}

/// The place `t` of the way along a Bézier curve.
fn bezier([a, b, c, d]: [Vec3; 4], t: f32) -> Vec3 {
    let u = 1.0 - t;
    a * (u * u * u) + b * (3.0 * u * u * t) + c * (3.0 * u * t * t) + d * (t * t * t)
}
