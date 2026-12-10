//! What a [`LargeTerrain`] answers on the CPU: the ground under a point,
//! along a segment and along a ray, from the finest loaded tile at each
//! place, worked out in double precision in each tile's own coordinates.

use glam::{DVec3, Vec2, Vec3};

use super::{Key, LargeTerrain, State, corner_f64};

/// Where a ray meets a [`LargeTerrain`], from
/// [`LargeTerrain::cast_ray`].
///
/// The terrain makes it; it can gain fields in a minor release (it is
/// `#[non_exhaustive]`).
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct TerrainHit {
    /// Where the ray meets the ground, where it's drawn (like the ray's
    /// origin): the place for a marker or a model.
    pub point: Vec3,
    /// The same place in the world, in double precision: before the
    /// engine's [world origin](crate::origin) and the terrain's own
    /// [`offset`](LargeTerrain::offset). For keeping where something was
    /// built in a world too large for `f32`.
    pub world: DVec3,
    /// Which way the ground faces there (unit length, up the slope's
    /// side): the flat triangle's, as [`LargeTerrain::normal_at`] gives it.
    pub normal: Vec3,
    /// How far along the ray it is, from the ray's origin.
    pub distance: f32,
    /// The quadtree level of the tile that answered: the finest level
    /// (`levels - 1`) where the finest tiles are loaded, a coarser one
    /// where they aren't yet.
    pub level: u32,
}

/// The ground at a point of a [`LargeTerrain`], from
/// [`LargeTerrain::ground_at`] and [`LargeTerrain::profile`].
///
/// The terrain makes it; it can gain fields in a minor release (it is
/// `#[non_exhaustive]`).
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct TerrainSample {
    /// The point on the ground, where it's drawn: `point.y` is the height.
    pub point: Vec3,
    /// The same point in the world, in double precision (see
    /// [`TerrainHit::world`]).
    pub world: DVec3,
    /// Which way the ground faces there (unit length): the flat
    /// triangle's. Along a [`profile`](LargeTerrain::profile), the triangle
    /// the segment goes on into from this point (for the last point, the
    /// one it came from).
    pub normal: Vec3,
    /// The quadtree level of the tile that answered.
    pub level: u32,
}

/// Barycentric slack, so a ray along a shared edge hits one triangle or
/// the other.
const EDGE: f64 = 1e-9;

/// A loaded tile's heights, in its own coordinates (X and Z from its
/// corner), in double precision.
#[derive(Clone, Copy)]
pub(super) struct Grid<'a> {
    pub(super) heights: &'a [f32],
    /// Heights along a side.
    n: usize,
    /// How far apart they are.
    cell: f64,
    /// The tile's corner in the world (x, z).
    pub(super) corner: [f64; 2],
    level: u32,
}

