//! [`GlobeCamera`], an orbit camera for a planet, and [`Handover`], the
//! matching cameras of the globe and of the flat map laid over it.

use glam::{DMat3, DQuat, DVec2, DVec3, Vec2};

use super::geo::LatLon;
use super::globe::PlanetDesc;
use super::projection::MapProjection;
use crate::origin::WorldOrigin;
use crate::three::Camera3D;

/// A camera's place and turn in absolute world coordinates (`f64`): what
/// [`GlobeCamera::pose`] and the [`Handover`] hand out. Put it on a camera
/// with [`apply`](Self::apply).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlobePose {
    /// Where the eye is, in absolute world coordinates.
    pub position: DVec3,
    /// Which way it looks: it sees along its −Z axis, +Y up the screen.
    pub rotation: DQuat,
}

impl GlobePose {
    /// Puts the pose on `camera`: its position less the engine's world
    /// `origin` (`ctx.gfx.world_origin()`), and its rotation.
    pub fn apply(&self, camera: &mut Camera3D, origin: WorldOrigin) {
        camera.position = origin.to_local(self.position);
        camera.rotation = self.rotation.as_quat().normalize();
    }

    /// The direction it looks.
    #[must_use]
    pub fn forward(&self) -> DVec3 {
        self.rotation * DVec3::NEG_Z
    }
}

/// An orbit camera for a planet: it looks at a place on the ground
/// ([`target`](Self::target)) from a [`distance`](Self::distance), turned
/// by a [`heading`](Self::heading) (0 has north up the screen) and tilted
/// from straight down by a [`tilt`](Self::tilt). Drag to spin the globe
/// under the mouse, scroll to zoom (by a share of the distance, so it
/// zooms as well from orbit as near the ground), right-drag to turn and
/// tilt ([`mouse_controls`](Self::mouse_controls)).
///
/// Its state is the place, not the eye: zooming in and out keeps the place
/// in the middle of the screen, which is what the [`Handover`] to a flat
/// map keeps on screen. Each [`update`](Self::update) eases toward the
/// goal, places the camera (in `f64`, less the world origin) and sets its
/// near and far planes from its height: the near plane a share of the way
/// to the ground, the far one past the horizon, so the reverse-Z depth
/// serves from orbit to the surface.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::planet::{GlobeCamera, LatLon, PlanetDesc};
/// Game::new("t", 640, 360).run_headless_with(0, |ctx| {
///     let earth = PlanetDesc::new(6_371_000.0);
///     let mut globe = GlobeCamera::new(LatLon::new(48.0, 11.0), 2.0e7);
///     globe.zoom(3.0); // three scroll steps in
///     globe.update(&mut ctx.scene3d.camera, &earth, ctx.gfx.world_origin(), 10.0);
///     // The camera looks straight down at the place.
///     let ahead = ctx.scene3d.camera.forward().as_dvec3();
///     let down = -LatLon::new(48.0, 11.0).direction();
///     assert!(ahead.dot(down) > 0.999_999);
///     assert!(globe.altitude(&earth) < 2.0e7);
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct GlobeCamera {
    /// The place it looks at, in the middle of the screen.
    pub target: LatLon,
    /// The ground's height at the target, above sea level. Default 0.
    pub target_height: f64,
    /// How far the eye is from the target, in world units.
    pub distance: f64,
    /// Degrees clockwise from north of the way it faces: 0 puts north up
    /// the screen, 90 east. Default 0.
    pub heading: f64,
    /// Degrees from looking straight down: 0 looks down, 90 along the
    /// ground. Default 0.
    pub tilt: f64,
    /// The closest it comes to the target. Default 100.
    pub min_distance: f64,
    /// The farthest it goes. Default 1e8.
    pub max_distance: f64,
    /// The most it tilts, in degrees. Default 80.
    pub max_tilt_degrees: f64,
    /// How much one scroll step zooms, as a share of the distance.
    /// Default 0.15.
    pub zoom_step: f64,
    /// Degrees of heading and tilt per pixel of a right-drag. Default 0.25.
    pub turn_speed_degrees: f64,
    /// Half-life of the easing, in seconds (see
    /// [`damp`](crate::camera::damp)). 0 moves at once. Default 0.08.
    pub smoothing: f32,
    /// State: the target, distance, heading and tilt the camera is at now.
    current: Option<(LatLon, f64, f64, f64, f64)>,
}

