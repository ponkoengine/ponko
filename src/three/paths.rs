//! Instances that travel along paths: vehicles on roads, boats on lanes,
//! birds circling, items on a conveyor. An instance batch made with
//! [`Graphics::create_path_batch`] keeps a set of paths and, per instance,
//! which path it follows, how far along it is, how fast it goes and what it
//! does at the end. Where each instance is follows from the batch's clock:
//! on devices with compute culling a compute pass places every instance
//! once a frame, before the batch is culled (the CPU does nothing per
//! instance); elsewhere (WebGL2, and a batch kept on the CPU path) the
//! engine places them on the CPU, with the same arithmetic, and moves them
//! as [`Graphics::set_instance_transforms`] does.
//!
//! The arithmetic is mirrored in `render/gpu3d/instances/paths.wgsl`:
//! [`BakedPaths::place`] and the shader's `place` must stay alike line by
//! line, so reading an instance back on the CPU gives where it is drawn.
use glam::{Mat4, Vec3, Vec4};

use super::Mesh;
use super::instances::{Batch, InstanceBatch, InstanceBatchOptions, InstanceLevel};
use crate::color::Color;
use crate::gfx::Graphics;

/// The most paths one batch has (an instance's path index takes 24 bits).
pub const MAX_INSTANCE_PATHS: usize = 1 << 24;

/// After this many seconds of a batch's clock the instances' places are
/// worked out again from now ([`PathState::rebase`]), so the time the
/// shader multiplies speeds by stays small and exact in `f32`.
pub(crate) const REBASE_SECONDS: f64 = 256.0;

/// Gravity for [`PathMotion::bank`], in units a second squared (metres).
const GRAVITY: f32 = 9.81;

/// A route for the instances of a path batch: a polyline through
/// `points`, or a smooth curve through them, open or closed.
///
/// Instances face along it: a mesh's -Z axis points the way it goes, +Y up
/// (the way a [`d3::Transform`](crate::d3::Transform) faces). Corners of a
/// polyline turn the instances gradually over the segments next to them;
/// a smooth curve (`smooth`) passes through every point with a
/// Catmull-Rom spline, sampled into `samples` segments between two points.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::render::InstancePath;
/// // A square loop, 40 units a side.
/// let ring = InstancePath::polyline(vec![
///     vec3(0.0, 0.0, 0.0), vec3(40.0, 0.0, 0.0), vec3(40.0, 0.0, 40.0), vec3(0.0, 0.0, 40.0),
/// ])
/// .with_closed(true);
/// assert_eq!(ring.length(), 160.0);
/// // A road that curves through three points.
/// let road = InstancePath::smooth(vec![vec3(0.0, 0.0, 0.0), vec3(50.0, 0.0, 20.0), vec3(100.0, 0.0, 0.0)]);
/// assert!(road.length() > 100.0);
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct InstancePath {
    /// The points it goes through, in order. At least one; points equal to
    /// the one before are skipped.
    pub points: Vec<Vec3>,
    /// From the last point back to the first (a loop with no seam).
    pub closed: bool,
    /// A smooth curve through the points, rather than straight segments.
    pub smooth: bool,
    /// For a smooth curve: straight segments between two points (at least
    /// 1). More follow the curve closer and cost a little more to look up.
    pub samples: u32,
}

impl Default for InstancePath {
    fn default() -> Self {
        Self {
            points: Vec::new(),
            closed: false,
            smooth: false,
            samples: 8,
        }
    }
}

impl InstancePath {
    /// Straight segments through `points`.
    #[must_use]
    pub fn polyline(points: impl Into<Vec<Vec3>>) -> Self {
        Self {
            points: points.into(),
            ..Self::default()
        }
    }

    /// A smooth curve through `points`.
    #[must_use]
    pub fn smooth(points: impl Into<Vec<Vec3>>) -> Self {
        Self {
            points: points.into(),
            smooth: true,
            ..Self::default()
        }
    }

    /// The same, with [`closed`](Self::closed) set to `closed`.
    #[must_use]
    pub fn with_closed(mut self, closed: bool) -> Self {
        self.closed = closed;
        self
    }

    /// The same, with [`smooth`](Self::smooth) set to `smooth`.
    #[must_use]
    pub fn with_smooth(mut self, smooth: bool) -> Self {
        self.smooth = smooth;
        self
    }

    /// The same, with [`samples`](Self::samples) set to `samples`.
    #[must_use]
    pub fn with_samples(mut self, samples: u32) -> Self {
        self.samples = samples;
        self
    }

    /// Its length as instances travel it (the sampled curve's, for a
    /// smooth one): offsets and speeds are measured along it.
    ///
    /// # Panics
    ///
    /// If it has no points or a point isn't finite.
    #[must_use]
    pub fn length(&self) -> f32 {
        let points = self.sampled(0);
        points.windows(2).map(|w| w[0].distance(w[1])).sum()
    }

    /// The polyline instances follow: the points without repeats, sampled
    /// along the curve when smooth, and closed by the first point again.
    /// `index` names the path in panic messages.
    fn sampled(&self, index: usize) -> Vec<Vec3> {
        assert!(
            !self.points.is_empty(),
            "instance path {index} has no points; give each path at least one"
        );
        assert!(
            self.points.iter().all(|p| p.is_finite()),
            "instance path {index} has a point that is not finite; give finite coordinates"
        );
        let mut points: Vec<Vec3> = Vec::with_capacity(self.points.len() + 1);
        for &p in &self.points {
            if points.last() != Some(&p) {
                points.push(p);
            }
        }
        if self.closed && points.len() > 2 && points.first() == points.last() {
            points.pop();
        }
        if self.smooth && points.len() > 2 {
            points = catmull_rom(&points, self.closed, self.samples.max(1));
        } else if self.closed && points.len() > 1 {
            points.push(points[0]);
        }
        points.dedup();
        points
    }
}

/// A centripetal Catmull-Rom spline through `points` (more than two),
/// `samples` straight segments a span; closed, it ends on the first point.
fn catmull_rom(points: &[Vec3], closed: bool, samples: u32) -> Vec<Vec3> {
    let n = points.len();
    let at = |i: isize| -> Vec3 {
        if closed {
            points[i.rem_euclid(n as isize) as usize]
        } else if i < 0 {
            // A point mirrored past the end keeps the end's direction.
            points[0] * 2.0 - points[1]
        } else if i as usize >= n {
            points[n - 1] * 2.0 - points[n - 2]
        } else {
            points[i as usize]
        }
    };
    let spans = if closed { n } else { n - 1 };
    let mut out = Vec::with_capacity(spans * samples as usize + 1);
    for span in 0..spans as isize {
        let (p0, p1, p2, p3) = (at(span - 1), at(span), at(span + 1), at(span + 2));
        let knot = |a: Vec3, b: Vec3| a.distance(b).sqrt().max(1e-4);
        let (t1, t2, t3) = {
            let t1 = knot(p0, p1);
            let t2 = t1 + knot(p1, p2);
            (t1, t2, t2 + knot(p2, p3))
        };
        for k in 0..samples {
            let t = t1 + (t2 - t1) * k as f32 / samples as f32;
            let a1 = p0 * ((t1 - t) / t1) + p1 * (t / t1);
            let a2 = p1 * ((t2 - t) / (t2 - t1)) + p2 * ((t - t1) / (t2 - t1));
            let a3 = p2 * ((t3 - t) / (t3 - t2)) + p3 * ((t - t2) / (t3 - t2));
            let b1 = a1 * ((t2 - t) / t2) + a2 * (t / t2);
            let b2 = a2 * ((t3 - t) / (t3 - t1)) + a3 * ((t - t1) / (t3 - t1));
            out.push(b1 * ((t2 - t) / (t2 - t1)) + b2 * ((t - t1) / (t2 - t1)));
        }
    }
    out.push(if closed { points[0] } else { points[n - 1] });
    out
}

