//! Random numbers that keep simulations reproducible, even on all cores.

use std::ops::{Bound, RangeBounds};

use glam::{Vec2, Vec3};
use ponko_ecs::Entity;

use crate::color::Color;
use crate::rect::Rect;

pub use crate::noise::Noise;

/// The seed games use unless `Game::seed` sets one, so
/// runs are reproducible by default.
pub const DEFAULT_SEED: u64 = 0x00C0_FFEE_C4AB_B1E5;

/// One splitmix64 step: a well-mixed 64-bit value from any 64-bit input.
#[inline(always)]
fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A small, fast random number generator (xoshiro256++). Same seed, same
/// numbers, on every machine.
///
/// In systems, get one from `Ctx::random`, which
/// keeps runs reproducible even inside `par_for_each`. `Rng::new` is for
/// setup code and tests.
///
/// ```
/// # use ponko_base as ponko;
/// use ponko::prelude::*;
///
/// let mut rng = Rng::new(42);
/// let x = rng.range(-1.0, 1.0);
/// assert!((-1.0..1.0).contains(&x));
/// assert_eq!(Rng::new(42).u64(), Rng::new(42).u64());
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rng {
    s: [u64; 4],
}

impl Rng {
    /// A generator seeded with `seed`.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let mut a = Rng::new(1);
    /// let mut b = Rng::new(2);
    /// assert_ne!(a.u64(), b.u64());
    /// ```
    #[must_use]
    pub fn new(seed: u64) -> Self {
        let a = mix(seed);
        let b = mix(a);
        let c = mix(b);
        let d = mix(c);
        Self { s: [a, b, c, d] }
    }

    /// 64 random bits.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let bits = Rng::new(7).u64();
    /// # let _ = bits;
    /// ```
    #[inline]
    pub fn u64(&mut self) -> u64 {
        let s = &mut self.s;
        let out = s[0].wrapping_add(s[3]).rotate_left(23).wrapping_add(s[0]);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        out
    }

    /// A number in `[0, 1)`.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let x = Rng::new(7).f32();
    /// assert!((0.0..1.0).contains(&x));
    /// ```
    #[inline]
    pub fn f32(&mut self) -> f32 {
        (self.u64() >> 40) as f32 * (1.0 / (1u64 << 24) as f32)
    }

    /// A number in `[low, high)`.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let speed = Rng::new(7).range(20.0, 40.0);
    /// assert!((20.0..40.0).contains(&speed));
    /// ```
    #[inline]
    pub fn range(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.f32()
    }

    /// A whole number in `0..n` (`0` when `n` is 0).
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let pick = Rng::new(7).below(6); // a die roll, 0..=5
    /// assert!(pick < 6);
    /// ```
    #[inline]
    pub fn below(&mut self, n: u32) -> u32 {
        // Lemire's multiply-shift: unbiased enough for games, no division.
        (((self.u64() >> 32) * u64::from(n)) >> 32) as u32
    }

    /// `true` with probability `p` (0 never, 1 always).
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let mut rng = Rng::new(7);
    /// assert!(!rng.chance(0.0));
    /// assert!(rng.chance(1.0));
    /// ```
    #[inline]
    pub fn chance(&mut self, p: f32) -> bool {
        self.f32() < p
    }

    /// An angle in radians, `[0, TAU)`.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let heading = Rng::new(7).angle();
    /// assert!((0.0..std::f32::consts::TAU).contains(&heading));
    /// ```
    #[inline]
    pub fn angle(&mut self) -> f32 {
        self.f32() * std::f32::consts::TAU
    }

    /// A direction: a vector of length 1 pointing anywhere, every direction
    /// equally likely.
    ///
    /// Bit-identical on every platform (and in the C++ header's `rng`): it
    /// picks a point in a disk with integers and divides it by its length,
    /// with no `sin` or `cos`, whose results differ between platforms'
    /// math libraries. It takes one or more numbers from the generator
    /// (1.27 on average).
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let dir = Rng::new(7).unit_vec2();
    /// assert!((dir.length() - 1.0).abs() < 1e-6);
    /// ```
    #[inline]
    pub fn unit_vec2(&mut self) -> Vec2 {
        // Two 24-bit integer coordinates in [-2^23, 2^23), kept when the
        // point lies in the disk of radius 2^23 (78.5 % of draws). The
        // square length is exact as an integer and as an `f64` (< 2^53),
        // and `sqrt` and `/` round the same everywhere.
        const HALF: i64 = 1 << 23;
        loop {
            let bits = self.u64();
            let x = (bits >> 40) as i64 - HALF;
            let y = ((bits >> 16) & 0xFF_FFFF) as i64 - HALF;
            let d2 = x * x + y * y;
            if d2 != 0 && d2 <= HALF * HALF {
                let d = (d2 as f64).sqrt();
                return Vec2::new((x as f64 / d) as f32, (y as f64 / d) as f32);
            }
        }
    }