impl Default for GlobeCamera {
    fn default() -> Self {
        Self::new(LatLon::default(), 2.0e7)
    }
}

impl GlobeCamera {
    /// Looking straight down at `target` from `distance` away, north up.
    #[must_use]
    pub fn new(target: LatLon, distance: f64) -> Self {
        Self {
            target,
            target_height: 0.0,
            distance,
            heading: 0.0,
            tilt: 0.0,
            min_distance: 100.0,
            max_distance: 1e8,
            max_tilt_degrees: 80.0,
            zoom_step: 0.15,
            turn_speed_degrees: 0.25,
            smoothing: 0.08,
            current: None,
        }
    }

    /// Zooms by `steps` scroll steps: in for positive, out for negative.
    pub fn zoom(&mut self, steps: f32) {
        self.distance = (self.distance * (1.0 - self.zoom_step).powf(f64::from(steps)))
            .clamp(self.min_distance, self.max_distance.max(self.min_distance));
    }

    /// Turns by `heading` degrees (clockwise) and tilts by `tilt` degrees.
    pub fn turn(&mut self, heading: f64, tilt: f64) {
        self.heading = (self.heading + heading).rem_euclid(360.0);
        self.tilt = (self.tilt + tilt).clamp(0.0, self.max_tilt_degrees);
    }

    /// Moves the target as if the ground were dragged `pixels` across a
    /// view `fov_y` radians tall and `height` pixels high: the ground under
    /// the middle of the screen follows the mouse.
    pub fn drag(&mut self, pixels: Vec2, fov_y: f32, height: f32, planet: &PlanetDesc) {
        let per_pixel = self.distance * 2.0 * f64::from(fov_y * 0.5).tan() / f64::from(height.max(1.0));
        let (sin_h, cos_h) = self.heading.to_radians().sin_cos();
        // The ground moves with the mouse: the target the other way.
        let right = -f64::from(pixels.x) * per_pixel;
        let up = f64::from(pixels.y) * per_pixel;
        let east = right * cos_h + up * sin_h;
        let north = -right * sin_h + up * cos_h;
        let r = planet.radius + self.target_height;
        let cos_lat = self.target.lat.to_radians().cos().max(1e-6);
        let lat = (self.target.lat + (north / r).to_degrees()).clamp(-89.9, 89.9);
        let lon = self.target.lon + (east / (r * cos_lat)).to_degrees();
        self.target = LatLon::new(lat, lon).normalized();
    }

    /// Drag with the left button to spin the globe, with the right (or
    /// middle) to turn and tilt, scroll to zoom.
    pub fn mouse_controls(&mut self, input: &crate::input::Input, camera: &Camera3D, planet: &PlanetDesc) {
        use crate::input::MouseButton;
        let delta = input.mouse_delta();
        if input.mouse_down(MouseButton::Left) {
            self.drag(delta, camera.fov_y, camera.viewport().y, planet);
        }
        if input.mouse_down(MouseButton::Right) || input.mouse_down(MouseButton::Middle) {
            self.turn(
                f64::from(delta.x) * self.turn_speed_degrees,
                -f64::from(delta.y) * self.turn_speed_degrees,
            );
        }
        let wheel = input.mouse_wheel().y;
        if wheel != 0.0 {
            self.zoom(wheel);
        }
    }

    /// Jumps to the goal at the next update, without easing.
    pub fn snap(&mut self) {
        self.current = None;
    }

    /// The goal, eased: target, distance, heading, tilt and target height.
    fn state(&self) -> (LatLon, f64, f64, f64, f64) {
        self.current
            .unwrap_or((self.target, self.distance, self.heading, self.tilt, self.target_height))
    }

