//! The handles of the move, turn and scale tools: where they are in the
//! view, which one is under the pointer, and the rays that drag them. A 2D
//! level is a 3D one looked at straight on, so both use the same maths.

use ponko::d3;
use ponko::prelude::*;

/// What a tool does to things.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Move,
    Turn,
    Scale,
}

/// What a drag took hold of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grip {
    /// Along (or, turning, about) axis 0, 1 or 2.
    Axis(usize),
    /// The two axes other than this one.
    Plane(usize),
    /// The middle: every way, or all sizes at once.
    Middle,
    /// The thing itself.
    Thing,
    /// A side (`[1, 0]`) or a corner (`[1, -1]`) of the frame.
    Frame([i8; 2]),
    /// Outside of a corner of the frame: turns.
    Outside,
    /// A corner of the thing, to lay on another.
    Corner(Vec3),
}

/// A ray from `from` along the unit vector `dir`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ray {
    pub from: Vec3,
    pub dir: Vec3,
}

impl Ray {
    pub fn new(from: Vec3, dir: Vec3) -> Self {
        Self {
            from,
            dir: dir.normalize_or(Vec3::NEG_Z),
        }
    }

    /// The camera's ray through point `at` of the view.
    pub fn from_screen(camera: &d3::Camera, at: Vec2) -> Self {
        let (from, dir) = camera.screen_ray(at);
        Self::new(from, dir)
    }

    /// Straight onto point `at` of a 2D level.
    pub fn flat(at: Vec2) -> Self {
        Self::new(at.extend(1.0), Vec3::NEG_Z)
    }

    pub fn at(&self, t: f32) -> Vec3 {
        self.from + self.dir * t
    }

    /// How far along it enters the sphere; `0` when it starts inside,
    /// `None` when it misses or the sphere is behind it.
    pub fn sphere(&self, center: Vec3, radius: f32) -> Option<f32> {
        let to = center - self.from;
        let along = to.dot(self.dir);
        let off = to.length_squared() - along * along;
        let room = radius * radius - off;
        if room < 0.0 || along + room.sqrt() < 0.0 {
            return None;
        }
        Some((along - room.sqrt()).max(0.0))
    }

    /// Where it meets the level ground at `height`; when it points away
    /// from it, the point `fallback` along.
    pub fn ground(&self, height: f32, fallback: f32) -> Vec3 {
        let t = (height - self.from.y) / self.dir.y;
        self.at(if self.dir.y.abs() > 1e-5 && t > 0.0 {
            t
        } else {
            fallback
        })
    }

    /// Where it meets the plane through `origin` with `normal`; `None` for
    /// a plane seen from its side.
    pub fn plane(&self, origin: Vec3, normal: Vec3) -> Option<Vec3> {
        let facing = normal.dot(self.dir);
        let t = normal.dot(origin - self.from) / facing;
        (facing.abs() > 1e-4 && t >= 0.0).then(|| self.at(t))
    }

    /// How far along the line through `origin` in direction `axis` its
    /// point nearest to this ray is; `None` when they are parallel.
    pub fn along(&self, origin: Vec3, axis: Vec3) -> Option<f32> {
        let to = origin - self.from;
        let b = axis.dot(self.dir);
        let room = 1.0 - b * b;
        (room > 1e-5).then(|| (b * to.dot(self.dir) - to.dot(axis)) / room)
    }
}

/// How large a point of the view is in the world at `p`.
pub fn point_size(camera: &d3::Camera, p: Vec3) -> f32 {
    let depth = (p - camera.position).dot(camera.forward()).max(camera.near);
    2.0 * depth * (camera.fov_y * 0.5).tan() / camera.viewport().y.max(1.0)
}

/// From the middle to the tip of an axis, in points.
pub const LENGTH: f32 = 84.0;
/// How near a handle the pointer takes it.
const REACH: f32 = 8.0;
/// How far outside a corner of the frame still turns it.
const OUTSIDE: f32 = 22.0;
/// Points of a ring.
const RING: usize = 48;

/// A frame around things in a 2D level, along two axes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub axes: [Vec2; 2],
    /// Along the axes.
    pub min: Vec2,
    pub max: Vec2,
}

impl Frame {
    /// Around `points`; at least `least` wide and high, so that there is
    /// something to take hold of.
    pub fn around(points: impl IntoIterator<Item = Vec2>, axes: [Vec2; 2], least: f32) -> Option<Self> {
        let (mut min, mut max) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
        for p in points {
            let p = vec2(p.dot(axes[0]), p.dot(axes[1]));
            (min, max) = (min.min(p), max.max(p));
        }
        if !(min.is_finite() && max.is_finite()) {
            return None;
        }
        let room = (Vec2::splat(least) - (max - min)).max(Vec2::ZERO) / 2.0;
        Some(Self {
            axes,
            min: min - room,
            max: max + room,
        })
    }

