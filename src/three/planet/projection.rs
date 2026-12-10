//! Map projections: latitude and longitude to the flat map's coordinates
//! and back.

use std::f64::consts::FRAC_PI_4;
use std::sync::Arc;

use glam::DVec2;

use super::geo::LatLon;

type ToMap = Arc<dyn Fn(LatLon) -> DVec2 + Send + Sync>;
type ToGeo = Arc<dyn Fn(DVec2) -> LatLon + Send + Sync>;

/// How a flat map is laid over a planet: two functions, from latitude and
/// longitude to map coordinates and back, in `f64`.
///
/// Map coordinates are `(east, north)` in the map's units (metres for the
/// ready-made ones). The flat scene puts map east along +X and map north
/// along −Z (see [`Handover`](super::Handover)).
///
/// [`equirectangular`](Self::equirectangular) and
/// [`lambert_conformal_conic`](Self::lambert_conformal_conic) are ready
/// made, on a sphere; [`new`](Self::new) takes any pair (an ellipsoidal
/// projection from a geodesy crate, a game's own grid). The pair must be
/// each other's inverse over the map.
///
/// ```
/// use ponko::planet::{LatLon, MapProjection};
/// use ponko::math::DVec2;
/// let r = 6_371_000.0;
/// let map = MapProjection::lambert_conformal_conic(r, LatLon::new(52.0, 10.0), 35.0, 65.0);
/// let paris = LatLon::new(48.8566, 2.3522);
/// let xy = map.to_map(paris);
/// let back = map.to_geo(xy);
/// assert!((back.lat - paris.lat).abs() < 1e-9 && (back.lon - paris.lon).abs() < 1e-9);
/// // A projection of the game's own: here, the plate carrée in degrees.
/// let degrees = MapProjection::new(|p: LatLon| DVec2::new(p.lon, p.lat), |m: DVec2| LatLon::new(m.y, m.x));
/// assert_eq!(degrees.to_map(paris), DVec2::new(2.3522, 48.8566));
/// ```
#[derive(Clone)]
pub struct MapProjection {
    to_map: ToMap,
    to_geo: ToGeo,
}

impl std::fmt::Debug for MapProjection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MapProjection").finish_non_exhaustive()
    }
}

impl MapProjection {
    /// A projection from its two functions: `to_map` from latitude and
    /// longitude to map `(east, north)`, `to_geo` back.
    #[must_use]
    pub fn new(
        to_map: impl Fn(LatLon) -> DVec2 + Send + Sync + 'static,
        to_geo: impl Fn(DVec2) -> LatLon + Send + Sync + 'static,
    ) -> Self {
        Self {
            to_map: Arc::new(to_map),
            to_geo: Arc::new(to_geo),
        }
    }

    /// The equirectangular projection on a sphere of `radius`: map
    /// `(0, 0)` at `origin`, true to scale along the meridians everywhere
    /// and along the parallels at latitude `standard_parallel` (and its
    /// mirror south). `x = R·(λ − λ₀)·cos φ₁`, `y = R·(φ − φ₀)`.
    /// Longitudes are taken the short way round from `origin`.
    ///
    /// ```
    /// use ponko::planet::{LatLon, MapProjection};
    /// let map = MapProjection::equirectangular(6_371_000.0, LatLon::new(0.0, 0.0), 0.0);
    /// // A degree along the equator.
    /// assert!((map.to_map(LatLon::new(0.0, 1.0)).x - 111_194.93).abs() < 0.01);
    /// ```
    #[must_use]
    pub fn equirectangular(radius: f64, origin: LatLon, standard_parallel: f64) -> Self {
        let cos1 = standard_parallel.to_radians().cos();
        Self::new(
            move |p: LatLon| {
                let dlon = wrap_degrees(p.lon - origin.lon).to_radians();
                DVec2::new(radius * dlon * cos1, radius * (p.lat - origin.lat).to_radians())
            },
            move |m: DVec2| {
                let lat = origin.lat + (m.y / radius).to_degrees();
                let lon = origin.lon + (m.x / (radius * cos1)).to_degrees();
                LatLon::new(lat, wrap_degrees(lon))
            },
        )
    }