/// What an instance does at the end of its path ([`PathMotion::end`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PathEnd {
    /// Starts again at the other end: around and around a closed path.
    #[default]
    Loop,
    /// Turns round and comes back, and turns round again at the start.
    PingPong,
    /// Stops there, facing the way it went.
    Stop,
}

impl PathEnd {
    fn bits(self) -> u32 {
        match self {
            PathEnd::Loop => 0,
            PathEnd::PingPong => 1,
            PathEnd::Stop => 2,
        }
    }
    fn of(bits: u32) -> Self {
        match bits {
            1 => PathEnd::PingPong,
            2 => PathEnd::Stop,
            _ => PathEnd::Loop,
        }
    }
}

/// How one instance of a path batch moves: along which of its paths, from
/// where, how fast, and what it does at the end; how far to the side of
/// the path it keeps (a lane), how it bobs up and down, and how far it
/// leans into turns.
///
/// ```
/// use ponko::render::{PathEnd, PathMotion};
/// // On path 2, 30 units along it, at 12 units a second, in the right-hand
/// // lane 1.75 units from the middle, back and forth.
/// let car = PathMotion::new(2, 30.0, 12.0).with_lane(1.75).with_end(PathEnd::PingPong);
/// // A bird: leans into its turns, and bobs 0.3 units twice a second.
/// let bird = PathMotion::new(0, 0.0, 9.0).with_bank(1.0).with_bob(0.3, 2.0);
/// assert_eq!(car.end, PathEnd::PingPong);
/// # let _ = bird;
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct PathMotion {
    /// The path it follows: an index into the batch's paths.
    pub path: u32,
    /// How far along the path it is when the motion is set, in the path's
    /// units. Negative, or past the path's length, it starts that far
    /// before or after (with [`PathEnd::Loop`] it wraps round at once).
    pub offset: f32,
    /// Units a second along the path; negative goes from the end to the
    /// start. The batch's time scale multiplies it.
    pub speed: f32,
    /// What it does at the end of the path.
    pub end: PathEnd,
    /// How far to the right of the path it keeps, facing the way it goes
    /// (negative: to the left). Going back along a path it keeps to its
    /// own right, so traffic in both directions shares one path.
    pub lane: f32,
    /// How high it bobs up and down around the path (0: not at all).
    pub bob_height: f32,
    /// How many times a second it bobs.
    pub bob_rate: f32,
    /// How far it leans into turns: 1 as far as something turning without
    /// slipping sideways would (a bird, an aircraft), 0 not at all. Speeds
    /// are taken as metres a second.
    pub bank: f32,
}

impl Default for PathMotion {
    fn default() -> Self {
        Self {
            path: 0,
            offset: 0.0,
            speed: 0.0,
            end: PathEnd::Loop,
            lane: 0.0,
            bob_height: 0.0,
            bob_rate: 0.0,
            bank: 0.0,
        }
    }
}

impl PathMotion {
    /// On path `path`, `offset` units along it, at `speed` units a second.
    #[must_use]
    pub fn new(path: u32, offset: f32, speed: f32) -> Self {
        Self {
            path,
            offset,
            speed,
            ..Self::default()
        }
    }

    /// The same, with [`path`](Self::path) set to `path`.
    #[must_use]
    pub fn with_path(mut self, path: u32) -> Self {
        self.path = path;
        self
    }

    /// The same, with [`offset`](Self::offset) set to `offset`.
    #[must_use]
    pub fn with_offset(mut self, offset: f32) -> Self {
        self.offset = offset;
        self
    }

    /// The same, with [`speed`](Self::speed) set to `speed`.
    #[must_use]
    pub fn with_speed(mut self, speed: f32) -> Self {
        self.speed = speed;
        self
    }

    /// The same, with [`end`](Self::end) set to `end`.
    #[must_use]
    pub fn with_end(mut self, end: PathEnd) -> Self {
        self.end = end;
        self
    }

    /// The same, with [`lane`](Self::lane) set to `lane`.
    #[must_use]
    pub fn with_lane(mut self, lane: f32) -> Self {
        self.lane = lane;
        self
    }

    /// The same, bobbing `height` units up and down `rate` times a second.
    #[must_use]
    pub fn with_bob(mut self, height: f32, rate: f32) -> Self {
        self.bob_height = height;
        self.bob_rate = rate;
        self
    }

    /// The same, with [`bank`](Self::bank) set to `bank`.
    #[must_use]
    pub fn with_bank(mut self, bank: f32) -> Self {
        self.bank = bank;
        self
    }

    fn check(&self, paths: usize) {
        assert!(
            (self.path as usize) < paths,
            "instance path motion: path {} of {paths}; give an index of one of the batch's paths",
            self.path
        );
        assert!(
            [
                self.offset,
                self.speed,
                self.lane,
                self.bob_height,
                self.bob_rate,
                self.bank
            ]
            .iter()
            .all(|v| v.is_finite()),
            "instance path motion: offset, speed, lane, bob and bank must be finite"
        );
    }
}

/// An instance's motion as the GPU reads it (two vec4s): the path and its
/// end in one word's bits (24 and 8), where it was at the batch's epoch,
/// its speed and its bob's phase; then lane, bob height and rate, bank.
pub(crate) type MotionWords = [[f32; 4]; 2];

/// The batch's paths as the GPU reads them: one vec4 per path (its first
/// point as bits, its points as bits, its length, 0), then two per point
/// (position and distance along the path; tangent and turn rate).
#[derive(Clone, Debug, Default)]
pub(crate) struct BakedPaths {
    pub words: Vec<[f32; 4]>,
    pub count: usize,
    /// Each path's box.
    pub boxes: Vec<(Vec3, Vec3)>,
}

