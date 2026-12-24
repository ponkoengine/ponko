//! What 2D and 3D particle emitters share: curves over a particle's life, and
//! the counting, aging and moving of particles.

use crate::error::OrPanic as _;
use std::ops::{Add, AddAssign, Mul};
use std::sync::Arc;

use crate::color::Color;

/// A piecewise linear size multiplier over normalized lifetime. Keys must be finite,
/// strictly increasing, and in 0..=1; sampling clamps to the endpoints.
/// A clone shares the keys.
/// ```
/// # use ponko_base as ponko;
/// use ponko::particles::ParticleCurve;
/// let curve = ParticleCurve::new(vec![(0.0, 1.0), (1.0, 0.0)]);
/// assert_eq!(curve.sample(0.5), 0.5);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct ParticleCurve(Arc<[(f32, f32)]>);

impl ParticleCurve {
    /// Creates a curve of `(time, value)` keys, times in `0..=1`.
    ///
    /// # Panics
    ///
    /// If `keys` is empty, a time is outside `0..=1` or not strictly
    /// increasing, or a time or value is not finite.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// use ponko::particles::ParticleCurve;
    /// let c = ParticleCurve::new(vec![(0.0, 2.0)]);
    /// assert_eq!(c.sample(1.0), 2.0);
    /// ```
    #[track_caller]
    pub fn new(keys: Vec<(f32, f32)>) -> Self {
        Self::try_new(keys).or_panic()
    }
    /// [`new`](Self::new) with the panic as an error.
    pub fn try_new(keys: Vec<(f32, f32)>) -> Result<Self, &'static str> {
        check_keys(&keys)?;
        if !keys.iter().all(|k| k.1.is_finite()) {
            return Err("particle curve values must be finite");
        }
        Ok(Self(keys.into()))
    }
    /// Evaluates the curve; NaN samples the start.
    /// ```
    /// # use ponko_base as ponko;
    /// use ponko::particles::ParticleCurve;
    /// assert_eq!(ParticleCurve::default().sample(0.5), 1.0);
    /// ```
    pub fn sample(&self, t: f32) -> f32 {
        let (a, b, f) = segment(&self.0, t);
        a + (b - a) * f
    }
    /// The keys, `(normalized age, value)`, in order.
    /// ```
    /// # use ponko_base as ponko;
    /// use ponko::particles::ParticleCurve;
    /// assert_eq!(ParticleCurve::default().keys(), &[(0.0, 1.0)]);
    /// ```
    #[must_use]
    pub fn keys(&self) -> &[(f32, f32)] {
        &self.0
    }
}

impl Default for ParticleCurve {
    fn default() -> Self {
        Self([(0.0, 1.0)].into())
    }
}

/// A piecewise linear RGBA gradient, interpolated in the supplied color space.
/// A clone shares the keys.
/// ```
/// # use ponko_base as ponko;
/// use ponko::prelude::*;
/// use ponko::particles::ParticleGradient;
/// let g = ParticleGradient::new(vec![(0.0, Color::WHITE), (1.0, Color::BLACK)]);
/// assert_eq!(g.sample(0.5).r, 0.5);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct ParticleGradient(Arc<[(f32, Color)]>);

impl ParticleGradient {
    /// Creates a gradient of `(time, color)` keys, times in `0..=1`.
    ///
    /// # Panics
    ///
    /// If `keys` is empty, a time is outside `0..=1` or not strictly
    /// increasing, or a time or color channel is not finite.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// use ponko::color::Color;
    /// use ponko::particles::ParticleGradient;
    /// let g = ParticleGradient::new(vec![(0.0, Color::WHITE)]);
    /// assert_eq!(g.sample(1.0), Color::WHITE);
    /// ```
    #[track_caller]
    pub fn new(keys: Vec<(f32, Color)>) -> Self {
        Self::try_new(keys).or_panic()
    }
    /// [`new`](Self::new) with the panic as an error.
    pub fn try_new(keys: Vec<(f32, Color)>) -> Result<Self, &'static str> {
        check_keys(&keys)?;
        if !keys
            .iter()
            .all(|k| [k.1.r, k.1.g, k.1.b, k.1.a].iter().all(|v| v.is_finite()))
        {
            return Err("particle colors must be finite");
        }
        Ok(Self(keys.into()))
    }
    /// Evaluates RGBA at normalized age, clamping beyond the keys.
    /// ```
    /// # use ponko_base as ponko;
    /// use ponko::color::Color;
    /// use ponko::particles::ParticleGradient;
    /// assert_eq!(ParticleGradient::default().sample(0.0), Color::WHITE);
    /// ```
    pub fn sample(&self, t: f32) -> Color {
        let (a, b, f) = segment(&self.0, t);
        Color::rgba(
            a.r + (b.r - a.r) * f,
            a.g + (b.g - a.g) * f,
            a.b + (b.b - a.b) * f,
            a.a + (b.a - a.a) * f,
        )
    }
    /// The keys, `(normalized age, color)`, in order.
    /// ```
    /// # use ponko_base as ponko;
    /// use ponko::particles::ParticleGradient;
    /// assert_eq!(ParticleGradient::default().keys().len(), 2);
    /// ```
    #[must_use]
    pub fn keys(&self) -> &[(f32, Color)] {
        &self.0
    }
}