    /// Eases toward the goal by `dt` seconds and places `camera` (less the
    /// world `origin`, `ctx.gfx.world_origin()`), with its near and far
    /// planes from its height over `planet`.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, globe: &mut ponko::planet::GlobeCamera, planet: &ponko::planet::PlanetDesc) {
    /// globe.mouse_controls(&ctx.input, &ctx.scene3d.camera, planet);
    /// globe.update(&mut ctx.scene3d.camera, planet, ctx.gfx.world_origin(), ctx.time.frame_dt());
    /// # }
    /// ```
    pub fn update(&mut self, camera: &mut Camera3D, planet: &PlanetDesc, origin: WorldOrigin, dt: f32) {
        self.distance = self
            .distance
            .clamp(self.min_distance, self.max_distance.max(self.min_distance));
        self.tilt = self.tilt.clamp(0.0, self.max_tilt_degrees);
        let goal = (self.target, self.distance, self.heading, self.tilt, self.target_height);
        let next = match self.current {
            Some(now) if self.smoothing > 0.0 && dt.is_finite() => {
                let k = f64::from((-dt.max(0.0) / self.smoothing).exp2());
                let mix = |a: f64, b: f64| b + (a - b) * k;
                let angle = |a: f64, b: f64| b + ((a - b + 180.0).rem_euclid(360.0) - 180.0) * k;
                let target = LatLon::new(mix(now.0.lat, goal.0.lat), angle(now.0.lon, goal.0.lon)).normalized();
                // Zoom in proportion: the same easing from orbit and near the ground.
                let distance = (now.1.max(1e-9).ln() * k + goal.1.max(1e-9).ln() * (1.0 - k)).exp();
                (
                    target,
                    distance,
                    angle(now.2, goal.2),
                    mix(now.3, goal.3),
                    mix(now.4, goal.4),
                )
            }
            _ => goal,
        };
        self.current = Some(next);
        self.pose(planet).apply(camera, origin);
        let (near, far) = self.planes(planet);
        camera.near = near as f32;
        camera.far = far as f32;
    }

    /// Where the eye is and how it is turned, now (eased), in absolute
    /// world coordinates.
    #[must_use]
    pub fn pose(&self, planet: &PlanetDesc) -> GlobePose {
        let (target, distance, heading, tilt, height) = self.state();
        let [east, north, up] = target.east_north_up();
        let (sin_h, cos_h) = heading.to_radians().sin_cos();
        let (sin_t, cos_t) = tilt.to_radians().sin_cos();
        // Level, the way it faces; then tilted down to the target.
        let [east, north, up] = [east, north, up].map(|v| planet.to_world(v));
        let ahead = north * cos_h + east * sin_h;
        let center = planet.point(target, height);
        let position = center + (up * cos_t - ahead * sin_t) * distance;
        let screen_up = ahead * cos_t + up * sin_t;
        let back = (position - center).normalize();
        let right = screen_up.cross(back).normalize();
        let screen_up = back.cross(right);
        let rotation = DQuat::from_mat3(&DMat3::from_cols(right, screen_up, back)).normalize();
        GlobePose { position, rotation }
    }

    /// The eye's height above the target's ground, now.
    #[must_use]
    pub fn altitude(&self, planet: &PlanetDesc) -> f64 {
        let (_, _, _, _, height) = self.state();
        let eye = self.pose(planet).position;
        (eye - planet.center).length() - planet.radius - height
    }

    /// The near and far planes for the eye now: the near plane a tenth of
    /// the way to the target (at least 0.1), the far one past the horizon
    /// of the sphere and of air 3 % of its radius above it.
    #[must_use]
    pub fn planes(&self, planet: &PlanetDesc) -> (f64, f64) {
        let (_, distance, _, _, _) = self.state();
        let eye = (self.pose(planet).position - planet.center).length();
        let r = planet.radius;
        let altitude = (eye - r).max(0.0);
        let near = (distance * 0.1).min(altitude * 0.5).max(0.1);
        let air = r * 1.03;
        let far = (eye * eye - r * r).max(0.0).sqrt() + (air * air - r * r).sqrt() + distance;
        (near, far.max(near * 2.0))
    }
}