impl Grid<'_> {
    /// Cell `(i, j)`'s triangle `upper` (the half beyond its b-c diagonal,
    /// as the mesh splits it), corners from the tile's corner, ordered so
    /// that `(q - p) × (r - p)` faces up; `None` for a hole.
    fn triangle(&self, i: usize, j: usize, upper: bool) -> Option<[DVec3; 3]> {
        let corner = |i: usize, j: usize| {
            let h = f64::from(self.heights[j * self.n + i]);
            DVec3::new(i as f64 * self.cell, h, j as f64 * self.cell)
        };
        let [a, b, c, d] = [corner(i, j), corner(i + 1, j), corner(i, j + 1), corner(i + 1, j + 1)];
        // A cell with a hole in any corner isn't drawn.
        if [a, b, c, d].iter().any(|p| p.y.is_nan()) {
            return None;
        }
        Some(if upper { [b, c, d] } else { [a, c, b] })
    }

    /// The cell and the triangle under local `(x, z)` (clamped onto the tile).
    pub(super) fn locate(&self, x: f64, z: f64) -> (usize, usize, bool) {
        let cells = self.n - 1;
        let (gx, gz) = (x / self.cell, z / self.cell);
        let i = (gx.max(0.0) as usize).min(cells - 1);
        let j = (gz.max(0.0) as usize).min(cells - 1);
        (i, j, (gx - i as f64) + (gz - j as f64) > 1.0)
    }

    /// The ground at local `(x, z)` on triangle `(i, j, upper)`: height and normal.
    pub(super) fn ground(&self, x: f64, z: f64, (i, j, upper): (usize, usize, bool)) -> Option<(f64, Vec3)> {
        let [p, q, r] = self.triangle(i, j, upper)?;
        let normal = (q - p).cross(r - p);
        let y = p.y - (normal.x * (x - p.x) + normal.z * (z - p.z)) / normal.y;
        Some((y, normal.normalize().as_vec3()))
    }

    /// Where a ray from `o` (local) along `d` first meets the front of the
    /// ground in cells `i0..i1` × `j0..j1` between `ta` and `tb`, at most
    /// `limit` along it: the distance and the normal.
    #[allow(clippy::too_many_arguments)]
    fn cast(&self, o: DVec3, d: DVec3, cells: [usize; 4], ta: f64, tb: f64, limit: f64) -> Option<(f64, Vec3)> {
        let mut found = None;
        self.walk(o, d, cells, ta, tb, |i, j, _, _| {
            for upper in [false, true] {
                let Some(tri) = self.triangle(i, j, upper) else {
                    continue;
                };
                if let Some(t) = front_hit(o, d, tri)
                    && (0.0..=limit).contains(&t)
                    && found.is_none_or(|(best, _)| t < best)
                {
                    let [p, q, r] = tri;
                    found = Some((t, (q - p).cross(r - p).normalize().as_vec3()));
                }
            }
            found.is_some()
        });
        found
    }

    /// Visits the cells of `i0..i1` × `j0..j1` a ray from `o` (local) along
    /// `d` crosses (seen from above) between `ta` and `tb`, in order: each
    /// with the distances it enters and leaves at. Stops when `visit` says so.
    fn walk(
        &self,
        o: DVec3,
        d: DVec3,
        [i0, i1, j0, j1]: [usize; 4],
        ta: f64,
        tb: f64,
        mut visit: impl FnMut(usize, usize, f64, f64) -> bool,
    ) {
        if i0 >= i1 || j0 >= j1 || ta > tb {
            return;
        }
        let s = self.cell;
        // A point a little inside the span, so a ray entering on a cell's
        // edge starts in the cell it goes into.
        let start = o + d * (ta + (tb - ta) * 1e-9);
        let clamp = |g: f64, lo: usize, hi: usize| (g.floor().max(lo as f64) as usize).min(hi - 1);
        let (mut i, mut j) = (clamp(start.x / s, i0, i1), clamp(start.z / s, j0, j1));
        // Distance to the next cell edge along each axis, and between edges.
        let axis = |o: f64, d: f64, at: usize| -> (i64, f64, f64) {
            if d > 0.0 {
                (1, ((at + 1) as f64 * s - o) / d, s / d)
            } else if d < 0.0 {
                (-1, (at as f64 * s - o) / d, -s / d)
            } else {
                (0, f64::INFINITY, f64::INFINITY)
            }
        };
        let (step_i, mut next_x, delta_x) = axis(o.x, d.x, i);
        let (step_j, mut next_z, delta_z) = axis(o.z, d.z, j);
        let mut enter = ta;
        loop {
            let along_x = next_x < next_z;
            let next = if along_x {
                i.checked_add_signed(step_i as isize).filter(|n| (i0..i1).contains(n))
            } else {
                j.checked_add_signed(step_j as isize).filter(|n| (j0..j1).contains(n))
            };
            // The last cell in range runs to the end of the span.
            let leave = match next {
                Some(_) => next_x.min(next_z).min(tb),
                None => tb,
            };
            if visit(i, j, enter, leave.max(enter)) || leave >= tb {
                return;
            }
            let Some(next) = next else { return };
            enter = leave;
            if along_x {
                next_x += delta_x;
                i = next;
            } else {
                next_z += delta_z;
                j = next;
            }
        }
    }
}

/// Where a ray from `o` along `d` meets the front (the side its normal
/// faces) of triangle `p, q, r`, by Möller and Trumbore.
fn front_hit(o: DVec3, d: DVec3, [p, q, r]: [DVec3; 3]) -> Option<f64> {
    let (e1, e2) = (q - p, r - p);
    let h = d.cross(e2);
    // Minus `d` along the face's normal: positive when it faces the ray.
    let a = e1.dot(h);
    if a <= 1e-300 {
        return None;
    }
    let s = o - p;
    let u = s.dot(h) / a;
    if !(-EDGE..=1.0 + EDGE).contains(&u) {
        return None;
    }
    let qv = s.cross(e1);
    let v = d.dot(qv) / a;
    if v < -EDGE || u + v > 1.0 + EDGE {
        return None;
    }
    Some(e2.dot(qv) / a)
}

