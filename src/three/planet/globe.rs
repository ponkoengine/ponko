//! [`Planet`]: a sphere hundreds to thousands of kilometres across, drawn as
//! a quadtree of patches on each face of a cube, streamed around the
//! camera.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{DQuat, DVec2, DVec3, Vec2, Vec3};
use ponko_ecs::Entity;

use super::geo::{self, LatLon};
use crate::color::Color;
use crate::ctx::Ctx;
use crate::d3::Transform as Transform3D;
use crate::render::{Material, Mesh, MeshData, Model};
use crate::streaming::Job;
use crate::three::ground_entity;

/// The most levels a [`Planet`] can have.
pub const PLANET_MAX_LEVELS: u32 = 24;

/// A planet's size and place, and how finely it is drawn: a sphere of
/// [`radius`](Self::radius) around [`center`](Self::center), cut into the
/// six faces of a cube, each face a quadtree of square patches of
/// [`resolution`](Self::resolution) × `resolution` points.
///
/// A patch of level `L` spans `90° / 2^L` of the sphere, so its points are
/// about [`spacing`](Self::spacing)`(L)` apart on the ground: with the
/// defaults on an Earth-sized planet, 312 km at level 0 and 38 m at level
/// 13, the finest.
///
/// It also answers where things are: [`point`](Self::point) and
/// [`lat_lon`](Self::lat_lon) convert between places and absolute world
/// positions (`f64`), and [`pick`](Self::pick) intersects a ray with the
/// sphere.
///
/// ```
/// use ponko::planet::{LatLon, PlanetDesc};
/// use ponko::math::DVec3;
/// let earth = PlanetDesc::new(6_371_000.0);
/// let p = earth.point(LatLon::new(10.0, 20.0), 500.0);
/// assert!((p.length() - 6_371_500.0).abs() < 1e-6);
/// let (place, height) = earth.lat_lon(p);
/// assert!((place.lat - 10.0).abs() < 1e-9 && (height - 500.0).abs() < 1e-6);
/// ```
///
/// New fields may be added in any release: build one with
/// [`PlanetDesc::new`] and the `with_*` methods.
///
/// # Defaults and cost
///
/// 33 points per patch side, 14 levels, at most 2 pixels of screen error,
/// 8 patches building at once and 4 uploaded a frame, no shadows. A loaded
/// patch keeps its heights on the CPU (`resolution²` floats, 4.4 KB at 33)
/// and a mesh of `resolution²` corners plus its skirt on the GPU (about
/// 70 KB at 33). How many patches are loaded depends on the screen error
/// and the camera's height, not on the planet's size: see
/// [`Planet::stats`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct PlanetDesc {
    /// The sphere's radius: sea level, where heights are measured from.
    pub radius: f64,
    /// Where the planet's centre is, in absolute world coordinates (the
    /// engine's [world origin](crate::origin) is taken off when drawing).
    /// Default zero.
    pub center: DVec3,
    /// How the planet's own frame (see [`LatLon`]: +Y the north pole) is
    /// turned in the world. Default none. Turn it to spin the planet
    /// ([`Planet::set_rotation`] moves the drawn patches without building
    /// them again), or to stand a region the game plays in upright, its
    /// up along +Y, so a flat map of it shares the scene's sun.
    pub rotation: DQuat,
    /// Points along each side of a patch: one more than a power of two, 3
    /// to 257. Default 33.
    pub resolution: u32,
    /// How many levels each face's quadtree has, 1 to
    /// [`PLANET_MAX_LEVELS`]. Default 14.
    pub levels: u32,
    /// How far, in pixels on the screen, the drawn surface may stray from
    /// the finest level's: a patch splits into its four children once its
    /// error, seen from the camera, is larger. Default 2.
    pub max_screen_error: f32,
    /// How far apart, in pixels on the screen, a patch's points may be: a
    /// patch also splits once they are farther apart. Colours, night
    /// lights and water are given at the points, so this sets how much of
    /// their detail shows, even on flat ground. Default 8.
    pub max_point_spacing: f32,
    /// How many patches may be building on worker threads at once.
    /// Default 8.
    pub max_loading: u32,
    /// How many built patches go on the GPU per update. Default 4.
    pub max_uploads: u32,
    /// Whether the patches cast shadows. Default false: a planet seen from
    /// afar has no use for the sun's shadow maps.
    pub shadows: bool,
}

impl PlanetDesc {
    /// A planet of `radius` at the world's zero; everything else as by
    /// default.
    #[must_use]
    pub fn new(radius: f64) -> Self {
        Self {
            radius,
            center: DVec3::ZERO,
            rotation: DQuat::IDENTITY,
            resolution: 33,
            levels: 14,
            max_screen_error: 2.0,
            max_point_spacing: 8.0,
            max_loading: 8,
            max_uploads: 4,
            shadows: false,
        }
    }

    with_fields! {
        /// Sets [`center`](Self::center), in absolute world coordinates.
        center: DVec3 => with_center;
        /// Sets [`rotation`](Self::rotation).
        rotation: DQuat => with_rotation;
        /// Sets [`resolution`](Self::resolution), the points along each side of a patch.
        resolution: u32 => with_resolution;
        /// Sets [`levels`](Self::levels).
        levels: u32 => with_levels;
        /// Sets [`max_screen_error`](Self::max_screen_error), in pixels.
        max_screen_error: f32 => with_max_screen_error;
        /// Sets [`max_point_spacing`](Self::max_point_spacing), in pixels.
        max_point_spacing: f32 => with_max_point_spacing;
        /// Sets [`max_loading`](Self::max_loading), the patches building at once.
        max_loading: u32 => with_max_loading;
        /// Sets [`max_uploads`](Self::max_uploads), the patches uploaded per update.
        max_uploads: u32 => with_max_uploads;
        /// Sets [`shadows`](Self::shadows).
        shadows: bool => with_shadows;
    }

    /// About how far apart a patch's points are on the ground at `level`
    /// (at a face's middle; the equal-angle cube keeps the rest within a
    /// few per cent).
    ///
    /// ```
    /// use ponko::planet::PlanetDesc;
    /// let earth = PlanetDesc::new(6_371_000.0);
    /// assert!((earth.spacing(0) - 312_700.0).abs() < 100.0);
    /// ```
    #[must_use]
    pub fn spacing(&self, level: u32) -> f64 {
        self.radius * std::f64::consts::FRAC_PI_2
            / f64::from(1u32 << level.min(31))
            / f64::from(self.resolution.max(2) - 1)
    }

    /// The absolute world position of `place`, `height` above sea level.
    #[must_use]
    pub fn point(&self, place: LatLon, height: f64) -> DVec3 {
        self.center + self.rotation * place.direction() * (self.radius + height)
    }

    /// A direction in the planet's own frame (see [`LatLon`]), turned into
    /// the world's.
    #[must_use]
    pub fn to_world(&self, direction: DVec3) -> DVec3 {
        self.rotation * direction
    }

    /// A direction in the world, turned into the planet's own frame.
    #[must_use]
    pub fn to_planet(&self, direction: DVec3) -> DVec3 {
        self.rotation.inverse() * direction
    }

    /// The turn that stands `place` upright: its up along +Y, north along
    /// −Z and east along +X, as a flat map's scene lies (see
    /// [`Handover`](super::Handover)). Put it in [`rotation`](Self::rotation)
    /// with the centre `radius` below the map's middle, and the globe
    /// touches the flat map there.
    ///
    /// ```
    /// use ponko::planet::{LatLon, PlanetDesc};
    /// use ponko::math::DVec3;
    /// let alps = LatLon::new(46.0, 8.0);
    /// let earth = PlanetDesc::new(6_371_000.0)
    ///     .with_rotation(PlanetDesc::upright_at(alps))
    ///     .with_center(DVec3::new(0.0, -6_371_000.0, 0.0));
    /// assert!(earth.point(alps, 0.0).length() < 1e-6);
    /// ```
    #[must_use]
    pub fn upright_at(place: LatLon) -> DQuat {
        let [east, north, up] = place.east_north_up();
        let world = glam::DMat3::from_cols(DVec3::X, DVec3::NEG_Z, DVec3::Y);
        DQuat::from_mat3(&(world * glam::DMat3::from_cols(east, north, up).transpose())).normalize()
    }

    /// The place under an absolute world position, and its height above sea
    /// level.
    #[must_use]
    pub fn lat_lon(&self, point: DVec3) -> (LatLon, f64) {
        let d = self.to_planet(point - self.center);
        (LatLon::from_direction(d), d.length() - self.radius)
    }

    /// The place a ray (absolute `origin`, unit `dir`) first meets the
    /// sphere at sea level, or `None` if it misses. From inside the sphere
    /// it meets it on the way out.
    ///
    /// ```
    /// use ponko::planet::{LatLon, PlanetDesc};
    /// use ponko::math::DVec3;
    /// let earth = PlanetDesc::new(6_371_000.0);
    /// let hit = earth.pick(DVec3::new(2.0e7, 0.0, 0.0), DVec3::NEG_X).unwrap();
    /// assert!(hit.lat.abs() < 1e-9 && hit.lon.abs() < 1e-9);
    /// assert_eq!(earth.pick(DVec3::new(2.0e7, 0.0, 0.0), DVec3::X), None);
    /// ```
    #[must_use]
    pub fn pick(&self, origin: DVec3, dir: DVec3) -> Option<LatLon> {
        self.pick_at(origin, dir, 0.0).map(|(p, _)| p)
    }