impl Default for ParticleGradient {
    fn default() -> Self {
        Self([(0.0, Color::WHITE), (1.0, Color::rgba(1.0, 1.0, 1.0, 0.0))].into())
    }
}

fn check_keys<T>(keys: &[(f32, T)]) -> Result<(), &'static str> {
    if !keys.is_empty()
        && keys.iter().all(|k| k.0.is_finite() && (0.0..=1.0).contains(&k.0))
        && keys.windows(2).all(|w| w[0].0 < w[1].0)
    {
        Ok(())
    } else {
        Err("particle keys must be nonempty, ordered and in 0..=1")
    }
}

fn segment<T: Copy>(keys: &[(f32, T)], t: f32) -> (T, T, f32) {
    let t = if t.is_nan() { 0.0 } else { t };
    let i = keys.partition_point(|k| k.0 <= t);
    if i == 0 {
        return (keys[0].1, keys[0].1, 0.0);
    }
    if i == keys.len() {
        return (keys[i - 1].1, keys[i - 1].1, 0.0);
    }
    let (a, b) = (keys[i - 1], keys[i]);
    (a.1, b.1, (t - a.0) / (b.0 - a.0))
}

/// Whether existing particles follow the emitter's transform.
/// ```
/// # use ponko_base as ponko;
/// use ponko::particles::ParticleSpace;
/// assert_eq!(ParticleSpace::default(), ParticleSpace::World);
/// ```
///
/// Exhaustive on purpose, so a `match` on it needs no `_` arm: it is a
/// closed set (particles live in the world or follow their emitter).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ParticleSpace {
    /// Spawn transform is applied once; gravity is in world coordinates.
    #[default]
    World,
    /// Position and gravity stay in entity coordinates; scale affects particle size.
    Local,
}

/// One living particle, in 2D (`Vec2`) or 3D (`Vec3`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Particle<V> {
    pub position: V,
    pub velocity: V,
    pub age: f32,
    pub lifetime: f32,
    pub size: f32,
    pub rotation: f32,
}

/// Ages and moves every particle by `dt`, then drops the expired ones
/// (keeping the others in order and the pool's storage).
pub fn advance<V>(particles: &mut Vec<Particle<V>>, dt: f32, gravity: V, drag: f32)
where
    V: Copy + Add<Output = V> + Mul<f32, Output = V> + AddAssign,
{
    let damping = (-drag * dt).exp();
    let pull = gravity * dt;
    for p in particles.iter_mut() {
        p.age += dt;
        p.velocity = (p.velocity + pull) * damping;
        p.position += p.velocity * dt;
    }
    particles.retain(|p| p.age < p.lifetime);
}

/// How many particles an emitter spawns: queued bursts plus the rate's
/// share of time, carried between frames.
#[derive(Debug, Clone, Default)]
pub struct Emission {
    pending: usize,
    elapsed: f64,
    fraction: f64,
    stopped: bool,
    /// Its entity goes when the effect is over: see [`tick`](Self::tick).
    pub then_despawn: bool,
    /// Simulation seconds so far.
    age: f64,
    /// Simulation seconds since it last had something to emit; `None` if it
    /// never had.
    quiet: Option<f64>,
}