    /// The Lambert conformal conic projection on a sphere of `radius`
    /// (Snyder, *Map Projections: A Working Manual*, 1987, §15): map
    /// `(0, 0)` at `origin` (its longitude the central meridian), true to
    /// scale along the standard parallels `parallel1` and `parallel2`
    /// (degrees; equal for the one-parallel form). Conformal: shapes and
    /// angles are kept locally, so a camera handed over keeps the
    /// neighbourhood of its anchor exactly (up to the projection's scale
    /// and meridian convergence there, which [`Handover`](super::Handover)
    /// takes into account). Meant for mid latitudes; the pole on the
    /// cone's side maps to its apex.
    ///
    /// ```
    /// use ponko::planet::{LatLon, MapProjection};
    /// // Snyder's worked example on the unit sphere (p. 296).
    /// let map = MapProjection::lambert_conformal_conic(1.0, LatLon::new(23.0, -96.0), 33.0, 45.0);
    /// let xy = map.to_map(LatLon::new(35.0, -75.0));
    /// assert!((xy.x - 0.2966785).abs() < 1e-7 && (xy.y - 0.2462112).abs() < 1e-7);
    /// ```
    #[must_use]
    pub fn lambert_conformal_conic(radius: f64, origin: LatLon, parallel1: f64, parallel2: f64) -> Self {
        let (p1, p2) = (parallel1.to_radians(), parallel2.to_radians());
        let t = |phi: f64| (FRAC_PI_4 + phi * 0.5).tan();
        let n = if (p1 - p2).abs() < 1e-12 {
            p1.sin()
        } else {
            (p1.cos() / p2.cos()).ln() / (t(p2) / t(p1)).ln()
        };
        let f = p1.cos() * t(p1).powf(n) / n;
        let rho0 = radius * f / t(origin.lat.to_radians()).powf(n);
        Self::new(
            move |p: LatLon| {
                let phi = p.lat.to_radians();
                let rho = if (phi.abs() - std::f64::consts::FRAC_PI_2).abs() < 1e-15 && phi * n > 0.0 {
                    0.0
                } else {
                    radius * f / t(phi).powf(n)
                };
                let theta = n * wrap_degrees(p.lon - origin.lon).to_radians();
                DVec2::new(rho * theta.sin(), rho0 - rho * theta.cos())
            },
            move |m: DVec2| {
                let (x, y) = (m.x, rho0 - m.y);
                let rho = n.signum() * x.hypot(y);
                let theta = if n < 0.0 { (-x).atan2(-y) } else { x.atan2(y) };
                let lat = if rho == 0.0 {
                    90f64.copysign(n)
                } else {
                    (2.0 * (radius * f / rho).powf(1.0 / n).atan() - std::f64::consts::FRAC_PI_2).to_degrees()
                };
                LatLon::new(lat, wrap_degrees(origin.lon + (theta / n).to_degrees()))
            },
        )
    }

    /// Where `place` lies on the map: `(east, north)`.
    #[must_use]
    pub fn to_map(&self, place: LatLon) -> DVec2 {
        (self.to_map)(place)
    }

    /// The place at map point `map`.
    #[must_use]
    pub fn to_geo(&self, map: DVec2) -> LatLon {
        (self.to_geo)(map)
    }

    /// How a step on the ground at `at` shows on the map, on a planet of
    /// `radius`: the map vectors of one unit east and one unit north there
    /// (central differences, a few hundred-thousandths of the radius
    /// wide). For a conformal projection the two are at right angles and
    /// of one length, the projection's scale there; the angle from map east
    /// to the first is the meridian convergence.
    ///
    /// ```
    /// use ponko::planet::{LatLon, MapProjection};
    /// let map = MapProjection::equirectangular(1000.0, LatLon::new(0.0, 0.0), 0.0);
    /// let [east, north] = map.local_axes(LatLon::new(60.0, 0.0), 1000.0);
    /// // Twice too long along the parallels at 60°, true along the meridians.
    /// assert!((east.x - 2.0).abs() < 1e-6 && (north.y - 1.0).abs() < 1e-6);
    /// ```
    #[must_use]
    pub fn local_axes(&self, at: LatLon, radius: f64) -> [glam::DVec2; 2] {
        // Half a step each way, in degrees of latitude.
        let step: f64 = 2e-5;
        let metres = (2.0 * step).to_radians() * radius;
        let cos_lat = at.lat.to_radians().cos().max(1e-9);
        let east = self.to_map(LatLon::new(at.lat, at.lon + step / cos_lat))
            - self.to_map(LatLon::new(at.lat, at.lon - step / cos_lat));
        let north = self.to_map(LatLon::new(at.lat + step, at.lon)) - self.to_map(LatLon::new(at.lat - step, at.lon));
        [east / metres, north / metres]
    }
}