    /// The place and distance a ray first meets the sphere `height` above
    /// sea level.
    pub(crate) fn pick_at(&self, origin: DVec3, dir: DVec3, height: f64) -> Option<(LatLon, f64)> {
        let local = self.to_planet(origin - self.center);
        let dir = self.to_planet(dir.normalize_or_zero());
        let t = geo::ray_sphere(local, dir, self.radius + height)?;
        Some((LatLon::from_direction(local + dir * t), t))
    }

    /// Says what's wrong, if anything.
    pub(crate) fn check(&self) -> Result<(), String> {
        if !(self.radius > 0.0 && self.radius.is_finite()) {
            return Err(format!("the radius must be above 0 (got {})", self.radius));
        }
        if !self.center.is_finite() {
            return Err(format!("the centre must be finite (got {})", self.center));
        }
        if !self.rotation.is_finite() || (self.rotation.length() - 1.0).abs() > 1e-6 {
            return Err(format!(
                "the rotation must be a unit quaternion (got {})",
                self.rotation
            ));
        }
        if !(1..=PLANET_MAX_LEVELS).contains(&self.levels) {
            return Err(format!(
                "a planet has 1 to {PLANET_MAX_LEVELS} levels (got {})",
                self.levels
            ));
        }
        let cells = self.resolution.wrapping_sub(1);
        if !(2..=256).contains(&cells) || !cells.is_power_of_two() {
            return Err(format!(
                "a patch's resolution is one more than a power of two, 3 to 257 (got {})",
                self.resolution
            ));
        }
        if !(self.max_point_spacing > 0.0 && self.max_point_spacing.is_finite()) {
            return Err(format!(
                "the point spacing must be above 0 pixels (got {})",
                self.max_point_spacing
            ));
        }
        if !(self.max_screen_error > 0.0 && self.max_screen_error.is_finite()) {
            return Err(format!(
                "the screen error must be above 0 pixels (got {})",
                self.max_screen_error
            ));
        }
        if self.max_loading == 0 || self.max_uploads == 0 {
            return Err(format!(
                "at least one patch must load and upload at a time (got {} and {})",
                self.max_loading, self.max_uploads
            ));
        }
        Ok(())
    }
}

/// A patch a [`Planet`] asks the game to fill: [`count`](Self::count) ×
/// [`count`](Self::count) points, row after row, each a place on the
/// sphere ([`lat_lon`](Self::lat_lon), [`direction`](Self::direction)).
///
/// The points reach one step beyond the patch on every side (for the
/// normals along its edges): the patch's own are `1..count - 1` in each
/// direction. They're worked out in double precision from the cube's
/// face, so neighbouring patches (at any level, and across the cube's
/// edges) ask for exactly the same points where they meet: give the same
/// values for the same point, and the surface is whole.
///
/// ```
/// use ponko::planet::{PlanetPatch, PatchSamples};
/// fn fill(patch: &PlanetPatch, out: &mut PatchSamples) {
///     let n = patch.count();
///     for j in 0..n {
///         for i in 0..n {
///             let place = patch.lat_lon(i, j);
///             out.heights[j * n + i] = (place.lat.to_radians() * 7.0).sin() as f32 * 1000.0;
///         }
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanetPatch {
    face: u8,
    level: u32,
    x: u32,
    y: u32,
    /// Face coordinates of point `(0, 0)` (one step outside the patch).
    start: DVec2,
    step: f64,
    count: usize,
}

impl PlanetPatch {
    fn new(key: Key, resolution: u32) -> Self {
        let size = 2.0 / f64::from(1u32 << key.level);
        let step = size / f64::from(resolution - 1);
        Self {
            face: key.face,
            level: u32::from(key.level),
            x: key.x,
            y: key.y,
            start: DVec2::new(
                -1.0 + f64::from(key.x) * size - step,
                -1.0 + f64::from(key.y) * size - step,
            ),
            step,
            count: resolution as usize + 2,
        }
    }

    /// The cube face (0 to 5: +X, −X, +Y, −Y, +Z, −Z) it is on.
    #[must_use]
    pub fn face(&self) -> u32 {
        u32::from(self.face)
    }

    /// Its quadtree level (0 is a whole face).
    #[must_use]
    pub fn level(&self) -> u32 {
        self.level
    }

    /// Its column and row within its face at its level.
    #[must_use]
    pub fn index(&self) -> (u32, u32) {
        (self.x, self.y)
    }

    /// Points along each side, its border included: the patch's
    /// resolution plus 2.
    #[must_use]
    pub fn count(&self) -> usize {
        self.count
    }

    /// The unit direction from the planet's centre through point `(i, j)`,
    /// in the planet's frame (see [`LatLon`]).
    #[must_use]
    pub fn direction(&self, i: usize, j: usize) -> DVec3 {
        let s = self.start.x + i as f64 * self.step;
        let t = self.start.y + j as f64 * self.step;
        geo::face_direction(usize::from(self.face), s, t)
    }

    /// The place of point `(i, j)`.
    #[must_use]
    pub fn lat_lon(&self, i: usize, j: usize) -> LatLon {
        LatLon::from_direction(self.direction(i, j))
    }
}

/// What the game fills for a [`PlanetPatch`]: one value per point, row
/// after row, in each field. Every field starts at its default, so fill only
/// what you use.
#[derive(Debug)]
#[non_exhaustive]
pub struct PatchSamples<'a> {
    /// Height above sea level (the planet's radius). Default 0.
    pub heights: &'a mut [f32],
    /// The ground's colour by day (sRGB). Default white.
    pub colors: &'a mut [Color],
    /// How bright the ground's own light is at night, 0 to 1: city lights.
    /// The planet material ([`planet_material`](super::planet_material))
    /// shows it on the night side only. Default 0.
    pub night: &'a mut [f32],
    /// How much of the ground is water, 0 to 1: water is smooth, so the
    /// sun glints on it. Default 0.
    pub water: &'a mut [f32],
}

/// The air around a [`Planet`], from [`Planet::set_atmosphere`]: it glows
/// over the limb on the day side, reddens toward the terminator, and lies as
/// a haze over the ground, thicker toward the horizon. It is drawn from
/// outside and from within. Give it the colour of the scene's sky (the sky
/// kit's zenith, say) so the two agree, and draw the sky itself from near
/// the ground.
///
/// New fields may be added in any release: start from
/// [`PlanetAtmosphere::default`] and the `with_*` methods.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanetAtmosphere {
    /// How high the air reaches, as a share of the radius. It thins out on
    /// the way: at a sixth of it by a factor of e. Default 0.02 (127 km on
    /// an Earth-sized planet, twice as thick as the real air).
    pub height: f32,
    /// The air's colour lit by a white sun (sRGB). Default a clear sky blue.
    pub color: Color,
    /// How bright it glows. Default 0.4.
    pub strength: f32,
    /// How much air there is: how much of its colour's light it scatters
    /// straight overhead (its optical depth). Toward the horizon it is many
    /// times that. Default 0.12.
    pub thickness: f32,
}

impl Default for PlanetAtmosphere {
    fn default() -> Self {
        Self {
            height: 0.02,
            color: Color::rgb(0.38, 0.62, 1.0),
            strength: 0.4,
            thickness: 0.12,
        }
    }
}

impl PlanetAtmosphere {
    with_fields! {
        /// Sets [`height`](Self::height), a share of the radius.
        height: f32 => with_height;
        /// Sets [`color`](Self::color).
        color: Color => with_color;
        /// Sets [`strength`](Self::strength).
        strength: f32 => with_strength;
        /// Sets [`thickness`](Self::thickness).
        thickness: f32 => with_thickness;
    }
}

/// The atmosphere's shell: its entity, mesh and material.
struct Air {
    /// `None` after a load, until the next update.
    entity: Option<Entity>,
    mesh: Mesh,
    material: Material,
}

/// Fills a patch; shared by the worker threads.
type Fill = Arc<dyn Fn(&PlanetPatch, &mut PatchSamples) + Send + Sync>;

/// A patch: face, level, then column and row within the face.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Key {
    level: u8,
    face: u8,
    x: u32,
    y: u32,
}

impl Key {
    fn children(self) -> [Key; 4] {
        let (level, face, x, y) = (self.level + 1, self.face, self.x * 2, self.y * 2);
        [
            Key { level, face, x, y },
            Key {
                level,
                face,
                x: x + 1,
                y,
            },
            Key {
                level,
                face,
                x,
                y: y + 1,
            },
            Key {
                level,
                face,
                x: x + 1,
                y: y + 1,
            },
        ]
    }
}

const ROOTS: [Key; 6] = {
    let mut roots = [Key {
        level: 0,
        face: 0,
        x: 0,
        y: 0,
    }; 6];
    let mut f = 0;
    while f < 6 {
        roots[f].face = f as u8;
        f += 1;
    }
    roots
};

/// Where a patch is and how far it reaches: the planet-frame point its
/// vertices are relative to (on the sphere, at its middle), and the
/// distance from there to its farthest vertex.
#[derive(Debug, Clone, Copy)]
struct Bounds {
    center: DVec3,
    radius: f64,
    min_h: f32,
    max_h: f32,
}

/// A patch built on a worker.
struct Built {
    mesh: MeshData,
    /// Its own heights (`resolution²`, without the border).
    heights: Vec<f32>,
    /// How far its mesh strays from the finest level's, about.
    error: f32,
    bounds: Bounds,
    /// How long building took, in seconds.
    seconds: f32,
}

