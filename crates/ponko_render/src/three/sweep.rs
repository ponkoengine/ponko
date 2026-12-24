use std::collections::HashSet;

use glam::{Quat, Vec2, Vec3};

use super::MeshData;
use crate::color::Color;
use crate::error::{Error, ErrorKind};

/// Settings for sweeping a cross-section along a path.
///
/// ```
/// # use ponko::prelude::*;
/// use ponko::render::{MeshData, SweepOptions};
/// let options = SweepOptions::default().with_smooth_path(true).with_uv_scale(0.25);
/// let mesh = MeshData::sweep(&[vec3(0., 0., 0.), vec3(0., 0., 4.)], &[vec2(-1., 0.), vec2(1., 0.)], &options)?;
/// assert!(!mesh.indices.is_empty());
/// # Ok::<(), ponko::error::Error>(())
/// ```
///
/// Per-point settings take one value per profile point
/// ([`colors`](Self::colors)) or one per path point
/// ([`path_colors`](Self::path_colors), [`roll`](Self::roll),
/// [`scale`](Self::scale)); between path points (on a spline or a
/// subdivided span) they are interpolated. Empty leaves them out. A grey
/// road with white edge lines, narrowing and banking into a curve:
///
/// ```
/// # use ponko::prelude::*;
/// use ponko::render::{MeshData, SweepOptions};
/// let (white, grey) = (Color::WHITE, Color::rgb(0.3, 0.3, 0.3));
/// let road = [vec2(-3.0, 0.0), vec2(-2.8, 0.0), vec2(2.8, 0.0), vec2(3.0, 0.0)];
/// let path = [vec3(0., 0., 0.), vec3(0., 0., 20.), vec3(10., 0., 30.)];
/// let (edges, narrowing) = ([white, white, grey, grey], [Vec2::ONE, Vec2::ONE, vec2(0.8, 1.0)]);
/// let options = SweepOptions::default()
///     .with_colors(&edges)
///     .with_roll(&[0.0, 0.05, 0.1])
///     .with_scale(&narrowing);
/// let mesh = MeshData::sweep(&path, &road, &options)?;
/// assert_eq!(mesh.colors.len(), mesh.positions.len());
/// # Ok::<(), ponko::error::Error>(())
/// ```
///
/// New fields may be added in any release: start from [`Default`] and the
/// `with_*` methods, or set the public fields of a `mut` value.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub struct SweepOptions<'a> {
    /// Connects the last path point back to the first, which is supplied once.
    pub closed_path: bool,
    /// Connects the last profile point back to the first, which is supplied once.
    pub closed_profile: bool,
    /// Seals both ends of an open path with a closed profile.
    pub cap_ends: bool,
    /// Uses a centripetal Catmull–Rom spline through the path points.
    pub smooth_path: bool,
    /// Maximum spacing along the input path (in XZ when draping). The default
    /// keeps polyline segments intact and samples splines at most one unit apart.
    pub max_segment_length: Option<f32>,
    /// Maximum cross-section stretch at a corner, at least one.
    pub miter_limit: f32,
    /// Initial up hint, projected onto the first cross-section. The frame
    /// follows the path by parallel transport, with a matching seam on a loop.
    pub up: Vec3,
    /// Roll about the path in radians. Positive roll turns profile X toward Y.
    pub bank: f32,
    /// Texture repeats per unit of sampled centerline distance (positive).
    pub uv_scale: f32,
    /// Also writes a second UV set with side V normalized from zero to one.
    pub second_uv: bool,
    /// Gives each profile edge separate normals. The path remains smooth shaded.
    pub hard_edges: bool,
    /// Samples world height at each vertex's XZ and adds the cross-section's
    /// vertical displacement. Path control Y is ignored. Return None off the
    /// terrain or in a hole. Normals follow the resulting mesh.
    pub height: Option<&'a dyn Fn(f32, f32) -> Option<f32>>,
    /// Vertical lift applied when draping.
    pub height_offset: f32,
    /// One vertex color per profile point (end caps too), as
    /// [`MeshData::colors`] holds them: a grey road with white edges is one
    /// sweep. Empty: no colors of its own (white).
    pub colors: &'a [Color],
    /// One color per path point ([`MeshData::sweep_along`]: per frame),
    /// interpolated along the path and multiplied with
    /// [`colors`](Self::colors). Empty: white.
    pub path_colors: &'a [Color],
    /// Extra roll in radians per path point, added to [`bank`](Self::bank)
    /// and interpolated along the path: a road banking into a curve.
    pub roll: &'a [f32],
    /// Profile scale per path point, interpolated along the path: X scales
    /// the profile's width, Y its height (both positive). For tapering.
    pub scale: &'a [Vec2],
}

impl Default for SweepOptions<'_> {
    fn default() -> Self {
        Self {
            closed_path: false,
            closed_profile: false,
            cap_ends: false,
            smooth_path: false,
            max_segment_length: None,
            miter_limit: 4.0,
            up: Vec3::Y,
            bank: 0.0,
            uv_scale: 1.0,
            second_uv: false,
            hard_edges: false,
            height: None,
            height_offset: 0.0,
            colors: &[],
            path_colors: &[],
            roll: &[],
            scale: &[],
        }
    }
}

