//! The shapes of what a level shows, for finding what is under the pointer
//! and drawing around it: the triangles of models, and which pixels of an
//! image can be seen.

use std::collections::HashMap;

use ponko::d3;
use ponko::prelude::*;
use ponko::render::MeshData;
use ponko::terrain::Heightfield;

/// Where a ray meets a shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// Along the ray, in lengths of its direction.
    pub distance: f32,
    /// Of the surface there, in the world, towards where the ray is from.
    pub normal: Vec3,
    /// The model's triangle that is there, by its number in the file.
    pub face: u32,
}

/// A line between two corners, and the one or two triangles at it.
#[derive(Clone, Copy, Debug)]
struct Edge {
    ends: [u32; 2],
    faces: [u32; 2],
}

const NO_FACE: u32 = u32::MAX;

/// The triangles of a model, with corners at the same place joined.
#[derive(Debug)]
pub struct Shape {
    pub min: Vec3,
    pub max: Vec3,
    points: Vec<Vec3>,
    faces: Vec<[u32; 3]>,
    /// The number of each face in the file, where some had no area.
    numbers: Vec<u32>,
    /// Each face's normal and how far its plane is from the middle.
    planes: Vec<(Vec3, f32)>,
    edges: Vec<Edge>,
    /// Of a terrain: its triangles here are coarse, a ray meets these.
    ground: Option<Heightfield>,
}

/// The most squares along a side of a terrain that are drawn around.
const COARSE: usize = 48;

impl Shape {
    /// The shape of a terrain, from its corner.
    pub fn of_ground(ground: Heightfield) -> Option<Self> {
        let n = ground.heights().len().isqrt();
        let cells = (n - 1).min(COARSE);
        let line = |j: usize| (0..=cells).map(move |i| [i * (n - 1) / cells, j * (n - 1) / cells]);
        let points = (0..=cells).flat_map(line).map(|[x, z]| ground.heights()[z * n + x]);
        // It has no room for holes: the ray knows of them.
        let coarse: Vec<f32> = points.map(|h| if h.is_nan() { 0.0 } else { h }).collect();
        let mut shape = Self::new(&MeshData::heightfield(&coarse, ground.size(), 1))?;
        let heights = || ground.heights().iter().copied().filter(|h| !h.is_nan());
        shape.min.y = heights().reduce(f32::min)?;
        shape.max.y = heights().reduce(f32::max)?;
        shape.ground = Some(ground);
        Some(shape)
    }

    /// `None` for a model without triangles.
    pub fn new(data: &MeshData) -> Option<Self> {
        let mut at: HashMap<[u32; 3], u32> = HashMap::with_capacity(data.positions.len());
        let mut points: Vec<Vec3> = Vec::new();
        // -0.0 and 0.0 are the same place.
        let key = |p: Vec3| (p + Vec3::ZERO).to_array().map(f32::to_bits);
        let joined: Vec<u32> = data
            .positions
            .iter()
            .map(|&p| {
                *at.entry(key(p)).or_insert_with(|| {
                    points.push(p);
                    points.len() as u32 - 1
                })
            })
            .collect();
        let mut faces = Vec::with_capacity(data.indices.len() / 3);
        let mut planes = Vec::with_capacity(data.indices.len() / 3);
        let mut numbers = Vec::with_capacity(data.indices.len() / 3);
        for (number, face) in data.indices.as_chunks::<3>().0.iter().enumerate() {
            let [Some(a), Some(b), Some(c)] = face.map(|i| joined.get(i as usize).copied()) else {
                continue;
            };
            let [pa, pb, pc] = [a, b, c].map(|i| points[i as usize]);
            let normal = (pb - pa).cross(pc - pa).normalize_or_zero();
            if normal != Vec3::ZERO {
                faces.push([a, b, c]);
                planes.push((normal, normal.dot(pa)));
                numbers.push(number as u32);
            }
        }
        let mut edges: Vec<Edge> = Vec::with_capacity(faces.len() * 3 / 2);
        let mut open: HashMap<[u32; 2], usize> = HashMap::with_capacity(faces.len() * 3 / 2);
        for (i, face) in faces.iter().enumerate() {
            for k in 0..3 {
                let (a, b) = (face[k], face[(k + 1) % 3]);
                let ends = [a.min(b), a.max(b)];
                if let Some(edge) = open.remove(&ends) {
                    edges[edge].faces[1] = i as u32;
                } else {
                    open.insert(ends, edges.len());
                    edges.push(Edge {
                        ends,
                        faces: [i as u32, NO_FACE],
                    });
                }
            }
        }
        let used = |f: fn(Vec3, Vec3) -> Vec3| faces.iter().flatten().map(|&i| points[i as usize]).reduce(f);
        Some(Self {
            min: used(Vec3::min)?,
            max: used(Vec3::max)?,
            points,
            faces,
            numbers,
            planes,
            edges,
            ground: None,
        })
    }