struct Loaded {
    mesh: Option<Mesh>,
    entity: Option<Entity>,
    heights: Vec<f32>,
    error: f32,
    bounds: Bounds,
    gpu_bytes: u64,
    /// Drawn now.
    shown: bool,
    /// Draw this update.
    draw: bool,
    /// Its children are drawn instead (kept for the hysteresis).
    split: bool,
    /// New data on the way after a [`Planet::refresh_region`].
    refresh: Option<Box<Refresh>>,
}

/// A patch's new data, uploaded and waiting to swap in.
struct Next {
    mesh: Option<Mesh>,
    heights: Vec<f32>,
    error: f32,
    bounds: Bounds,
    gpu_bytes: u64,
}

/// A loaded patch's refresh: newer data being built and uploaded while
/// the old data draws. Refreshes are numbered in the order they were
/// asked for.
#[derive(Default)]
struct Refresh {
    /// The newest refresh over the patch.
    want: u64,
    /// The newest refresh before the patch's last build started.
    have: u64,
    /// The refreshes over the patch its uploaded data doesn't reflect yet.
    calls: Vec<u64>,
    /// The refreshes its uploaded data reflects whose other patches aren't
    /// all uploaded yet: it swaps in when the first of them is done.
    done: Vec<u64>,
    building: Option<(Job<Built>, u64)>,
    built: Option<(Box<Built>, u64)>,
    /// Uploaded, waiting to swap in.
    next: Option<(Box<Next>, u64)>,
}

impl Refresh {
    fn finished(&self) -> bool {
        self.have >= self.want
            && self.calls.is_empty()
            && self.building.is_none()
            && self.built.is_none()
            && self.next.is_none()
    }
}

/// A box of latitudes and longitudes (see [`Planet::refresh_region`]).
#[derive(Debug, Clone, Copy)]
struct Area {
    lat: [f64; 2],
    /// The westernmost longitude, and how many degrees east it reaches.
    west: f64,
    span: f64,
}

impl Area {
    fn new(min: LatLon, max: LatLon) -> Self {
        let span = if (max.lon - min.lon).abs() >= 360.0 {
            360.0
        } else {
            (max.lon - min.lon).rem_euclid(360.0)
        };
        Self {
            lat: [min.lat.min(max.lat), min.lat.max(max.lat)],
            west: min.lon,
            span,
        }
    }

    /// Whether `place` is inside (with a hair of slack for rounding).
    fn contains(&self, place: LatLon) -> bool {
        const SLACK: f64 = 1e-9;
        if place.lat < self.lat[0] - SLACK || place.lat > self.lat[1] + SLACK {
            return false;
        }
        // At a pole every longitude is the same place.
        if place.lat.abs() >= 90.0 - SLACK || self.span >= 360.0 {
            return true;
        }
        let east = (place.lon - self.west).rem_euclid(360.0);
        east <= self.span + SLACK || east >= 360.0 - SLACK
    }

    /// Whether a cap of `angle` radians round the unit `direction` might
    /// reach inside: never false for a cap that does.
    fn may_meet(&self, direction: DVec3, angle: f64) -> bool {
        if angle >= 1.2 {
            return true;
        }
        let center = LatLon::from_direction(direction);
        let reach = angle.to_degrees();
        if center.lat + reach < self.lat[0] || center.lat - reach > self.lat[1] {
            return false;
        }
        if self.span >= 360.0 || center.lat.abs() + reach >= 89.0 {
            return true;
        }
        // How far in longitude the cap reaches at its widest.
        let cos_lat = (center.lat.abs() + reach).to_radians().cos().max(1e-9);
        let half = (angle.sin() / cos_lat).clamp(-1.0, 1.0).asin().to_degrees() + 1e-6;
        if half >= 180.0 {
            return true;
        }
        // The distance east from the box's west edge to the cap's west edge.
        let start = (center.lon - half - self.west).rem_euclid(360.0);
        start <= self.span || start + 2.0 * half >= 360.0
    }
}

enum State {
    Loading(Job<Built>),
    Ready(Box<Built>),
    Loaded(Box<Loaded>),
}

struct Node {
    state: State,
    /// The last update that needed it.
    used: u64,
}

/// What a [`Planet`] holds and did, from [`Planet::stats`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[non_exhaustive]
pub struct PlanetStats {
    /// Patches on the GPU (drawn, or kept for a while).
    pub loaded: usize,
    /// Patches drawn now.
    pub drawn: usize,
    /// Patches building on worker threads, or built and waiting to upload.
    pub loading: usize,
    /// The finest level drawn now.
    pub finest_level: u32,
    /// Bytes of heights and built meshes kept on the CPU.
    pub cpu_bytes: u64,
    /// Bytes of the loaded patches' vertex and index buffers on the GPU.
    pub gpu_bytes: u64,
    /// Patches uploaded by the last update.
    pub uploads: u32,
    /// Patches freed by the last update.
    pub frees: u32,
    /// Loaded patches with new data on the way after a
    /// [`Planet::refresh_region`]: still to build, building, or built and
    /// waiting for the other patches of the same refresh. They draw their
    /// old data meanwhile.
    pub refreshing: usize,
    /// Patches the last update swapped their refreshed data in for.
    pub swaps: u32,
    /// Time the last update took on the game's thread, uploads included, in
    /// milliseconds.
    pub update_ms: f32,
    /// Patch builds started since the planet was made.
    pub builds: u64,
    /// The mean time a patch took to build on its worker (the game's fill
    /// included), over every patch uploaded so far, in milliseconds.
    pub mean_build_ms: f32,
}

/// Once split, a patch stays split until its error falls below this share
/// of the limit, so it doesn't flicker between levels at the boundary.
const MERGE_BELOW: f32 = 0.7;
/// A patch keeps its loaded children while its error is above this share
/// of the limit (they'll likely be needed again soon).
const KEEP_CHILDREN_ABOVE: f32 = 0.5;

/// A planet: a sphere of a given radius drawn as a quadtree of patches on
/// each of a cube's six faces (an equal-angle cube sphere), finer near the
/// camera and coarser far away, built from heights and colours the game
/// gives on worker threads, uploaded a few a frame and freed when no
/// longer needed. The level-of-detail counterpart of
/// [`LargeTerrain`](crate::terrain::LargeTerrain) for a round world seen
/// from orbit down to a few kilometres up.
///
/// Make it with a [`PlanetDesc`], a material and a function that fills a
/// [`PlanetPatch`]'s [`PatchSamples`]; then call [`update`](Self::update)
/// every frame. Each update picks the patches to draw so that the surface
/// strays at most [`max_screen_error`](PlanetDesc::max_screen_error)
/// pixels from the finest level's (patches over the horizon don't split),
/// and its points at most [`max_point_spacing`](PlanetDesc::max_point_spacing)
/// pixels apart, asks for those it lacks (coarser and nearer first) and frees those it
/// no longer needs. A patch's four children are drawn only once all four
/// are loaded, so the sphere never has a hole or an overlap, and skirts
/// hang down from every patch's edges, deep enough to cover the gap to a
/// coarser neighbour: no cracks between levels.
///
/// **Precision.** Each patch is placed in `f64`: its vertices are relative
/// to its own middle (small `f32` numbers), and its entity's transform is
/// that middle less the engine's [world origin](crate::origin), worked out
/// again from `f64` whenever the origin moves. With
/// [camera-relative rendering](crate::gfx::Graphics::set_camera_relative)
/// (or the origin kept near the camera) the surface stays steady from
/// orbit down to a few kilometres up. The scene's depth is reverse-Z,
/// which keeps its precision from the near plane to the far one: set the
/// camera's planes from its height, as [`GlobeCamera`](super::GlobeCamera)
/// does.
///
/// **Look.** Any material draws it: the vertex colours are the day colour,
/// lit by the scene's sun, so the night side is dark. The ready-made
/// [`planet_material`](super::planet_material) adds the night lights and a
/// glint on water, and [`set_atmosphere`](Self::set_atmosphere) the
/// air. The planet writes its centre (in the game's coordinates) and radius
/// into its material's `custom[3]` at its first update and whenever the
/// origin moves, for the planet material's shader (or a game's own) to
/// read: give it a material of its own.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::planet::{PatchSamples, Planet, PlanetDesc, PlanetPatch};
/// Game::new("t", 640, 360).run_headless_with(0, |ctx| {
///     let ground = ctx.gfx.default_material();
///     let desc = PlanetDesc::new(1_000_000.0).with_resolution(9).with_levels(4);
///     let mut planet = Planet::new(desc, ground, |patch: &PlanetPatch, out: &mut PatchSamples| {
///         let n = patch.count();
///         for k in 0..n * n {
///             out.heights[k] = (patch.direction(k % n, k / n).x * 20.0).sin() as f32 * 2000.0;
///         }
///     });
///     ctx.scene3d.camera.position = vec3(0.0, 0.0, 3_000_000.0);
///     ctx.scene3d.camera.far = 1.0e7;
///     while !planet.is_settled() {
///         planet.update(ctx);
///     }
///     assert!(planet.stats().drawn >= 6);
/// });
/// ```
pub struct Planet {
    desc: PlanetDesc,
    material: Material,
    fill: Fill,
    nodes: HashMap<Key, Node>,
    frame: u64,
    /// The engine's world origin the patches' transforms were placed from.
    engine_origin: DVec3,
    layers: crate::camera::RenderLayers,
    /// Whether the material's `custom[3]` holds the centre for `engine_origin`.
    material_placed: bool,
    air: Option<Air>,
    /// Skirts on the patches (off only for the render test's negative control).
    pub(crate) skirts: bool,
    stats: PlanetStats,
    builds: u64,
    built: u64,
    build_seconds: f64,
    /// The last refresh's number (0: none yet).
    last_refresh: u64,
    /// Every refresh some of whose patches haven't uploaded their new
    /// data yet, with how many.
    refreshes: Vec<(u64, u32)>,
    /// The refreshes all of whose patches uploaded during this update.
    completed: Vec<u64>,
    /// A refresh may have left patches to rebuild.
    stale: bool,
    /// Its entities in the world, see [`Self::forget_replaced`].
    owned: ground_entity::Owned,
    /// Loaded patches may be without their entity.
    respawn: bool,
    // Kept between updates, so a still camera allocates nothing.
    stack: Vec<Key>,
    wanted: Vec<(u8, f64, Key)>,
    ready: Vec<(u8, f64, Key)>,
    gone: Vec<Key>,
    /// Every mesh made, in order (for render tests).
    #[cfg(test)]
    pub(crate) uploaded: Vec<(Mesh, Box<MeshData>, Material)>,
}

