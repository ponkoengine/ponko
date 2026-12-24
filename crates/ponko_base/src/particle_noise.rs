//! The swirls that push particles off their paths, in 2D and 3D.

use glam::Vec3;

use crate::random::Rng;

/// A direction of length 1 with the given `y` (the angle around Y random).
pub fn unit_vector(rng: &mut Rng, y: f32) -> Vec3 {
    let angle = rng.angle();
    let r = (1.0 - y * y).max(0.0).sqrt();
    Vec3::new(angle.cos() * r, y, angle.sin() * r)
}

/// The turbulence field of one frame, as gradient noise on an integer lattice, three components out
/// of one lattice cell.
pub struct Field {
    frequency: f32,
    /// The scroll so far, split into whole lattice cells and the remainder
    /// (so the field stays exact however long the emitter has run).
    cells: [i32; 3],
    rest: Vec3,
    salt: u32,
}
impl Field {
    /// Swirls `1 / frequency` large that moved along `scroll` for `clock` seconds.
    pub fn new(frequency: f32, scroll: Vec3, clock: f64, seed: u64) -> Self {
        // The pattern rides along `scroll`: its lattice position moves against it.
        let offset = |v: f32| -f64::from(v) * f64::from(frequency) * clock;
        let (x, y, z) = (offset(scroll.x), offset(scroll.y), offset(scroll.z));
        let (fx, fy, fz) = (x.floor(), y.floor(), z.floor());
        Self {
            frequency,
            cells: [fx as i64 as i32, fy as i64 as i32, fz as i64 as i32],
            rest: Vec3::new((x - fx) as f32, (y - fy) as f32, (z - fz) as f32),
            salt: (seed ^ seed >> 32) as u32,
        }
    }

    /// The field at `position`: each component in -1..=1.
    pub fn sample(&self, position: Vec3) -> Vec3 {
        let q = position * self.frequency + self.rest;
        let (i, f) = (q.floor(), q - q.floor());
        let base = [
            (i.x as i32).wrapping_add(self.cells[0]),
            (i.y as i32).wrapping_add(self.cells[1]),
            (i.z as i32).wrapping_add(self.cells[2]),
        ];
        let fade = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
        let (u, v, w) = (fade(f.x), fade(f.y), fade(f.z));
        let mut out = [0.0f32; 3];
        let mut corners = [[0.0f32; 3]; 8];
        for (n, corner) in corners.iter_mut().enumerate() {
            let (dx, dy, dz) = ((n & 1) as i32, (n >> 1 & 1) as i32, (n >> 2 & 1) as i32);
            let h = lattice_hash(
                base[0].wrapping_add(dx),
                base[1].wrapping_add(dy),
                base[2].wrapping_add(dz),
                self.salt,
            );
            let (x, y, z) = (f.x - dx as f32, f.y - dy as f32, f.z - dz as f32);
            for (k, c) in corner.iter_mut().enumerate() {
                *c = gradient(h >> (k * 4), x, y, z);
            }
        }
        for (k, o) in out.iter_mut().enumerate() {
            let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
            let x0 = lerp(corners[0][k], corners[1][k], u);
            let x1 = lerp(corners[2][k], corners[3][k], u);
            let x2 = lerp(corners[4][k], corners[5][k], u);
            let x3 = lerp(corners[6][k], corners[7][k], u);
            *o = lerp(lerp(x0, x1, v), lerp(x2, x3, v), w).clamp(-1.0, 1.0);
        }
        Vec3::from(out)
    }
}
/// A well-mixed 32-bit value for one lattice corner.
#[inline]
fn lattice_hash(x: i32, y: i32, z: i32, salt: u32) -> u32 {
    let mut h = salt
        ^ (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ (z as u32).wrapping_mul(0xcb1a_b31f);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^ h >> 16
}
/// Perlin's improved noise gradients: the 12 edge directions of a cube, four
/// of them twice to fill 16 (picked by four bits of the corner's hash).
const GRADIENTS: [[f32; 3]; 16] = [
    [1.0, 1.0, 0.0],
    [-1.0, 1.0, 0.0],
    [1.0, -1.0, 0.0],
    [-1.0, -1.0, 0.0],
    [1.0, 0.0, 1.0],
    [-1.0, 0.0, 1.0],
    [1.0, 0.0, -1.0],
    [-1.0, 0.0, -1.0],
    [0.0, 1.0, 1.0],
    [0.0, -1.0, 1.0],
    [0.0, 1.0, -1.0],
    [0.0, -1.0, -1.0],
    [1.0, 1.0, 0.0],
    [0.0, -1.0, 1.0],
    [-1.0, 1.0, 0.0],
    [0.0, -1.0, -1.0],
];
/// The gradient picked by the low four bits of `h`, dotted with the offset `(x, y, z)`.
#[inline]
fn gradient(h: u32, x: f32, y: f32, z: f32) -> f32 {
    let g = &GRADIENTS[(h & 15) as usize];
    g[0] * x + g[1] * y + g[2] * z
}

/// How many steps of how many seconds make up for `seconds` that passed.
pub fn warm_up(seconds: f32) -> (u32, f32) {
    let steps = (seconds * 30.0).ceil().clamp(1.0, 300.0);
    (steps as u32, seconds / steps)
}