    /// Whether it is a terrain: a surface without an inside.
    pub const fn is_ground(&self) -> bool {
        self.ground.is_some()
    }

    pub fn middle(&self) -> Vec3 {
        (self.min + self.max) / 2.0
    }

    /// How many lines it is made of: what drawing around it costs.
    pub fn edge_count(&self) -> usize {
        self.edges.len()
    }

    /// The first place where the ray meets the shape put at `at`.
    pub fn hit(&self, at: &d3::Transform, from: Vec3, dir: Vec3) -> Option<Hit> {
        let matrix = at.matrix();
        let to_local = matrix.inverse();
        let (from, along) = (to_local.transform_point3(from), to_local.transform_vector3(dir));
        let part = in_box(from, along, self.min, self.max)?;
        if let Some(ground) = &self.ground {
            // A terrain is neither turned nor scaled.
            let (distance, normal) = meets_ground(ground, from, along, part)?;
            let normal = if normal.dot(dir) > 0.0 { -normal } else { normal };
            let face = NO_FACE;
            return Some(Hit { distance, normal, face });
        }
        let mut best: Option<(f32, usize)> = None;
        for (i, face) in self.faces.iter().enumerate() {
            let [a, b, c] = face.map(|i| self.points[i as usize]);
            if let Some(t) = ray_triangle(from, along, a, b, c)
                && best.is_none_or(|(best, _)| t < best)
            {
                best = Some((t, i));
            }
        }
        let (distance, face) = best?;
        // Normals turn with the inverse transpose, as sides do when scaled.
        let normal = to_local.transpose().transform_vector3(self.planes[face].0);
        let normal = normal.normalize_or(-dir);
        let normal = if normal.dot(dir) > 0.0 { -normal } else { normal };
        let face = self.numbers[face];
        Some(Hit { distance, normal, face })
    }

    /// The corners of the shape put at `at`.
    pub fn corners(&self, at: &d3::Transform) -> impl Iterator<Item = Vec3> + '_ {
        let matrix = at.matrix();
        self.points.iter().map(move |p| matrix.transform_point3(*p))
    }

    pub fn corner_count(&self) -> usize {
        self.points.len()
    }

    /// The corners of its box put at `at`: the lower four, then the upper
    /// four above them.
    pub fn box_corners(&self, at: &d3::Transform) -> [Vec3; 8] {
        let (a, b) = (self.min, self.max);
        [
            vec3(a.x, a.y, a.z),
            vec3(b.x, a.y, a.z),
            vec3(b.x, a.y, b.z),
            vec3(a.x, a.y, b.z),
            vec3(a.x, b.y, a.z),
            vec3(b.x, b.y, a.z),
            vec3(b.x, b.y, b.z),
            vec3(a.x, b.y, b.z),
        ]
        .map(|p| at.matrix().transform_point3(p))
    }

    /// Every line of the shape put at `at`.
    pub fn lines(&self, at: &d3::Transform, mut line: impl FnMut(Vec3, Vec3)) {
        let points: Vec<Vec3> = self.corners(at).collect();
        for edge in &self.edges {
            let [a, b] = edge.ends.map(|i| points[i as usize]);
            line(a, b);
        }
    }

    /// The lines of the shape put at `at` that one can see on it: where it
    /// ends, and where two sides meet at an angle.
    pub fn creases(&self, at: &d3::Transform, mut line: impl FnMut(Vec3, Vec3)) {
        let matrix = at.matrix();
        for edge in &self.edges {
            let [a, b] = edge.faces;
            let bends = || self.planes[a as usize].0.dot(self.planes[b as usize].0) < 0.97;
            if b == NO_FACE || bends() {
                let [a, b] = edge.ends.map(|i| matrix.transform_point3(self.points[i as usize]));
                line(a, b);
            }
        }
    }

    /// The lines around the shape put at `at` as seen from `eye`: those
    /// between a side that faces the eye and one that doesn't.
    pub fn outline(&self, at: &d3::Transform, eye: Vec3, mut line: impl FnMut(Vec3, Vec3)) {
        let matrix = at.matrix();
        let eye = matrix.inverse().transform_point3(eye);
        let facing: Vec<bool> = self.planes.iter().map(|(n, d)| n.dot(eye) > *d).collect();
        for edge in &self.edges {
            let [a, b] = edge.faces;
            if b == NO_FACE || facing[a as usize] != facing[b as usize] {
                let [a, b] = edge.ends.map(|i| matrix.transform_point3(self.points[i as usize]));
                line(a, b);
            }
        }
    }
}