/// Seconds an entity stays after its last particle is due to go: frames may
/// be a little behind the ticks.
const ENDED: f64 = 0.1;

impl Emission {
    /// The first frame's burst, capped at the pool size.
    pub fn new(burst: usize, max: usize) -> Self {
        Self {
            pending: burst.min(max),
            quiet: (burst.min(max) > 0).then_some(0.0),
            ..Self::default()
        }
    }

    /// The same for an entity that goes when the effect is over.
    pub fn despawning(mut self) -> Self {
        self.then_despawn = true;
        self
    }

    /// Ends the emission: what is waiting is dropped, later bursts work.
    pub fn stop(&mut self) {
        self.stopped = true;
        self.pending = 0;
    }

    /// Whether nothing more comes by itself.
    pub fn is_over(&self, rate: f32, duration: f32, looping: bool) -> bool {
        self.pending == 0 && (self.stopped || rate <= 0.0 || (!looping && self.elapsed >= f64::from(duration)))
    }

    /// Counts one simulation tick of `dt` seconds, and says whether the
    /// last particle is gone by now, which lives `lifetime` at most.
    /// Counted in ticks and not seen in the pool, so the entity goes in the
    /// same tick on every machine, whatever its frame rate, with or without
    /// a window: entity ids are reused, and lockstep needs the same ones.
    pub fn tick(&mut self, dt: f64, rate: f32, duration: f32, looping: bool, lifetime: f32) -> bool {
        let emits = rate > 0.0 && !self.stopped && (looping || self.age < f64::from(duration));
        self.age += dt;
        if emits {
            self.quiet = Some(0.0);
        } else if let Some(quiet) = &mut self.quiet {
            *quiet += dt;
        }
        self.quiet.is_some_and(|quiet| quiet > f64::from(lifetime) + ENDED)
    }

    /// Queues `count` more for the next frame, capped at the pool size.
    pub fn burst(&mut self, count: usize, max: usize) {
        self.pending = self.pending.saturating_add(count).min(max);
        if count > 0 {
            self.quiet = Some(0.0);
        }
    }

    /// The particles to spawn after `dt` seconds, at most `free`.
    pub fn take(&mut self, dt: f32, rate: f32, duration: f32, looping: bool, free: usize) -> usize {
        let active = if self.stopped {
            0.0
        } else if looping {
            f64::from(dt)
        } else {
            f64::from(dt).min((f64::from(duration) - self.elapsed).max(0.0))
        };
        self.elapsed += f64::from(dt);
        self.fraction += active * f64::from(rate);
        let rate_count = self.fraction.floor() as usize;
        self.fraction -= self.fraction.floor();
        let count = self.pending.saturating_add(rate_count).min(free);
        self.pending = 0;
        count
    }
}

/// The settings both emitters reject: unordered or nonfinite ranges
/// (lifetime, speed, size, rotation), a lifetime that isn't positive,
/// negative speed or size, bad rate, duration, drag or gravity, and empty
/// sprite sheets. The emitters panic with the message.
pub fn validate(
    ranges: [(f32, f32); 4],
    rate: f32,
    duration: f32,
    drag: f32,
    gravity_finite: bool,
    sheet: (u32, u32),
) -> Result<(), &'static str> {
    if !ranges.iter().all(|&(a, b)| a.is_finite() && b.is_finite() && a <= b) {
        return Err("particle ranges must be finite and ordered");
    }
    let [lifetime, speed, size, _] = ranges;
    if !(lifetime.0 > 0.0
        && speed.0 >= 0.0
        && size.0 >= 0.0
        && rate.is_finite()
        && rate >= 0.0
        && duration.is_finite()
        && duration > 0.0
        && drag.is_finite()
        && drag >= 0.0
        && gravity_finite)
    {
        return Err("invalid particle settings");
    }
    if !(sheet.0 > 0 && sheet.1 > 0 && sheet.0.checked_mul(sheet.1).is_some()) {
        return Err("invalid particle sheet");
    }
    Ok(())
}

/// The sprite sheet frame (row-major) for normalized age `age`.
#[inline]
pub fn sheet_frame(age: f32, sheet: (u32, u32)) -> u32 {
    let frames = sheet.0 * sheet.1;
    ((age * frames as f32).floor().max(0.0) as u32).min(frames - 1)
}