/// The views on both sides of the hand-over from a globe to a flat map, from
/// [`Handover::views`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct HandoverViews {
    /// The camera over the globe.
    pub globe: GlobePose,
    /// The matching camera over the flat map: the anchor (the globe
    /// camera's target) is at the same place on the screen, its
    /// neighbourhood too, at the same size.
    pub flat: GlobePose,
    /// How far into the flat map the hand-over is: 0 above the fade (draw
    /// the globe), 1 below it (draw the flat map), smoothly between.
    pub blend: f32,
    /// The eye's height above the anchor's ground.
    pub altitude: f64,
}

/// How a globe hands over to a flat map of the same planet: the planet, a
/// [`MapProjection`] from it to the map, where the map lies in the flat
/// scene, and the band of heights the two cross-fade over.
///
/// The flat scene puts map `(east, north)` at absolute world
/// `flat_origin + (east, height, −north)`: map east along +X, north along
/// −Z, up along +Y, as a [`LargeTerrain`](crate::terrain::LargeTerrain)
/// covering the map would lie.
///
/// [`flat_pose`](Self::flat_pose) turns a camera over the globe into the
/// matching camera over the flat map, and [`globe_pose`](Self::globe_pose)
/// back: the camera is moved with its anchor (a place on the ground,
/// usually what it looks at) from the globe to the map, turned by the
/// map's meridian convergence there and scaled by its scale factor there.
/// The anchor then lands on exactly the same pixel on both sides, and so
/// does its neighbourhood, up to the planet's curvature (a few kilometres
/// around it, at the heights of a hand-over, stay within a pixel or two)
/// and, for a projection that isn't conformal, its shear.
/// [`views`](Self::views) does both for a [`GlobeCamera`], with the blend
/// factor from the eye's height.
///
/// The engine hands out the two cameras and the blend; the game decides
/// what each side draws and how they mix: put the planet and the flat
/// map on different [`RenderLayers`](crate::camera::RenderLayers), draw
/// one with the main camera and the other into a render target, and mix
/// them by the blend (the `planet` example does), or simply switch at
/// half way.
///
/// ```
/// use ponko::planet::{GlobeCamera, Handover, LatLon, MapProjection, PlanetDesc};
/// let earth = PlanetDesc::new(6_371_000.0);
/// let map = MapProjection::lambert_conformal_conic(earth.radius, LatLon::new(50.0, 10.0), 40.0, 60.0);
/// let handover = Handover::new(&earth, map).with_fade(120_000.0, 60_000.0);
/// let camera = GlobeCamera::new(LatLon::new(47.0, 15.0), 80_000.0);
/// let views = handover.views(&camera);
/// assert!(views.blend > 0.0 && views.blend < 1.0);
/// // The anchor is straight ahead on both sides.
/// let anchor = handover.flat_point(LatLon::new(47.0, 15.0), 0.0);
/// let ahead = (anchor - views.flat.position).normalize();
/// assert!(ahead.dot(views.flat.forward()) > 0.999_999);
/// ```
#[derive(Debug, Clone)]
pub struct Handover {
    planet: PlanetDesc,
    projection: MapProjection,
    flat_origin: DVec3,
    fade: (f64, f64),
}

impl Handover {
    /// The hand-over from `planet` to the flat map `projection` makes, the
    /// map's `(0, 0)` at the world's zero, fading from 2 % of the radius
    /// above the ground (the globe) down to 1 % (the flat map): 127 km and
    /// 64 km on an Earth-sized planet.
    #[must_use]
    pub fn new(planet: &PlanetDesc, projection: MapProjection) -> Self {
        Self {
            planet: *planet,
            projection,
            flat_origin: DVec3::ZERO,
            fade: (planet.radius * 0.02, planet.radius * 0.01),
        }
    }

    /// Puts the map's `(0, 0)`, at height 0, at absolute `origin` in the
    /// flat scene.
    #[must_use]
    pub fn with_flat_origin(mut self, origin: DVec3) -> Self {
        self.flat_origin = origin;
        self
    }

    /// Fades from the globe at `start` above the ground to the flat map at
    /// `end` (`end` below `start`).
    #[must_use]
    pub fn with_fade(mut self, start: f64, end: f64) -> Self {
        self.fade = (start, end);
        self
    }

    /// Its projection.
    #[must_use]
    pub fn projection(&self) -> &MapProjection {
        &self.projection
    }