    /// A whole number in `range`, both ends as they are written: `1..=6` is a
    /// die, `0..10` a digit. An empty range gives its start, and a line in
    /// the log.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let roll = Rng::new(7).int(1..=6);
    /// assert!((1..=6).contains(&roll));
    /// ```
    pub fn int(&mut self, range: impl RangeBounds<i32>) -> i32 {
        let low = match range.start_bound() {
            Bound::Included(&n) => i64::from(n),
            Bound::Excluded(&n) => i64::from(n) + 1,
            Bound::Unbounded => i64::from(i32::MIN),
        };
        let end = match range.end_bound() {
            Bound::Included(&n) => i64::from(n) + 1,
            Bound::Excluded(&n) => i64::from(n),
            Bound::Unbounded => i64::from(i32::MAX) + 1,
        };
        let bits = self.u64() >> 32;
        if end <= low {
            static TOLD: std::sync::Once = std::sync::Once::new();
            TOLD.call_once(|| crate::say!(Warn, "Rng::int: no number is in {low}..{end}, so it is {low}"));
            return low.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        }
        // As in `below`, for up to 2^32 numbers.
        (low + ((bits * (end - low) as u64) >> 32) as i64) as i32
    }

    /// A number at most `spread` away from `center`: for a pitch, a size or
    /// some damage that isn't the same every time.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let pitch = Rng::new(7).around(1.0, 0.1);
    /// assert!((0.9..=1.1).contains(&pitch));
    /// ```
    #[inline]
    pub fn around(&mut self, center: f32, spread: f32) -> f32 {
        self.range(center - spread, center + spread)
    }

    /// A number from a bell curve: two of three are within `deviation` of
    /// `mean`, and 95 of 100 within twice that. None is further away than six
    /// times.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let height = Rng::new(7).normal(1.75, 0.07); // a crowd of all sizes
    /// assert!((1.3..2.2).contains(&height));
    /// ```
    pub fn normal(&mut self, mean: f32, deviation: f32) -> f32 {
        // The sum of twelve has a deviation of 1, and needs no logarithm,
        // which differs between platforms.
        let sum: f32 = (0..12).map(|_| self.f32()).sum();
        mean + deviation * (sum - 6.0)
    }