impl std::fmt::Debug for Planet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Planet")
            .field("desc", &self.desc)
            .field("stats", &self.stats)
            .finish_non_exhaustive()
    }
}

impl Planet {
    /// A planet as `desc` says, drawn with `material`, its points from
    /// `fill`. `fill` runs on worker threads, several at once: it fills
    /// the [`PatchSamples`] (`count²` of each) for the patch it's given,
    /// and must give the same values for the same point every time.
    /// Nothing is loaded until the first [`update`](Self::update).
    ///
    /// # Panics
    ///
    /// If the description doesn't fit together (see
    /// [`try_new`](Self::try_new)).
    #[must_use]
    pub fn new(
        desc: PlanetDesc,
        material: Material,
        fill: impl Fn(&PlanetPatch, &mut PatchSamples) + Send + Sync + 'static,
    ) -> Self {
        Self::try_new(desc, material, fill).unwrap_or_else(|e| panic!("ponko: Planet::new: {e}"))
    }

    /// [`new`](Self::new) with errors as values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Invalid`](crate::error::ErrorKind::Invalid) for a
    /// radius not above 0, a centre not finite, levels outside 1 to
    /// [`PLANET_MAX_LEVELS`], a resolution that isn't one more than a
    /// power of two from 3 to 257, a screen error not above 0, or no
    /// patches loading or uploading at a time.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::planet::{Planet, PlanetDesc};
    /// # fn f(ground: ponko::render::Material) {
    /// let err = Planet::try_new(PlanetDesc::new(-1.0), ground, |_, _| {}).unwrap_err();
    /// assert_eq!(err.kind(), ErrorKind::Invalid);
    /// # }
    /// ```
    pub fn try_new(
        desc: PlanetDesc,
        material: Material,
        fill: impl Fn(&PlanetPatch, &mut PatchSamples) + Send + Sync + 'static,
    ) -> Result<Self, crate::error::Error> {
        desc.check()
            .map_err(|e| crate::error::Error::new(crate::error::ErrorKind::Invalid, e))?;
        Ok(Self {
            desc,
            material,
            fill: Arc::new(fill),
            nodes: HashMap::new(),
            frame: 0,
            engine_origin: DVec3::ZERO,
            layers: crate::camera::RenderLayers::DEFAULT,
            material_placed: false,
            air: None,
            skirts: true,
            stats: PlanetStats::default(),
            builds: 0,
            built: 0,
            build_seconds: 0.0,
            last_refresh: 0,
            refreshes: Vec::new(),
            completed: Vec::new(),
            stale: false,
            owned: ground_entity::Owned::new(),
            respawn: false,
            stack: Vec::new(),
            wanted: Vec::new(),
            ready: Vec::new(),
            gone: Vec::new(),
            #[cfg(test)]
            uploaded: Vec::new(),
        })
    }

    /// Its description.
    #[must_use]
    pub fn desc(&self) -> &PlanetDesc {
        &self.desc
    }

    /// Picks the patches to draw for the 3D camera
    /// (`ctx.scene3d.camera`: its position, `fov_y` and the window's
    /// height), uploads patches that finished building, asks for those it
    /// lacks and frees those it no longer needs. Call it once a frame.
    pub fn update(&mut self, ctx: &mut Ctx) {
        let eye = ctx.scene3d.camera.position;
        self.update_from(ctx, eye);
    }

    /// [`update`](Self::update) for an eye at `eye` (in the game's
    /// coordinates, like the camera's position) instead of the camera's.
    pub fn update_from(&mut self, ctx: &mut Ctx, eye: Vec3) {
        let start = crate::perf::Instant::now();
        self.frame += 1;
        let frame = self.frame;
        let origin = ctx.gfx.world_origin().position();
        self.forget_replaced(ctx);
        if origin != self.engine_origin || !self.material_placed {
            self.engine_origin = origin;
            self.place_all(ctx);
        }
        self.respawn(ctx);
        // The eye in the planet's frame, in f64.
        let eye = self.desc.to_planet(origin + eye.as_dvec3() - self.desc.center);
        let height = f64::from(ctx.window_size().y.max(1.0));
        let fov = f64::from(ctx.scene3d.camera.fov_y.clamp(1e-3, 3.1));
        // Pixels per world unit of error, one unit from the eye.
        let pixels = height / (2.0 * (fov * 0.5).tan());
        self.collect_built();
        let uploads = self.upload_ready(ctx, eye);
        self.choose(eye, pixels, frame);
        let frees = self.apply(ctx, frame);
        let swaps = self.swap_completed(ctx);
        self.start_loading(eye);
        let elapsed = start.elapsed().as_secs_f32() * 1000.0;
        self.refresh_stats(uploads, frees, swaps, elapsed);
    }

    /// Where a patch is drawn: its middle in the game's coordinates, turned
    /// with the planet.
    fn drawn_at(&self, bounds: &Bounds) -> Transform3D {
        let at = self.desc.center + self.desc.rotation * bounds.center - self.engine_origin;
        Transform3D::at(at.as_vec3()).rotated(self.desc.rotation.as_quat().normalize())
    }

    /// Turns the planet ([`PlanetDesc::rotation`]): its patches and
    /// atmosphere move at once, nothing is built again. The next update
    /// chooses the patches for the turned planet.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, planet: &mut ponko::planet::Planet) {
    /// // A day in ten minutes.
    /// let angle = ctx.time.elapsed() * std::f64::consts::TAU / 600.0;
    /// planet.set_rotation(ctx, ponko::math::DQuat::from_rotation_y(angle));
    /// # }
    /// ```
    pub fn set_rotation(&mut self, ctx: &mut Ctx, rotation: DQuat) {
        self.desc.rotation = rotation.normalize();
        self.forget_replaced(ctx);
        self.place_all(ctx);
    }

    /// Places every patch's entity, the atmosphere and the centre the
    /// material reads again from `f64`, after the engine's origin moved.
    fn place_all(&mut self, ctx: &mut Ctx) {
        let center = (self.desc.center - self.engine_origin).as_vec3();
        if let Some(desc) = ctx.gfx.assets3d.material_descs.get(&self.material.id).copied() {
            let mut desc = desc;
            desc.custom[3] = center.extend(self.desc.radius as f32);
            ctx.gfx.update_material(self.material, desc);
        }
        self.material_placed = true;
        if let Some(entity) = self.air.as_ref().and_then(|air| air.entity)
            && let Some(t) = ctx.world.get_mut::<Transform3D>(entity)
        {
            t.position = center;
        }
        for node in self.nodes.values() {
            if let State::Loaded(tile) = &node.state
                && let Some(entity) = tile.entity
            {
                let placed = self.drawn_at(&tile.bounds);
                if let Some(t) = ctx.world.get_mut::<Transform3D>(entity) {
                    t.position = placed.position;
                    t.rotation = placed.rotation;
                }
            }
        }
        self.owned.changed(&mut ctx.world);
    }

    fn collect_built(&mut self) {
        for node in self.nodes.values_mut() {
            match &mut node.state {
                State::Loading(job) => {
                    if let Some(built) = job.take() {
                        node.state = State::Ready(Box::new(built));
                    }
                }
                State::Loaded(tile) => {
                    if let Some(refresh) = tile.refresh.as_deref_mut()
                        && let Some((job, after)) = &mut refresh.building
                        && let Some(built) = job.take()
                    {
                        // A newer build replaces an older one not yet uploaded.
                        refresh.built = Some((Box::new(built), *after));
                        refresh.building = None;
                    }
                }
                State::Ready(_) => {}
            }
        }
    }

    /// The distance from `eye` to the nearest point of `bounds`.
    fn distance(bounds: &Bounds, eye: DVec3) -> f64 {
        (eye.distance(bounds.center) - bounds.radius).max(1e-3)
    }