    /// Its point on `side`: a corner, or the middle of a side.
    pub fn at(&self, side: [i8; 2]) -> Vec2 {
        let along = |i: usize| match side[i] {
            0 => (self.min[i] + self.max[i]) / 2.0,
            s if s < 0 => self.min[i],
            _ => self.max[i],
        };
        self.axes[0] * along(0) + self.axes[1] * along(1)
    }

    pub fn corners(&self) -> [Vec2; 4] {
        CORNERS.map(|c| self.at(c))
    }
}

/// The corners of a frame, around it.
pub const CORNERS: [[i8; 2]; 4] = [[-1, -1], [1, -1], [1, 1], [-1, 1]];
const SIDES: [[i8; 2]; 4] = [[0, -1], [1, 0], [0, 1], [-1, 0]];

/// Where the handles are, in points of the view.
#[derive(Clone, Debug, Default)]
pub struct Handles {
    pub mode: Mode,
    pub center: Vec2,
    /// The tip of each axis, if it can be seen and dragged.
    pub tips: [Option<Vec2>; 3],
    /// The middle of the square between the two axes other than this one.
    pub planes: [Option<Vec2>; 3],
    /// The ring around each axis.
    pub rings: [Vec<Vec2>; 3],
    /// Corners and middles of the sides of the frame around 2D things.
    pub frame: Vec<([i8; 2], Vec2)>,
}

impl Handles {
    /// Lays them out around `pivot` along `axes`. `length` is how long an
    /// axis is in the world, `project` where a point of the world is in the
    /// view. `None` when that is behind the camera.
    pub fn new(
        mode: Mode,
        solid: bool,
        pivot: Vec3,
        axes: &[Vec3; 3],
        length: f32,
        project: impl Fn(Vec3) -> Option<Vec2>,
    ) -> Option<Self> {
        let mut out = Self {
            mode,
            center: project(pivot)?,
            ..Self::default()
        };
        for i in 0..3 {
            let (a, b) = (axes[(i + 1) % 3], axes[(i + 2) % 3]);
            if mode == Mode::Turn {
                if solid || i == 2 {
                    let turn = |k: usize| Vec2::from_angle(k as f32 / RING as f32 * std::f32::consts::TAU);
                    let points = (0..=RING).map(turn).map(|t| pivot + (a * t.x + b * t.y) * length);
                    out.rings[i] = points.filter_map(&project).collect();
                }
            } else if solid || i < 2 {
                // An axis seen from its end can't be dragged.
                let tip = project(pivot + axes[i] * length);
                out.tips[i] = tip.filter(|tip| tip.distance(out.center) > 14.0);
                if solid {
                    out.planes[i] = project(pivot + (a + b) * length * 0.3);
                }
            }
        }
        Some(out)
    }

    /// The handles of a frame around 2D things.
    pub fn framed(frame: &Frame, project: impl Fn(Vec3) -> Option<Vec2>) -> Self {
        let sides = CORNERS.into_iter().chain(SIDES);
        Self {
            mode: Mode::Scale,
            center: project(frame.at([0, 0]).extend(0.0)).unwrap_or_default(),
            frame: sides
                .filter_map(|side| Some((side, project(frame.at(side).extend(0.0))?)))
                .collect(),
            ..Self::default()
        }
    }

    /// The handle at `at`, if any.
    pub fn hit(&self, at: Vec2) -> Option<Grip> {
        if !self.frame.is_empty() {
            return self.hit_frame(at);
        }
        let mut best: Option<(f32, usize)> = None;
        let mut offer = |distance: f32, i: usize| {
            if distance <= REACH && best.is_none_or(|(b, _)| distance < b) {
                best = Some((distance, i));
            }
        };
        if self.mode == Mode::Turn {
            for (i, ring) in self.rings.iter().enumerate() {
                for pair in ring.windows(2) {
                    offer(to_segment(at, pair[0], pair[1]), i);
                }
            }
            return best.map(|(_, i)| Grip::Axis(i));
        }
        if at.distance(self.center) <= REACH {
            return Some(Grip::Middle);
        }
        for (i, plane) in self.planes.iter().enumerate() {
            if plane.is_some_and(|p| at.distance(p) <= REACH) {
                return Some(Grip::Plane(i));
            }
        }
        for (i, tip) in self.tips.iter().enumerate() {
            if let Some(tip) = *tip {
                // The head of the arrow is beyond the tip.
                let head = tip + (tip - self.center).normalize_or_zero() * 10.0;
                offer(to_segment(at, self.center, head), i);
            }
        }
        best.map(|(_, i)| Grip::Axis(i))
    }