impl<'a> SweepOptions<'a> {
    with_fields! {
        /// Sets [`closed_path`](Self::closed_path).
        closed_path: bool => with_closed_path;
        /// Sets [`closed_profile`](Self::closed_profile).
        closed_profile: bool => with_closed_profile;
        /// Sets [`cap_ends`](Self::cap_ends).
        cap_ends: bool => with_cap_ends;
        /// Sets [`smooth_path`](Self::smooth_path).
        smooth_path: bool => with_smooth_path;
        /// Sets [`max_segment_length`](Self::max_segment_length); `None` keeps the default spacing.
        max_segment_length: Option<f32> => with_max_segment_length;
        /// Sets [`miter_limit`](Self::miter_limit).
        miter_limit: f32 => with_miter_limit;
        /// Sets [`up`](Self::up), the initial up hint.
        up: Vec3 => with_up;
        /// Sets [`bank`](Self::bank), the roll about the path in radians.
        bank: f32 => with_bank;
        /// Sets [`uv_scale`](Self::uv_scale).
        uv_scale: f32 => with_uv_scale;
        /// Sets [`second_uv`](Self::second_uv).
        second_uv: bool => with_second_uv;
        /// Sets [`hard_edges`](Self::hard_edges).
        hard_edges: bool => with_hard_edges;
        /// Sets [`height_offset`](Self::height_offset).
        height_offset: f32 => with_height_offset;
        /// Sets [`colors`](Self::colors), one per profile point.
        colors: &'a [Color] => with_colors;
        /// Sets [`path_colors`](Self::path_colors), one per path point.
        path_colors: &'a [Color] => with_path_colors;
        /// Sets [`roll`](Self::roll), radians per path point.
        roll: &'a [f32] => with_roll;
        /// Sets [`scale`](Self::scale), the profile's scale per path point.
        scale: &'a [Vec2] => with_scale;
    }

    /// Drapes the sweep over terrain: sets [`height`](Self::height) to
    /// sample world height at an XZ position (`None` off the terrain or in
    /// a hole). To clear it again, assign `None` to the field.
    #[must_use]
    pub fn with_height(mut self, height: &'a dyn Fn(f32, f32) -> Option<f32>) -> Self {
        self.height = Some(height);
        self
    }
}

/// One place a sweep passes through: where, and the directions profile X
/// and profile Y point there. For [`MeshData::sweep_along`], which follows
/// frames exactly as given (a path the game already solved: transition
/// curves, superelevation), and what [`along`](Self::along) samples from a
/// path.
///
/// `right` and `up` need not be unit length or square to each other: their
/// lengths scale the profile (a frame [`along`](Self::along) makes at a
/// corner is stretched across the bend). `right.cross(up)` points the way
/// the path goes, as with the frames a path sweep makes, so that a flat
/// strip from negative to positive X faces `up`.
///
/// ```
/// # use ponko::prelude::*;
/// use ponko::render::{MeshData, SweepFrame, SweepOptions};
/// // Travelling +Z, banked 0.1 radians.
/// let up = Quat::from_rotation_z(0.1) * Vec3::Y;
/// let frames: Vec<SweepFrame> = (0..5)
///     .map(|i| SweepFrame::new(vec3(0.0, 0.0, i as f32 * 2.0), up.cross(Vec3::Z), up))
///     .collect();
/// let strip = MeshData::sweep_along(&frames, &[vec2(-1.0, 0.0), vec2(1.0, 0.0)], &SweepOptions::default())?;
/// assert!(strip.normals.iter().all(|n| n.dot(up) > 0.999));
/// # Ok::<(), ponko::error::Error>(())
/// ```
///
/// New fields may be added in any release: build one with [`new`](Self::new).
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct SweepFrame {
    /// Where the profile's origin goes.
    pub position: Vec3,
    /// Where profile X points (scaled by its length).
    pub right: Vec3,
    /// Where profile Y points (scaled by its length).
    pub up: Vec3,
}

impl SweepFrame {
    /// A frame at `position` with profile X along `right` and Y along `up`.
    /// ```
    /// # use ponko::prelude::*;
    /// let frame = ponko::render::SweepFrame::new(Vec3::ZERO, Vec3::X, Vec3::Y);
    /// assert_eq!(frame.right.cross(frame.up), Vec3::Z); // travels +Z
    /// ```
    #[must_use]
    pub fn new(position: Vec3, right: Vec3, up: Vec3) -> Self {
        Self { position, right, up }
    }

    /// The frames [`MeshData::sweep`] sweeps a profile through for `path`
    /// and `options`: the spline or polyline sampled, mitred at corners,
    /// transported, banked, rolled and scaled. Sweeping several profiles
    /// over the same path (a deck and two parapets, a road and its kerbs) with
    /// [`MeshData::sweep_along`] samples the path once, and the pieces
    /// line up exactly: `sweep_along(&along(path, o)?, profile, o)` makes
    /// the same mesh as `sweep(path, profile, o)`. On a closed path the
    /// first frame is not repeated at the end. With
    /// [`height`](SweepOptions::height) set, positions lie at Y 0 and the
    /// sweep adds the terrain's height to each corner.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::render::{MeshData, SweepFrame, SweepOptions};
    /// let path = [vec3(0., 0., 0.), vec3(0., 0., 10.), vec3(6., 0., 16.)];
    /// let options = SweepOptions::default().with_smooth_path(true);
    /// let frames = SweepFrame::along(&path, &options)?;
    /// let mut deck = MeshData::sweep_along(&frames, &[vec2(-1.5, 0.0), vec2(1.5, 0.0)], &options)?;
    /// for side in [-0.75, 0.75] {
    ///     let parapet = [vec2(side - 0.05, 0.0), vec2(side + 0.05, 0.0), vec2(side + 0.05, 0.15), vec2(side - 0.05, 0.15)];
    ///     let parapet_options = options.with_closed_profile(true).with_hard_edges(true);
    ///     deck.append(&MeshData::sweep_along(&frames, &parapet, &parapet_options)?)?;
    /// }
    /// assert_eq!(deck, {
    ///     let mut whole = MeshData::sweep(&path, &[vec2(-1.5, 0.0), vec2(1.5, 0.0)], &options)?;
    ///     for side in [-0.75, 0.75] {
    ///         let parapet = [vec2(side - 0.05, 0.0), vec2(side + 0.05, 0.0), vec2(side + 0.05, 0.15), vec2(side - 0.05, 0.15)];
    ///         whole.append(&MeshData::sweep(&path, &parapet, &options.with_closed_profile(true).with_hard_edges(true))?)?;
    ///     }
    ///     whole
    /// });
    /// # Ok::<(), ponko::error::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// As [`MeshData::sweep`] for the path and its settings.
    pub fn along(path: &[Vec3], options: &SweepOptions<'_>) -> Result<Vec<SweepFrame>, Error> {
        check_options(options)?;
        let limit = MAX_VERTICES / 2;
        let step = path_step(options, None);
        let frames = shape_path(path, options, step, limit)?;
        let step = if options.smooth_path { f32::INFINITY } else { step };
        let mut rings = subdivide(&frames, &[], options.closed_path, step, limit)?;
        if options.closed_path {
            rings.pop();
        }
        Ok(rings
            .into_iter()
            .map(|f| SweepFrame::new(f.center, f.right, f.up))
            .collect())
    }
}