    /// Puts up to `max_uploads` built patches on the GPU, coarser and
    /// nearer first; returns how many.
    fn upload_ready(&mut self, ctx: &mut Ctx, eye: DVec3) -> u32 {
        self.ready.clear();
        for (&key, node) in &self.nodes {
            let bounds = match &node.state {
                State::Ready(built) => Some(&built.bounds),
                State::Loaded(tile) => match tile.refresh.as_deref() {
                    Some(Refresh {
                        built: Some((built, _)),
                        next: None,
                        ..
                    }) => Some(&built.bounds),
                    _ => None,
                },
                State::Loading(_) => None,
            };
            if let Some(bounds) = bounds {
                self.ready.push((key.level, Self::distance(bounds, eye), key));
            }
        }
        self.ready
            .sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
        let mut uploads = 0;
        for k in 0..self.ready.len().min(self.desc.max_uploads as usize) {
            let key = self.ready[k].2;
            match self.nodes.get_mut(&key).map(|n| &mut n.state) {
                Some(State::Ready(_)) => {
                    let Some(Node {
                        state: State::Ready(built),
                        used,
                    }) = self.nodes.remove(&key)
                    else {
                        continue;
                    };
                    let next = self.upload_built(ctx, *built);
                    let entity = next
                        .mesh
                        .map(|_| self.spawn_patch(ctx, self.drawn_at(&next.bounds), Mesh::NONE));
                    let Next {
                        mesh,
                        heights,
                        error,
                        bounds,
                        gpu_bytes,
                    } = next;
                    let state = State::Loaded(Box::new(Loaded {
                        mesh,
                        entity,
                        heights,
                        error,
                        bounds,
                        gpu_bytes,
                        shown: false,
                        draw: false,
                        split: false,
                        refresh: None,
                    }));
                    self.nodes.insert(key, Node { state, used });
                }
                Some(State::Loaded(tile)) => {
                    let Some((built, after)) = tile.refresh.as_deref_mut().and_then(|r| r.built.take()) else {
                        continue;
                    };
                    let next = self.upload_built(ctx, *built);
                    let Some(State::Loaded(tile)) = self.nodes.get_mut(&key).map(|n| &mut n.state) else {
                        continue;
                    };
                    let Some(refresh) = tile.refresh.as_deref_mut() else {
                        continue;
                    };
                    refresh.next = Some((Box::new(next), after));
                    // The refreshes up to the one its build started after
                    // have this patch's new data now.
                    let refreshes = &mut self.refreshes;
                    let completed = &mut self.completed;
                    let done = &mut refresh.done;
                    refresh.calls.retain(|&call| {
                        if call > after {
                            return true;
                        }
                        done.push(call);
                        patch_arrived(refreshes, completed, call);
                        false
                    });
                }
                _ => continue,
            }
            uploads += 1;
        }
        uploads
    }

    /// Puts `built`'s mesh on the GPU.
    fn upload_built(&mut self, ctx: &mut Ctx, built: Built) -> Next {
        let Built {
            mesh,
            heights,
            error,
            bounds,
            seconds,
        } = built;
        self.built += 1;
        self.build_seconds += f64::from(seconds);
        let gpu_bytes = crate::three::mesh_gpu_bytes(&mesh);
        let made = (!mesh.indices.is_empty()).then(|| {
            let made = ctx.gfx.create_mesh(&mesh, self.material);
            #[cfg(test)]
            self.uploaded.push((made, Box::new(mesh), self.material));
            made
        });
        Next {
            mesh: made,
            heights,
            error,
            bounds,
            gpu_bytes,
        }
    }

    /// Whether `bounds` lies wholly beyond the horizon seen from `eye`.
    fn over_horizon(&self, bounds: &Bounds, eye: DVec3) -> bool {
        let r = self.desc.radius;
        let low = r + f64::from(bounds.min_h.min(0.0));
        let high = r + f64::from(bounds.max_h.max(0.0));
        let e = eye.length();
        if e <= low {
            return false;
        }
        // The angle from the eye's nadir to the horizon, plus how far past
        // it the highest ground can still peek out, plus the patch's own
        // angular radius.
        let horizon = (low / e).acos() + (low / high).min(1.0).acos();
        let spread = (bounds.radius / r).min(1.0).asin();
        let angle = eye.angle_between(bounds.center);
        angle > horizon + spread
    }

    /// Walks the trees from the roots: marks what's needed this update and
    /// what to draw, and lists the patches to ask for.
    fn choose(&mut self, eye: DVec3, pixels: f64, frame: u64) {
        let limit = f64::from(self.desc.max_screen_error);
        let spacing_limit = f64::from(self.desc.max_point_spacing);
        let finest = (self.desc.levels - 1) as u8;
        self.wanted.clear();
        self.stack.clear();
        self.stack.extend_from_slice(&ROOTS);
        while let Some(key) = self.stack.pop() {
            let Some(node) = self.nodes.get_mut(&key) else {
                // Only roots get here unasked; children are asked for below.
                self.wanted.push((key.level, 0.0, key));
                continue;
            };
            node.used = frame;
            let State::Loaded(tile) = &node.state else { continue };
            let (error, bounds, was_split) = (tile.error, tile.bounds, tile.split);
            let distance = Self::distance(&bounds, eye);
            // The larger of the error and the point spacing seen from the
            // eye, each as a share of its limit.
            let seen = if self.over_horizon(&bounds, eye) {
                0.0
            } else {
                let spacing = self.desc.spacing(u32::from(key.level));
                (f64::from(error) / limit).max(spacing / spacing_limit) * pixels / distance
            };
            let threshold = if was_split { f64::from(MERGE_BELOW) } else { 1.0 };
            let refine = key.level < finest && seen > threshold;
            let keep_children = key.level < finest && seen > f64::from(KEEP_CHILDREN_ABOVE);
            let mut all_in = keep_children;
            if keep_children {
                for child in key.children() {
                    let state = self.nodes.get_mut(&child).map(|c| {
                        c.used = frame;
                        matches!(c.state, State::Loaded(_))
                    });
                    all_in &= state == Some(true);
                    if refine && state.is_none() {
                        self.wanted.push((child.level, distance, child));
                    }
                }
            }
            let split = refine && all_in;
            if let Some(Node {
                state: State::Loaded(tile),
                ..
            }) = self.nodes.get_mut(&key)
            {
                tile.split = split;
                tile.draw = !split;
            }
            if split {
                self.stack.extend(key.children());
            }
        }
    }

    /// Shows and hides patches as chosen, and frees those not needed;
    /// returns how many were freed.
    fn apply(&mut self, ctx: &mut Ctx, frame: u64) -> u32 {
        self.gone.clear();
        for (&key, node) in &mut self.nodes {
            if node.used != frame {
                self.gone.push(key);
                continue;
            }
            if let State::Loaded(tile) = &mut node.state {
                if tile.draw != tile.shown {
                    tile.shown = tile.draw;
                    self.owned.changed(&mut ctx.world);
                    if let (Some(entity), Some(mesh)) = (tile.entity, tile.mesh)
                        && let Some(model) = ctx.world.get_mut::<Model>(entity)
                    {
                        model.mesh = if tile.draw { mesh } else { Mesh::NONE };
                    }
                }
                tile.draw = false;
            }
        }
        let mut frees = 0;
        for k in 0..self.gone.len() {
            let key = self.gone[k];
            if let Some(Node {
                state: State::Loaded(tile),
                ..
            }) = self.nodes.remove(&key)
            {
                if let Some(entity) = tile.entity {
                    ctx.world.despawn(entity);
                    self.owned.changed(&mut ctx.world);
                }
                if let Some(mesh) = tile.mesh {
                    ctx.gfx.free(mesh);
                }
                if let Some(refresh) = tile.refresh {
                    // Nothing to wait for here any more.
                    for &call in &refresh.calls {
                        patch_arrived(&mut self.refreshes, &mut self.completed, call);
                    }
                    if let Some(mesh) = refresh.next.and_then(|(next, _)| next.mesh) {
                        ctx.gfx.free(mesh);
                    }
                }
                frees += 1;
            }
            // A job still building is dropped with its result.
        }
        frees
    }

    /// Swaps in the new data of every patch of the refreshes all of whose
    /// patches are uploaded now, at once; returns how many patches.
    fn swap_completed(&mut self, ctx: &mut Ctx) -> u32 {
        if self.completed.is_empty() {
            return 0;
        }
        let mut swaps = 0;
        for node in self.nodes.values_mut() {
            let State::Loaded(tile) = &mut node.state else { continue };
            let Some(refresh) = tile.refresh.as_deref_mut() else {
                continue;
            };
            if !refresh.done.iter().any(|c| self.completed.contains(c)) {
                continue;
            }
            let Some((next, _)) = refresh.next.take() else { continue };
            refresh.done.clear();
            let old = tile.mesh;
            let Next {
                mesh,
                heights,
                error,
                bounds,
                gpu_bytes,
            } = *next;
            (tile.mesh, tile.heights, tile.error, tile.bounds, tile.gpu_bytes) =
                (mesh, heights, error, bounds, gpu_bytes);
            self.owned.changed(&mut ctx.world);
            // The entity stays (and keeps its place: a patch's middle
            // doesn't depend on its heights); its mesh changes in this same
            // update, so no frame shows a hole.
            match (tile.entity, tile.mesh) {
                (Some(entity), Some(mesh)) => {
                    if let Some(model) = ctx.world.get_mut::<Model>(entity) {
                        model.mesh = if tile.shown { mesh } else { Mesh::NONE };
                    }
                }
                (Some(entity), None) => {
                    ctx.world.despawn(entity);
                    tile.entity = None;
                }
                (None, Some(mesh)) => {
                    let at = self.desc.center + self.desc.rotation * tile.bounds.center - self.engine_origin;
                    let placed = Transform3D::at(at.as_vec3()).rotated(self.desc.rotation.as_quat().normalize());
                    let mesh = if tile.shown { mesh } else { Mesh::NONE };
                    tile.entity = Some(ground_entity::spawn(
                        &mut ctx.world,
                        &mut self.owned,
                        placed,
                        mesh,
                        self.layers,
                        self.desc.shadows,
                    ));
                }
                (None, None) => {}
            }
            if let Some(old) = old {
                ctx.gfx.free(old);
            }
            if refresh.finished() {
                tile.refresh = None;
            }
            swaps += 1;
        }
        self.refreshes.retain(|(call, _)| !self.completed.contains(call));
        self.completed.clear();
        swaps
    }

