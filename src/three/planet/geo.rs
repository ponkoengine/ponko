//! Latitude and longitude, points on a planet, the cube the planet's
//! patches are cut from, and rays against the sphere. All `f64`.

use glam::{DVec2, DVec3};

/// A place on a planet: latitude and longitude in degrees, `f64`.
///
/// Latitude is north of the equator (−90 to 90), longitude east of the
/// prime meridian (−180 to 180). In the planet's own frame, whose axes are
/// the world's, +Y is the north pole, latitude 0 longitude 0 is +X and
/// longitude 90° east is −Z: a right-handed frame in which east, north and
/// up at any place are a right-handed set too ([`east_north_up`](Self::east_north_up)).
///
/// ```
/// use ponko::planet::LatLon;
/// use ponko::math::DVec3;
/// let north_pole = LatLon::new(90.0, 0.0).direction();
/// assert!((north_pole - DVec3::Y).length() < 1e-12);
/// let east = LatLon::new(0.0, 90.0).direction();
/// assert!((east - DVec3::NEG_Z).length() < 1e-12);
/// let back = LatLon::from_direction(LatLon::new(45.0, -120.0).direction());
/// assert!((back.lat - 45.0).abs() < 1e-9 && (back.lon + 120.0).abs() < 1e-9);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LatLon {
    /// Degrees north of the equator, −90 to 90.
    pub lat: f64,
    /// Degrees east of the prime meridian, −180 to 180.
    pub lon: f64,
}

impl LatLon {
    /// `lat` degrees north, `lon` degrees east.
    #[must_use]
    pub const fn new(lat: f64, lon: f64) -> Self {
        Self { lat, lon }
    }

    /// The unit vector from the planet's centre through this place, in the
    /// planet's frame (see [`LatLon`]).
    #[must_use]
    pub fn direction(self) -> DVec3 {
        let (sin_lat, cos_lat) = self.lat.to_radians().sin_cos();
        let (sin_lon, cos_lon) = self.lon.to_radians().sin_cos();
        DVec3::new(cos_lat * cos_lon, sin_lat, -cos_lat * sin_lon)
    }

    /// The place a direction from the planet's centre points at (any
    /// length; zero gives latitude 0, longitude 0).
    #[must_use]
    pub fn from_direction(direction: DVec3) -> Self {
        let d = direction.normalize_or(DVec3::X);
        let lat = d.y.clamp(-1.0, 1.0).asin().to_degrees();
        let lon = if d.x == 0.0 && d.z == 0.0 {
            0.0
        } else {
            (-d.z).atan2(d.x).to_degrees()
        };
        Self { lat, lon }
    }

    /// The same place with its longitude in −180 to 180 and its latitude
    /// clamped to −90 to 90.
    ///
    /// ```
    /// use ponko::planet::LatLon;
    /// assert_eq!(LatLon::new(10.0, 190.0).normalized(), LatLon::new(10.0, -170.0));
    /// ```
    #[must_use]
    pub fn normalized(self) -> Self {
        let lon = (self.lon + 180.0).rem_euclid(360.0) - 180.0;
        Self {
            lat: self.lat.clamp(-90.0, 90.0),
            lon,
        }
    }

    /// East, north and up at this place, unit vectors in the planet's
    /// frame. At the poles "north" is along the meridian of this longitude
    /// and "east" across it.
    #[must_use]
    pub fn east_north_up(self) -> [DVec3; 3] {
        let (sin_lat, cos_lat) = self.lat.to_radians().sin_cos();
        let (sin_lon, cos_lon) = self.lon.to_radians().sin_cos();
        let up = DVec3::new(cos_lat * cos_lon, sin_lat, -cos_lat * sin_lon);
        let east = DVec3::new(-sin_lon, 0.0, -cos_lon);
        let north = DVec3::new(-sin_lat * cos_lon, cos_lat, sin_lat * sin_lon);
        [east, north, up]
    }

    /// The great-circle distance to `other` over a sphere of `radius`.
    ///
    /// ```
    /// use ponko::planet::LatLon;
    /// // A quarter of the way round.
    /// let d = LatLon::new(0.0, 0.0).distance_to(LatLon::new(0.0, 90.0), 1000.0);
    /// assert!((d - 1000.0 * std::f64::consts::FRAC_PI_2).abs() < 1e-9);
    /// ```
    #[must_use]
    pub fn distance_to(self, other: LatLon, radius: f64) -> f64 {
        let (a, b) = (self.direction(), other.direction());
        // atan2 of the cross and dot products: accurate at every distance.
        a.cross(b).length().atan2(a.dot(b)) * radius
    }
}

/// The nearest distance along a ray (`origin`, unit `dir`) to a sphere of
/// `radius` at the origin, from outside or inside; `None` if it misses or
/// the sphere is behind.
pub(crate) fn ray_sphere(origin: DVec3, dir: DVec3, radius: f64) -> Option<f64> {
    let b = origin.dot(dir);
    let c = origin.length_squared() - radius * radius;
    let disc = b * b - c;
    if disc < 0.0 {
        return None;
    }
    let root = disc.sqrt();
    // The numerically stable pair of roots.
    let q = -b - root.copysign(b);
    let (t0, t1) = if q == 0.0 { (0.0, 0.0) } else { (q, c / q) };
    let (near, far) = if t0 < t1 { (t0, t1) } else { (t1, t0) };
    if near >= 0.0 {
        Some(near)
    } else if far >= 0.0 {
        Some(far)
    } else {
        None
    }
}