/// Degrees in −180 to 180.
fn wrap_degrees(d: f64) -> f64 {
    let w = (d + 180.0).rem_euclid(360.0) - 180.0;
    if w == -180.0 && d > 0.0 { 180.0 } else { w }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Snyder (1987), p. 296: the Lambert conformal conic on the unit
    /// sphere, standard parallels 33° and 45° N, origin 23° N 96° W, at
    /// 35° N 75° W.
    #[test]
    fn lambert_matches_snyders_worked_example() {
        let map = MapProjection::lambert_conformal_conic(1.0, LatLon::new(23.0, -96.0), 33.0, 45.0);
        let xy = map.to_map(LatLon::new(35.0, -75.0));
        assert!((xy.x - 0.296_678_5).abs() < 1e-7, "{xy}");
        assert!((xy.y - 0.246_211_2).abs() < 1e-7, "{xy}");
        let back = map.to_geo(xy);
        assert!(
            (back.lat - 35.0).abs() < 1e-10 && (back.lon + 75.0).abs() < 1e-10,
            "{back:?}"
        );
    }

    #[test]
    fn lambert_is_true_to_scale_and_conformal_on_its_standard_parallels() {
        let r = 6_371_000.0;
        let map = MapProjection::lambert_conformal_conic(r, LatLon::new(50.0, 10.0), 40.0, 60.0);
        for lat in [40.0, 60.0] {
            let [east, north] = map.local_axes(LatLon::new(lat, 25.0), r);
            assert!((east.length() - 1.0).abs() < 1e-8, "{lat}: {}", east.length());
            assert!((north.length() - 1.0).abs() < 1e-8, "{lat}");
            assert!(east.dot(north).abs() < 1e-8);
        }
        // Between them, smaller; still conformal.
        let [east, north] = map.local_axes(LatLon::new(50.0, -5.0), r);
        assert!(east.length() < 0.99 && (east.length() - north.length()).abs() < 1e-8);
        // Off the central meridian the meridians lean: here by n·Δλ.
        let n = (40f64.to_radians().cos() / 60f64.to_radians().cos()).ln()
            / ((FRAC_PI_4 + 30f64.to_radians()).tan() / (FRAC_PI_4 + 20f64.to_radians()).tan()).ln();
        let convergence = east.y.atan2(east.x);
        assert!((convergence + n * 15f64.to_radians()).abs() < 1e-7, "{convergence}");
    }

    #[test]
    fn lambert_with_one_standard_parallel_and_south_of_the_equator() {
        let map = MapProjection::lambert_conformal_conic(1.0, LatLon::new(-30.0, 140.0), -35.0, -35.0);
        for p in [
            LatLon::new(-20.0, 150.0),
            LatLon::new(-45.0, 120.0),
            LatLon::new(-35.0, 140.0),
        ] {
            let back = map.to_geo(map.to_map(p));
            assert!(
                (back.lat - p.lat).abs() < 1e-9 && (back.lon - p.lon).abs() < 1e-9,
                "{p:?} {back:?}"
            );
        }
        assert!(map.to_map(LatLon::new(-30.0, 140.0)).length() < 1e-12);
    }

    #[test]
    fn equirectangular_known_values_and_round_trips() {
        let r = 6_371_000.0;
        let map = MapProjection::equirectangular(r, LatLon::new(45.0, 10.0), 45.0);
        assert!(map.to_map(LatLon::new(45.0, 10.0)).length() < 1e-9);
        // One degree east at the standard parallel: a degree of the equator times cos 45°.
        let degree = r * std::f64::consts::PI / 180.0;
        let east = map.to_map(LatLon::new(45.0, 11.0));
        assert!((east.x - degree * 45f64.to_radians().cos()).abs() < 1e-6 && east.y.abs() < 1e-9);
        let north = map.to_map(LatLon::new(46.0, 10.0));
        assert!((north.y - degree).abs() < 1e-6);
        // Across the antimeridian, the short way.
        let map = MapProjection::equirectangular(r, LatLon::new(0.0, 179.0), 0.0);
        assert!((map.to_map(LatLon::new(0.0, -179.0)).x - 2.0 * degree).abs() < 1e-6);
        let back = map.to_geo(DVec2::new(2.0 * degree, 0.0));
        assert!((back.lon + 179.0).abs() < 1e-9, "{back:?}");
    }

    #[test]
    fn wrapping_keeps_both_ends() {
        assert_eq!(wrap_degrees(190.0), -170.0);
        assert_eq!(wrap_degrees(180.0), 180.0);
        assert_eq!(wrap_degrees(-180.0), -180.0);
        assert_eq!(wrap_degrees(-190.0), 170.0);
    }
}