/// The part of the ray in the box between two corners.
fn in_box(from: Vec3, dir: Vec3, min: Vec3, max: Vec3) -> Option<[f32; 2]> {
    let (mut near, mut far) = (0.0f32, f32::INFINITY);
    for i in 0..3 {
        if dir[i].abs() < 1e-20 {
            if from[i] < min[i] || from[i] > max[i] {
                return None;
            }
            continue;
        }
        let (a, b) = ((min[i] - from[i]) / dir[i], (max[i] - from[i]) / dir[i]);
        // A little room: flat shapes have boxes without a thickness.
        let room = 1e-4 * (1.0 + a.abs().min(b.abs()));
        near = near.max(a.min(b) - room);
        far = far.min(a.max(b) + room);
    }
    (near <= far).then_some([near, far])
}

/// Where the part from `near` to `far` of a ray goes through the ground, and
/// the way that faces.
fn meets_ground(ground: &Heightfield, from: Vec3, dir: Vec3, [near, far]: [f32; 2]) -> Option<(f32, Vec3)> {
    let at = |t: f32| from + dir * t;
    let above = |t: f32| {
        let at = at(t);
        let size = ground.size();
        // A hair's breadth beside it is still on it.
        let on = |v: f32| {
            if (v - v.clamp(0.0, size)).abs() < size * 1e-3 {
                v.clamp(0.0, size)
            } else {
                v
            }
        };
        ground.height_at(on(at.x), on(at.z)).map(|h| at.y - h)
    };
    let found = |t: f32| {
        let at = at(t).clamp(Vec3::ZERO, Vec3::splat(ground.size()));
        Some((t, ground.normal_at(at.x, at.z).unwrap_or(Vec3::Y)))
    };
    // Every half square it passes over.
    let square = ground.size() / (ground.heights().len().isqrt() - 1) as f32;
    let over = vec2(dir.x, dir.z).length() * (far - near);
    let steps = (over / (square * 0.5)).ceil().clamp(1.0, 20_000.0) as usize;
    let mut last: Option<(f32, f32)> = None;
    for i in 0..=steps {
        let t = near + (far - near) * i as f32 / steps as f32;
        let now = above(t).map(|high| (t, high));
        if let (Some((mut a, high)), Some((mut b, low))) = (last, now)
            && (high > 0.0) != (low > 0.0)
        {
            for _ in 0..24 {
                let middle = (a + b) / 2.0;
                if above(middle).is_some_and(|h| (h > 0.0) == (high > 0.0)) {
                    a = middle;
                } else {
                    b = middle;
                }
            }
            return found((a + b) / 2.0);
        }
        last = now;
    }
    None
}

fn ray_triangle(from: Vec3, dir: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
    let (ab, ac) = (b - a, c - a);
    let p = dir.cross(ac);
    let det = ab.dot(p);
    if det.abs() < 1e-12 {
        return None;
    }
    let s = (from - a) / det;
    let u = s.dot(p);
    let q = s.cross(ab);
    let v = dir.dot(q);
    let t = ac.dot(q);
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 0.0).then_some(t)
}

/// How opaque a pixel must be to be seen, of 255.
const SEEN: u8 = 24;
/// The most squares an outline is traced on, along the longer side.
const FINE: usize = 160;

/// Which pixels of an image can be seen.
#[derive(Debug)]
pub struct Picture {
    size: [usize; 2],
    seen: Vec<bool>,
}

/// Lines around something, each closed.
pub type Loops = Vec<Vec<Vec2>>;

impl Picture {
    pub fn new(image: &image::RgbaImage) -> Self {
        Self {
            size: [image.width() as usize, image.height() as usize],
            seen: image.pixels().map(|p| p.0[3] >= SEEN).collect(),
        }
    }

    /// Whether the pixel at `at`, from the top left corner, can be seen.
    pub fn is_seen(&self, at: Vec2) -> bool {
        let [w, h] = self.size;
        let inside = at.x >= 0.0 && at.y >= 0.0 && at.x < w as f32 && at.y < h as f32;
        inside && self.seen[at.y as usize * w + at.x as usize]
    }