    /// Starts building the patches asked for, coarser and nearer first,
    /// while fewer than `max_loading` are on the way.
    fn start_loading(&mut self, eye: DVec3) {
        let busy = self
            .nodes
            .values()
            .filter(|n| match &n.state {
                State::Loading(_) | State::Ready(_) => true,
                State::Loaded(tile) => tile.refresh.as_deref().is_some_and(|r| r.building.is_some()),
            })
            .count();
        let room = (self.desc.max_loading as usize).saturating_sub(busy);
        if room == 0 {
            return;
        }
        if self.stale {
            // Refreshed patches whose newest data isn't building yet.
            self.stale = false;
            for (&key, node) in &self.nodes {
                if let State::Loaded(tile) = &node.state
                    && let Some(refresh) = tile.refresh.as_deref()
                    && refresh.have < refresh.want
                {
                    self.stale = true;
                    if refresh.building.is_none() {
                        self.wanted.push((key.level, 0.0, key));
                    }
                }
            }
        }
        if self.wanted.is_empty() {
            return;
        }
        // Order by level, then by the distance to the patch's middle.
        for w in &mut self.wanted {
            let patch = PlanetPatch::new(w.2, self.desc.resolution);
            let middle = patch.direction(patch.count / 2, patch.count / 2) * self.desc.radius;
            w.1 = eye.distance(middle);
        }
        self.wanted
            .sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
        for k in 0..self.wanted.len().min(room) {
            let key = self.wanted[k].2;
            let job = self.spawn_build(key);
            self.builds += 1;
            match self.nodes.get_mut(&key).map(|n| &mut n.state) {
                Some(State::Loaded(tile)) => {
                    if let Some(refresh) = tile.refresh.as_deref_mut() {
                        // The build reads data at least as new as this refresh.
                        refresh.have = refresh.want;
                        refresh.building = Some((job, refresh.want));
                    }
                }
                _ => {
                    self.nodes.insert(
                        key,
                        Node {
                            state: State::Loading(job),
                            used: self.frame,
                        },
                    );
                }
            }
        }
    }

    fn spawn_build(&self, key: Key) -> Job<Built> {
        let fill = Arc::clone(&self.fill);
        let (desc, skirts) = (self.desc, self.skirts);
        Job::spawn(move || build(key, &desc, &*fill, skirts))
    }

    fn refresh_stats(&mut self, uploads: u32, frees: u32, swaps: u32, update_ms: f32) {
        let n = u64::from(self.desc.resolution);
        let mut stats = PlanetStats {
            uploads,
            frees,
            swaps,
            update_ms,
            builds: self.builds,
            mean_build_ms: if self.built == 0 {
                0.0
            } else {
                (self.build_seconds * 1000.0 / self.built as f64) as f32
            },
            ..Default::default()
        };
        for (key, node) in &self.nodes {
            match &node.state {
                State::Loading(_) => stats.loading += 1,
                State::Ready(built) => {
                    stats.loading += 1;
                    stats.cpu_bytes += built.heights.len() as u64 * 4 + crate::three::mesh_gpu_bytes(&built.mesh);
                }
                State::Loaded(tile) => {
                    stats.loaded += 1;
                    stats.cpu_bytes += n * n * 4;
                    stats.gpu_bytes += tile.gpu_bytes;
                    if let Some(refresh) = tile.refresh.as_deref() {
                        stats.refreshing += 1;
                        if let Some((built, _)) = &refresh.built {
                            stats.cpu_bytes +=
                                built.heights.len() as u64 * 4 + crate::three::mesh_gpu_bytes(&built.mesh);
                        }
                        if let Some((next, _)) = &refresh.next {
                            stats.cpu_bytes += next.heights.len() as u64 * 4;
                            stats.gpu_bytes += next.gpu_bytes;
                        }
                    }
                    if tile.shown {
                        stats.drawn += 1;
                        stats.finest_level = stats.finest_level.max(u32::from(key.level));
                    }
                }
            }
        }
        self.stats = stats;
    }

    /// Whether it has everything it wants for the last update's eye:
    /// nothing building, waiting to upload or still to ask for, and no
    /// [refresh](Self::refresh_region) still on the way.
    #[must_use]
    pub fn is_settled(&self) -> bool {
        self.frame > 0
            && self.wanted.is_empty()
            && !self.nodes.values().any(|n| match &n.state {
                State::Loading(_) | State::Ready(_) => true,
                State::Loaded(tile) => tile.refresh.is_some(),
            })
    }

    /// What it holds and did at the last update.
    #[must_use]
    pub fn stats(&self) -> PlanetStats {
        self.stats
    }

    /// The height above sea level at `place`, from the finest loaded patch
    /// over it (between its points, bilinear in the cube's face
    /// coordinates). `None` until a patch over it is loaded.
    #[must_use]
    pub fn height_at(&self, place: LatLon) -> Option<f32> {
        let (face, st) = geo::face_coords(place.direction());
        let mut key = ROOTS[face];
        let mut found = None;
        while let Some(Node {
            state: State::Loaded(tile),
            ..
        }) = self.nodes.get(&key)
        {
            found = Some((key, &tile.heights));
            if u32::from(key.level) + 1 >= self.desc.levels {
                break;
            }
            let size = 2.0 / f64::from(1u32 << (key.level + 1));
            let cx = (((st.x + 1.0) / size).floor() as u32).min((1u32 << (key.level + 1)) - 1);
            let cy = (((st.y + 1.0) / size).floor() as u32).min((1u32 << (key.level + 1)) - 1);
            key = Key {
                level: key.level + 1,
                face: key.face,
                x: cx,
                y: cy,
            };
        }
        let (key, heights) = found?;
        let n = self.desc.resolution as usize;
        let size = 2.0 / f64::from(1u32 << key.level);
        let u = ((st.x + 1.0) / size - f64::from(key.x)) * (n - 1) as f64;
        let v = ((st.y + 1.0) / size - f64::from(key.y)) * (n - 1) as f64;
        let (u, v) = (u.clamp(0.0, (n - 1) as f64), v.clamp(0.0, (n - 1) as f64));
        let (i, j) = ((u as usize).min(n - 2), (v as usize).min(n - 2));
        let (fu, fv) = ((u - i as f64) as f32, (v - j as f64) as f32);
        let h = |i: usize, j: usize| heights[j * n + i];
        let a = h(i, j) + (h(i + 1, j) - h(i, j)) * fu;
        let b = h(i, j + 1) + (h(i + 1, j + 1) - h(i, j + 1)) * fu;
        Some(a + (b - a) * fv)
    }

    /// The place a ray (absolute `origin`, unit `dir`) first meets the
    /// ground, the heights of the loaded patches included: the sphere at
    /// sea level first, then a few steps onto the ground there (on the
    /// near side of tall mountains seen edge-on it may pick the wrong
    /// slope). `None` if it misses.
    #[must_use]
    pub fn pick(&self, origin: DVec3, dir: DVec3) -> Option<LatLon> {
        let mut height = 0.0;
        let mut place = self.desc.pick(origin, dir);
        for _ in 0..4 {
            let at = place?;
            let h = f64::from(self.height_at(at).unwrap_or(0.0));
            if (h - height).abs() < 1e-3 {
                break;
            }
            height = h;
            place = self.desc.pick_at(origin, dir, height).map(|(p, _)| p).or(place);
        }
        place
    }

    /// [`pick`](Self::pick) under a window point (logical pixels, as
    /// [`Input::mouse_pos`](crate::input::Input::mouse_pos)) through the 3D
    /// camera.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, planet: &ponko::planet::Planet) {
    /// if let Some(place) = planet.pick_screen(ctx, ctx.input.mouse_pos()) {
    ///     println!("{:.3}° N {:.3}° E", place.lat, place.lon);
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn pick_screen(&self, ctx: &Ctx, screen: Vec2) -> Option<LatLon> {
        let (from, dir) = ctx.scene3d.camera.screen_ray(screen);
        let origin = ctx.gfx.world_origin().to_absolute(from);
        self.pick(origin, dir.as_dvec3())
    }

    /// Gives the planet its air ([`PlanetAtmosphere`]), or takes it away
    /// with `None`: a sphere on the planet's layers, blended over the solid
    /// scene, without shadows.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, planet: &mut ponko::planet::Planet) {
    /// use ponko::planet::PlanetAtmosphere;
    /// planet.set_atmosphere(ctx, Some(PlanetAtmosphere::default().with_strength(0.5)));
    /// # }
    /// ```
    pub fn set_atmosphere(&mut self, ctx: &mut Ctx, atmosphere: Option<PlanetAtmosphere>) {
        self.forget_replaced(ctx);
        if let Some(air) = self.air.take() {
            if let Some(entity) = air.entity {
                ctx.world.despawn(entity);
                self.owned.changed(&mut ctx.world);
            }
            ctx.gfx.free(air.mesh);
            ctx.gfx.free(air.material);
        }
        let Some(desc) = atmosphere else { return };
        let height = f64::from(desc.height.max(1e-4));
        let shell = (self.desc.radius * (1.0 + height)) as f32;
        let material = super::atmosphere_material(ctx, &desc, (self.desc.radius as f32, shell));
        let mesh = ctx.gfx.create_mesh(&MeshData::sphere(shell, 160), material);
        let entity = Some(self.spawn_air(ctx, mesh));
        self.air = Some(Air { entity, mesh, material });
    }