    /// The blend at `altitude` above the ground: 0 at and above the fade's
    /// start, 1 at and below its end, smooth between.
    ///
    /// ```
    /// # use ponko::planet::{Handover, LatLon, MapProjection, PlanetDesc};
    /// let earth = PlanetDesc::new(6_371_000.0);
    /// let map = MapProjection::equirectangular(earth.radius, LatLon::new(0.0, 0.0), 0.0);
    /// let handover = Handover::new(&earth, map).with_fade(100_000.0, 50_000.0);
    /// assert_eq!(handover.blend(200_000.0), 0.0);
    /// assert_eq!(handover.blend(75_000.0), 0.5);
    /// assert_eq!(handover.blend(10_000.0), 1.0);
    /// ```
    #[must_use]
    pub fn blend(&self, altitude: f64) -> f32 {
        let (start, end) = self.fade;
        if start <= end {
            return if altitude <= end { 1.0 } else { 0.0 };
        }
        let x = ((start - altitude) / (start - end)).clamp(0.0, 1.0);
        (x * x * (3.0 - 2.0 * x)) as f32
    }

    /// The absolute flat-scene position of `place`, `height` above sea
    /// level.
    #[must_use]
    pub fn flat_point(&self, place: LatLon, height: f64) -> DVec3 {
        let m = self.projection.to_map(place);
        self.flat_origin + DVec3::new(m.x, height, -m.y)
    }

    /// The place and height at an absolute flat-scene position.
    #[must_use]
    pub fn flat_place(&self, point: DVec3) -> (LatLon, f64) {
        let d = point - self.flat_origin;
        (self.projection.to_geo(DVec2::new(d.x, -d.z)), d.y)
    }

    /// From the globe's frame to the flat scene's at `anchor`: the turn,
    /// and the scale.
    fn frame(&self, anchor: LatLon) -> (DMat3, f64) {
        let [map_east, map_north] = self.projection.local_axes(anchor, self.planet.radius);
        // The 2×2 map Jacobian's nearest similarity: a turn and a scale
        // (exactly the Jacobian for a conformal projection).
        let (a, c, b, d) = (map_east.x, map_east.y, map_north.x, map_north.y);
        let (cos_s, sin_s) = (a + d, c - b);
        let scale = cos_s.hypot(sin_s) * 0.5;
        let gamma = sin_s.atan2(cos_s);
        let (sin_g, cos_g) = gamma.sin_cos();
        let [east, north, up] = anchor.east_north_up().map(|v| self.planet.to_world(v));
        // Map (x, y) goes to the flat scene's (x, ·, −y).
        let to_flat = DMat3::from_cols(
            DVec3::new(cos_g, 0.0, -sin_g),
            DVec3::new(-sin_g, 0.0, -cos_g),
            DVec3::Y,
        );
        (to_flat * DMat3::from_cols(east, north, up).transpose(), scale)
    }

    /// A direction in the globe's world (the sun's, say) as seen in the flat
    /// scene at `anchor`: turned as [`flat_pose`](Self::flat_pose) turns
    /// the camera. Near the anchor the flat scene is then lit as the globe
    /// is there.
    #[must_use]
    pub fn flat_direction(&self, direction: DVec3, anchor: LatLon) -> DVec3 {
        self.frame(anchor).0 * direction
    }

    /// The camera over the flat map matching `globe`, a camera over the
    /// globe, at `anchor` (`height` above sea level): moved with the
    /// anchor, turned by the map's convergence and scaled by its scale
    /// there.
    #[must_use]
    pub fn flat_pose(&self, globe: GlobePose, anchor: LatLon, height: f64) -> GlobePose {
        let (turn, scale) = self.frame(anchor);
        let on_globe = self.planet.point(anchor, height);
        let on_map = self.flat_point(anchor, height);
        GlobePose {
            position: on_map + turn * (globe.position - on_globe) * scale,
            rotation: (DQuat::from_mat3(&turn) * globe.rotation).normalize(),
        }
    }