    fn hit_frame(&self, at: Vec2) -> Option<Grip> {
        let near = self.frame.iter().map(|(side, p)| (p.distance(at), *side));
        // Corners come first in the list, and so before the sides.
        if let Some((_, side)) = near.filter(|(d, _)| *d <= REACH).min_by(|a, b| a.0.total_cmp(&b.0)) {
            return Some(Grip::Frame(side));
        }
        let corners: Vec<Vec2> = self.frame.iter().take(4).map(|(_, p)| *p).collect();
        if corners.len() < 4 {
            return None;
        }
        for (i, side) in SIDES.into_iter().enumerate() {
            if to_segment(at, corners[i], corners[(i + 1) % 4]) <= REACH * 0.6 {
                return Some(Grip::Frame(side));
            }
        }
        let outside = !within(at, &corners);
        let turns = outside && corners.iter().any(|c| c.distance(at) <= OUTSIDE);
        turns.then_some(Grip::Outside)
    }
}

/// Whether `at` is inside of the four `corners`, given around them.
fn within(at: Vec2, corners: &[Vec2]) -> bool {
    let side = |i: usize| {
        let (a, b) = (corners[i], corners[(i + 1) % corners.len()]);
        (b - a).perp_dot(at - a)
    };
    let sides = (0..corners.len()).map(side);
    sides.clone().all(|s| s >= 0.0) || sides.clone().all(|s| s <= 0.0)
}

/// Distance from `p` to the segment from `a` to `b`.
fn to_segment(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_squared().max(1e-6)).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::motion::WORLD;

    #[test]
    fn rays_find_spheres_planes_and_lines() {
        let ray = Ray::new(vec3(0.0, 0.0, 10.0), Vec3::NEG_Z);
        assert_eq!(ray.sphere(Vec3::ZERO, 2.0), Some(8.0));
        assert_eq!(ray.sphere(vec3(3.0, 0.0, 0.0), 2.0), None);
        assert_eq!(ray.sphere(vec3(0.0, 0.0, 20.0), 2.0), None, "behind it");
        assert_eq!(ray.plane(Vec3::ZERO, Vec3::X), None, "seen from its side");
        let down = Ray::new(vec3(1.0, 5.0, 0.0), vec3(0.0, -1.0, 0.0));
        assert_eq!(down.ground(0.0, 9.0), vec3(1.0, 0.0, 0.0));
        assert_eq!(down.along(Vec3::ZERO, Vec3::X), Some(1.0));
        assert_eq!(down.along(Vec3::ZERO, Vec3::Y), None);
    }

    #[test]
    fn the_handle_under_the_pointer_is_found() {
        let project = |p: Vec3| Some(p.truncate());
        let flat = Handles::new(Mode::Move, false, Vec3::ZERO, &WORLD, LENGTH, project).unwrap();
        assert_eq!(flat.hit(vec2(40.0, 3.0)), Some(Grip::Axis(0)));
        assert_eq!(flat.hit(vec2(0.0, 90.0)), Some(Grip::Axis(1)));
        assert_eq!(flat.hit(vec2(2.0, 2.0)), Some(Grip::Middle));
        assert_eq!(flat.hit(vec2(40.0, 40.0)), None);
        let turn = Handles::new(Mode::Turn, false, Vec3::ZERO, &WORLD, LENGTH, project).unwrap();
        assert_eq!(turn.hit(vec2(0.0, LENGTH)), Some(Grip::Axis(2)));
    }

    #[test]
    fn a_frame_has_sides_corners_and_turns_from_outside() {
        let points = [vec2(0.0, 0.0), vec2(100.0, 60.0)];
        let frame = Frame::around(points, [Vec2::X, Vec2::Y], 4.0).unwrap();
        let handles = Handles::framed(&frame, |p| Some(p.truncate()));
        assert_eq!(handles.hit(vec2(100.0, 61.0)), Some(Grip::Frame([1, 1])));
        assert_eq!(handles.hit(vec2(0.0, 30.0)), Some(Grip::Frame([-1, 0])));
        assert_eq!(
            handles.hit(vec2(25.0, 0.0)),
            Some(Grip::Frame([0, -1])),
            "the line, too"
        );
        assert_eq!(handles.hit(vec2(112.0, 70.0)), Some(Grip::Outside));
        assert_eq!(handles.hit(vec2(50.0, 30.0)), None);
    }
}