    fn spawn_air(&mut self, ctx: &mut Ctx, mesh: Mesh) -> Entity {
        let at = (self.desc.center - ctx.gfx.world_origin().position()).as_vec3();
        ground_entity::spawn(
            &mut ctx.world,
            &mut self.owned,
            Transform3D::at(at),
            mesh,
            self.layers,
            false,
        )
    }

    fn spawn_patch(&mut self, ctx: &mut Ctx, at: Transform3D, mesh: Mesh) -> Entity {
        let shadows = self.desc.shadows;
        ground_entity::spawn(&mut ctx.world, &mut self.owned, at, mesh, self.layers, shadows)
    }

    /// Forgets its entities if a load replaced the world's or a rollback
    /// went back to before they changed: the ids may name others now. First
    /// in every method that uses them.
    fn forget_replaced(&mut self, ctx: &mut Ctx) {
        if !self.owned.replaced(&mut ctx.world) {
            return;
        }
        self.respawn = true;
        if let Some(air) = &mut self.air {
            air.entity = None;
        }
        for node in self.nodes.values_mut() {
            if let State::Loaded(tile) = &mut node.state {
                tile.entity = None;
            }
        }
    }

    /// Gives the atmosphere and the loaded patches new entities after
    /// [`Self::forget_replaced`].
    fn respawn(&mut self, ctx: &mut Ctx) {
        if !std::mem::take(&mut self.respawn) {
            return;
        }
        if let Some(&Air { entity: None, mesh, .. }) = self.air.as_ref() {
            let entity = self.spawn_air(ctx, mesh);
            if let Some(air) = &mut self.air {
                air.entity = Some(entity);
            }
        }
        let mut lost: Vec<(Key, Mesh, Transform3D)> = self
            .nodes
            .iter()
            .filter_map(|(&key, node)| match &node.state {
                State::Loaded(tile) if tile.entity.is_none() => {
                    let mesh = if tile.shown { tile.mesh? } else { Mesh::NONE };
                    tile.mesh.map(|_| (key, mesh, self.drawn_at(&tile.bounds)))
                }
                _ => None,
            })
            .collect();
        lost.sort_unstable_by_key(|l| l.0);
        for (key, mesh, at) in lost {
            let entity = self.spawn_patch(ctx, at, mesh);
            if let Some(State::Loaded(tile)) = self.nodes.get_mut(&key).map(|n| &mut n.state) {
                tile.entity = Some(entity);
            }
        }
    }

    /// Puts its patches on `layers` (default: the default layer), so
    /// cameras can draw the planet or leave it out.
    pub fn set_layers(&mut self, ctx: &mut Ctx, layers: crate::camera::RenderLayers) {
        self.layers = layers;
        self.forget_replaced(ctx);
        if let Some(entity) = self.air.as_ref().and_then(|air| air.entity) {
            ctx.world.insert(entity, layers);
        }
        for node in self.nodes.values() {
            if let State::Loaded(tile) = &node.state
                && let Some(entity) = tile.entity
            {
                ctx.world.insert(entity, layers);
            }
        }
        self.owned.changed(&mut ctx.world);
    }

    /// The layers its patches are on.
    #[must_use]
    pub fn layers(&self) -> crate::camera::RenderLayers {
        self.layers
    }

    /// Frees every patch (their entities and meshes) and the atmosphere;
    /// the next update starts again from the six faces.
    pub fn clear(&mut self, ctx: &mut Ctx) {
        self.set_atmosphere(ctx, None);
        for (_, node) in self.nodes.drain() {
            if let State::Loaded(tile) = node.state {
                if let Some(entity) = tile.entity {
                    ctx.world.despawn(entity);
                }
                if let Some(mesh) = tile.mesh {
                    ctx.gfx.free(mesh);
                }
                if let Some(mesh) = tile.refresh.and_then(|r| r.next).and_then(|(next, _)| next.mesh) {
                    ctx.gfx.free(mesh);
                }
            }
        }
        self.owned.changed(&mut ctx.world);
        self.wanted.clear();
        self.refreshes.clear();
        self.completed.clear();
        self.stale = false;
        self.stats = PlanetStats {
            builds: self.builds,
            ..PlanetStats::default()
        };
    }

    /// Builds the loaded patches that read a point inside the box from
    /// `min` to `max` again, at every level, for heights, colours, night
    /// lights or water that changed there: a crater, a new lake, a city
    /// grown or a region painted over. The box runs from `min.lat` to
    /// `max.lat` and east from `min.lon` to `max.lon`, across the
    /// antimeridian when `max.lon` is less than `min.lon`.
    ///
    /// Change what the fill function gives first, then call it. As
    /// [`LargeTerrain::refresh_region`](crate::terrain::LargeTerrain::refresh_region)
    /// does for a flat map: each patch is built again on the workers (with
    /// the patches still to load, at most
    /// [`max_loading`](PlanetDesc::max_loading) at a time) and uploaded with
    /// them (at most [`max_uploads`](PlanetDesc::max_uploads) a frame). The
    /// old patches keep drawing meanwhile; once every patch of this refresh
    /// is uploaded, they all swap in within the same update, so the surface
    /// never shows a hole or an edge half rebuilt. From then on
    /// [`height_at`](Self::height_at) and [`pick`](Self::pick) read the new
    /// heights.
    ///
    /// A patch still loading when the refresh comes is asked for again, so
    /// data read before the refresh never shows. A patch refreshed again
    /// while it builds is built once more after. Patches not loaded yet get
    /// the new data when they load. Only patches that read a point inside
    /// the box (including the ring of points one step beyond their edges,
    /// for the normals) are rebuilt: the others' data can't change. A small
    /// edit rebuilds a patch or a few at each fine level, and none at the
    /// coarse levels whose points lie further apart than the edit is wide
    /// (they draw it from afar no differently). Rebuilding a patch costs
    /// what loading it did.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(planet: &mut ponko::planet::Planet) {
    /// use ponko::planet::LatLon;
    /// // After the fill function gives the new lake: the ground round it.
    /// planet.refresh_region(LatLon::new(46.10, 8.95), LatLon::new(46.16, 9.05));
    /// # }
    /// ```
    pub fn refresh_region(&mut self, min: LatLon, max: LatLon) {
        let area = Area::new(min, max);
        let call = self.last_refresh + 1;
        let mut patches = 0;
        self.gone.clear();
        let (radius, resolution) = (self.desc.radius, self.desc.resolution);
        for (&key, node) in &mut self.nodes {
            let reads = |bounds: Option<&Bounds>| {
                let patch = PlanetPatch::new(key, resolution);
                // A quick test first: the cap round the patch, its border
                // ring included, against the box.
                let middle = patch.direction(patch.count / 2, patch.count / 2);
                let reach = bounds.map_or(std::f64::consts::PI, |b| (b.radius / radius).min(1.0).asin())
                    + 1.5 * patch.step * std::f64::consts::FRAC_PI_4 * 2.0;
                if !area.may_meet(middle, reach) {
                    return false;
                }
                (0..patch.count).any(|j| (0..patch.count).any(|i| area.contains(patch.lat_lon(i, j))))
            };
            match &mut node.state {
                State::Loaded(tile) => {
                    if !reads(Some(&tile.bounds)) {
                        continue;
                    }
                    let refresh = tile.refresh.get_or_insert_with(Box::default);
                    refresh.want = call;
                    refresh.calls.push(call);
                    patches += 1;
                }
                // Read before the refresh: ask again.
                State::Loading(_) | State::Ready(_) => {
                    if reads(None) {
                        self.gone.push(key);
                    }
                }
            }
        }
        for k in 0..self.gone.len() {
            self.nodes.remove(&self.gone[k]);
        }
        if patches > 0 {
            self.last_refresh = call;
            self.refreshes.push((call, patches));
            self.stale = true;
        }
    }

    /// The patches drawn now: their face, level and index within the
    /// face, for tools and tests.
    pub fn drawn_patches(&self) -> impl Iterator<Item = PlanetPatch> + '_ {
        let resolution = self.desc.resolution;
        self.nodes.iter().filter_map(move |(&key, node)| match &node.state {
            State::Loaded(tile) if tile.shown => Some(PlanetPatch::new(key, resolution)),
            _ => None,
        })
    }
}

/// One more of refresh `call`'s patches has its new data uploaded (or is
/// gone); once all have, the refresh goes on `completed`.
fn patch_arrived(refreshes: &mut [(u64, u32)], completed: &mut Vec<u64>, call: u64) {
    if let Some((_, left)) = refreshes.iter_mut().find(|(c, _)| *c == call) {
        *left = left.saturating_sub(1);
        if *left == 0 && !completed.contains(&call) {
            completed.push(call);
        }
    }
}

/// The geometric error of drawing a sphere of `radius` with straight
/// chords `spacing` long: the sag of the chord.
fn sag(spacing: f64, radius: f64) -> f64 {
    spacing * spacing / (8.0 * radius)
}