    /// The camera over the globe matching `flat`, a camera over the flat
    /// map, at `anchor`: the inverse of [`flat_pose`](Self::flat_pose).
    #[must_use]
    pub fn globe_pose(&self, flat: GlobePose, anchor: LatLon, height: f64) -> GlobePose {
        let (turn, scale) = self.frame(anchor);
        let on_globe = self.planet.point(anchor, height);
        let on_map = self.flat_point(anchor, height);
        GlobePose {
            position: on_globe + turn.transpose() * (flat.position - on_map) / scale,
            rotation: (DQuat::from_mat3(&turn).inverse() * flat.rotation).normalize(),
        }
    }

    /// Both cameras for `camera` (anchored at its target) and the blend
    /// from its height.
    #[must_use]
    pub fn views(&self, camera: &GlobeCamera) -> HandoverViews {
        let (target, _, _, _, height) = camera.state();
        let globe = camera.pose(&self.planet);
        let altitude = (globe.position - self.planet.center).length() - self.planet.radius - height;
        HandoverViews {
            globe,
            flat: self.flat_pose(globe, target, height),
            blend: self.blend(altitude),
            altitude,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn earth() -> PlanetDesc {
        PlanetDesc::new(6_371_000.0)
    }

    #[test]
    fn a_tilted_turned_camera_looks_at_its_target_with_the_heading_up_the_screen() {
        let planet = earth();
        let mut camera = GlobeCamera::new(LatLon::new(30.0, 40.0), 50_000.0);
        camera.heading = 90.0;
        camera.tilt = 45.0;
        let pose = camera.pose(&planet);
        let target = planet.point(LatLon::new(30.0, 40.0), 0.0);
        assert!((target - pose.position).normalize().dot(pose.forward()) > 1.0 - 1e-12);
        assert!(((target - pose.position).length() - 50_000.0).abs() < 1e-6);
        // Facing east: east is up the screen, tilted up towards the sky.
        let [east, _, up] = LatLon::new(30.0, 40.0).east_north_up();
        let screen_up = pose.rotation * DVec3::Y;
        assert!(screen_up.dot(east) > 0.7 && screen_up.dot(up) > 0.7);
    }

    #[test]
    fn flat_and_globe_poses_invert_each_other() {
        let planet = earth();
        let map = MapProjection::lambert_conformal_conic(planet.radius, LatLon::new(50.0, 10.0), 40.0, 60.0);
        let handover = Handover::new(&planet, map).with_flat_origin(DVec3::new(1000.0, 0.0, -50.0));
        let mut camera = GlobeCamera::new(LatLon::new(44.0, 27.0), 70_000.0);
        camera.heading = 33.0;
        camera.tilt = 20.0;
        let globe = camera.pose(&planet);
        let anchor = LatLon::new(44.0, 27.0);
        let flat = handover.flat_pose(globe, anchor, 300.0);
        let back = handover.globe_pose(flat, anchor, 300.0);
        assert!((back.position - globe.position).length() < 1e-6);
        assert!(back.rotation.dot(globe.rotation).abs() > 1.0 - 1e-12);
    }

    #[test]
    fn the_blend_runs_from_the_globe_to_the_flat_map() {
        let planet = earth();
        let map = MapProjection::equirectangular(planet.radius, LatLon::new(0.0, 0.0), 0.0);
        let handover = Handover::new(&planet, map);
        assert_eq!(handover.blend(planet.radius * 0.03), 0.0);
        assert_eq!(handover.blend(planet.radius * 0.005), 1.0);
        let mut last = 0.0;
        for k in 0..=20 {
            let b = handover.blend(planet.radius * (0.02 - 0.0005 * f64::from(k)));
            assert!(b >= last);
            last = b;
        }
    }

    #[test]
    fn dragging_moves_the_target_against_the_mouse() {
        let planet = earth();
        let mut camera = GlobeCamera::new(LatLon::new(0.0, 0.0), 1_000_000.0);
        camera.drag(Vec2::new(100.0, 0.0), 1.0, 1000.0, &planet);
        assert!(camera.target.lon < 0.0 && camera.target.lat.abs() < 1e-9);
        camera.drag(Vec2::new(0.0, 100.0), 1.0, 1000.0, &planet);
        assert!(camera.target.lat > 0.0);
    }
}
