//! Smooth random values over a plane or through space: hills, patches of
//! grass, clouds, flicker.

use glam::{IVec2, IVec3, Vec2, Vec3};

/// Smooth random values: close points get close values, and points more
/// than a unit apart have nothing to do with each other. For hills, islands,
/// ore in rock, uneven grass, a flickering light. The same seed gives the
/// same values, to the last bit, on every machine.
///
/// One unit is about the size of a bump, so divide by the size you want.
///
/// ```
/// # use ponko_base as ponko;
/// use ponko::random::Noise;
/// use glam::vec2;
/// let noise = Noise::new(7);
/// // Hills about 300 m wide and 40 m high, with smaller ones on them.
/// let height = |x: f32, z: f32| noise.layers(vec2(x, z) / 300.0, 5) * 40.0;
/// assert!(height(12.0, 90.0).abs() <= 40.0);
/// assert_eq!(height(12.0, 90.0), height(12.0, 90.0));
/// ```
#[doc(alias = "perlin")]
#[doc(alias = "simplex")]
#[doc(alias = "gradient noise")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Noise {
    seed: u64,
}

impl Noise {
    /// The noise of `seed`; another seed gives another landscape.
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self { seed }
    }

    /// The value at `p`, -1 to 1 and 0 on average.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::random::Noise;
    /// # use glam::vec2;
    /// let noise = Noise::new(1);
    /// let step = noise.at(vec2(3.3, 0.5)) - noise.at(vec2(3.31, 0.5));
    /// assert!(step.abs() < 0.05);
    /// ```
    #[must_use]
    pub fn at(&self, p: Vec2) -> f32 {
        let corner = p.floor();
        let (cell, f) = (corner.as_ivec2(), p - corner);
        let pull = |x: i32, y: i32| {
            let at = IVec2::new(cell.x.wrapping_add(x), cell.y.wrapping_add(y));
            // One of eight directions, all of length 1.
            const D: f32 = std::f32::consts::FRAC_1_SQRT_2;
            let (gx, gy) = match self.hash(at.x, at.y, 0) & 7 {
                0 => (1.0, 0.0),
                1 => (-1.0, 0.0),
                2 => (0.0, 1.0),
                3 => (0.0, -1.0),
                4 => (D, D),
                5 => (-D, D),
                6 => (D, -D),
                _ => (-D, -D),
            };
            gx * (f.x - x as f32) + gy * (f.y - y as f32)
        };
        let u = Vec2::new(ease(f.x), ease(f.y));
        let low = mix(pull(0, 0), pull(1, 0), u.x);
        let high = mix(pull(0, 1), pull(1, 1), u.x);
        // The most the four corners can add up to is half the root of 2.
        (mix(low, high, u.y) * std::f32::consts::SQRT_2).clamp(-1.0, 1.0)
    }

    /// The value at `p` in space, -1 to 1 and 0 on average: caves, ore, or a
    /// plane that changes with time as `z`.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::random::Noise;
    /// # use glam::vec3;
    /// let noise = Noise::new(1);
    /// let hollow = |x: f32, y: f32, z: f32| noise.at3(vec3(x, y, z) / 12.0) > 0.35;
    /// assert_eq!(hollow(5.0, 2.0, 9.0), hollow(5.0, 2.0, 9.0));
    /// ```
    #[must_use]
    pub fn at3(&self, p: Vec3) -> f32 {
        let corner = p.floor();
        let (cell, f) = (corner.as_ivec3(), p - corner);
        let pull = |x: i32, y: i32, z: i32| {
            let at = IVec3::new(
                cell.x.wrapping_add(x),
                cell.y.wrapping_add(y),
                cell.z.wrapping_add(z),
            );
            let d = f - Vec3::new(x as f32, y as f32, z as f32);
            // One of the twelve directions to the edges of a cube.
            let h = self.hash(at.x, at.y, at.z);
            let (a, b) = match (h >> 2) % 3 {
                0 => (d.x, d.y),
                1 => (d.y, d.z),
                _ => (d.z, d.x),
            };
            (if h & 1 == 0 { a } else { -a }) + (if h & 2 == 0 { b } else { -b })
        };
        let u = Vec3::new(ease(f.x), ease(f.y), ease(f.z));
        let side = |z: i32| {
            let low = mix(pull(0, 0, z), pull(1, 0, z), u.x);
            let high = mix(pull(0, 1, z), pull(1, 1, z), u.x);
            mix(low, high, u.y)
        };
        mix(side(0), side(1), u.z).clamp(-1.0, 1.0)
    }

    /// `layers` of [`at`](Self::at) on top of each other, each twice as fine
    /// and half as strong as the one before: the usual shape of hills and
    /// clouds. Still -1 to 1. Four to six layers look natural, and each
    /// costs one `at`.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::random::Noise;
    /// # use glam::vec2;
    /// let noise = Noise::new(1);
    /// assert!(noise.layers(vec2(0.4, 8.2), 5).abs() <= 1.0);
    /// ```
    #[doc(alias = "fbm")]
    #[doc(alias = "fractal")]
    #[doc(alias = "octaves")]
    #[must_use]
    pub fn layers(&self, p: Vec2, layers: u32) -> f32 {
        let (mut p, mut sum, mut all, mut strength) = (p, 0.0, 0.0, 1.0);
        for layer in 0..layers.max(1) {
            let noise = Self::new(self.seed.wrapping_add(u64::from(layer)));
            sum += noise.at(p) * strength;
            all += strength;
            strength *= 0.5;
            // Turned a little as well, so that the grids of the layers,
            // where each of them is 0, don't lie on each other.
            p = Vec2::new(p.x * 0.8 - p.y * 0.6, p.x * 0.6 + p.y * 0.8) * 2.0;
        }
        sum / all
    }

    /// Mixes a corner of the grid with the seed.
    fn hash(&self, x: i32, y: i32, z: i32) -> u32 {
        let mut h = self.seed ^ 0x9E37_79B9_7F4A_7C15;
        for v in [x, y, z] {
            h = (h ^ u64::from(v as u32)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            h ^= h >> 29;
        }
        h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
        (h >> 40) as u32
    }
}