impl MeshData {
    /// Sweeps a 2D cross-section along a 3D path, with no GPU work.
    ///
    /// Profile X is lateral and Y follows the frame's up direction. A flat
    /// strip ordered from negative to positive X faces up with the default
    /// up hint. Closed profiles face outward in either ordering. Closed paths
    /// and profiles duplicate vertices at their texture seams. U follows
    /// normalized profile perimeter and V follows centerline distance,
    /// multiplied by the UV scale. The renderer derives the tangent frame
    /// from these UVs and the geometry.
    ///
    /// For several profiles along one path, sample it once with
    /// [`SweepFrame::along`] and sweep each with [`sweep_along`](Self::sweep_along).
    ///
    /// # Errors
    ///
    /// Returns an error for invalid options, non-finite or repeated input
    /// points, insufficient points, reversals with no corner bisector,
    /// unavailable heights, per-point settings that aren't one per point
    /// (or empty), or geometry that collapses at the chosen width and
    /// sampling. Closed shapes need at least three points. Caps require a
    /// simple closed profile on an open path. The limit is one million
    /// generated vertices.
    pub fn sweep(path: &[Vec3], profile: &[Vec2], options: &SweepOptions<'_>) -> Result<Self, Error> {
        Ok(build(Source::Path(path), profile, options, None)?.mesh)
    }

    /// Sweeps with shared normals and UVs at chunk boundaries. Chunks end at
    /// sampled rings and retain the original coordinate system and texture
    /// distances. Only the ends of the full sweep receive caps.
    ///
    /// The chunk length is the target maximum along the sampled centerline.
    /// A single ring interval can exceed it when terrain rises steeply.
    ///
    /// # Errors
    ///
    /// The same errors as [`Self::sweep`], or a nonpositive or nonfinite length.
    pub fn sweep_chunks(
        path: &[Vec3],
        profile: &[Vec2],
        options: &SweepOptions<'_>,
        chunk_length: f32,
    ) -> Result<Vec<Self>, Error> {
        if !positive(chunk_length) {
            return Err(invalid("chunk length must be finite and positive"));
        }
        Ok(build(Source::Path(path), profile, options, Some(chunk_length))?.chunks(chunk_length))
    }

    /// Sweeps a 2D cross-section through `frames` exactly as given: each
    /// frame places the profile's X along its `right` and Y along its `up`
    /// (see [`SweepFrame`]). For paths whose geometry the game already
    /// solved (transition curves, superelevation) and that must not be
    /// smoothed again, and for several profiles over the frames one
    /// [`SweepFrame::along`] sampled.
    ///
    /// The settings that shape a path ([`smooth_path`](SweepOptions::smooth_path),
    /// [`miter_limit`](SweepOptions::miter_limit), [`up`](SweepOptions::up),
    /// [`bank`](SweepOptions::bank), [`roll`](SweepOptions::roll) and
    /// [`scale`](SweepOptions::scale)) don't apply: build them into the
    /// frames. [`max_segment_length`](SweepOptions::max_segment_length)
    /// adds frames between them, interpolated in a straight line (for
    /// draping long spans over terrain). [`path_colors`](SweepOptions::path_colors)
    /// has one color per frame. With [`height`](SweepOptions::height), a
    /// frame's position Y is added to the terrain's height.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::render::{MeshData, SweepFrame, SweepOptions};
    /// // A quarter circle of radius 20, banked into the bend.
    /// let frames: Vec<SweepFrame> = (0..=16)
    ///     .map(|i| {
    ///         let a = i as f32 / 16.0 * std::f32::consts::FRAC_PI_2;
    ///         let (position, ahead) = (vec3(20.0 - 20.0 * a.cos(), 0.0, 20.0 * a.sin()), vec3(a.sin(), 0.0, a.cos()));
    ///         let up = Quat::from_axis_angle(ahead, -0.08) * Vec3::Y;
    ///         SweepFrame::new(position, up.cross(ahead), up)
    ///     })
    ///     .collect();
    /// let road = MeshData::sweep_along(&frames, &[vec2(-3.0, 0.0), vec2(3.0, 0.0)], &SweepOptions::default())?;
    /// assert_eq!(road.positions.len(), 34);
    /// # Ok::<(), ponko::error::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// As [`sweep`](Self::sweep), and for frames whose `right` and `up`
    /// aren't finite, are parallel, or whose `right.cross(up)` points back
    /// along the path.
    pub fn sweep_along(frames: &[SweepFrame], profile: &[Vec2], options: &SweepOptions<'_>) -> Result<Self, Error> {
        Ok(build(Source::Frames(frames), profile, options, None)?.mesh)
    }

    /// [`sweep_along`](Self::sweep_along) in chunks, as
    /// [`sweep_chunks`](Self::sweep_chunks) makes them. Profiles swept over
    /// the same frames with the same chunk length (and draping) are cut at
    /// the same frames.
    ///
    /// # Errors
    ///
    /// As [`sweep_along`](Self::sweep_along), or a nonpositive or nonfinite length.
    pub fn sweep_along_chunks(
        frames: &[SweepFrame],
        profile: &[Vec2],
        options: &SweepOptions<'_>,
        chunk_length: f32,
    ) -> Result<Vec<Self>, Error> {
        if !positive(chunk_length) {
            return Err(invalid("chunk length must be finite and positive"));
        }
        Ok(build(Source::Frames(frames), profile, options, Some(chunk_length))?.chunks(chunk_length))
    }
}