    /// Puts `items` in a random order, every order equally likely.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let mut deck: Vec<u32> = (0..52).collect();
    /// Rng::new(7).shuffle(&mut deck);
    /// assert_eq!(deck.len(), 52);
    /// ```
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let other = self.below(i as u32 + 1) as usize;
            items.swap(i, other);
        }
    }

    /// One of `items`, each equally likely; `None` if there are none.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let greeting = Rng::new(7).pick(&["Hey!", "Hello.", "What now?"]);
    /// assert!(greeting.is_some());
    /// ```
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        items.get(self.below(items.len() as u32) as usize)
    }

    /// `count` of `items`, none of them twice, in random order. All of them
    /// if there are fewer.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let deck = ["fire", "ice", "wind", "stone"];
    /// let hand = Rng::new(7).pick_many(&deck, 2);
    /// assert!(hand.len() == 2 && hand[0] != hand[1]);
    /// ```
    pub fn pick_many<'a, T>(&mut self, items: &'a [T], count: usize) -> Vec<&'a T> {
        let mut all: Vec<&T> = items.iter().collect();
        let count = count.min(all.len());
        for i in 0..count {
            let other = i + self.below((all.len() - i) as u32) as usize;
            all.swap(i, other);
        }
        all.truncate(count);
        all
    }

    /// One of `items` by its weight: what weighs 6 comes six times as often
    /// as what weighs 1. The weights needn't add up to anything. What weighs
    /// nothing never comes, and neither does a weight below 0 or one that is
    /// no number; `None` if nothing is left.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let loot = [("gold", 60.0), ("gem", 9.0), ("sword", 1.0), ("air", 0.0)];
    /// let drop = Rng::new(7).weighted(&loot);
    /// assert!(drop.is_some_and(|&d| d != "air"));
    /// ```
    pub fn weighted<'a, T>(&mut self, items: &'a [(T, f32)]) -> Option<&'a T> {
        let weight = |w: f32| if w.is_finite() { f64::from(w.max(0.0)) } else { 0.0 };
        let total: f64 = items.iter().map(|i| weight(i.1)).sum();
        // Taken also when there is nothing to pick: the numbers after it
        // don't depend on the table.
        let mut at = f64::from(self.f32()) * total;
        let some = items.iter().filter(|i| weight(i.1) > 0.0);
        let mut last = None;
        for (item, w) in some {
            last = Some(item);
            at -= weight(*w);
            if at < 0.0 {
                break;
            }
        }
        last
    }

    /// A direction in space, every one equally likely. The same bits on every
    /// platform, as from [`unit_vec2`](Self::unit_vec2).
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// assert!((Rng::new(7).unit_vec3().length() - 1.0).abs() < 1e-6);
    /// ```
    pub fn unit_vec3(&mut self) -> Vec3 {
        self.cap(-1.0)
    }

    /// A direction whose z is `lowest` at least, even over the sphere.
    fn cap(&mut self, lowest: f32) -> Vec3 {
        // The same height has the same area anywhere on a sphere.
        let z = self.range(lowest, 1.0);
        let around = self.direction() * (1.0 - z * z).max(0.0).sqrt();
        Vec3::new(around.x, around.y, z)
    }

    /// A direction from one number: `unit_vec2` takes as many as it needs,
    /// and what is drawn after it would differ from one seed to the next.
    fn direction(&mut self) -> Vec2 {
        let quarters = f64::from(self.f32()) * 4.0;
        let whole = quarters.floor();
        let angle = (quarters - whole) * std::f64::consts::FRAC_PI_2;
        let (cos, sin) = (cos(angle) as f32, sin(angle) as f32);
        match whole as u32 {
            0 => Vec2::new(cos, sin),
            1 => Vec2::new(-sin, cos),
            2 => Vec2::new(-cos, -sin),
            _ => Vec2::new(sin, -cos),
        }
    }

    /// A point in a circle around zero, even over its area: they don't crowd
    /// in the middle.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let nest = vec2(400.0, 300.0);
    /// let egg = nest + Rng::new(7).in_circle(40.0);
    /// assert!(egg.distance(nest) <= 40.0);
    /// ```
    pub fn in_circle(&mut self, radius: f32) -> Vec2 {
        let distance = self.f32().sqrt() * radius;
        self.direction() * distance
    }

    /// A point in `rect`.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let field = Rect::new(100.0, 100.0, 300.0, 200.0);
    /// assert!(field.contains(Rng::new(7).in_rect(field)));
    /// ```
    pub fn in_rect(&mut self, rect: Rect) -> Vec2 {
        let x = self.range(rect.min.x, rect.max.x);
        Vec2::new(x, self.range(rect.min.y, rect.max.y))
    }

    /// A point in a ball around zero, even over its volume.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// assert!(Rng::new(7).in_sphere(3.0).length() <= 3.0);
    /// ```
    pub fn in_sphere(&mut self, radius: f32) -> Vec3 {
        // The furthest of three is spread as the cube root of one is, which
        // platforms round differently.
        let distance = self.f32().max(self.f32()).max(self.f32());
        self.unit_vec3() * (distance * radius)
    }

    /// A direction at most `half_angle` radians off `direction`, even over
    /// the cap: the spread of a shotgun. `direction` can have any length;
    /// zero is any direction.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let pellet = Rng::new(7).in_cone(Vec3::NEG_Z, 0.1);
    /// assert!(pellet.angle_between(Vec3::NEG_Z) <= 0.1 + 1e-4);
    /// ```
    pub fn in_cone(&mut self, direction: Vec3, half_angle: f32) -> Vec3 {
        let axis = direction.try_normalize();
        let lowest = if axis.is_some() {
            cos(f64::from(half_angle)) as f32
        } else {
            -1.0
        };
        let local = self.cap(lowest);
        let axis = axis.unwrap_or(Vec3::Z);
        // Two axes across it, without a branch that jumps (Duff et al.).
        let sign = 1f32.copysign(axis.z);
        let a = -1.0 / (sign + axis.z);
        let b = axis.x * axis.y * a;
        let right = Vec3::new(1.0 + sign * axis.x * axis.x * a, sign * b, -sign * axis.x);
        let up = Vec3::new(b, sign + axis.y * axis.y * a, -axis.y);
        right * local.x + up * local.y + axis * local.z
    }

    /// `color` with red, green and blue each at most `spread` away, and the
    /// same alpha: grass that isn't all of one green.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let blade = Rng::new(7).color_near(Color::rgb(0.2, 0.7, 0.3), 0.05);
    /// assert!((blade.g - 0.7).abs() <= 0.05);
    /// ```
    pub fn color_near(&mut self, color: Color, spread: f32) -> Color {
        let mut near = |c: f32| self.around(c, spread).clamp(0.0, 1.0);
        Color::rgba(near(color.r), near(color.g), near(color.b), color.a)
    }
}

