//! Lines through points that things go along, by themselves (`ponko::path`) or
//! by the thousand on the GPU (`Graphics::create_path_batch`).

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// A centripetal Catmull-Rom spline through `points` (more than two),
/// `samples` straight segments a span; closed, it ends on the first point.
#[must_use]
pub fn smooth_line(points: &[Vec3], closed: bool, samples: u32) -> Vec<Vec3> {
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

/// What something does at the end of its path.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
    #[doc(hidden)]
    #[must_use]
    pub fn bits(self) -> u32 {
        match self {
            PathEnd::Loop => 0,
            PathEnd::PingPong => 1,
            PathEnd::Stop => 2,
        }
    }
    #[doc(hidden)]
    #[must_use]
    pub fn of(bits: u32) -> Self {
        match bits {
            1 => PathEnd::PingPong,
            2 => PathEnd::Stop,
            _ => PathEnd::Loop,
        }
    }
}