fn invalid(message: &str) -> Error {
    Error::new(ErrorKind::Invalid, format!("mesh sweep: {message}"))
}

fn positive(value: f32) -> bool {
    value.is_finite() && value > 0.0
}

fn limited() -> Error {
    Error::new(ErrorKind::Limit, "mesh sweep: too many generated vertices")
}

const MAX_VERTICES: usize = 1_000_000;

fn distinct(points: impl Iterator<Item = Vec3>) -> bool {
    let mut keys = HashSet::new();
    points
        .into_iter()
        .all(|p| p.is_finite() && keys.insert(p.to_array().map(|n| if n == 0.0 { 0 } else { n.to_bits() })))
}

/// Where a sweep's frames come from.
#[derive(Clone, Copy)]
enum Source<'p> {
    Path(&'p [Vec3]),
    Frames(&'p [SweepFrame]),
}

/// A sampled cross-section: profile X goes along `right` and Y along `up`
/// (both scaled, and stretched across a mitred bend). `param` is where on
/// the input it lies (path point `i` at `i`), for per-point settings.
#[derive(Clone, Copy)]
struct Frame {
    center: Vec3,
    right: Vec3,
    up: Vec3,
    param: f32,
}

impl Frame {
    fn point(self, p: Vec2) -> Vec3 {
        self.center + self.right * p.x + self.up * p.y
    }

    fn lerp(self, other: Frame, t: f32) -> Frame {
        Frame {
            center: self.center.lerp(other.center, t),
            right: self.right.lerp(other.right, t),
            up: self.up.lerp(other.up, t),
            param: self.param + (other.param - self.param) * t,
        }
    }
}

/// `values` (one per input point) at `param`, linearly between points; on
/// a closed path the last point blends back into the first. `None` when
/// empty.
fn interpolate<T: Copy>(values: &[T], param: f32, closed: bool, lerp: impl Fn(T, T, f32) -> T) -> Option<T> {
    let n = values.len();
    if n == 0 {
        return None;
    }
    let below = param.floor().max(0.0);
    let i = below as usize;
    let t = param - below;
    let (a, b) = if closed {
        (i % n, (i + 1) % n)
    } else {
        (i.min(n - 1), (i + 1).min(n - 1))
    };
    Some(if t == 0.0 {
        values[a]
    } else {
        lerp(values[a], values[b], t)
    })
}

/// The default step along a path: the given maximum, or one unit on a
/// spline and whole segments on a polyline, at most the chunk length.
fn path_step(opts: &SweepOptions<'_>, chunk_length: Option<f32>) -> f32 {
    opts.max_segment_length
        .unwrap_or(if opts.smooth_path { 1.0 } else { f32::INFINITY })
        .min(chunk_length.unwrap_or(f32::INFINITY))
}

fn check_options(opts: &SweepOptions<'_>) -> Result<(), Error> {
    if !opts.up.is_finite()
        || opts.up.try_normalize().is_none()
        || !opts.bank.is_finite()
        || !opts.height_offset.is_finite()
        || !positive(opts.uv_scale)
        || !opts.miter_limit.is_finite()
        || opts.miter_limit < 1.0
        || opts.max_segment_length.is_some_and(|step| !positive(step))
    {
        return Err(invalid("invalid sampling, frame, offset or UV settings"));
    }
    let finite = |c: &Color| c.r.is_finite() && c.g.is_finite() && c.b.is_finite() && c.a.is_finite();
    if !opts.colors.iter().chain(opts.path_colors).all(finite) {
        return Err(invalid("colors must be finite"));
    }
    if !opts.roll.iter().all(|r| r.is_finite()) || !opts.scale.iter().all(|s| positive(s.x) && positive(s.y)) {
        return Err(invalid("roll must be finite and scale finite and positive"));
    }
    Ok(())
}

/// Checks a per-path-point setting has one value per point, or none.
fn per_point(len: usize, points: usize, what: &str) -> Result<(), Error> {
    if len == 0 || len == points {
        Ok(())
    } else {
        Err(invalid(&format!(
            "{len} {what} for {points} path points: give one per point, or none"
        )))
    }
}

/// The frames at the path's points (after spline sampling): transported,
/// banked, rolled, scaled and mitred. A closed path's first frame is not
/// repeated.
fn shape_path(path: &[Vec3], opts: &SweepOptions<'_>, step: f32, max_rings: usize) -> Result<Vec<Frame>, Error> {
    if path.len() > MAX_VERTICES / 2 {
        return Err(limited());
    }
    if path.len() < 2 + usize::from(opts.closed_path) || !distinct(path.iter().copied()) {
        return Err(invalid("path needs distinct finite points (three for a closed path)"));
    }
    per_point(opts.roll.len(), path.len(), "roll values")?;
    per_point(opts.scale.len(), path.len(), "scales")?;
    if path.len() + usize::from(opts.closed_path) > max_rings {
        return Err(limited());
    }
    let mut points = path.to_vec();
    if opts.height.is_some() {
        for p in &mut points {
            p.y = 0.0;
        }
        if !distinct(points.iter().copied()) {
            return Err(invalid("draped path has repeated XZ coordinates"));
        }
    }
    let (points, params) = if opts.smooth_path {
        spline(&points, opts.closed_path, step, max_rings)?
    } else {
        let params = (0..points.len()).map(|i| i as f32).collect();
        (points, params)
    };
    path_frames(&points, &params, opts)
}

fn path_frames(path: &[Vec3], params: &[f32], opts: &SweepOptions<'_>) -> Result<Vec<Frame>, Error> {
    let count = path.len();
    let steps = count - usize::from(!opts.closed_path);
    let segments: Vec<_> = (0..steps)
        .map(|i| {
            (path[(i + 1) % count] - path[i])
                .try_normalize()
                .ok_or_else(|| invalid("a path segment has zero or unrepresentable length"))
        })
        .collect::<Result<_, _>>()?;
    // Center, tangent, right, bend direction and stretch at each point.
    let mut shaped: Vec<(Vec3, Vec3, Vec3, Vec3, f32)> = Vec::with_capacity(count);
    let mut distance = vec![0.0];
    for (i, &center) in path.iter().enumerate() {
        let incoming = segments[if i == 0 && opts.closed_path {
            steps - 1
        } else {
            i.saturating_sub(1)
        }];
        let outgoing = segments[i.min(steps - 1)];
        let bisector = incoming + outgoing;
        let tangent = bisector
            .try_normalize()
            .ok_or_else(|| invalid("a path corner reverses direction"))?;
        // Stretch only the component in the bend's plane.
        let bend = (outgoing - incoming).normalize_or_zero();
        let stretch = (2.0 / bisector.length()).min(opts.miter_limit) - 1.0;
        let right = if let Some(&(last_center, last_tangent, last_right, ..)) = shaped.last() {
            distance.push(distance[i - 1] + center.distance(last_center));
            transport(last_right, last_tangent, tangent)
        } else {
            // At a vertical start the up hint may be parallel to the path.
            let fallback = if tangent.x.abs() < tangent.z.abs() {
                Vec3::X
            } else {
                Vec3::Z
            };
            opts.up
                .cross(tangent)
                .try_normalize()
                .unwrap_or_else(|| fallback.cross(tangent).normalize())
        };
        let right = (right - tangent * right.dot(tangent)).normalize_or_zero();
        shaped.push((center, tangent, right, bend, stretch));
    }
    let mut closure_roll = 0.0;
    let mut total = 1.0;
    if opts.closed_path {
        let (first_center, first_tangent, first_right, ..) = shaped[0];
        let (last_center, last_tangent, last_right, ..) = shaped[count - 1];
        let end = transport(last_right, last_tangent, first_tangent);
        closure_roll = first_tangent.dot(end.cross(first_right)).atan2(end.dot(first_right));
        total = distance[count - 1] + last_center.distance(first_center);
    }
    let closed = opts.closed_path;
    Ok(shaped
        .into_iter()
        .zip(distance)
        .zip(params)
        .map(|(((center, tangent, right, bend, stretch), length), &param)| {
            let roll = opts.bank
                + closure_roll * (length / total)
                + interpolate(opts.roll, param, closed, |a, b, t| a + (b - a) * t).unwrap_or(0.0);
            let right = Quat::from_axis_angle(tangent, roll) * right;
            let scale = interpolate(opts.scale, param, closed, Vec2::lerp).unwrap_or(Vec2::ONE);
            let mitre = |v: Vec3| v + bend * (bend.dot(v) * stretch);
            Frame {
                center,
                right: mitre(right * scale.x),
                up: mitre(tangent.cross(right) * scale.y),
                param,
            }
        })
        .collect())
}

/// The game's frames, checked: finite and distinct positions, finite
/// non-parallel axes with `right × up` along the path.
fn given_frames(frames: &[SweepFrame], closed: bool) -> Result<Vec<Frame>, Error> {
    let count = frames.len();
    if count > MAX_VERTICES / 2 {
        return Err(limited());
    }
    if count < 2 + usize::from(closed) || !distinct(frames.iter().map(|f| f.position)) {
        return Err(invalid(
            "frames need distinct finite positions (three for a closed path)",
        ));
    }
    let steps = count - usize::from(!closed);
    let segment = |i: usize| (frames[(i + 1) % count].position - frames[i].position).normalize_or_zero();
    frames
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let incoming = segment(if i == 0 && closed {
                steps - 1
            } else {
                i.saturating_sub(1)
            });
            let outgoing = segment(i.min(steps - 1));
            let forward = f.right.cross(f.up);
            if !f.right.is_finite() || !f.up.is_finite() || forward.try_normalize().is_none() {
                return Err(invalid("a frame's right and up must be finite and not parallel"));
            }
            if forward.dot(incoming + outgoing) <= 0.0 {
                return Err(invalid(
                    "a frame's right.cross(up) must point the way the path goes (swap or negate right)",
                ));
            }
            Ok(Frame {
                center: f.position,
                right: f.right,
                up: f.up,
                param: i as f32,
            })
        })
        .collect()
}