/// The sine of an angle from 0 to a right one, the same bits on every
/// platform: its series, exact to an f32.
fn sin(x: f64) -> f64 {
    let square = x * x;
    let (mut term, mut sin) = (x, x);
    for n in [2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0] {
        term *= -square / (n * (n + 1.0));
        sin += term;
    }
    sin
}

/// The cosine of an angle from 0 to π, as [`sin`].
fn cos(angle: f64) -> f64 {
    let half = sin(angle.clamp(0.0, std::f64::consts::PI) * 0.5);
    1.0 - 2.0 * half * half
}

/// Where a system's random numbers come from this tick: from
/// `Ctx::random`. `Copy`, so it can be used inside
/// `par_for_each`.
///
/// Every (seed, tick, system, entity) gets its own stream, so the numbers
/// don't depend on thread scheduling or on how many entities other systems
/// touched: a simulation run twice with the same seed comes out the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Random {
    base: u64,
}

impl Random {
    #[doc(hidden)]
    pub fn new(seed: u64, tick: u64, system: usize) -> Self {
        Self {
            base: mix(mix(seed ^ mix(tick)) ^ system as u64),
        }
    }

    /// The random stream of `entity` for this tick and system.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// use ponko::prelude::*;
    ///
    /// # struct Ctx { world: ponko_ecs::World }
    /// # impl Ctx { fn random(&self) -> Random { Random::new(1, 2, 3) } }
    /// #[derive(Component)]
    /// struct Wander(f32);
    ///
    /// fn wander(ctx: &mut Ctx) {
    ///     let random = ctx.random();
    ///     ctx.world.query::<(Entity, &mut Wander)>().par_for_each(|(e, w)| {
    ///         w.0 += random.of(e).range(-0.1, 0.1);
    ///     });
    /// }
    /// # let mut ctx = Ctx { world: ponko_ecs::World::new() };
    /// # let e = ctx.world.spawn((Wander(0.0),));
    /// # wander(&mut ctx);
    /// # assert_ne!(ctx.world.get::<Wander>(e).unwrap().0, 0.0);
    /// ```
    #[inline]
    #[must_use]
    pub fn of(self, entity: Entity) -> Rng {
        self.stream(entity.to_bits())
    }

    /// The raw stream base, so other languages (the C++ header) can derive
    /// the same streams as [`of`](Self::of) and [`stream`](Self::stream).
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// # struct Ctx;
    /// # impl Ctx { fn random(&self) -> Random { Random::new(1, 2, 3) } }
    /// # fn f(ctx: &mut Ctx) {
    /// let bits: u64 = ctx.random().to_bits();
    /// # let _ = bits;
    /// # }
    /// ```
    #[must_use]
    pub fn to_bits(self) -> u64 {
        self.base
    }