impl BakedPaths {
    pub(crate) fn bake(paths: &[InstancePath]) -> Self {
        assert!(
            paths.len() <= MAX_INSTANCE_PATHS,
            "instance paths: {} given, at most {MAX_INSTANCE_PATHS}; split them over batches",
            paths.len()
        );
        let polylines: Vec<Vec<Vec3>> = paths.iter().enumerate().map(|(i, p)| p.sampled(i)).collect();
        let points: usize = polylines.iter().map(|p| p.len().max(2)).sum();
        let mut words = Vec::with_capacity(paths.len() + 2 * points);
        let mut boxes = Vec::with_capacity(paths.len());
        let mut first = 0u32;
        for line in &polylines {
            let count = line.len().max(2) as u32;
            words.push([f32::from_bits(first), f32::from_bits(count), 0.0, 0.0]);
            first += count;
        }
        for (index, line) in polylines.iter().enumerate() {
            // A single point is a path of no length, standing there.
            let line: Vec<Vec3> = if line.len() == 1 {
                vec![line[0]; 2]
            } else {
                line.clone()
            };
            let closed = paths[index].closed && line.len() > 2 && line[0] == line[line.len() - 1];
            let n = line.len();
            let direction = |i: usize| (line[i + 1] - line[i]).normalize_or_zero();
            let mut distance = 0.0f32;
            let (mut lo, mut hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
            for i in 0..n {
                if i > 0 {
                    distance += line[i - 1].distance(line[i]);
                }
                let before = if i > 0 {
                    Some(i - 1)
                } else if closed {
                    Some(n - 2)
                } else {
                    None
                };
                let after = if i + 1 < n {
                    Some(i)
                } else if closed {
                    Some(0)
                } else {
                    None
                };
                let (tangent, turn) = match (before, after) {
                    (Some(b), Some(a)) => {
                        let (d0, d1) = (direction(b), direction(a));
                        let tangent = (d0 + d1).normalize_or(d1);
                        // Turn rate: the angle between the segments around
                        // +Y (left positive), over the length about the corner.
                        let span = 0.5 * (line[b].distance(line[b + 1]) + line[a].distance(line[a + 1]));
                        let flat0 = Vec3::new(d0.x, 0.0, d0.z);
                        let flat1 = Vec3::new(d1.x, 0.0, d1.z);
                        let angle = flat0.cross(flat1).y.atan2(flat0.dot(flat1));
                        (tangent, if span > 0.0 { angle / span } else { 0.0 })
                    }
                    (Some(b), None) => (direction(b), 0.0),
                    (None, Some(a)) => (direction(a), 0.0),
                    (None, None) => (Vec3::NEG_Z, 0.0),
                };
                let tangent = if tangent == Vec3::ZERO { Vec3::NEG_Z } else { tangent };
                words.push(line[i].extend(distance).to_array());
                words.push(tangent.extend(turn).to_array());
                lo = lo.min(line[i]);
                hi = hi.max(line[i]);
            }
            words[index][2] = distance;
            boxes.push((lo, hi));
        }
        Self {
            words,
            count: paths.len(),
            boxes,
        }
    }

    /// Path `path`'s length.
    pub(crate) fn length(&self, path: u32) -> f32 {
        self.words[path as usize][2]
    }

    /// Moves every point by `-delta` (a world origin shift).
    pub(crate) fn shift_origin(&mut self, delta: Vec3) {
        let first = self.count;
        for point in self.words[first..].iter_mut().step_by(2) {
            point[0] -= delta.x;
            point[1] -= delta.y;
            point[2] -= delta.z;
        }
        for (lo, hi) in &mut self.boxes {
            *lo -= delta;
            *hi -= delta;
        }
    }

    /// Where an instance moving by `motion` is `time` seconds after its
    /// batch's epoch: the axes of its transform and its position. The
    /// shader's `place` (`paths.wgsl`) does the same, step by step.
    pub(crate) fn place(&self, motion: &MotionWords, time: f32) -> [Vec3; 4] {
        let [m0, m1] = *motion;
        let bits = m0[0].to_bits();
        let path = bits & 0x00ff_ffff;
        let end = bits >> 24;
        let (offset, speed, phase) = (m0[1], m0[2], m0[3]);
        let [lane, bob_height, bob_rate, bank] = m1;
        let info = self.words[path as usize];
        let first = info[0].to_bits();
        let count = info[1].to_bits();
        let length = info[2];
        let raw = offset + speed * time;
        let mut way = if speed < 0.0 { -1.0f32 } else { 1.0 };
        let mut s = 0.0f32;
        if length > 0.0 {
            if end == 0 {
                s = raw - (raw / length).floor() * length;
            } else if end == 1 {
                let period = 2.0 * length;
                let u = raw - (raw / period).floor() * period;
                if u > length {
                    s = period - u;
                    way = -way;
                } else {
                    s = u;
                }
            } else {
                s = raw;
            }
            s = s.clamp(0.0, length);
        }
        let base = self.count as u32 + 2 * first;
        let distance = |k: u32| self.words[(base + 2 * k) as usize][3];
        let (mut lo, mut hi) = (0u32, count - 1);
        while hi - lo > 1 {
            let mid = (lo + hi) / 2;
            if distance(mid) <= s {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let at = (base + 2 * lo) as usize;
        let (pa, ta, pb, tb) = (
            Vec4::from_array(self.words[at]),
            Vec4::from_array(self.words[at + 1]),
            Vec4::from_array(self.words[at + 2]),
            Vec4::from_array(self.words[at + 3]),
        );
        let span = pb.w - pa.w;
        let f = if span > 0.0 {
            ((s - pa.w) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mut position = pa.truncate() + (pb.truncate() - pa.truncate()) * f;
        let mut tangent = ta.truncate() + (tb.truncate() - ta.truncate()) * f;
        let mut turn = ta.w + (tb.w - ta.w) * f;
        if tangent.length() < 1e-6 {
            tangent = pb.truncate() - pa.truncate();
            if tangent.length() < 1e-6 {
                tangent = Vec3::NEG_Z;
            }
        }
        let forward = tangent.normalize() * way;
        turn *= way;
        let mut right = forward.cross(Vec3::Y);
        if right.length() < 1e-6 {
            right = Vec3::X;
        }
        right = right.normalize();
        let mut up = right.cross(forward);
        position += right * lane;
        if bob_height != 0.0 {
            let cycle = bob_rate * time + phase;
            position += up * (bob_height * (std::f32::consts::TAU * (cycle - cycle.floor())).sin());
        }
        if bank != 0.0 {
            let lean = (bank * speed * speed * turn / GRAVITY).atan();
            let (sin, cos) = (lean.sin(), lean.cos());
            let r = right * cos + up * sin;
            up = up * cos - right * sin;
            right = r;
        }
        [right, up, -forward, position]
    }

    /// How far along its path (`0..=length`) an instance moving by `motion`
    /// is `time` seconds after the epoch, and the offset that, set now,
    /// keeps it moving as it does (see [`Graphics::instance_path_motion`]).
    fn offset_now(&self, motion: &MotionWords, time: f32) -> f32 {
        let [m0, _] = *motion;
        let bits = m0[0].to_bits();
        let length = self.length(bits & 0x00ff_ffff);
        let raw = m0[1] + m0[2] * time;
        if length <= 0.0 {
            return 0.0;
        }
        match bits >> 24 {
            0 => raw - (raw / length).floor() * length,
            1 => raw - (raw / (2.0 * length)).floor() * 2.0 * length,
            _ => raw.clamp(0.0, length),
        }
    }
}

/// A transform from [`BakedPaths::place`]'s axes and position.
pub(crate) fn transform([x, y, z, w]: [Vec3; 4]) -> Mat4 {
    Mat4::from_cols(x.extend(0.0), y.extend(0.0), z.extend(0.0), w.extend(1.0))
}

/// What a path batch keeps besides its instances (see [`Batch::paths`]).
#[derive(Clone, Debug)]
pub(crate) struct PathState {
    pub baked: BakedPaths,
    /// Each instance's motion, in the order of the batch's `instances`.
    pub motion: Vec<MotionWords>,
    /// The batch's clock, in seconds, and the time its motions count from.
    pub time: f64,
    pub epoch: f64,
    /// The time last handed to the renderer (the last frame's).
    pub drawn: f64,
    pub scale: f32,
    pub paused: bool,
    /// Motions changed since the renderer last heard (positions in
    /// `motion`, maybe repeated), or all of them (`all`), and whether the
    /// paths changed.
    pub changed: Vec<u32>,
    pub all: bool,
    pub paths_changed: bool,
    /// The cells' boxes changed (see [`Batch::path_cells`]).
    pub cells_changed: bool,
    /// The time the instances' transforms in the batch were last worked
    /// out for, on the CPU path (`None`: work them out).
    pub placed: Option<f64>,
}

impl PathState {
    /// Seconds since the epoch, as the shader gets them.
    pub(crate) fn since_epoch(&self) -> f32 {
        (self.time - self.epoch) as f32
    }

    /// The words of `motion` set now, `index` being the instance's place
    /// in the order the game gave (its bob's phase).
    fn words(&self, motion: &PathMotion, index: usize) -> MotionWords {
        let now = self.since_epoch();
        let phase = (index as f32 * 0.618_034).fract();
        let offset = f64::from(motion.offset) - f64::from(motion.speed) * f64::from(now);
        let phase = f64::from(phase) - f64::from(motion.bob_rate) * f64::from(now);
        [
            [
                f32::from_bits(motion.path | (motion.end.bits() << 24)),
                offset as f32,
                motion.speed,
                phase.rem_euclid(1.0) as f32,
            ],
            [motion.lane, motion.bob_height, motion.bob_rate, motion.bank],
        ]
    }

    /// Moves the epoch to now: every instance's offset becomes where it is
    /// now (wrapped round its path, so it stays small) and its bob's phase
    /// follows. Its places are the same; the renderer uploads every motion.
    pub(crate) fn rebase(&mut self) {
        let elapsed = self.time - self.epoch;
        for [m0, m1] in &mut self.motion {
            let bits = m0[0].to_bits();
            let length = f64::from(self.baked.length(bits & 0x00ff_ffff));
            let speed = f64::from(m0[2]);
            let raw = f64::from(m0[1]) + speed * elapsed;
            let offset = if length <= 0.0 {
                0.0
            } else {
                match bits >> 24 {
                    0 => raw.rem_euclid(length),
                    1 => raw.rem_euclid(2.0 * length),
                    // Past an end it stays there: kept a little past it, so
                    // the last frame's place (for motion vectors) is too.
                    _ => {
                        let margin = speed.abs() * 2.0 * REBASE_SECONDS;
                        raw.clamp(-margin, length + margin)
                    }
                }
            };
            m0[1] = offset as f32;
            m0[3] = (f64::from(m0[3]) + f64::from(m1[2]) * elapsed).rem_euclid(1.0) as f32;
        }
        self.epoch = self.time;
        self.all = true;
    }

    /// The transform of the instance at `at` (in the batch's order) now.
    pub(crate) fn transform_at(&self, at: usize) -> Mat4 {
        transform(self.baked.place(&self.motion[at], self.since_epoch()))
    }
}

/// Panics unless `index`'s instances, from `first`, fit `len` instances.
fn check_range(what: &str, first: usize, given: usize, len: usize) {
    assert!(
        first.checked_add(given).is_some_and(|end| end <= len),
        "{what}: first {first} + {given} is past the {len} instances; set the ones the batch has"
    );
}

impl Batch {
    /// A batch whose instances follow `paths` (see
    /// [`Graphics::create_path_batch`]): its instances are grouped into
    /// cells by path and by how far along it they start, so instances that
    /// travel together share a cell; each cell's box holds the paths its
    /// instances follow (the compute pass works out tighter ones each frame).
    pub(crate) fn paths(
        levels: &[super::InstanceLevel],
        legacy_distance: bool,
        paths: &[InstancePath],
        motion: &[PathMotion],
        colors: &[Color],
        options: InstanceBatchOptions,
        bounds: (Vec3, f32),
    ) -> Self {
        let baked = BakedPaths::bake(paths);
        for m in motion {
            m.check(baked.count);
        }
        let mut state = PathState {
            baked,
            motion: Vec::with_capacity(motion.len()),
            time: 0.0,
            epoch: 0.0,
            drawn: 0.0,
            scale: 1.0,
            paused: false,
            changed: Vec::new(),
            all: true,
            paths_changed: true,
            cells_changed: true,
            placed: None,
        };
        let given: Vec<MotionWords> = motion.iter().enumerate().map(|(i, m)| state.words(m, i)).collect();
        let transforms: Vec<Mat4> = given.iter().map(|w| transform(state.baked.place(w, 0.0))).collect();
        let keys: Vec<[i32; 3]> = motion
            .iter()
            .map(|m| {
                let along = (m.offset / options.cell_size).floor();
                [m.path as i32, along.clamp(i32::MIN as f32, i32::MAX as f32) as i32, 0]
            })
            .collect();
        let mut batch = Batch::keyed(
            levels,
            &transforms,
            colors,
            &[],
            &[],
            options,
            bounds,
            legacy_distance,
            Some(&keys),
        );
        state.motion = vec![[[0.0; 4]; 2]; given.len()];
        for (index, words) in given.into_iter().enumerate() {
            state.motion[batch.order[index] as usize] = words;
        }
        batch.paths = Some(Box::new(state));
        batch.path_cells(None);
        batch
    }

    /// Sets each cell's box (or only those of `cells`) to hold the paths
    /// its instances follow, as far as they reach from them: the mesh's
    /// sphere, the lane and the bob. The batch's box follows.
    pub(crate) fn path_cells(&mut self, cells: Option<&[u32]>) {
        let Some(state) = self.paths.as_deref() else {
            return;
        };
        let (center, radius) = self.bounds;
        let reach = center.length() + radius;
        let mut work = |cell: &mut super::instances::Cell| {
            let (mut lo, mut hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
            for at in cell.start..cell.start + cell.count {
                let [m0, m1] = state.motion[at as usize];
                let (a, b) = state.baked.boxes[(m0[0].to_bits() & 0x00ff_ffff) as usize];
                let r = reach + m1[0].abs() + m1[1].abs();
                lo = lo.min(a - r);
                hi = hi.max(b + r);
            }
            cell.min = lo;
            cell.max = hi;
            cell.reach = radius;
        };
        match cells {
            Some(cells) => {
                for &c in cells {
                    work(&mut self.cells[c as usize]);
                }
            }
            None => self.cells.iter_mut().for_each(&mut work),
        }
        (self.min, self.max) = self.cells.iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(min, max), c| (min.min(c.min), max.max(c.max)),
        );
        if let Some(state) = self.paths.as_deref_mut() {
            state.cells_changed = true;
        }
    }

    /// Works out every instance's transform at the clock's time into
    /// `instances` (the w components kept) and lists them all as moved,
    /// for the CPU path: [`Graphics::flush_instance_moves`] does the rest.
    /// False when they are where they were.
    pub(crate) fn place_on_paths(&mut self) -> bool {
        let Some(state) = self.paths.as_deref_mut() else {
            return false;
        };
        let fresh = state.all || state.paths_changed || !state.changed.is_empty();
        if !fresh && state.placed == Some(state.time) {
            return false;
        }
        state.placed = Some(state.time);
        let time = state.since_epoch();
        self.moved.clear();
        for (at, (instance, words)) in self.instances.iter_mut().zip(&state.motion).enumerate() {
            let [x, y, z, w] = state.baked.place(words, time);
            for (column, v) in instance.model.iter_mut().zip([x, y, z, w]) {
                column[0] = v.x;
                column[1] = v.y;
                column[2] = v.z;
            }
            self.moved.push(at as u32);
        }
        true
    }
}

/// What a frame hands the renderer of one GPU path batch.
pub(crate) struct PathFrame<'a> {
    /// The clock's seconds since the epoch now, and the last frame's.
    pub time: f32,
    pub past: f32,
    /// Motions changed since the last frame (positions in the batch's
    /// order, ascending), or all of them.
    pub changed: &'a [u32],
    pub all: bool,
    /// The paths changed.
    pub paths: bool,
    /// The cells' boxes changed.
    pub cells: bool,
    /// The instances move this frame (their shadows are drawn again and
    /// they draw motion vectors).
    pub moving: bool,
}

/// # Instances and crowds: along paths
///
/// Copies the GPU moves along paths.
impl Graphics {
    /// Makes an instance batch whose instances travel along `paths`:
    /// instance `i` moves as `motion[i]` says, from the batch's clock,
    /// which runs with the game's frames from 0 (see
    /// [`set_instance_path_time_scale`](Self::set_instance_path_time_scale)
    /// and [`set_instance_paths_paused`](Self::set_instance_paths_paused)).
    /// Empty `colors` use `options.tint`; otherwise one sRGB colour an
    /// instance.
    ///
    /// Nothing is done per instance on the CPU in a frame: where the device
    /// has compute culling, a compute pass places every instance before the
    /// batch is culled, from the paths and motions uploaded once (32 bytes
    /// an instance); each frame only the clock is sent. The batch is culled
    /// as other batches are: each cell's box is worked out every frame from
    /// where its instances are, and it casts shadows and, for temporal
    /// antialiasing, draws its own motion. On WebGL2, and for a batch on
    /// the CPU path ([`BatchCulling::PreferCpu`](crate::render::BatchCulling)),
    /// the engine places the instances on the CPU each frame instead, with
    /// the same arithmetic, and moves them as
    /// [`set_instance_transforms`](Self::set_instance_transforms) would
    /// (there they draw no motion vectors of their own).
    ///
    /// A path batch is GPU-driven wherever the device allows, whatever its
    /// size, unless `options.culling` says otherwise. Its instances' other
    /// setters work as on any batch ([`set_instance_emissive`](Self::set_instance_emissive),
    /// [`set_instance_custom`](Self::set_instance_custom));
    /// [`instance_transform`](Self::instance_transform) reads where one is
    /// now, as it is drawn. [`set_instance_transforms`](Self::set_instance_transforms)
    /// does nothing to it (change [`set_instance_path_motion`](Self::set_instance_path_motion)
    /// instead), and [`update_instance_batch`](Self::update_instance_batch)
    /// makes it a batch of instances that stand still.
    ///
    /// # Panics
    ///
    /// For a freed or skinned mesh, a path with no points or a point that
    /// isn't finite, a motion whose path isn't one of `paths` or whose
    /// numbers aren't finite, colours that are neither empty nor one per
    /// motion, more than 16,777,216 instances or paths, or the invalid
    /// options of [`create_instance_batch`](Self::create_instance_batch).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::render::{InstanceBatchOptions, InstancePath, MaterialDesc, MeshData, PathMotion};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let mat = ctx.gfx.create_material(MaterialDesc::default());
    ///     let car = ctx.gfx.create_mesh(&MeshData::cube(1.0), mat);
    ///     let ring = InstancePath::polyline(vec![
    ///         vec3(0.0, 0.0, 0.0), vec3(100.0, 0.0, 0.0), vec3(100.0, 0.0, 100.0), vec3(0.0, 0.0, 100.0),
    ///     ])
    ///     .with_closed(true);
    ///     // Twenty cars spread round the ring, at 10 to 14 units a second.
    ///     let cars: Vec<PathMotion> =
    ///         (0..20).map(|i| PathMotion::new(0, i as f32 * 20.0, 10.0 + (i % 5) as f32)).collect();
    ///     let traffic = ctx.gfx.create_path_batch(car, &[ring], &cars, &[], InstanceBatchOptions::default());
    ///     assert_eq!(ctx.gfx.instance_batch_len(traffic), Some(20));
    ///     // Where the second car is now (20 units along the first side).
    ///     let at = ctx.gfx.instance_transform(traffic, 1).unwrap().w_axis;
    ///     assert!((at.truncate() - vec3(20.0, 0.0, 0.0)).length() < 1e-4);
    /// });
    /// ```
    pub fn create_path_batch(
        &mut self,
        mesh: Mesh,
        paths: &[InstancePath],
        motion: &[PathMotion],
        colors: &[Color],
        options: InstanceBatchOptions,
    ) -> InstanceBatch {
        self.check_static_instance_mesh(mesh);
        let bounds = self
            .assets3d
            .live_bounds(mesh.id)
            .expect("path batch: mesh is freed or foreign; create a live mesh in this game");
        let level = InstanceLevel {
            mesh,
            min_distance: 0.0,
            max_distance: options.max_distance,
            camera: true,
            shadows: true,
        };
        let batch = Batch::paths(&[level], true, paths, motion, colors, options, bounds);
        self.add_instance_batch(batch)
    }

    /// [`create_path_batch`](Self::create_path_batch) with distance levels:
    /// each instance draws the level whose band holds its distance from
    /// the camera, as in a batch made with
    /// [`create_instance_batch_levels`](Self::create_instance_batch_levels)
    /// (the bands, `camera` and `shadows` mean the same, and
    /// `options.max_distance` isn't used). [`MeshLevels`](crate::render::MeshLevels)
    /// and [`LodGroup::instance_levels`](crate::render::LodGroup::instance_levels)
    /// make the bands from a mesh's levels:
    /// `levels.lod_group().instance_levels(1.0, fov, &ctx.scene3d.lod)`.
    ///
    /// Where the device has compute culling, the level is picked for each
    /// instance on the GPU, in the culling pass that follows the one that
    /// places it, so a frame still uploads no instance data and the CPU does
    /// nothing per instance. Levels switch at once at their band's edge.
    /// On WebGL2, or with [`BatchCulling::PreferCpu`](crate::render::BatchCulling),
    /// the engine places the instances on the CPU and picks their levels
    /// there, as for a batch of standing instances.
    ///
    /// # Panics
    ///
    /// Those of [`create_path_batch`](Self::create_path_batch), and those of
    /// `create_instance_batch_levels` for the levels.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::render::{InstanceBatchOptions, InstanceLevel, InstancePath, MaterialDesc, MeshData, PathMotion};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let mat = ctx.gfx.create_material(MaterialDesc::default());
    ///     let detailed = ctx.gfx.create_mesh(&MeshData::sphere(1.0, 32), mat);
    ///     let cheap = ctx.gfx.create_mesh(&MeshData::cube(2.0), mat);
    ///     let levels = [
    ///         InstanceLevel { mesh: detailed, min_distance: 0.0, max_distance: 80.0, camera: true, shadows: true },
    ///         InstanceLevel { mesh: cheap, min_distance: 80.0, max_distance: f32::INFINITY, camera: true, shadows: true },
    ///     ];
    ///     let road = InstancePath::polyline(vec![Vec3::ZERO, vec3(1000.0, 0.0, 0.0)]).with_closed(true);
    ///     let cars: Vec<PathMotion> = (0..50).map(|i| PathMotion::new(0, i as f32 * 40.0, 15.0)).collect();
    ///     let traffic = ctx.gfx.create_path_batch_levels(&levels, &[road], &cars, &[], InstanceBatchOptions::default());
    ///     assert_eq!(ctx.gfx.instance_batch_len(traffic), Some(50));
    /// });
    /// ```
    pub fn create_path_batch_levels(
        &mut self,
        levels: &[InstanceLevel],
        paths: &[InstancePath],
        motion: &[PathMotion],
        colors: &[Color],
        options: InstanceBatchOptions,
    ) -> InstanceBatch {
        let bounds = self
            .instance_level_bounds(levels)
            .expect("path batch: a level's mesh is freed or foreign; create live meshes in this game");
        let batch = Batch::paths(levels, false, paths, motion, colors, options, bounds);
        self.add_instance_batch(batch)
    }

    /// Replaces the paths of `batch` (made by [`create_path_batch`](Self::create_path_batch)):
    /// its instances keep their motions, and follow the new shapes from the
    /// next frame. Only the paths are uploaded. False for a freed batch or
    /// one that isn't a path batch.
    ///
    /// # Panics
    ///
    /// For a path with no points or a point that isn't finite, or fewer
    /// paths than an instance's path index needs.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::render::{InstanceBatchOptions, InstancePath, MaterialDesc, MeshData, PathMotion};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    /// #   let mat = ctx.gfx.create_material(MaterialDesc::default());
    /// #   let boat = ctx.gfx.create_mesh(&MeshData::cube(1.0), mat);
    ///     let lane = InstancePath::polyline(vec![Vec3::ZERO, vec3(50.0, 0.0, 0.0)]);
    ///     let boats = ctx.gfx.create_path_batch(boat, &[lane], &[PathMotion::new(0, 10.0, 0.0)], &[], InstanceBatchOptions::default());
    ///     // The channel is dug further: the boat stays 10 units along it.
    ///     let longer = InstancePath::polyline(vec![vec3(0.0, 0.0, 5.0), vec3(80.0, 0.0, 5.0)]);
    ///     assert!(ctx.gfx.set_instance_paths(boats, &[longer]));
    ///     assert_eq!(ctx.gfx.instance_transform(boats, 0).unwrap().w_axis, vec4(10.0, 0.0, 5.0, 1.0));
    /// });
    /// ```
    pub fn set_instance_paths(&mut self, batch: InstanceBatch, paths: &[InstancePath]) -> bool {
        let Some(Some(b)) = self.assets3d.instance_batches.get_mut(batch.id as usize) else {
            return false;
        };
        let Some(state) = b.paths.as_deref_mut() else {
            return false;
        };
        let baked = BakedPaths::bake(paths);
        let needed = state.motion.iter().map(|[m0, _]| m0[0].to_bits() & 0x00ff_ffff).max();
        assert!(
            needed.is_none_or(|p| (p as usize) < baked.count),
            "set_instance_paths: an instance follows path {}, but {} paths were given; give every path the instances follow",
            needed.unwrap_or(0),
            baked.count
        );
        state.baked = baked;
        state.paths_changed = true;
        b.path_cells(None);
        self.bump_instance_revision();
        true
    }

    /// Changes how instances of a path batch move: `motion[i]` for the
    /// instance at index `first + i`, from where it says, now. Only those
    /// instances' motions are uploaded (32 bytes each); their cells' boxes
    /// follow a change of path. Speed one up and it goes on from where it
    /// is: set [`PathMotion::offset`] from [`instance_path_motion`](Self::instance_path_motion).
    /// False for a freed batch or one that isn't a path batch.
    ///
    /// # Panics
    ///
    /// If `first + motion.len()` is more than the batch's instances, or a
    /// motion's path isn't one of the batch's or its numbers aren't finite.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::render::{InstanceBatchOptions, InstancePath, MaterialDesc, MeshData, PathEnd, PathMotion};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    /// #   let mat = ctx.gfx.create_material(MaterialDesc::default());
    /// #   let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), mat);
    ///     let road = InstancePath::polyline(vec![Vec3::ZERO, vec3(200.0, 0.0, 0.0)]);
    ///     let motion = vec![PathMotion::new(0, 0.0, 10.0); 100];
    ///     let cars = ctx.gfx.create_path_batch(mesh, &[road], &motion, &[], InstanceBatchOptions::default());
    ///     // Car 7 brakes to a stop where it is.
    ///     let now = ctx.gfx.instance_path_motion(cars, 7).unwrap();
    ///     assert!(ctx.gfx.set_instance_path_motion(cars, 7, &[now.with_speed(0.0).with_end(PathEnd::Stop)]));
    /// });
    /// ```
    pub fn set_instance_path_motion(&mut self, batch: InstanceBatch, first: usize, motion: &[PathMotion]) -> bool {
        let Some(Some(b)) = self.assets3d.instance_batches.get_mut(batch.id as usize) else {
            return false;
        };
        let Some(state) = b.paths.as_deref_mut() else {
            return false;
        };
        check_range("set_instance_path_motion", first, motion.len(), b.order.len());
        let mut cells = std::mem::take(&mut self.assets3d.moved_cells);
        cells.clear();
        for (i, m) in motion.iter().enumerate() {
            m.check(state.baked.count);
            let at = b.order[first + i] as usize;
            let words = state.words(m, first + i);
            let old_path = state.motion[at][0][0].to_bits() & 0x00ff_ffff;
            let reach = |w: &MotionWords| (w[1][0].abs(), w[1][1].abs());
            if old_path != m.path || reach(&state.motion[at]) != reach(&words) {
                let cell = b.cells.partition_point(|c| c.start <= at as u32) - 1;
                cells.push(cell as u32);
            }
            state.motion[at] = words;
            if !state.all {
                state.changed.push(at as u32);
            }
        }
        // More changes than instances before a flush (none runs headless):
        // all of them go.
        if state.changed.len() > state.motion.len() {
            state.changed.clear();
            state.all = true;
        }
        if !cells.is_empty() {
            cells.sort_unstable();
            cells.dedup();
            b.path_cells(Some(&cells));
        }
        self.assets3d.moved_cells = cells;
        self.bump_instance_revision();
        true
    }

    /// How the instance at `index` of a path batch moves now: its
    /// [`offset`](PathMotion::offset) is how far along its path it is now
    /// (for [`PathEnd::PingPong`], past the path's length it is on its way
    /// back: up to twice the length). Setting it again keeps the instance
    /// where it is. `None` for a freed batch, one that isn't a path batch
    /// or an index past its instances.
    #[must_use]
    pub fn instance_path_motion(&self, batch: InstanceBatch, index: usize) -> Option<PathMotion> {
        let b = self.assets3d.instance_batches.get(batch.id as usize)?.as_ref()?;
        let state = b.paths.as_deref()?;
        let words = &state.motion[*b.order.get(index)? as usize];
        let [m0, m1] = *words;
        let bits = m0[0].to_bits();
        Some(PathMotion {
            path: bits & 0x00ff_ffff,
            offset: state.baked.offset_now(words, state.since_epoch()),
            speed: m0[2],
            end: PathEnd::of(bits >> 24),
            lane: m1[0],
            bob_height: m1[1],
            bob_rate: m1[2],
            bank: m1[3],
        })
    }

    /// Sets the clock of a path batch to `seconds` (it starts at 0 when
    /// the batch is made): every instance is where its motion puts it then,
    /// from the next frame, without anything uploaded but the clock. A
    /// game that runs its own simulation clock sets it each frame.
    /// False for a freed batch or one that isn't a path batch.
    ///
    /// # Panics
    ///
    /// If `seconds` isn't finite.
    pub fn set_instance_path_time(&mut self, batch: InstanceBatch, seconds: f64) -> bool {
        assert!(
            seconds.is_finite(),
            "set_instance_path_time: seconds must be finite (got {seconds}); give a finite time"
        );
        let Some(state) = self.path_state_mut(batch) else {
            return false;
        };
        state.time = seconds;
        if (state.time - state.epoch).abs() >= REBASE_SECONDS {
            state.rebase();
        }
        true
    }

    /// The clock of a path batch, in seconds: what its instances are
    /// drawn at in the next frame (and were read back at by
    /// [`instance_transform`](Self::instance_transform)). `None` for a
    /// freed batch or one that isn't a path batch.
    #[must_use]
    pub fn instance_path_time(&self, batch: InstanceBatch) -> Option<f64> {
        let b = self.assets3d.instance_batches.get(batch.id as usize)?.as_ref()?;
        Some(b.paths.as_deref()?.time)
    }

    /// How fast the clock of a path batch runs: 1 (the default) with the
    /// game's frames, 2 twice as fast (a game's fast-forward), 0 stands
    /// still. False for a freed batch or one that isn't a path batch.
    ///
    /// # Panics
    ///
    /// If `scale` isn't finite.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::render::{InstanceBatchOptions, InstancePath, MaterialDesc, MeshData, PathMotion};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    /// #   let mat = ctx.gfx.create_material(MaterialDesc::default());
    /// #   let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), mat);
    /// #   let road = InstancePath::polyline(vec![Vec3::ZERO, vec3(200.0, 0.0, 0.0)]);
    ///     let cars = ctx.gfx.create_path_batch(mesh, &[road], &[PathMotion::new(0, 0.0, 10.0)], &[], InstanceBatchOptions::default());
    ///     // The game runs at triple speed; then the player pauses it.
    ///     assert!(ctx.gfx.set_instance_path_time_scale(cars, 3.0));
    ///     assert!(ctx.gfx.set_instance_paths_paused(cars, true));
    /// });
    /// ```
    pub fn set_instance_path_time_scale(&mut self, batch: InstanceBatch, scale: f32) -> bool {
        assert!(
            scale.is_finite(),
            "set_instance_path_time_scale: scale must be finite (got {scale}); use 0 to stop the clock"
        );
        let Some(state) = self.path_state_mut(batch) else {
            return false;
        };
        state.scale = scale;
        true
    }

    /// Stops (`true`) or restarts the clock of a path batch, keeping its
    /// time scale: its instances stand where they are, and a paused
    /// batch's shadows aren't drawn again. False for a freed batch or one
    /// that isn't a path batch.
    pub fn set_instance_paths_paused(&mut self, batch: InstanceBatch, paused: bool) -> bool {
        let Some(state) = self.path_state_mut(batch) else {
            return false;
        };
        state.paused = paused;
        true
    }

    fn path_state_mut(&mut self, batch: InstanceBatch) -> Option<&mut PathState> {
        let b = self.assets3d.instance_batches.get_mut(batch.id as usize)?.as_mut()?;
        b.paths.as_deref_mut()
    }

    /// Notes that a batch has something for the renderer.
    fn bump_instance_revision(&mut self) {
        let a = &mut self.assets3d;
        a.instance_batch_revision = a.instance_batch_revision.wrapping_add(1);
    }

    /// Moves every path batch's clock on by `seconds` (the frame's), at its
    /// time scale, unless it is paused. Called as a frame begins, so the
    /// game's systems read the instances where this frame draws them.
    pub(crate) fn advance_instance_paths(&mut self, seconds: f64) {
        for batch in self.assets3d.instance_batches.iter_mut().flatten() {
            if let Some(state) = batch.paths.as_deref_mut()
                && !state.paused
            {
                state.time += seconds * f64::from(state.scale);
                // Kept exact without a renderer's flush too (headless).
                if (state.time - state.epoch).abs() >= REBASE_SECONDS {
                    state.rebase();
                }
            }
        }
    }

    /// Hands each path batch's frame to the renderer, before the moved
    /// instances are (see [`Assets3D::flush_instance_paths`]).
    pub(crate) fn flush_instance_paths(&mut self) {
        match self.renderer.as_mut() {
            Some(r) => self.assets3d.flush_instance_paths(Some(&mut |call| match call {
                PathCall::OnGpu(row) => r.instance_paths_on_gpu(row),
                PathCall::Frame(row, batch, frame) => {
                    r.advance_instance_paths(row, batch, frame);
                    true
                }
            })),
            None => self.assets3d.flush_instance_paths(None),
        }
    }
}

/// What [`Assets3D::flush_instance_paths`] asks or tells the renderer.
pub(crate) enum PathCall<'a> {
    /// Whether this batch row is placed by the GPU (answered with `true`).
    OnGpu(u32),
    /// A GPU path batch's frame.
    Frame(u32, &'a Batch, &'a PathFrame<'a>),
}

impl super::Assets3D {
    /// Hands each path batch's frame to `renderer`: on the GPU path its
    /// clock (and the motions and paths that changed), on the CPU path its
    /// instances, placed on the CPU and listed as moved (the moves' flush
    /// hands them over next). Without a renderer nothing is placed (reads
    /// work it out). Allocates nothing in steady frames.
    pub(crate) fn flush_instance_paths(&mut self, mut renderer: Option<&mut dyn FnMut(PathCall<'_>) -> bool>) {
        let mut any = false;
        for row in 0..self.instance_batches.len() {
            let Some(Some(batch)) = self.instance_batches.get_mut(row) else {
                continue;
            };
            let Some(state) = batch.paths.as_deref_mut() else {
                continue;
            };
            any = true;
            if (state.time - state.epoch).abs() >= REBASE_SECONDS {
                state.rebase();
            }
            state.changed.sort_unstable();
            state.changed.dedup();
            let live = !batch.suspended;
            let on_gpu = match renderer.as_mut() {
                Some(send) if live => send(PathCall::OnGpu(row as u32)),
                _ => false,
            };
            match renderer.as_mut() {
                Some(send) if on_gpu => {
                    let batch: &Batch = batch;
                    let Some(state) = batch.paths.as_deref() else {
                        continue;
                    };
                    let moving =
                        state.time != state.drawn || state.all || state.paths_changed || !state.changed.is_empty();
                    let frame = PathFrame {
                        time: state.since_epoch(),
                        past: (state.drawn - state.epoch) as f32,
                        changed: &state.changed,
                        all: state.all,
                        paths: state.paths_changed,
                        cells: state.cells_changed,
                        moving,
                    };
                    send(PathCall::Frame(row as u32, batch, &frame));
                }
                Some(_) if live => {
                    if batch.place_on_paths() && !self.moved_rows.contains(&(row as u32)) {
                        self.moved_rows.push(row as u32);
                    }
                }
                // Withdrawn: handed over whole when it comes back.
                Some(_) => continue,
                None => {}
            }
            let Some(Some(batch)) = self.instance_batches.get_mut(row) else {
                continue;
            };
            let Some(state) = batch.paths.as_deref_mut() else {
                continue;
            };
            state.changed.clear();
            state.all = false;
            state.paths_changed = false;
            state.cells_changed = false;
            state.drawn = state.time;
        }
        if any {
            self.instance_batch_revision = self.instance_batch_revision.wrapping_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::vec3;

    /// The words of a motion as the engine keeps them at its epoch.
    fn words(m: &PathMotion, phase: f32) -> MotionWords {
        [
            [f32::from_bits(m.path | (m.end.bits() << 24)), m.offset, m.speed, phase],
            [m.lane, m.bob_height, m.bob_rate, m.bank],
        ]
    }

    fn line() -> BakedPaths {
        BakedPaths::bake(&[InstancePath::polyline(vec![Vec3::ZERO, vec3(10.0, 0.0, 0.0)])])
    }

    fn near(a: Vec3, b: Vec3) {
        assert!((a - b).abs().max_element() < 1e-4, "{a} against {b}");
    }

    #[test]
    fn a_looping_instance_starts_again_at_the_start() {
        let [_, _, z, w] = line().place(&words(&PathMotion::new(0, 0.0, 3.0), 0.0), 4.0);
        near(w, vec3(2.0, 0.0, 0.0));
        // -Z faces the way it travels.
        near(z, -Vec3::X);
    }

    #[test]
    fn a_ping_pong_instance_turns_round_at_the_end() {
        let m = PathMotion::new(0, 0.0, 3.0).with_end(PathEnd::PingPong);
        let [_, _, z, w] = line().place(&words(&m, 0.0), 4.0);
        near(w, vec3(8.0, 0.0, 0.0));
        near(z, Vec3::X);
        // And again at the start.
        let [_, _, z, w] = line().place(&words(&m, 0.0), 7.0);
        near(w, vec3(1.0, 0.0, 0.0));
        near(z, -Vec3::X);
    }

    #[test]
    fn a_stopping_instance_stays_at_the_end_facing_the_way_it_went() {
        let m = PathMotion::new(0, 0.0, 3.0).with_end(PathEnd::Stop);
        let [_, _, z, w] = line().place(&words(&m, 0.0), 40.0);
        near(w, vec3(10.0, 0.0, 0.0));
        near(z, -Vec3::X);
        let back = m.with_speed(-3.0).with_offset(5.0);
        let [_, _, z, w] = line().place(&words(&back, 0.0), 40.0);
        near(w, Vec3::ZERO);
        near(z, Vec3::X);
    }

    #[test]
    fn a_negative_speed_travels_backwards_and_faces_that_way() {
        let [_, _, z, w] = line().place(&words(&PathMotion::new(0, 2.0, -1.0), 0.0), 3.0);
        near(w, vec3(9.0, 0.0, 0.0));
        near(z, Vec3::X);
    }

    #[test]
    fn a_lane_keeps_to_the_right_of_the_way_it_travels() {
        let m = PathMotion::new(0, 5.0, 1.0).with_lane(1.5);
        let [x, y, _, w] = line().place(&words(&m, 0.0), 0.0);
        // Travelling +X with +Y up, its right is +Z.
        near(x, Vec3::Z);
        near(y, Vec3::Y);
        near(w, vec3(5.0, 0.0, 1.5));
        let [_, _, _, w] = line().place(&words(&m.with_speed(-1.0), 0.0), 0.0);
        near(w, vec3(5.0, 0.0, -1.5));
    }

    #[test]
    fn a_bob_rises_and_falls_by_its_height() {
        let m = PathMotion::new(0, 5.0, 0.0).with_bob(0.5, 2.0);
        let at = |t: f32| line().place(&words(&m, 0.25), t)[3].y;
        // A quarter cycle in: at the top; half a cycle on: at the bottom.
        assert!((at(0.0) - 0.5).abs() < 1e-4);
        assert!((at(0.25) + 0.5).abs() < 1e-4);
        assert!((at(0.5) - 0.5).abs() < 1e-4);
        assert!((at(0.125)).abs() < 1e-4);
    }

    #[test]
    fn banking_leans_into_turns_both_ways_round() {
        let ring: Vec<Vec3> = (0..16)
            .map(|i| {
                let a = i as f32 / 16.0 * std::f32::consts::TAU;
                vec3(a.cos(), 0.0, a.sin()) * 20.0
            })
            .collect();
        let baked = BakedPaths::bake(&[InstancePath::polyline(ring).with_closed(true)]);
        for speed in [15.0, -15.0] {
            let m = PathMotion::new(0, 30.0, speed).with_bank(1.0);
            let [x, y, z, w] = baked.place(&words(&m, 0.0), 0.0);
            let inward = (-w).normalize();
            assert!(y.dot(inward) > 0.3, "{speed}: leans in: up {y}, inward {inward}");
            assert!(y.y > 0.5, "{speed}: and not over");
            // Still a rotation.
            assert!((x.cross(y) - z).length() < 1e-4);
            let flat = baked.place(&words(&m.with_bank(0.0), 0.0), 0.0)[1];
            near(flat, Vec3::Y);
        }
    }

    #[test]
    fn a_smooth_path_passes_through_its_points() {
        let points = vec![
            vec3(0.0, 0.0, 0.0),
            vec3(10.0, 0.0, 3.0),
            vec3(20.0, 2.0, 0.0),
            vec3(30.0, 0.0, -4.0),
        ];
        for closed in [false, true] {
            let path = InstancePath::smooth(points.clone()).with_closed(closed);
            let sampled = path.sampled(0);
            for p in &points {
                assert!(sampled.iter().any(|q| q.distance(*p) < 1e-4), "{closed}: through {p}");
            }
            assert_eq!(sampled.len(), (points.len() - usize::from(!closed)) * 8 + 1);
            let polyline = InstancePath::polyline(points.clone()).with_closed(closed).length();
            assert!(path.length() > polyline, "a curve is longer than its chords");
        }
    }

    #[test]
    fn a_closed_path_comes_back_to_its_first_point() {
        let square = vec![
            Vec3::ZERO,
            vec3(2.0, 0.0, 0.0),
            vec3(2.0, 0.0, 2.0),
            vec3(0.0, 0.0, 2.0),
        ];
        assert_eq!(InstancePath::polyline(square.clone()).length(), 6.0);
        assert_eq!(InstancePath::polyline(square.clone()).with_closed(true).length(), 8.0);
        // Its first point given again at the end changes nothing.
        let mut again = square.clone();
        again.push(Vec3::ZERO);
        assert_eq!(InstancePath::polyline(again).with_closed(true).length(), 8.0);
        // Round the corner at the start, the tangent is the corner's.
        let baked = BakedPaths::bake(&[InstancePath::polyline(square).with_closed(true)]);
        let [_, _, z, _] = baked.place(&words(&PathMotion::new(0, 0.0, 1.0), 0.0), 0.0);
        near(-z, vec3(1.0, 0.0, -1.0).normalize());
    }

    #[test]
    fn a_path_of_one_point_holds_its_instances_there() {
        let baked = BakedPaths::bake(&[InstancePath::polyline(vec![vec3(1.0, 2.0, 3.0)])]);
        let [x, y, z, w] = baked.place(&words(&PathMotion::new(0, 4.0, 2.0), 0.0), 9.0);
        near(w, vec3(1.0, 2.0, 3.0));
        near(x, Vec3::X);
        near(y, Vec3::Y);
        near(z, Vec3::Z);
    }

    #[test]
    fn moving_the_epoch_keeps_every_instance_where_it_is() {
        let paths = [
            InstancePath::smooth(vec![Vec3::ZERO, vec3(50.0, 0.0, 10.0), vec3(90.0, 5.0, -20.0)]),
            InstancePath::polyline(vec![Vec3::ZERO, vec3(0.0, 0.0, 40.0), vec3(40.0, 0.0, 40.0)]).with_closed(true),
        ];
        let motions = [
            PathMotion::new(0, 3.0, 7.0),
            PathMotion::new(0, 3.0, 7.0).with_end(PathEnd::PingPong),
            PathMotion::new(0, 3.0, -4.0).with_end(PathEnd::Stop),
            PathMotion::new(1, 100.0, 11.0).with_bob(0.4, 0.3).with_lane(-1.0),
            PathMotion::new(1, 7.0, -3.5).with_end(PathEnd::PingPong).with_bank(1.0),
        ];
        let mut state = PathState {
            baked: BakedPaths::bake(&paths),
            motion: Vec::new(),
            time: 0.0,
            epoch: 0.0,
            drawn: 0.0,
            scale: 1.0,
            paused: false,
            changed: Vec::new(),
            all: false,
            paths_changed: false,
            cells_changed: false,
            placed: None,
        };
        state.motion = motions.iter().enumerate().map(|(i, m)| state.words(m, i)).collect();
        let fresh = state.clone();
        for time in [100.0, 200.5, 255.9] {
            let mut state = fresh.clone();
            state.time = time;
            let before: Vec<Mat4> = (0..motions.len()).map(|i| state.transform_at(i)).collect();
            state.rebase();
            assert_eq!(state.since_epoch(), 0.0);
            assert!(state.all, "every motion is uploaded again");
            for (i, m) in before.iter().enumerate() {
                let now = state.transform_at(i);
                assert!(
                    now.abs_diff_eq(*m, 2e-3),
                    "{time}: instance {i} is where it was: {now} against {m}"
                );
            }
        }
    }

    #[test]
    fn a_clock_running_for_a_day_still_places_instances_exactly() {
        let mut state = PathState {
            baked: line(),
            motion: Vec::new(),
            time: 0.0,
            epoch: 0.0,
            drawn: 0.0,
            scale: 1.0,
            paused: false,
            changed: Vec::new(),
            all: false,
            paths_changed: false,
            cells_changed: false,
            placed: None,
        };
        state.motion = vec![state.words(&PathMotion::new(0, 1.0, 3.7), 0)];
        // Frames of a 60 Hz game for a day, a rebase as the flush makes them.
        let dt = 1.0 / 60.0;
        for _ in 0..(24 * 3600 * 60 / 1000) {
            state.time += dt * 1000.0;
            if state.time - state.epoch >= REBASE_SECONDS {
                state.rebase();
            }
        }
        let expected = (1.0 + f64::from(3.7f32) * state.time).rem_euclid(10.0) as f32;
        let got = state.transform_at(0).w_axis.x;
        assert!((got - expected).abs() < 1e-3, "{got} against {expected}");
    }

    #[test]
    fn the_offset_read_back_keeps_an_instance_where_it_is() {
        let baked = line();
        for end in [PathEnd::Loop, PathEnd::PingPong, PathEnd::Stop] {
            let m = PathMotion::new(0, 1.0, 3.7).with_end(end);
            for time in [0.5, 3.0, 6.0] {
                let w = words(&m, 0.0);
                let offset = baked.offset_now(&w, time);
                let again = words(&m.with_offset(offset), 0.0);
                near(baked.place(&w, time)[3], baked.place(&again, 0.0)[3]);
            }
        }
    }

    #[test]
    #[should_panic(expected = "instance path 1 has no points")]
    fn a_path_without_points_is_refused() {
        BakedPaths::bake(&[InstancePath::polyline(vec![Vec3::ZERO]), InstancePath::polyline(vec![])]);
    }

    #[test]
    #[should_panic(expected = "instance path 0 has a point that is not finite")]
    fn a_path_through_a_point_that_is_not_finite_is_refused() {
        BakedPaths::bake(&[InstancePath::polyline(vec![Vec3::ZERO, Vec3::NAN])]);
    }
}
