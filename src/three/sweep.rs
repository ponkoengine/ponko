use std::collections::HashSet;

use glam::{Quat, Vec2, Vec3};

use super::MeshData;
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
    /// # Errors
    ///
    /// Returns an error for invalid options, non-finite or repeated input
    /// points, insufficient points, reversals with no corner bisector,
    /// unavailable heights, or geometry that collapses at the chosen width
    /// and sampling. Closed shapes need at least three points. Caps require
    /// a simple closed profile on an open path. The limit is one million
    /// generated vertices.
    pub fn sweep(path: &[Vec3], profile: &[Vec2], options: &SweepOptions<'_>) -> Result<Self, Error> {
        Ok(build(path, profile, options, None)?.mesh)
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
        Ok(build(path, profile, options, Some(chunk_length))?.chunks(chunk_length))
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

#[derive(Clone, Copy)]
struct Frame {
    center: Vec3,
    tangent: Vec3,
    right: Vec3,
    // Stretch only the component in the bend's plane.
    bend: Vec3,
    stretch: f32,
}

impl Frame {
    fn point(self, p: Vec2) -> Vec3 {
        let local = self.right * p.x + self.tangent.cross(self.right) * p.y;
        self.center + local + self.bend * (self.bend.dot(local) * self.stretch)
    }
}

fn path_frames(path: &[Vec3], opts: &SweepOptions<'_>) -> Result<Vec<Frame>, Error> {
    let count = path.len();
    let steps = count - usize::from(!opts.closed_path);
    let segments: Vec<_> = (0..steps)
        .map(|i| {
            (path[(i + 1) % count] - path[i])
                .try_normalize()
                .ok_or_else(|| invalid("a path segment has zero or unrepresentable length"))
        })
        .collect::<Result<_, _>>()?;
    let mut frames: Vec<Frame> = Vec::with_capacity(count);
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
        let bend = (outgoing - incoming).normalize_or_zero();
        let stretch = (2.0 / bisector.length()).min(opts.miter_limit) - 1.0;
        let right = if let Some(last) = frames.last() {
            distance.push(distance[i - 1] + center.distance(last.center));
            transport(last.right, last.tangent, tangent)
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
        frames.push(Frame {
            center,
            tangent,
            right,
            bend,
            stretch,
        });
    }
    let mut closure_roll = 0.0;
    let mut total = 1.0;
    if opts.closed_path {
        let first = frames[0];
        let last = frames[count - 1];
        let end = transport(last.right, last.tangent, first.tangent);
        closure_roll = first.tangent.dot(end.cross(first.right)).atan2(end.dot(first.right));
        total = distance[count - 1] + last.center.distance(first.center);
    }
    for (frame, length) in frames.iter_mut().zip(distance) {
        frame.right = Quat::from_axis_angle(frame.tangent, opts.bank + closure_roll * (length / total)) * frame.right;
    }
    Ok(frames)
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

fn spline(path: &[Vec3], closed: bool, max_step: f32, max_rings: usize) -> Result<Vec<Vec3>, Error> {
    let n = path.len();
    let mut result = vec![path[0]];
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
        sample_curve(curve, max_step, max_rings, &mut result)?;
    }
    if closed {
        result.pop();
    }
    Ok(result)
}

fn sample_curve(curve: [Vec3; 4], max_step: f32, max_rings: usize, result: &mut Vec<Vec3>) -> Result<(), Error> {
    let mut stack = vec![(curve, 0)];
    while let Some(([a, b, c, d], depth)) = stack.pop() {
        let bound = a.distance(b) + b.distance(c) + c.distance(d);
        let aligned = (b - a).normalize_or_zero().dot((d - c).normalize_or_zero()) >= 0.97;
        if bound <= max_step && (aligned || depth >= 8) {
            if result.len() >= max_rings {
                return Err(limited());
            }
            result.push(d);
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
            stack.push(([mid, bcd, cd, d], depth + 1));
            stack.push(([a, ab, abc, mid], depth + 1));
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
            out.uvs1.extend_from_slice(&self.mesh.uvs1[range]);
        }
    }
}

fn build(path: &[Vec3], points: &[Vec2], opts: &SweepOptions<'_>, chunk_length: Option<f32>) -> Result<Sweep, Error> {
    if path.len() > MAX_VERTICES / 2 {
        return Err(limited());
    }
    if path.len() < 2 + usize::from(opts.closed_path) || !distinct(path.iter().copied()) {
        return Err(invalid("path needs distinct finite points (three for a closed path)"));
    }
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
    if opts.cap_ends && (opts.closed_path || !opts.closed_profile) {
        return Err(invalid("caps require a closed profile on an open path"));
    }
    let profile = Profile::new(points, opts)?;
    let cap_vertices = if opts.cap_ends { points.len() } else { 0 };
    let max_rings = (MAX_VERTICES - 2 * cap_vertices) / profile.cols.len();
    let closed = usize::from(opts.closed_path);
    if path.len() + closed > max_rings {
        return Err(limited());
    }
    let mut path = path.to_vec();
    if opts.height.is_some() {
        for p in &mut path {
            p.y = 0.0;
        }
        if !distinct(path.iter().copied()) {
            return Err(invalid("draped path has repeated XZ coordinates"));
        }
    }
    let step = opts
        .max_segment_length
        .unwrap_or(if opts.smooth_path { 1.0 } else { f32::INFINITY });
    let step = step.min(chunk_length.unwrap_or(f32::INFINITY));
    if opts.smooth_path {
        path = spline(&path, opts.closed_path, step, max_rings)?;
    }
    let frames = path_frames(&path, opts)?;
    let (rings, distance) = sample_rings(&frames, points, opts, step, max_rings)?;
    let (mesh, span_indices) = surface(&profile, &rings, &distance, opts)?;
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

// Subdivide straight spans between the mitered endpoint rings. Starting a
// separate frame at each subdivision would pinch the inside of a corner.
fn sample_rings(
    frames: &[Frame],
    points: &[Vec2],
    opts: &SweepOptions<'_>,
    step: f32,
    max_rings: usize,
) -> Result<(Vec<Vec3>, Vec<f32>), Error> {
    let count = frames.len();
    let spans = count - usize::from(!opts.closed_path);
    let divisions = |a: Frame, b: Frame| (a.center.distance(b.center) / step).ceil().max(1.0) as usize;
    let mut ring_count = 1usize;
    for i in 0..spans {
        ring_count = ring_count.saturating_add(if opts.smooth_path {
            1
        } else {
            divisions(frames[i], frames[(i + 1) % count])
        });
        if ring_count > max_rings {
            return Err(limited());
        }
    }

    let mut rings = Vec::with_capacity(ring_count * points.len());
    let mut distance = Vec::with_capacity(ring_count);
    let mut last_center = drape(frames[0].center, opts)?;
    let first_center = last_center;
    let mut first_ring = Vec::with_capacity(points.len());
    for &p in points {
        first_ring.push(drape(frames[0].point(p), opts)?);
    }
    rings.extend_from_slice(&first_ring);
    distance.push(0.0);
    let mut length = 0.0;
    for i in 0..spans {
        let a = frames[i];
        let b = frames[(i + 1) % count];
        let steps = if opts.smooth_path { 1 } else { divisions(a, b) };
        let direction = (b.center - a.center).normalize_or_zero();
        if points.iter().any(|&p| (b.point(p) - a.point(p)).dot(direction) <= 0.0) {
            return Err(invalid("the profile is too wide for a bend in the path"));
        }
        for j in 1..=steps {
            let t = j as f32 / steps as f32;
            let closes = opts.closed_path && i + 1 == spans && j == steps;
            let center = if closes {
                first_center
            } else {
                drape(
                    if j == steps {
                        b.center
                    } else {
                        a.center.lerp(b.center, t)
                    },
                    opts,
                )?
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
            if closes {
                rings.extend_from_slice(&first_ring);
            } else {
                for &p in points {
                    let end = b.point(p);
                    rings.push(drape(if j == steps { end } else { a.point(p).lerp(end, t) }, opts)?);
                }
            }
        }
    }
    Ok((rings, distance))
}

fn surface(
    profile: &Profile<'_>,
    rings: &[Vec3],
    distance: &[f32],
    opts: &SweepOptions<'_>,
) -> Result<(MeshData, usize), Error> {
    let n = profile.points.len();
    let columns = profile.cols.len();
    let last = distance.len() - 1;
    let cap_vertices = if profile.cap.is_empty() { 0 } else { 2 * n };
    let vertex_count = distance.len() * columns + cap_vertices;
    let span_indices = profile.edges.len() * 6;
    let mut mesh = MeshData {
        positions: Vec::with_capacity(vertex_count),
        uvs: Vec::with_capacity(vertex_count),
        indices: Vec::with_capacity(last * span_indices + profile.cap.len() * 6),
        ..Default::default()
    };
    let mut groups = Vec::with_capacity(vertex_count);
    for (row, &length) in distance.iter().enumerate() {
        let normal_row = if opts.closed_path && row == last { 0 } else { row };
        for col in &profile.cols {
            mesh.positions.push(rings[row * n + col.point]);
            mesh.uvs.push(Vec2::new(col.u, length * opts.uv_scale));
            if opts.second_uv {
                mesh.uvs1.push(Vec2::new(col.u, length / distance[last]));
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
                mesh.positions.push(rings[row * n + i]);
                let uv = (p - min) / (max - min);
                mesh.uvs.push(uv);
                if opts.second_uv {
                    mesh.uvs1.push(uv);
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
    Ok((mesh, span_indices))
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