fn transport(right: Vec3, from: Vec3, to: Vec3) -> Vec3 {
    // At an antiparallel pair, the previous right axis is a deterministic
    // half-turn axis. Near it, use the actual bend axis when representable.
    let axis = from.cross(to);
    if let Some(unit) = axis.try_normalize() {
        Quat::from_axis_angle(unit, axis.length().atan2(from.dot(to))) * right
    } else {
        right
    }
}

/// Samples a spline through `path`: the points, and where each lies on the
/// input (point `i` at `i`, a sample between `i` and `i + 1` between).
fn spline(path: &[Vec3], closed: bool, max_step: f32, max_rings: usize) -> Result<(Vec<Vec3>, Vec<f32>), Error> {
    let n = path.len();
    let mut result = vec![path[0]];
    let mut params = vec![0.0];
    for i in 0..n - usize::from(!closed) {
        let a = path[i];
        let b = path[(i + 1) % n];
        let prev = if i == 0 && !closed {
            a - (b - a)
        } else {
            path[(i + n - 1) % n]
        };
        let next = if i + 2 == n && !closed {
            b + (b - a)
        } else {
            path[(i + 2) % n]
        };
        // Centripetal knot intervals are the square roots of chord lengths.
        let tangent = |p: Vec3, q: Vec3, r: Vec3| {
            let l = p.distance(q).sqrt();
            let m = q.distance(r).sqrt();
            (q - p) * (m / l) + (r - q) - (r - p) * (m / (l + m))
        };
        let curve = [a, a + tangent(prev, a, b) / 3.0, b + tangent(next, b, a) / 3.0, b];
        sample_curve(curve, i as f32, max_step, max_rings, &mut result, &mut params)?;
    }
    if closed {
        result.pop();
        params.pop();
    }
    Ok((result, params))
}

