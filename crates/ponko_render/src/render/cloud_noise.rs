//! The 3D noise the sculpted volumetric clouds are carved from
//! (`Clouds::detail`): a 64 x 64 x 64 volume that tiles in every
//! direction, baked once per process on the CPU (about a megabyte).
//!
//! - **r**: Perlin-Worley noise: smooth Perlin noise whose low values are
//!   pushed down by inverted cellular (Worley) noise, so it rises in round
//!   heaps with billowed sides; the clouds' shapes.
//! - **g, b, a**: inverted Worley noise at 4, 8 and 16 cells across the
//!   volume (each with two finer octaves): round puffs of three sizes; the
//!   detail that erodes the shapes' edges.

use std::sync::OnceLock;

/// The volume's side in texels.
#[doc(hidden)]
pub const SIDE: u32 = 64;

/// The baked volume, RGBA8 texels, x fastest, then y, then z.
#[doc(hidden)]
pub fn volume() -> &'static [u8] {
    static VOLUME: OnceLock<Vec<u8>> = OnceLock::new();
    VOLUME.get_or_init(bake)
}

fn hash(x: i32, y: i32, z: i32, seed: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ (z as u32).wrapping_mul(0xcb1a_b31f)
        ^ seed.wrapping_mul(0x9e37_79b9);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^ (h >> 15)
}

fn unit(h: u32) -> f32 {
    (h >> 8) as f32 / (1u32 << 24) as f32
}

fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Perlin gradient noise at `p` (in cells) repeating every `period` cells,
/// about -1..1.
fn perlin(p: [f32; 3], period: i32, seed: u32) -> f32 {
    let cell = p.map(|v| v.floor() as i32);
    let f = [p[0] - cell[0] as f32, p[1] - cell[1] as f32, p[2] - cell[2] as f32];
    let corner = |dx: i32, dy: i32, dz: i32| {
        let h = hash(
            (cell[0] + dx).rem_euclid(period),
            (cell[1] + dy).rem_euclid(period),
            (cell[2] + dz).rem_euclid(period),
            seed,
        );
        // One of the twelve cube-edge gradients.
        let (x, y, z) = (f[0] - dx as f32, f[1] - dy as f32, f[2] - dz as f32);
        match h % 12 {
            0 => x + y,
            1 => -x + y,
            2 => x - y,
            3 => -x - y,
            4 => x + z,
            5 => -x + z,
            6 => x - z,
            7 => -x - z,
            8 => y + z,
            9 => -y + z,
            10 => y - z,
            _ => -y - z,
        }
    };
    let (u, v, w) = (fade(f[0]), fade(f[1]), fade(f[2]));
    let x00 = lerp(corner(0, 0, 0), corner(1, 0, 0), u);
    let x10 = lerp(corner(0, 1, 0), corner(1, 1, 0), u);
    let x01 = lerp(corner(0, 0, 1), corner(1, 0, 1), u);
    let x11 = lerp(corner(0, 1, 1), corner(1, 1, 1), u);
    lerp(lerp(x00, x10, v), lerp(x01, x11, v), w)
}

/// Inverted Worley noise at `p` (in cells) repeating every `period` cells:
/// 1 at each cell's feature point, falling off between them, 0..1.
fn worley(p: [f32; 3], period: i32, seed: u32) -> f32 {
    let cell = p.map(|v| v.floor() as i32);
    let mut nearest = f32::MAX;
    for dz in -1..=1 {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let c = [cell[0] + dx, cell[1] + dy, cell[2] + dz];
                let (wx, wy, wz) = (
                    c[0].rem_euclid(period),
                    c[1].rem_euclid(period),
                    c[2].rem_euclid(period),
                );
                let point = [
                    c[0] as f32 + unit(hash(wx, wy, wz, seed)),
                    c[1] as f32 + unit(hash(wx, wy, wz, seed ^ 0x51ed)),
                    c[2] as f32 + unit(hash(wx, wy, wz, seed ^ 0xa3c1)),
                ];
                let d = (point[0] - p[0]).powi(2) + (point[1] - p[1]).powi(2) + (point[2] - p[2]).powi(2);
                nearest = nearest.min(d);
            }
        }
    }
    1.0 - nearest.sqrt().min(1.0)
}

/// Three octaves of inverted Worley noise from `cells` across the volume.
fn worley_fbm(t: [f32; 3], cells: i32, seed: u32) -> f32 {
    let at = |k: i32| t.map(|v| v * k as f32);
    worley(at(cells), cells, seed) * 0.625
        + worley(at(cells * 2), cells * 2, seed + 1) * 0.25
        + worley(at(cells * 4), cells * 4, seed + 2) * 0.125
}

fn remap(v: f32, lo: f32, hi: f32) -> f32 {
    ((v - lo) / (hi - lo)).clamp(0.0, 1.0)
}

fn bake() -> Vec<u8> {
    let side = SIDE as usize;
    let mut texels = vec![0u8; side * side * side * 4];
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    for z in 0..side {
        for y in 0..side {
            for x in 0..side {
                let t = [x, y, z].map(|v| (v as f32 + 0.5) / SIDE as f32);
                let at = |k: f32| t.map(|v| v * k);
                // Perlin fbm, four cells across, 0..1.
                let smooth =
                    (perlin(at(4.0), 4, 1) + perlin(at(8.0), 8, 2) * 0.5 + perlin(at(16.0), 16, 3) * 0.25) / 1.75 * 0.5
                        + 0.5;
                let cells = worley_fbm(t, 4, 10);
                // Perlin-Worley: the cells carve the smooth noise's lows.
                let shape = remap(smooth, -(1.0 - cells), 1.0);
                let texel = ((z * side + y) * side + x) * 4;
                texels[texel] = byte(remap(shape, 0.25, 1.0));
                texels[texel + 1] = byte(cells);
                texels[texel + 2] = byte(worley_fbm(t, 8, 20));
                texels[texel + 3] = byte(worley_fbm(t, 16, 30));
            }
        }
    }
    texels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_noise_tiles_and_spans_its_range() {
        // Opposite faces meet: noise at the far side equals the near side.
        for (cells, seed) in [(4, 10), (8, 20)] {
            let a = worley([0.0, 0.3, 0.7], cells, seed);
            let b = worley([cells as f32, 0.3, 0.7], cells, seed);
            assert!((a - b).abs() < 1e-5, "worley wraps: {a} {b}");
            let c = perlin([0.2, 0.0, 0.5], cells, seed);
            let d = perlin([0.2, cells as f32, 0.5], cells, seed);
            assert!((c - d).abs() < 1e-5, "perlin wraps: {c} {d}");
        }
        let v = volume();
        assert_eq!(v.len(), (SIDE * SIDE * SIDE * 4) as usize);
        for channel in 0..4 {
            let (lo, hi) = v
                .iter()
                .skip(channel)
                .step_by(4)
                .fold((255u8, 0u8), |(lo, hi), &b| (lo.min(b), hi.max(b)));
            assert!(lo < 60 && hi > 190, "channel {channel} spans {lo}..{hi}");
        }
    }
}