    /// Lines around what can be seen between the corners `min` and `max`,
    /// in pixels from `min`. Empty if nothing can.
    pub fn outline(&self, min: Vec2, max: Vec2) -> Loops {
        let size = (max - min).max(Vec2::ONE);
        let cell = (size.max_element() / FINE as f32).max(1.0);
        let (w, h) = ((size.x / cell).ceil() as i32, (size.y / cell).ceil() as i32);
        let full = |x: i32, y: i32| {
            if x < 0 || y < 0 || x >= w || y >= h {
                return false;
            }
            let from = min + vec2(x as f32, y as f32) * cell;
            let steps = cell.ceil() as i32;
            let step = cell / steps as f32;
            (0..steps * steps).any(|i| {
                let at = vec2((i % steps) as f32 + 0.5, (i / steps) as f32 + 0.5) * step;
                self.is_seen(from + at)
            })
        };
        let grid: Vec<bool> = (0..w * h).map(|i| full(i % w, i / w)).collect();
        let full = |x: i32, y: i32| x >= 0 && y >= 0 && x < w && y < h && grid[(y * w + x) as usize];
        // The sides between a full square and an empty one, going around
        // the full ones clockwise.
        let mut next: HashMap<(i32, i32), Vec<(i32, i32)>> = HashMap::new();
        let mut side = |a: (i32, i32), b: (i32, i32)| next.entry(a).or_default().push(b);
        for y in 0..h {
            for x in 0..w {
                if !full(x, y) {
                    continue;
                }
                if !full(x, y - 1) {
                    side((x, y), (x + 1, y));
                }
                if !full(x + 1, y) {
                    side((x + 1, y), (x + 1, y + 1));
                }
                if !full(x, y + 1) {
                    side((x + 1, y + 1), (x, y + 1));
                }
                if !full(x - 1, y) {
                    side((x, y + 1), (x, y));
                }
            }
        }
        let mut starts: Vec<(i32, i32)> = next.keys().copied().collect();
        starts.sort_unstable();
        let mut loops: Loops = Vec::new();
        for start in starts {
            while let Some(first) = next.get_mut(&start).and_then(Vec::pop) {
                let mut points = vec![start];
                let mut at = first;
                while at != start {
                    points.push(at);
                    match next.get_mut(&at).and_then(Vec::pop) {
                        Some(to) => at = to,
                        None => break,
                    }
                }
                let points: Vec<Vec2> = points
                    .into_iter()
                    .map(|(x, y)| (vec2(x as f32, y as f32) * cell).min(size))
                    .collect();
                loops.push(simpler(&points, cell * 0.8));
            }
        }
        // Specks say nothing beside a large outline.
        let length = |l: &Vec<Vec2>| {
            l.iter()
                .zip(l.iter().cycle().skip(1))
                .map(|(a, b)| a.distance(*b))
                .sum::<f32>()
        };
        loops.sort_by(|a, b| length(b).total_cmp(&length(a)));
        let longest = loops.first().map_or(0.0, length);
        loops.retain(|l| l.len() >= 3 && length(l) >= longest * 0.04);
        loops.truncate(24);
        loops
    }
}