/// 0 to 1, flat at both ends, so that no edge shows between cells.
fn ease(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Points over a wide area, on and between the grid's corners.
    fn points() -> impl Iterator<Item = Vec2> {
        (0..40_000).map(|i| Vec2::new((i % 200) as f32 * 0.37 - 30.0, (i / 200) as f32 * 0.41 - 40.0))
    }

    #[test]
    fn values_fill_minus_one_to_one_around_zero() {
        let noise = Noise::new(3);
        type Way = fn(&Noise, Vec2) -> f32;
        let ways: [(Way, f32); 3] = [
            (|n, p| n.at(p), 0.75),
            (|n, p| n.at3(p.extend(p.x * 0.7)), 0.7),
            (|n, p| n.layers(p, 5), 0.55),
        ];
        for (way, reach) in ways {
            let (mut low, mut high, mut sum) = (0.0f32, 0.0f32, 0.0);
            for p in points() {
                let v = way(&noise, p);
                assert!((-1.0..=1.0).contains(&v));
                (low, high, sum) = (low.min(v), high.max(v), sum + v);
            }
            assert!(low < -reach && high > reach, "{low} to {high}");
            assert!((sum / 40_000.0).abs() < 0.03, "{sum}");
        }
    }

    #[test]
    fn close_points_have_close_values_also_across_cells() {
        let noise = Noise::new(8);
        for p in points() {
            let step = Vec2::new(0.001, 0.0007);
            assert!((noise.at(p + step) - noise.at(p)).abs() < 0.01, "{p}");
            let (a, b) = (p.extend(2.0), (p + step).extend(2.0));
            assert!((noise.at3(a) - noise.at3(b)).abs() < 0.01, "{p}");
        }
        // Just before and just after a corner of the grid, on either side of 0.
        for x in [-3.0f32, 0.0, 5.0] {
            let gap = noise.at(Vec2::new(x - 1e-4, 0.4)) - noise.at(Vec2::new(x + 1e-4, 0.4));
            assert!(gap.abs() < 1e-3, "{gap}");
        }
    }

    /// The numbers themselves: a saved seed must give its landscape again.
    #[test]
    fn a_seed_gives_its_values_for_good() {
        let (a, b) = (Noise::new(1), Noise::new(2));
        let p = Vec2::new(12.3, -4.56);
        assert_ne!(a.at(p), b.at(p));
        assert_eq!(a.at(p).to_bits(), Noise::new(1).at(p).to_bits());
        assert_eq!(
            [a.at(p), a.at3(p.extend(0.5)), a.layers(p, 4)].map(f32::to_bits),
            [0, 0, 0]
        );
    }
}