/// The six faces of the cube the sphere is cut from: each face's outward
/// axis and the two axes along it, with `u × v = normal`, so a patch's
/// grid, walked along `u` then `v`, winds counter-clockwise seen from
/// outside.
pub(crate) const FACES: [[DVec3; 3]; 6] = [
    [DVec3::X, DVec3::NEG_Z, DVec3::Y],
    [DVec3::NEG_X, DVec3::Z, DVec3::Y],
    [DVec3::Y, DVec3::X, DVec3::NEG_Z],
    [DVec3::NEG_Y, DVec3::X, DVec3::Z],
    [DVec3::Z, DVec3::X, DVec3::Y],
    [DVec3::NEG_Z, DVec3::NEG_X, DVec3::Y],
];

/// A face coordinate (−1 to 1, or a little beyond for the border samples)
/// warped so that equal steps make about equal angles on the sphere: the
/// equal-angle cube. Exactly ±1 at the face's edges, and odd, so faces
/// meeting at an edge compute the same points.
pub(crate) fn warp(s: f64) -> f64 {
    let a = s.abs();
    let w = if a == 1.0 {
        1.0
    } else {
        (a * std::f64::consts::FRAC_PI_4).tan()
    };
    w.copysign(s)
}

/// The inverse of [`warp`].
pub(crate) fn unwarp(w: f64) -> f64 {
    let a = w.abs();
    let s = if a == 1.0 {
        1.0
    } else {
        a.atan() / std::f64::consts::FRAC_PI_4
    };
    s.copysign(w)
}

/// The unit direction of face coordinates `(s, t)` on `face`.
pub(crate) fn face_direction(face: usize, s: f64, t: f64) -> DVec3 {
    let [n, u, v] = FACES[face];
    (n + u * warp(s) + v * warp(t)).normalize()
}

/// Which face a direction is on, and its face coordinates there.
pub(crate) fn face_coords(direction: DVec3) -> (usize, DVec2) {
    let a = direction.abs();
    let face = if a.x >= a.y && a.x >= a.z {
        usize::from(direction.x < 0.0)
    } else if a.y >= a.z {
        2 + usize::from(direction.y < 0.0)
    } else {
        4 + usize::from(direction.z < 0.0)
    };
    let [n, u, v] = FACES[face];
    let d = direction / direction.dot(n);
    (face, DVec2::new(unwarp(d.dot(u)), unwarp(d.dot(v))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn east_north_up_is_right_handed_and_matches_the_derivatives() {
        for &(lat, lon) in &[(0.0, 0.0), (45.0, 30.0), (-60.0, -150.0), (89.0, 10.0)] {
            let p = LatLon::new(lat, lon);
            let [e, n, u] = p.east_north_up();
            assert!((e.cross(n) - u).length() < 1e-12, "{lat} {lon}");
            let step = 1e-6;
            let de = LatLon::new(lat, lon + step).direction() - p.direction();
            let dn = LatLon::new(lat + step, lon).direction() - p.direction();
            assert!(de.normalize().dot(e) > 0.999_999);
            assert!(dn.normalize().dot(n) > 0.999_999);
        }
    }

    #[test]
    fn faces_are_right_handed_and_share_their_edges() {
        for [n, u, v] in FACES {
            assert_eq!(u.cross(v), n);
        }
        // Every point on an edge of one face is, exactly, a point on an
        // edge of another.
        for face in 0..6 {
            for k in 0..=16 {
                let t = -1.0 + f64::from(k) / 8.0;
                for (s, t) in [(1.0, t), (-1.0, t), (t, 1.0), (t, -1.0)] {
                    let d = face_direction(face, s, t);
                    let shared = (0..6).filter(|&f| f != face).any(|f| {
                        (0..=16).any(|j| {
                            let w = -1.0 + f64::from(j) / 8.0;
                            [(1.0, w), (-1.0, w), (w, 1.0), (w, -1.0)]
                                .iter()
                                .any(|&(a, b)| face_direction(f, a, b) == d)
                        })
                    });
                    assert!(shared, "face {face} ({s}, {t})");
                }
            }
        }
    }

    #[test]
    fn face_coords_invert_face_direction() {
        for face in 0..6 {
            for &(s, t) in &[(0.0, 0.0), (0.3, -0.7), (-0.99, 0.5)] {
                let (f, st) = face_coords(face_direction(face, s, t));
                assert_eq!(f, face);
                assert!((st - DVec2::new(s, t)).length() < 1e-12);
            }
        }
    }

    #[test]
    fn rays_hit_the_near_side_from_outside_and_the_far_side_from_inside() {
        let t = ray_sphere(DVec3::new(0.0, 0.0, 10.0), DVec3::NEG_Z, 2.0).unwrap();
        assert!((t - 8.0).abs() < 1e-12);
        let t = ray_sphere(DVec3::ZERO, DVec3::X, 2.0).unwrap();
        assert!((t - 2.0).abs() < 1e-12);
        assert_eq!(ray_sphere(DVec3::new(0.0, 5.0, 10.0), DVec3::NEG_Z, 2.0), None);
        assert_eq!(ray_sphere(DVec3::new(0.0, 0.0, 10.0), DVec3::Z, 2.0), None);
        // Far from the planet, still to the millimetre.
        let r = 6_371_000.0;
        let t = ray_sphere(DVec3::new(0.0, 0.0, 4.0e7), DVec3::NEG_Z, r).unwrap();
        assert!((t - (4.0e7 - r)).abs() < 1e-6);
    }
}