/// A closed line without the points that are nearer than `room` to the
/// straight line between their neighbours.
fn simpler(points: &[Vec2], room: f32) -> Vec<Vec2> {
    if points.len() < 4 {
        return points.to_vec();
    }
    // Cut in two at the point furthest from the first.
    let far = (1..points.len())
        .max_by(|&a, &b| points[0].distance(points[a]).total_cmp(&points[0].distance(points[b])))
        .unwrap_or(1);
    let mut closed = points.to_vec();
    closed.push(points[0]);
    let mut keep = vec![false; closed.len()];
    keep[0] = true;
    keep[far] = true;
    let mut parts = vec![(0, far), (far, closed.len() - 1)];
    while let Some((a, b)) = parts.pop() {
        let line = (closed[b] - closed[a]).normalize_or_zero();
        let off = |i: usize| line.perp_dot(closed[i] - closed[a]).abs();
        if let Some(most) = (a + 1..b).max_by(|&i, &j| off(i).total_cmp(&off(j)))
            && off(most) > room
        {
            keep[most] = true;
            parts.extend([(a, most), (most, b)]);
        }
    }
    let kept = closed.iter().zip(&keep).take(points.len());
    kept.filter(|(_, keep)| **keep).map(|(p, _)| *p).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ray_meets_a_terrain_at_its_full_detail() {
        // 101 heights a side, far finer than what is drawn around: one peak.
        let mut heights = vec![1.0; 101 * 101];
        heights[50 * 101 + 51] = 9.0;
        let shape = Shape::of_ground(Heightfield::new(&heights, 100.0)).unwrap();
        assert_eq!((shape.min.y, shape.max.y), (1.0, 9.0));
        let at = d3::Transform::at(vec3(-50.0, 2.0, -50.0));
        let hit = |from: Vec3, dir: Vec3| shape.hit(&at, from, dir).map(|hit| from + dir * hit.distance);
        let near = |a: Option<Vec3>, b: Vec3| assert!(a.unwrap().distance(b) < 0.02, "{a:?} is not {b}");
        near(hit(vec3(1.0, 50.0, 0.0), Vec3::NEG_Y), vec3(1.0, 11.0, 0.0));
        near(hit(vec3(20.0, 50.0, 0.0), Vec3::NEG_Y), vec3(20.0, 3.0, 0.0));
        // From the side, halfway up the peak.
        near(hit(vec3(-40.0, 7.0, 0.0), Vec3::X), vec3(0.5, 7.0, 0.0));
        assert_eq!(hit(vec3(60.0, 50.0, 0.0), Vec3::NEG_Y), None, "beside it");
        assert_eq!(hit(vec3(-40.0, 12.0, 0.0), Vec3::X), None, "over it");
    }

    #[test]
    fn a_ray_meets_the_near_side_of_a_scaled_and_turned_cube() {
        let cube = Shape::new(&MeshData::cube(1.0)).unwrap();
        assert_eq!((cube.points.len(), cube.faces.len(), cube.edges.len()), (8, 12, 18));
        let at = d3::Transform {
            position: vec3(5.0, 0.0, 0.0),
            rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
            scale: vec3(1.0, 1.0, 4.0),
        };
        // Turned, its long side goes along x: from 3 to 7.
        let hit = cube.hit(&at, Vec3::ZERO, Vec3::X).unwrap();
        assert!((hit.distance - 3.0).abs() < 1e-4, "{hit:?}");
        assert!((hit.normal - Vec3::NEG_X).length() < 1e-4, "{hit:?}");
        assert!(cube.hit(&at, vec3(0.0, 0.6, 0.0), Vec3::X).is_none(), "past its top");
    }

    #[test]
    fn a_cube_seen_from_the_front_has_the_outline_of_its_front() {
        let cube = Shape::new(&MeshData::cube(1.0)).unwrap();
        let count = |eye: Vec3| {
            let mut lines = 0;
            cube.outline(&d3::Transform::default(), eye, |_, _| lines += 1);
            lines
        };
        assert_eq!(count(vec3(0.0, 0.0, 9.0)), 4, "a square");
        assert_eq!(count(vec3(9.0, 9.0, 9.0)), 6, "a hexagon");
    }

    #[test]
    fn a_plane_is_hit_though_it_is_flat() {
        let plane = Shape::new(&MeshData::plane(2.0)).unwrap();
        let from = vec3(0.3, 4.0, 0.2);
        let hit = plane.hit(&d3::Transform::default(), from, Vec3::NEG_Y).unwrap();
        assert!((hit.distance - 4.0).abs() < 1e-4);
        assert!((hit.normal - Vec3::Y).length() < 1e-4);
    }

    fn ring() -> Picture {
        let clear = image::Rgba([255, 255, 255, 0]);
        let full = image::Rgba([255, 255, 255, 255]);
        Picture::new(&image::RgbaImage::from_fn(20, 20, |x, y| {
            let edge = |v: u32| (4..16).contains(&v);
            let hole = |v: u32| (8..12).contains(&v);
            let inside = edge(x) && edge(y) && !(hole(x) && hole(y));
            if inside { full } else { clear }
        }))
    }

    #[test]
    fn only_pixels_that_can_be_seen_are_hit() {
        let ring = ring();
        assert!(ring.is_seen(vec2(5.5, 5.5)));
        assert!(!ring.is_seen(vec2(10.0, 10.0)), "through the hole");
        assert!(!ring.is_seen(vec2(-1.0, 5.0)));
    }

    #[test]
    fn the_outline_goes_around_the_shape_and_its_hole() {
        let loops = ring().outline(Vec2::ZERO, vec2(20.0, 20.0));
        assert_eq!(loops.len(), 2);
        assert_eq!(loops[0].len(), 4, "a square has four corners: {:?}", loops[0]);
        assert!(loops[0].contains(&vec2(4.0, 4.0)) && loops[0].contains(&vec2(16.0, 16.0)));
        // The right half alone, counted from its own corner.
        let half = ring().outline(vec2(10.0, 0.0), vec2(20.0, 20.0));
        assert!(half[0].contains(&vec2(6.0, 4.0)), "{half:?}");
    }
}