/// Builds patch `key` on a worker: asks the game for its points, then
/// makes its mesh (relative to its middle), skirts and error.
fn build(
    key: Key,
    desc: &PlanetDesc,
    fill: &(dyn Fn(&PlanetPatch, &mut PatchSamples) + Send + Sync),
    skirts: bool,
) -> Built {
    let started = crate::perf::Instant::now();
    let patch = PlanetPatch::new(key, desc.resolution);
    let m = patch.count;
    let n = m - 2;
    let mut heights = vec![0.0f32; m * m];
    let mut colors = vec![Color::WHITE; m * m];
    let mut night = vec![0.0f32; m * m];
    let mut water = vec![0.0f32; m * m];
    fill(
        &patch,
        &mut PatchSamples {
            heights: &mut heights,
            colors: &mut colors,
            night: &mut night,
            water: &mut water,
        },
    );
    for h in &mut heights {
        if !h.is_finite() {
            *h = 0.0;
        }
    }
    let r = desc.radius;
    // Every point in the planet's frame, in f64.
    let mut dirs = Vec::with_capacity(m * m);
    let mut points = Vec::with_capacity(m * m);
    for j in 0..m {
        for i in 0..m {
            let d = patch.direction(i, j);
            dirs.push(d);
            points.push(d * (r + f64::from(heights[j * m + i])));
        }
    }
    let center = patch.direction(m / 2, m / 2) * r;
    let at = |i: usize, j: usize| j * m + i;

    // How much a parent (half the points) would miss here: each point
    // between its even neighbours, against their mean.
    let mut coarse_error = 0.0f32;
    for j in 0..n {
        for i in 0..n {
            if i % 2 == 0 && j % 2 == 0 {
                continue;
            }
            let (i0, i1) = if i % 2 == 0 { (i, i) } else { (i - 1, i + 1) };
            let (j0, j1) = if j % 2 == 0 { (j, j) } else { (j - 1, j + 1) };
            let h = |i: usize, j: usize| heights[at(i + 1, j + 1)];
            let mean = (h(i0, j0) + h(i1, j0) + h(i0, j1) + h(i1, j1)) * 0.25;
            coarse_error = coarse_error.max((h(i, j) - mean).abs());
        }
    }
    let spacing = desc.spacing(u32::from(key.level));
    let finest = u32::from(key.level) + 1 >= desc.levels;
    // Detail halves about each level down: what this patch misses below it
    // is about half what its parent misses over it, plus the sag of its
    // chords.
    let error = if finest {
        0.0
    } else {
        (f64::from(coarse_error) * 0.5 + sag(spacing, r)) as f32
    };
    // Deep enough to cover the gap to a neighbour two levels coarser, and
    // the rounding of each patch's place in f32 (a few ulps of the radius).
    let skirt = f64::from(coarse_error) * 4.0 + sag(spacing * 4.0, r) * 2.0 + r * 4.0 * f64::from(f32::EPSILON) + 1.0;

    let mut mesh = MeshData::default();
    let vertices = n * n + if skirts { 4 * n } else { 0 };
    mesh.positions.reserve(vertices);
    mesh.normals.reserve(vertices);
    mesh.uvs.reserve(vertices);
    mesh.uvs1.reserve(vertices);
    mesh.colors.reserve(vertices);
    let (mut min_h, mut max_h) = (f32::INFINITY, f32::NEG_INFINITY);
    let mut radius = 0.0f64;
    for j in 1..=n {
        for i in 1..=n {
            let k = at(i, j);
            let p = points[k] - center;
            radius = radius.max(p.length());
            mesh.positions.push(p.as_vec3());
            let du = points[at(i + 1, j)] - points[at(i - 1, j)];
            let dv = points[at(i, j + 1)] - points[at(i, j - 1)];
            mesh.normals.push(du.cross(dv).normalize_or(dirs[k]).as_vec3());
            mesh.uvs.push(Vec2::new(
                (i - 1) as f32 / (n - 1) as f32,
                (j - 1) as f32 / (n - 1) as f32,
            ));
            mesh.uvs1
                .push(Vec2::new(night[k].clamp(0.0, 1.0), water[k].clamp(0.0, 1.0)));
            mesh.colors.push(colors[k]);
            min_h = min_h.min(heights[k]);
            max_h = max_h.max(heights[k]);
        }
    }
    let grid = |i: usize, j: usize| (j * n + i) as u32;
    mesh.indices
        .reserve(6 * (n - 1) * (n - 1) + if skirts { 4 * 12 * (n - 1) } else { 0 });
    for j in 0..n - 1 {
        for i in 0..n - 1 {
            let (a, b, c, d) = (grid(i, j), grid(i + 1, j), grid(i + 1, j + 1), grid(i, j + 1));
            mesh.indices.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }
    if skirts {
        // Each edge's points again, lowered by `skirt`, joined to the edge
        // on both sides (seen from either side of the gap it covers).
        let edges: [&dyn Fn(usize) -> (usize, usize); 4] =
            [&|k| (k, 0), &|k| (n - 1, k), &|k| (n - 1 - k, n - 1), &|k| {
                (0, n - 1 - k)
            }];
        for edge in edges {
            let base = mesh.positions.len() as u32;
            for k in 0..n {
                let (i, j) = edge(k);
                let src = at(i + 1, j + 1);
                let low = dirs[src] * (r + f64::from(heights[src]) - skirt) - center;
                radius = radius.max(low.length());
                mesh.positions.push(low.as_vec3());
                let g = grid(i, j) as usize;
                let (normal, uv, uv1, color) = (mesh.normals[g], mesh.uvs[g], mesh.uvs1[g], mesh.colors[g]);
                mesh.normals.push(normal);
                mesh.uvs.push(uv);
                mesh.uvs1.push(uv1);
                mesh.colors.push(color);
            }
            for k in 0..n - 1 {
                let ((i0, j0), (i1, j1)) = (edge(k), edge(k + 1));
                let (a, b) = (grid(i0, j0), grid(i1, j1));
                let (c, d) = (base + k as u32 + 1, base + k as u32);
                mesh.indices.extend_from_slice(&[a, d, c, a, c, b, a, c, d, a, b, c]);
            }
        }
    }
    let mut own = Vec::with_capacity(n * n);
    for j in 1..=n {
        for i in 1..=n {
            own.push(heights[at(i, j)]);
        }
    }
    Built {
        mesh,
        heights: own,
        error,
        bounds: Bounds {
            center,
            radius,
            min_h,
            max_h,
        },
        seconds: started.elapsed().as_secs_f32(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbouring_patches_share_their_edge_points_exactly() {
        let res = 9;
        let left = PlanetPatch::new(
            Key {
                level: 2,
                face: 4,
                x: 1,
                y: 2,
            },
            res,
        );
        let right = PlanetPatch::new(
            Key {
                level: 2,
                face: 4,
                x: 2,
                y: 2,
            },
            res,
        );
        for j in 1..left.count() - 1 {
            assert_eq!(left.direction(left.count() - 2, j), right.direction(1, j));
        }
        // A coarser neighbour's points are every other one of the finer's.
        let coarse = PlanetPatch::new(
            Key {
                level: 1,
                face: 4,
                x: 1,
                y: 1,
            },
            res,
        );
        let fine = PlanetPatch::new(
            Key {
                level: 2,
                face: 4,
                x: 2,
                y: 2,
            },
            res,
        );
        for k in 0..=(res as usize - 1) / 2 {
            assert_eq!(coarse.direction(k + 1, 1), fine.direction(2 * k + 1, 1));
        }
    }

    #[test]
    fn a_built_patch_is_relative_to_its_middle_and_has_skirts() {
        let desc = PlanetDesc::new(1000.0).with_resolution(5);
        let key = Key {
            level: 1,
            face: 0,
            x: 0,
            y: 1,
        };
        let built = build(key, &desc, &|_: &PlanetPatch, _: &mut PatchSamples| {}, true);
        assert_eq!(built.mesh.positions.len(), 25 + 4 * 5);
        assert_eq!(built.heights.len(), 25);
        // The middle vertex sits at the patch's middle.
        assert!(built.mesh.positions[12].length() < 1e-3);
        // Its normals point out of the sphere.
        let up = built.bounds.center.normalize().as_vec3();
        assert!(built.mesh.normals.iter().all(|n| n.dot(up) > 0.5));
        // Triangles face out (counter-clockwise from outside).
        let p = &built.mesh.positions;
        let [a, b, c] = [0, 1, 2].map(|i| p[built.mesh.indices[i] as usize]);
        assert!((b - a).cross(c - a).dot(up) > 0.0);
        let without = build(key, &desc, &|_: &PlanetPatch, _: &mut PatchSamples| {}, false);
        assert_eq!(without.mesh.positions.len(), 25);
    }

    #[test]
    fn the_material_reads_the_centre_where_the_origin_puts_it() {
        use crate::prelude::*;
        Game::new("t", 64, 64).run_headless_with(0, |ctx| {
            let material = super::super::planet_material(ctx, super::super::PlanetLook::default());
            let center = DVec3::new(10.0, -2.0e6, 3.0);
            let mut planet = Planet::new(PlanetDesc::new(1.0e6).with_center(center), material, |_, _| {});
            planet.update(ctx);
            let custom = |ctx: &Ctx| ctx.gfx.assets3d.material_descs[&material.id].custom[3];
            assert_eq!(custom(ctx), Vec3::new(10.0, -2.0e6, 3.0).extend(1.0e6));
            crate::origin::shift(ctx, Vec3::new(0.0, -1.0e6, 0.0));
            planet.update(ctx);
            assert_eq!(custom(ctx), Vec3::new(10.0, -1.0e6, 3.0).extend(1.0e6));
        });
    }
}