    /// Stream number `n` for this tick and system, for random numbers that
    /// don't belong to one entity (where to spawn, which event fires).
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// # struct Ctx;
    /// # impl Ctx { fn random(&self) -> Random { Random::new(1, 2, 3) } }
    /// # fn f(ctx: &mut Ctx) {
    /// let mut rng = ctx.random().stream(0);
    /// let spawn_at = vec2(rng.range(0.0, 800.0), rng.range(0.0, 600.0));
    /// # let _ = spawn_at;
    /// # }
    /// ```
    #[inline]
    #[must_use]
    pub fn stream(self, n: u64) -> Rng {
        Rng::new(self.base ^ mix(n))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pins the generator: saved runs and the C++ header (`ponko::rng`,
    /// checked against the same numbers in examples/cpp/tests.cpp) rely on it.
    #[test]
    fn the_generator_never_changes() {
        let mut rng = Rng::new(42);
        assert_eq!(
            [rng.u64(), rng.u64(), rng.u64()],
            [0xc757960b442b0ac3, 0x4bb22a7f77ff8c6c, 0x04950439d3c5eafe]
        );
        assert_eq!(Random { base: 7 }.stream(3).u64(), 0x6045c0e00af2e148);
    }

    #[test]
    fn values_stay_in_range_and_look_uniform() {
        let mut rng = Rng::new(3);
        let mut buckets = [0u32; 10];
        for _ in 0..100_000 {
            let x = rng.f32();
            assert!((0.0..1.0).contains(&x));
            buckets[(x * 10.0) as usize] += 1;
        }
        assert!(buckets.iter().all(|&b| (9_000..11_000).contains(&b)), "{buckets:?}");
        let mut seen = [false; 6];
        for _ in 0..1000 {
            seen[rng.below(6) as usize] = true;
        }
        assert!(seen.iter().all(|&s| s));
        assert_eq!(rng.below(0), 0);
    }

    #[test]
    fn unit_vectors_have_length_one_and_point_every_way_alike() {
        let mut rng = Rng::new(11);
        let mut sectors = [0u32; 8];
        for _ in 0..80_000 {
            let v = rng.unit_vec2();
            assert!((v.length() - 1.0).abs() < 1e-6, "{v}");
            let angle = v.y.atan2(v.x) + std::f32::consts::PI;
            sectors[((angle / std::f32::consts::TAU * 8.0) as usize).min(7)] += 1;
        }
        assert!(sectors.iter().all(|&n| (9_500..10_500).contains(&n)), "{sectors:?}");
    }

    /// Pins `unit_vec2` bit for bit: no platform math library is involved,
    /// and the C++ header's `rng::unit_vec2` (examples/cpp/tests.cpp)
    /// checks the same bits.
    #[test]
    fn unit_vectors_are_the_same_bits_everywhere() {
        let mut rng = Rng::new(42);
        let bits: Vec<[u32; 2]> = (0..4).map(|_| rng.unit_vec2().to_array().map(f32::to_bits)).collect();
        assert_eq!(
            bits,
            [
                [0xbf7ffc9f, 0xbc266865],
                [0x3f2e9265, 0xbf3b3eb5],
                [0xbf70cf38, 0x3eadbea9],
                [0xbd82aa6b, 0xbf7f7a7a]
            ]
        );
    }

    #[test]
    fn a_shuffle_prefers_no_order_and_weights_are_kept() {
        let mut rng = Rng::new(5);
        let mut orders = std::collections::HashMap::<[u8; 3], u32>::new();
        for _ in 0..60_000 {
            let mut cards = [0, 1, 2];
            rng.shuffle(&mut cards);
            *orders.entry(cards).or_default() += 1;
        }
        assert!(
            orders.len() == 6 && orders.values().all(|n| (9_600..10_400).contains(n)),
            "{orders:?}"
        );
        let table = [
            ("a", 3.0),
            ("never", -1.0),
            ("nor", f32::NAN),
            ("b", 1.0),
            ("last", 0.0),
        ];
        let mut a = 0;
        for _ in 0..40_000 {
            match *rng.weighted(&table).unwrap() {
                "a" => a += 1,
                "b" => {}
                other => panic!("{other}"),
            }
        }
        assert!((29_500..30_500).contains(&a), "{a}");
        assert_eq!(rng.weighted(&[("a", 0.0)]), None);
        assert_eq!(rng.pick::<u8>(&[]), None);
        let mut all = rng.pick_many(&[1, 2, 3], 9);
        all.sort();
        assert_eq!(all, [&1, &2, &3]);
        assert_eq!((rng.int(5..5), rng.int(i32::MIN..=i32::MIN)), (5, i32::MIN));
    }

    #[test]
    fn points_are_even_over_the_circle_the_ball_and_the_cone() {
        let mut rng = Rng::new(9);
        // Half of the circle's area is within 0.707 of its radius, half of
        // the ball within 0.794, and half of a cap below half its height.
        let share = |inside: &mut dyn FnMut() -> bool| (0..40_000).filter(|_| inside()).count() as f32 / 40_000.0;
        let circle = share(&mut || rng.in_circle(2.0).length() < 2.0 * 0.5f32.sqrt());
        let ball = share(&mut || rng.in_sphere(2.0).length() < 2.0 * 0.5f32.cbrt());
        let axis = Vec3::new(0.0, 3.0, -4.0);
        let half = (1.0 + 0.5f32.cos()) / 2.0;
        let cone = share(&mut || {
            let v = rng.in_cone(axis, 0.5);
            assert!(v.is_normalized() && v.angle_between(axis) <= 0.5 + 1e-3, "{v}");
            v.dot(axis.normalize()) > half
        });
        for part in [circle, ball, cone] {
            assert!((part - 0.5).abs() < 0.01, "{circle} {ball} {cone}");
        }
        assert!((0..=31).all(|i| (cos(f64::from(i) * 0.1) - (f64::from(i) * 0.1).cos()).abs() < 1e-9));
    }

    /// The numbers `examples/cpp/tests.cpp` has for the C++ header's `rng`,
    /// to the last bit.
    #[test]
    fn helpers_give_what_the_cpp_header_gives() {
        let mut rng = Rng::new(42);
        let mut deck = [0, 1, 2, 3, 4, 5, 6, 7];
        rng.shuffle(&mut deck);
        let hand: Vec<i32> = rng.pick_many(&deck, 3).into_iter().copied().collect();
        let picked = *rng.pick(&deck).unwrap();
        let loot = *rng.weighted(&[(10, 6.0), (20, 3.0), (30, 1.0)]).unwrap();
        assert_eq!(
            (deck, hand, picked, loot, rng.int(1..=6)),
            ([4, 7, 5, 1, 3, 0, 2, 6], vec![5, 6, 7], 7, 10, 1)
        );
        let mut numbers = vec![rng.range(-3.1, 7.7), rng.around(1.0, 0.1), rng.normal(1.75, 0.07)];
        numbers.extend(rng.unit_vec3().to_array());
        numbers.extend(rng.in_circle(40.0).to_array());
        numbers.extend(rng.in_rect(Rect::new(10.0, 20.0, 33.3, 44.4)).to_array());
        numbers.extend(rng.in_sphere(3.0).to_array());
        numbers.extend(rng.in_cone(Vec3::new(1.0, 2.0, -3.0), 0.3).to_array());
        let near = rng.color_near(Color::rgb(0.2, 0.7, 0.3), 0.05);
        numbers.extend([near.r, near.g, near.b]);
        let bits: Vec<u32> = numbers.into_iter().map(f32::to_bits).collect();
        assert_eq!(
            bits,
            [
                0x4085058d, 0x3f863388, 0x3fde8dd7, 0x3e42b598, 0x3e9e53a6, 0xbf6e895a, 0x4144d56b, 0x41e1ba19,
                0x4216fd12, 0x41acc28b, 0xbfa476b6, 0xc01e5e59, 0x3f0e1dd4, 0x3ebc91de, 0x3f176234, 0xbf37a7d1,
                0x3e545fbd, 0x3f2a8867, 0x3ea00083
            ]
        );
    }

    #[test]
    fn streams_differ_by_tick_system_and_key() {
        let base = Random::new(1, 10, 0).stream(5).u64();
        assert_ne!(base, Random::new(1, 11, 0).stream(5).u64());
        assert_ne!(base, Random::new(1, 10, 1).stream(5).u64());
        assert_ne!(base, Random::new(1, 10, 0).stream(6).u64());
        assert_ne!(base, Random::new(2, 10, 0).stream(5).u64());
        assert_eq!(base, Random::new(1, 10, 0).stream(5).u64());
    }
}