/// Where a ray from `o` along `d` is inside the box `min`..`max`, clipped
/// to `ta..tb`.
fn slab(o: DVec3, d: DVec3, min: DVec3, max: DVec3, ta: f64, tb: f64) -> Option<(f64, f64)> {
    let (mut lo, mut hi) = (ta, tb);
    for k in 0..3 {
        if d[k] == 0.0 {
            if o[k] < min[k] || o[k] > max[k] {
                return None;
            }
            continue;
        }
        let (a, b) = ((min[k] - o[k]) / d[k], (max[k] - o[k]) / d[k]);
        lo = lo.max(a.min(b));
        hi = hi.min(a.max(b));
        if lo > hi {
            return None;
        }
    }
    Some((lo, hi))
}

/// A piece of a ray or segment over one loaded tile's own heights: the
/// tile, its cells the piece may cross and the distances along the ray.
struct Piece<'a> {
    grid: Grid<'a>,
    cells: [usize; 4],
    ta: f64,
    tb: f64,
}

impl LargeTerrain {
    /// Where the ray from `origin` along `direction` (where it's drawn, like
    /// the camera's position; any length) first meets the ground as the
    /// terrain has it now, at most `max_distance` along it
    /// (`f32::INFINITY` for no limit); `None` if it meets none.
    ///
    /// At each place the finest tile loaded there answers, as for
    /// [`height_at`](Self::height_at): the finest level where it's loaded,
    /// and a coarser one where it isn't yet (a fast camera, or ground just
    /// come into view). [`TerrainHit::level`] says which. The ground meets
    /// the ray where the drawn triangles do, worked out in double precision
    /// in each tile's own coordinates, so a marker at
    /// [`TerrainHit::point`] sits on the drawn ground however far away it
    /// is. Only the ground's top side is hit (a ray from below passes
    /// through, as the drawn ground culls its back faces), and holes and
    /// skirts aren't.
    ///
    /// Cheap enough for every frame: it walks the quadtree along the ray,
    /// skipping every tile whose heights (and its loaded children's) the
    /// ray passes above or below, and tests only the cells it crosses.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, terrain: &ponko::terrain::LargeTerrain, marker: Entity) {
    /// let (from, dir) = ctx.scene3d.camera.screen_ray(ctx.input.mouse_pos());
    /// if let Some(hit) = terrain.cast_ray(from, dir, f32::INFINITY)
    ///     && let Some(t) = ctx.world.get_mut::<ponko::d3::Transform>(marker)
    /// {
    ///     t.position = hit.point;
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn cast_ray(&self, origin: Vec3, direction: Vec3, max_distance: f32) -> Option<TerrainHit> {
        let d = direction.as_dvec3().normalize_or_zero();
        if d == DVec3::ZERO || !origin.is_finite() || max_distance.is_nan() {
            return None;
        }
        let total = self.total_origin();
        let o = origin.as_dvec3() + total;
        let limit = f64::from(max_distance.max(0.0));
        let mut found: Option<(f64, Vec3, u32)> = None;
        self.pieces(o, d, 0.0, limit, true, &mut |piece: &Piece<'_>| {
            let [x, z] = piece.grid.corner;
            let local = o - DVec3::new(x, 0.0, z);
            if let Some((t, normal)) = piece.grid.cast(local, d, piece.cells, piece.ta, piece.tb, limit) {
                found = Some((t, normal, piece.grid.level));
                return true;
            }
            false
        });
        let (t, normal, level) = found?;
        let world = o + d * t;
        Some(TerrainHit {
            point: (world - total).as_vec3(),
            world,
            normal,
            distance: t as f32,
            level,
        })
    }

    /// The ground at `(x, z)` (where it's drawn), from the finest loaded
    /// tile: the point on it, which way it faces, and the level that
    /// answered (see [`cast_ray`](Self::cast_ray)); `None` outside the
    /// terrain, over a hole, or before anything there has loaded.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(terrain: &ponko::terrain::LargeTerrain) {
    /// if let Some(ground) = terrain.ground_at(120.0, -40.0) {
    ///     let exact = ground.level == terrain.desc().levels - 1;
    ///     println!("{} m up, facing {}, exact: {exact}", ground.point.y, ground.normal);
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn ground_at(&self, x: f32, z: f32) -> Option<TerrainSample> {
        let total = self.total_origin();
        let (wx, wz) = (f64::from(x) + total.x, f64::from(z) + total.z);
        let grid = self.finest_grid_at(wx, wz)?;
        let [cx, cz] = grid.corner;
        let (lx, lz) = (wx - cx, wz - cz);
        let (y, normal) = grid.ground(lx, lz, grid.locate(lx, lz))?;
        let world = DVec3::new(wx, y, wz);
        Some(TerrainSample {
            point: (world - total).as_vec3(),
            world,
            normal,
            level: grid.level,
        })
    }

    /// The ground along the segment from `from` to `to` (x, z, where
    /// they're drawn), into `out` (cleared first): a point at both ends and
    /// wherever the segment crosses an edge of the triangles that answer
    /// (the finest loaded at each place, as for [`cast_ray`](Self::cast_ray)),
    /// in order from `from`. The ground between two neighbouring points is
    /// the straight line between them, so the points are its exact profile:
    /// what a road, a rail or a fence laid along the segment follows.
    /// Where tiles of two levels meet, two points share a place, one on
    /// each tile's height.
    ///
    /// Returns whether there's ground along the whole segment: `false` if
    /// part of it is outside the terrain, over a hole or not loaded at all
    /// (no point is given there). [`TerrainSample::level`] says where
    /// coarser data answered; [`request_region`](Self::request_region) and
    /// [`is_region_ready`](Self::is_region_ready) wait for the finest.
    ///
    /// Keep `out` between calls: it allocates only when it must grow.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(terrain: &ponko::terrain::LargeTerrain) {
    /// let mut profile = Vec::new();
    /// if terrain.profile(vec2(0.0, 0.0), vec2(300.0, 40.0), &mut profile) {
    ///     let climb = profile.windows(2).map(|w| (w[1].point.y - w[0].point.y).max(0.0)).sum::<f32>();
    ///     println!("{} points, {climb} m of climbing", profile.len());
    /// }
    /// # }
    /// ```
    pub fn profile(&self, from: Vec2, to: Vec2, out: &mut Vec<TerrainSample>) -> bool {
        out.clear();
        let total = self.total_origin();
        let o = DVec3::new(f64::from(from.x) + total.x, 0.0, f64::from(from.y) + total.z);
        let span = DVec3::new(f64::from(to.x - from.x), 0.0, f64::from(to.y - from.y));
        let length = span.length();
        if !length.is_finite() || !o.is_finite() {
            return false;
        }
        if length == 0.0 {
            out.extend(self.ground_at(from.x, from.y));
            return !out.is_empty();
        }
        let d = span / length;
        // How much of the segment had ground.
        let mut covered = 0.0;
        self.pieces(o, d, 0.0, length, false, &mut |piece: &Piece<'_>| {
            let grid = piece.grid;
            let [cx, cz] = grid.corner;
            let local = o - DVec3::new(cx, 0.0, cz);
            let sample = |t: f64, at: (usize, usize, bool)| {
                let p = local + d * t;
                grid.ground(p.x, p.z, at).map(|(y, normal)| {
                    let world = DVec3::new(p.x + cx, y, p.z + cz);
                    TerrainSample {
                        point: (world - total).as_vec3(),
                        world,
                        normal,
                        level: grid.level,
                    }
                })
            };
            grid.walk(local, d, piece.cells, piece.ta, piece.tb, |i, j, enter, leave| {
                if grid.triangle(i, j, false).is_none() {
                    return false;
                }
                covered += leave - enter;
                // Where the segment crosses the cell's diagonal (gx + gz = i + j + 1).
                let s = grid.cell;
                let slope = (d.x + d.z) / s;
                let cross = if slope == 0.0 {
                    f64::NAN
                } else {
                    ((i + j + 1) as f64 - (local.x + local.z) / s) / slope
                };
                let mid = |a: f64, b: f64| {
                    let p = local + d * ((a + b) * 0.5);
                    (i, j, (p.x / s - i as f64) + (p.z / s - j as f64) > 1.0)
                };
                let inside = cross > enter && cross < leave;
                let first_end = if inside { cross } else { leave };
                push(out, sample(enter, mid(enter, first_end)));
                if inside {
                    push(out, sample(cross, mid(cross, leave)));
                }
                // The last point of the piece, on this tile's height.
                if leave >= piece.tb {
                    let last = if inside { cross } else { enter };
                    push(out, sample(leave, mid(last, leave)));
                }
                false
            });
            false
        });
        covered >= length * (1.0 - 1e-9)
    }

    /// The finest loaded tile under world `(x, z)` and its heights.
    fn finest_grid_at(&self, wx: f64, wz: f64) -> Option<Grid<'_>> {
        let (u, v) = (
            (wx - f64::from(self.desc.corner.x)) / f64::from(self.desc.size),
            (wz - f64::from(self.desc.corner.y)) / f64::from(self.desc.size),
        );
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
            return None;
        }
        let mut found = None;
        for level in 0..self.desc.levels {
            let side = f64::from(1u32 << level);
            let at = |t: f64| ((t * side) as u32).min((side as u32).saturating_sub(1));
            let key = Key {
                level,
                x: at(u),
                z: at(v),
            };
            match self.nodes.get(&key).map(|n| &n.state) {
                Some(State::Loaded(_)) => found = Some(key),
                _ => break,
            }
        }
        self.grid(found?)
    }

    /// A loaded tile's heights.
    pub(super) fn grid(&self, key: Key) -> Option<Grid<'_>> {
        let Some(State::Loaded(tile)) = self.nodes.get(&key).map(|n| &n.state) else {
            return None;
        };
        let n = self.desc.resolution as usize;
        let size = f64::from(self.desc.size) / f64::from(1u32 << key.level);
        Some(Grid {
            heights: tile.data.ground.heights(),
            n,
            cell: size / (n - 1) as f64,
            corner: corner_f64(&self.desc, key),
            level: key.level,
        })
    }

    /// Hands `piece` the pieces of the ray from `o` along `d` (in the
    /// world), from `ta` to `tb`, over the finest loaded tile at each
    /// place, in order along the ray, until it says to stop. With
    /// `heights`, skips tiles the ray passes above or below.
    fn pieces(&self, o: DVec3, d: DVec3, ta: f64, tb: f64, heights: bool, piece: &mut dyn FnMut(&Piece<'_>) -> bool) {
        if self.grid(Key::ROOT).is_some() {
            self.descend(Key::ROOT, o, d, ta, tb, heights, piece);
        }
    }

    /// [`pieces`](Self::pieces) within loaded tile `key`; true when stopped.
    #[allow(clippy::too_many_arguments)]
    fn descend(
        &self,
        key: Key,
        o: DVec3,
        d: DVec3,
        ta: f64,
        tb: f64,
        heights: bool,
        piece: &mut dyn FnMut(&Piece<'_>) -> bool,
    ) -> bool {
        let Some(State::Loaded(tile)) = self.nodes.get(&key).map(|n| &n.state) else {
            return false;
        };
        let size = f64::from(self.desc.size) / f64::from(1u32 << key.level);
        let [x, z] = corner_f64(&self.desc, key);
        let (lo_y, hi_y) = if heights {
            (f64::from(tile.tree_min), f64::from(tile.tree_max))
        } else {
            (f64::NEG_INFINITY, f64::INFINITY)
        };
        let Some((ta, tb)) = slab(
            o,
            d,
            DVec3::new(x, lo_y, z),
            DVec3::new(x + size, hi_y, z + size),
            ta,
            tb,
        ) else {
            return false;
        };
        let Some(grid) = self.grid(key) else { return false };
        let cells = self.desc.resolution as usize - 1;
        if key.level + 1 >= self.desc.levels {
            return piece(&Piece {
                grid,
                cells: [0, cells, 0, cells],
                ta,
                tb,
            });
        }
        // The four quarters in the order the ray crosses them.
        let half = size * 0.5;
        let mut quarters = [(f64::INFINITY, 0.0, 0usize); 4];
        let mut count = 0;
        for (k, child) in key.children().into_iter().enumerate() {
            let (qx, qz) = (f64::from(child.x & 1), f64::from(child.z & 1));
            // A ray along the line between two quarters goes over the far
            // one only (as `ground_at` takes the far tile on an edge).
            let side = |o: f64, d: f64, at: f64, q: f64| d != 0.0 || f64::from(u8::from(o >= at)) == q;
            if !side(o.x, d.x, x + half, qx) || !side(o.z, d.z, z + half, qz) {
                continue;
            }
            let min = DVec3::new(x + qx * half, f64::NEG_INFINITY, z + qz * half);
            let max = DVec3::new(min.x + half, f64::INFINITY, min.z + half);
            if let Some((a, b)) = slab(o, d, min, max, ta, tb) {
                quarters[count] = (a, b, k);
                count += 1;
            }
        }
        quarters[..count].sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let children = key.children();
        for &(a, b, k) in &quarters[..count] {
            let child = children[k];
            if matches!(self.nodes.get(&child).map(|n| &n.state), Some(State::Loaded(_))) {
                if self.descend(child, o, d, a, b, heights, piece) {
                    return true;
                }
                continue;
            }
            // Not loaded: this tile's own heights over that quarter.
            let (qx, qz) = ((child.x & 1) as usize, (child.z & 1) as usize);
            let h = cells / 2;
            let stop = piece(&Piece {
                grid,
                cells: [qx * h, qx * h + h, qz * h, qz * h + h],
                ta: a,
                tb: b,
            });
            if stop {
                return true;
            }
        }
        false
    }
}

/// Adds `sample` to a profile, dropping a repeat of the last point (the
/// same place and height: where two pieces of the same ground meet).
fn push(out: &mut Vec<TerrainSample>, sample: Option<TerrainSample>) {
    let Some(sample) = sample else { return };
    if let Some(last) = out.last_mut()
        && last.world.x == sample.world.x
        && last.world.z == sample.world.z
        && (last.world.y - sample.world.y).abs() <= 1e-9 * last.world.y.abs().max(1.0)
    {
        *last = TerrainSample {
            normal: sample.normal,
            ..*last
        };
        return;
    }
    out.push(sample);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(heights: &[f32], n: usize, cell: f64) -> Grid<'_> {
        Grid {
            heights,
            n,
            cell,
            corner: [0.0, 0.0],
            level: 0,
        }
    }

    #[test]
    fn a_ray_down_meets_the_triangle_under_it() {
        // A slope rising 1 per metre along X, 3 x 3 heights 2 m apart.
        let heights = [0.0, 2.0, 4.0, 0.0, 2.0, 4.0, 0.0, 2.0, 4.0];
        let g = grid(&heights, 3, 2.0);
        let (t, normal) = g
            .cast(
                DVec3::new(1.5, 10.0, 0.7),
                DVec3::NEG_Y,
                [0, 2, 0, 2],
                0.0,
                100.0,
                100.0,
            )
            .unwrap();
        assert!((t - (10.0 - 1.5)).abs() < 1e-12, "{t}");
        assert!((normal - Vec3::new(-1.0, 1.0, 0.0).normalize()).length() < 1e-6);
        // From below, the back of the ground isn't hit.
        assert!(
            g.cast(DVec3::new(1.5, -10.0, 0.7), DVec3::Y, [0, 2, 0, 2], 0.0, 100.0, 100.0)
                .is_none()
        );
    }

    #[test]
    fn a_long_ray_finds_the_nearest_crossing_cell_by_cell() {
        // A wall of height 5 in the third column: a level ray at 1 m meets
        // its near face, in the cell before it.
        let n = 9;
        let heights: Vec<f32> = (0..n * n).map(|k| if k % n == 4 { 5.0 } else { 0.0 }).collect();
        let g = grid(&heights, n, 1.0);
        let (t, _) = g
            .cast(DVec3::new(0.2, 1.0, 3.3), DVec3::X, [0, 8, 0, 8], 0.0, 100.0, 100.0)
            .unwrap();
        // The face rises from x = 3 to x = 4: 1 m up at x = 3.2.
        assert!((t - 3.0).abs() < 1e-12, "{t}");
        // A limit short of it finds nothing.
        assert!(
            g.cast(DVec3::new(0.2, 1.0, 3.3), DVec3::X, [0, 8, 0, 8], 0.0, 100.0, 2.5)
                .is_none()
        );
    }

    #[test]
    fn the_walk_visits_every_cell_the_ray_crosses_in_order() {
        let heights = [0.0; 25];
        let g = grid(&heights, 5, 1.0);
        let mut seen = Vec::new();
        let d = DVec3::new(1.0, 0.0, 0.5).normalize();
        g.walk(DVec3::new(0.5, 0.0, 0.3), d, [0, 4, 0, 4], 0.0, 10.0, |i, j, a, b| {
            assert!(a <= b);
            seen.push((i, j));
            false
        });
        assert_eq!(seen, vec![(0, 0), (1, 0), (1, 1), (2, 1), (3, 1), (3, 2)]);
    }
}