fn sample_curve(
    curve: [Vec3; 4],
    first: f32,
    max_step: f32,
    max_rings: usize,
    result: &mut Vec<Vec3>,
    params: &mut Vec<f32>,
) -> Result<(), Error> {
    let mut stack = vec![(curve, 0, (0.0f32, 1.0f32))];
    while let Some(([a, b, c, d], depth, (t0, t1))) = stack.pop() {
        let bound = a.distance(b) + b.distance(c) + c.distance(d);
        let aligned = (b - a).normalize_or_zero().dot((d - c).normalize_or_zero()) >= 0.97;
        if bound <= max_step && (aligned || depth >= 8) {
            if result.len() >= max_rings {
                return Err(limited());
            }
            result.push(d);
            params.push(first + t1);
        } else {
            if depth >= 24 || !positive(bound) {
                return Err(invalid("spline cannot be sampled at this spacing"));
            }
            let ab = a.lerp(b, 0.5);
            let bc = b.lerp(c, 0.5);
            let cd = c.lerp(d, 0.5);
            let abc = ab.lerp(bc, 0.5);
            let bcd = bc.lerp(cd, 0.5);
            let mid = abc.lerp(bcd, 0.5);
            let tm = (t0 + t1) * 0.5;
            stack.push(([mid, bcd, cd, d], depth + 1, (tm, t1)));
            stack.push(([a, ab, abc, mid], depth + 1, (t0, tm)));
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Column {
    point: usize,
    normal: usize,
    u: f32,
}

struct Profile<'a> {
    points: &'a [Vec2],
    cols: Vec<Column>,
    edges: Vec<[usize; 2]>,
    cap: Vec<[usize; 3]>,
    clockwise: bool,
}

impl<'a> Profile<'a> {
    fn new(points: &'a [Vec2], opts: &SweepOptions<'_>) -> Result<Self, Error> {
        let n = points.len();
        if n < 2 + usize::from(opts.closed_profile) || !distinct(points.iter().map(|p| p.extend(0.0))) {
            return Err(invalid(
                "profile needs distinct finite points (three for a closed profile)",
            ));
        }
        if n > MAX_VERTICES / 2 {
            return Err(limited());
        }
        let edge_count = n - usize::from(!opts.closed_profile);
        let mut lengths = vec![0.0];
        let mut area = 0.0;
        for i in 0..edge_count {
            let a = points[i];
            let b = points[(i + 1) % n];
            let length = a.distance(b);
            if !positive(length) {
                return Err(invalid("profile edge has zero or unrepresentable length"));
            }
            lengths.push(lengths[i] + length);
            area += (a - points[0]).perp_dot(b - points[0]);
        }
        let perimeter = lengths[edge_count];
        if !positive(perimeter) || opts.closed_profile && (!area.is_finite() || area == 0.0) {
            return Err(invalid("profile has invalid perimeter or area"));
        }
        let clockwise = area < 0.0;
        let cap = if opts.cap_ends {
            triangulate(points, clockwise)?
        } else {
            Vec::new()
        };
        for length in &mut lengths {
            *length /= perimeter;
        }
        if lengths.windows(2).any(|p| p[0] >= p[1]) {
            return Err(invalid("profile UVs exceed the available precision"));
        }
        let column = |i: usize, normal| Column {
            point: i % n,
            normal,
            u: lengths[i],
        };
        let (cols, edges) = if opts.hard_edges {
            (
                (0..edge_count)
                    .flat_map(|i| [column(i, i * 2), column(i + 1, i * 2 + 1)])
                    .collect(),
                (0..edge_count).map(|i| [i * 2, i * 2 + 1]).collect(),
            )
        } else {
            (
                (0..=edge_count).map(|i| column(i, i % n)).collect(),
                (0..edge_count).map(|i| [i, i + 1]).collect(),
            )
        };
        Ok(Self {
            points,
            cols,
            edges,
            cap,
            clockwise,
        })
    }
}

/// Ear clipping preserves concave cap boundaries, including collinear points.
fn triangulate(points: &[Vec2], clockwise: bool) -> Result<Vec<[usize; 3]>, Error> {
    let mut polygon: Vec<_> = (0..points.len()).collect();
    if clockwise {
        polygon.reverse();
    }
    let mut triangles = Vec::with_capacity(points.len() - 2);
    let side = |a: usize, b: usize, c: usize| (points[b] - points[a]).perp_dot(points[c] - points[a]);
    while polygon.len() > 3 {
        let len = polygon.len();
        let ear = (0..len).find_map(|i| {
            let [a, b, c] = [polygon[(i + len - 1) % len], polygon[i], polygon[(i + 1) % len]];
            if side(a, b, c) <= 0.0
                || polygon.iter().copied().any(|p| {
                    p != a && p != b && p != c && side(a, b, p) >= 0.0 && side(b, c, p) >= 0.0 && side(c, a, p) >= 0.0
                })
            {
                return None;
            }
            Some((i, [a, b, c]))
        });
        let Some((i, triangle)) = ear else {
            return Err(invalid("end cap needs a simple profile with nonzero area"));
        };
        triangles.push(triangle);
        polygon.remove(i);
    }
    let triangle = [polygon[0], polygon[1], polygon[2]];
    if side(triangle[0], triangle[1], triangle[2]) <= 0.0 {
        return Err(invalid("end cap needs a simple profile with nonzero area"));
    }
    triangles.push(triangle);
    Ok(triangles)
}

struct Sweep {
    mesh: MeshData,
    distance: Vec<f32>,
    columns: usize,
    span_indices: usize,
    cap_vertices: usize,
    cap_indices: usize,
}

impl Sweep {
    fn chunks(&self, length: f32) -> Vec<MeshData> {
        let last = self.distance.len() - 1;
        let mut chunks = Vec::new();
        let mut first = 0;
        while first < last {
            let mut end = first + 1;
            while end < last && self.distance[end + 1] - self.distance[first] <= length {
                end += 1;
            }
            let start_vertex = first * self.columns;
            let mut chunk = MeshData::default();
            self.copy_vertices(&mut chunk, start_vertex..(end + 1) * self.columns);
            chunk.indices.extend(
                self.mesh.indices[first * self.span_indices..end * self.span_indices]
                    .iter()
                    .map(|&i| i - start_vertex as u32),
            );
            if self.cap_vertices > 0 {
                for (include, cap) in [(first == 0, 0), (end == last, 1)] {
                    if include {
                        let start = (last + 1) * self.columns + cap * self.cap_vertices;
                        let base = chunk.positions.len() as u32;
                        self.copy_vertices(&mut chunk, start..start + self.cap_vertices);
                        let index = last * self.span_indices + cap * self.cap_indices;
                        chunk.indices.extend(
                            self.mesh.indices[index..index + self.cap_indices]
                                .iter()
                                .map(|&i| i - start as u32 + base),
                        );
                    }
                }
            }
            chunks.push(chunk);
            first = end;
        }
        chunks
    }

    fn copy_vertices(&self, out: &mut MeshData, range: std::ops::Range<usize>) {
        out.positions.extend_from_slice(&self.mesh.positions[range.clone()]);
        out.normals.extend_from_slice(&self.mesh.normals[range.clone()]);
        out.uvs.extend_from_slice(&self.mesh.uvs[range.clone()]);
        if !self.mesh.uvs1.is_empty() {
            out.uvs1.extend_from_slice(&self.mesh.uvs1[range.clone()]);
        }
        if !self.mesh.colors.is_empty() {
            out.colors.extend_from_slice(&self.mesh.colors[range]);
        }
    }
}

fn build(
    source: Source<'_>,
    points: &[Vec2],
    opts: &SweepOptions<'_>,
    chunk_length: Option<f32>,
) -> Result<Sweep, Error> {
    check_options(opts)?;
    if opts.cap_ends && (opts.closed_path || !opts.closed_profile) {
        return Err(invalid("caps require a closed profile on an open path"));
    }
    let profile = Profile::new(points, opts)?;
    if !opts.colors.is_empty() && opts.colors.len() != points.len() {
        return Err(invalid(&format!(
            "{} colors for {} profile points: give one per point, or none",
            opts.colors.len(),
            points.len()
        )));
    }
    let cap_vertices = if opts.cap_ends { points.len() } else { 0 };
    let max_rings = (MAX_VERTICES - 2 * cap_vertices) / profile.cols.len();
    let (frames, inputs, step) = match source {
        Source::Path(path) => {
            let step = path_step(opts, chunk_length);
            let frames = shape_path(path, opts, step, max_rings)?;
            // A spline is sampled at the step already.
            (frames, path.len(), if opts.smooth_path { f32::INFINITY } else { step })
        }
        Source::Frames(given) => {
            let step = opts
                .max_segment_length
                .unwrap_or(f32::INFINITY)
                .min(chunk_length.unwrap_or(f32::INFINITY));
            (given_frames(given, opts.closed_path)?, given.len(), step)
        }
    };
    per_point(opts.path_colors.len(), inputs, "path colors")?;
    let rings = subdivide(&frames, points, opts.closed_path, step, max_rings)?;
    let (mesh, distance, span_indices) = surface(&profile, &rings, opts)?;
    Ok(Sweep {
        mesh,
        distance,
        columns: profile.cols.len(),
        span_indices,
        cap_vertices,
        cap_indices: profile.cap.len() * 3,
    })
}

fn drape(mut point: Vec3, opts: &SweepOptions<'_>) -> Result<Vec3, Error> {
    if let Some(height) = opts.height {
        let y = height(point.x, point.z).ok_or_else(|| invalid("a terrain height is unavailable"))?;
        point.y += y + opts.height_offset;
    }
    if !point.is_finite() {
        return Err(invalid("a sampled position or terrain height isn't finite"));
    }
    Ok(point)
}

// Subdivide straight spans between the mitred frames, interpolating them.
// Starting a separate mitre at each subdivision would pinch the inside of
// a corner. A closed path ends with its first frame again (at `param` one
// past the last point).
fn subdivide(
    frames: &[Frame],
    points: &[Vec2],
    closed: bool,
    step: f32,
    max_rings: usize,
) -> Result<Vec<Frame>, Error> {
    let count = frames.len();
    let spans = count - usize::from(!closed);
    // Spans within a hair of the step aren't split again, so frames already
    // sampled at it (`SweepFrame::along`) come back as they are.
    let divisions = |a: Frame, b: Frame| (a.center.distance(b.center) / step * (1.0 - 1e-5)).ceil().max(1.0) as usize;
    let span = |i: usize| {
        let mut b = frames[(i + 1) % count];
        if i + 1 == count {
            b.param = count as f32;
        }
        (frames[i], b)
    };
    let mut ring_count = 1usize;
    for i in 0..spans {
        let (a, b) = span(i);
        ring_count = ring_count.saturating_add(divisions(a, b));
        if ring_count > max_rings {
            return Err(limited());
        }
    }
    let mut rings = Vec::with_capacity(ring_count);
    rings.push(frames[0]);
    for i in 0..spans {
        let (a, b) = span(i);
        let direction = (b.center - a.center).normalize_or_zero();
        if points.iter().any(|&p| (b.point(p) - a.point(p)).dot(direction) <= 0.0) {
            return Err(invalid("the profile is too wide for a bend in the path"));
        }
        let steps = divisions(a, b);
        for j in 1..=steps {
            rings.push(if j == steps {
                b
            } else {
                a.lerp(b, j as f32 / steps as f32)
            });
        }
    }
    Ok(rings)
}

fn multiply(a: Color, b: Color) -> Color {
    Color::rgba(a.r * b.r, a.g * b.g, a.b * b.b, a.a * b.a)
}

fn surface(
    profile: &Profile<'_>,
    rings: &[Frame],
    opts: &SweepOptions<'_>,
) -> Result<(MeshData, Vec<f32>, usize), Error> {
    let n = profile.points.len();
    let columns = profile.cols.len();
    let last = rings.len() - 1;
    // Each ring's corners, draped, and the centerline distance to it.
    let mut corners = Vec::with_capacity(rings.len() * n);
    let mut distance = Vec::with_capacity(rings.len());
    let mut last_center = drape(rings[0].center, opts)?;
    let first_center = last_center;
    let mut length = 0.0;
    for (row, ring) in rings.iter().enumerate() {
        let closes = opts.closed_path && row == last;
        if closes {
            corners.extend_from_within(..n);
        } else {
            for &p in profile.points {
                corners.push(drape(ring.point(p), opts)?);
            }
        }
        if row == 0 {
            distance.push(0.0);
            continue;
        }
        let center = if closes {
            first_center
        } else {
            drape(ring.center, opts)?
        };
        let next_length = length + center.distance(last_center);
        if !next_length.is_finite()
            || next_length * opts.uv_scale <= length * opts.uv_scale
            || !(next_length * opts.uv_scale).is_finite()
        {
            return Err(invalid("sampled path distances must be finite and increasing"));
        }
        distance.push(next_length);
        length = next_length;
        last_center = center;
    }

    let colored = !opts.colors.is_empty() || !opts.path_colors.is_empty();
    let color = |row: usize, point: usize| {
        let along = interpolate(opts.path_colors, rings[row].param, opts.closed_path, Color::lerp);
        let across = opts.colors.get(point).copied();
        multiply(across.unwrap_or(Color::WHITE), along.unwrap_or(Color::WHITE))
    };
    let cap_vertices = if profile.cap.is_empty() { 0 } else { 2 * n };
    let vertex_count = distance.len() * columns + cap_vertices;
    let span_indices = profile.edges.len() * 6;
    let mut mesh = MeshData {
        positions: Vec::with_capacity(vertex_count),
        uvs: Vec::with_capacity(vertex_count),
        colors: Vec::with_capacity(if colored { vertex_count } else { 0 }),
        indices: Vec::with_capacity(last * span_indices + profile.cap.len() * 6),
        ..Default::default()
    };
    let mut groups = Vec::with_capacity(vertex_count);
    for (row, &length) in distance.iter().enumerate() {
        let normal_row = if opts.closed_path && row == last { 0 } else { row };
        for col in &profile.cols {
            mesh.positions.push(corners[row * n + col.point]);
            mesh.uvs.push(Vec2::new(col.u, length * opts.uv_scale));
            if opts.second_uv {
                mesh.uvs1.push(Vec2::new(col.u, length / distance[last]));
            }
            if colored {
                mesh.colors.push(color(row, col.point));
            }
            groups.push(normal_row * columns + col.normal);
        }
    }
    for row in 0..last {
        for &[left, right] in &profile.edges {
            let [a, b, c, d] = [
                row * columns + left,
                row * columns + right,
                (row + 1) * columns + left,
                (row + 1) * columns + right,
            ]
            .map(|i| i as u32);
            let mut quad = [[a, c, b], [b, c, d]];
            if opts.closed_profile && !profile.clockwise {
                for tri in &mut quad {
                    tri.swap(1, 2);
                }
            }
            mesh.indices.extend(quad.into_iter().flatten());
        }
    }
    if !profile.cap.is_empty() {
        let (min, max) = profile.points.iter().fold(
            (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY)),
            |(min, max), &p| (min.min(p), max.max(p)),
        );
        for row in [0, last] {
            let base = mesh.positions.len();
            for (i, &p) in profile.points.iter().enumerate() {
                mesh.positions.push(corners[row * n + i]);
                let uv = (p - min) / (max - min);
                mesh.uvs.push(uv);
                if opts.second_uv {
                    mesh.uvs1.push(uv);
                }
                if colored {
                    mesh.colors.push(color(row, i));
                }
                groups.push(base + i);
            }
            for &[a, b, c] in &profile.cap {
                let tri = if row == 0 { [a, c, b] } else { [a, b, c] };
                mesh.indices.extend(tri.map(|i| (base + i) as u32));
            }
        }
    }
    mesh.normals = normals(&mesh, &groups)?;
    Ok((mesh, distance, span_indices))
}

fn normals(mesh: &MeshData, groups: &[usize]) -> Result<Vec<Vec3>, Error> {
    let mut sums = vec![Vec3::ZERO; groups.len()];
    let normal = |tri: &[u32; 3]| {
        let [a, b, c] = tri.map(|i| mesh.positions[i as usize]);
        (b - a).cross(c - a)
    };
    for tri in mesh.triangles() {
        let area = normal(tri);
        if area.try_normalize().is_none() {
            return Err(invalid("a swept triangle collapsed or exceeded the numeric range"));
        }
        for &idx in tri {
            sums[groups[idx as usize]] += area;
        }
    }
    let normals: Vec<Vec3> = groups
        .iter()
        .map(|&i| {
            sums[i]
                .try_normalize()
                .ok_or_else(|| invalid("a swept normal is undefined"))
        })
        .collect::<Result<_, _>>()?;
    for tri in mesh.triangles() {
        let [a, b, c] = tri.map(|i| normals[i as usize]);
        if normal(tri).dot(a + b + c) <= 0.0 {
            return Err(invalid("the profile folds at this width or path spacing"));
        }
    }
    Ok(normals)
}
