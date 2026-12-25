//! What 2D and 3D particle emitters share: curves over a particle's life, and
//! the counting, aging and moving of particles.

use crate::error::OrPanic as _;
use std::ops::{Add, AddAssign, Mul};
use std::sync::Arc;

use crate::color::Color;
use crate::random::Rng;

macro_rules! with_field {
    ($($(#[$doc:meta])* $field:ident: $ty:ty => $name:ident;)*) => {$(
        $(#[$doc])*
        #[must_use]
        pub fn $name(mut self, $field: $ty) -> Self {
            self.$field = $field;
            self
        }
    )*};
}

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
    /// Whether it changes nothing.
    pub fn is_one(&self) -> bool {
        self.0.iter().all(|k| k.1 == 1.0)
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
/// use ponko::color::Color;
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
    /// Radians a second.
    pub spin: f32,
    /// Its own color, by which the one over its life is multiplied.
    pub tint: [u8; 4],
    /// Tells a mesh particle which way it tumbles.
    pub salt: u32,
}

/// A particle of its own, for [`emit`](crate::d2::ParticleEmitter::emit): where
/// it starts (`Vec2` or `Vec3`), and how. It is in the emitter's
/// [`space`](crate::d2::ParticleSettings::space), and the emitter's gravity,
/// drag, curves and colors work on it as on the others.
///
/// ```
/// # use ponko_base as ponko;
/// use ponko::color::Color;
/// use ponko::particles::ParticleSpawn;
/// # use glam::vec2;
///
/// let shell = ParticleSpawn::at(vec2(40.0, 10.0))
///     .with_velocity(vec2(120.0, -200.0))
///     .with_size(6.0)
///     .with_color(Color::rgb(0.9, 0.7, 0.2));
/// // `emitter.emit(shell)` lets it go: false when there is no room for it.
/// assert_eq!(shell.velocity.x, 120.0);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct ParticleSpawn<V> {
    /// Where it starts.
    pub position: V,
    /// How it moves at first, per second.
    pub velocity: V,
    /// Seconds it lives.
    pub lifetime: f32,
    /// How big it is; `None` for a size of the emitter's.
    pub size: Option<f32>,
    /// How far it is turned, in radians.
    pub rotation: f32,
    /// How fast it turns, in radians a second.
    pub spin: f32,
    /// Its color, by which the emitter's color over life is multiplied.
    pub color: Color,
}

impl<V: Default> ParticleSpawn<V> {
    /// One that stands still at `position` for a second.
    #[must_use]
    pub fn at(position: V) -> Self {
        Self {
            position,
            velocity: V::default(),
            lifetime: 1.0,
            size: None,
            rotation: 0.0,
            spin: 0.0,
            color: Color::WHITE,
        }
    }

    with_field! {
        /// Sets [`velocity`](Self::velocity).
        velocity: V => with_velocity;
        /// Sets [`lifetime`](Self::lifetime).
        lifetime: f32 => with_lifetime;
        /// Sets [`rotation`](Self::rotation).
        rotation: f32 => with_rotation;
        /// Sets [`spin`](Self::spin).
        spin: f32 => with_spin;
        /// Sets [`color`](Self::color).
        color: Color => with_color;
    }

    /// Sets [`size`](Self::size).
    #[must_use]
    pub fn with_size(mut self, size: f32) -> Self {
        self.size = Some(size);
        self
    }

    /// It as a living particle; `None` if it could never be seen.
    pub fn born(self, rng: &mut Rng, sizes: (f32, f32), finite: bool) -> Option<Particle<V>> {
        let good = finite && self.lifetime.is_finite() && self.lifetime > 0.0;
        (good && self.rotation.is_finite() && self.spin.is_finite()).then(|| Particle {
            position: self.position,
            velocity: self.velocity,
            age: 0.0,
            lifetime: self.lifetime,
            size: self.size.unwrap_or_else(|| rng.range(sizes.0, sizes.1)),
            rotation: self.rotation,
            spin: self.spin,
            tint: self.color.to_rgba8(),
            salt: rng.u64() as u32,
        })
    }
}

/// Ages and moves every particle by `dt`, then drops the expired ones
/// (keeping the others in order and the pool's storage). `pace` is by how
/// much their speed is multiplied over their life; they turn if `turns`.
pub fn advance<V>(particles: &mut Vec<Particle<V>>, dt: f32, gravity: V, drag: f32, pace: &ParticleCurve, turns: bool)
where
    V: Copy + Add<Output = V> + Mul<f32, Output = V> + AddAssign,
{
    let damping = (-drag * dt).exp();
    let pull = gravity * dt;
    // What most emitters don't use costs them nothing.
    if turns {
        for p in particles.iter_mut() {
            p.rotation += p.spin * dt;
        }
    }
    if pace.is_one() {
        for p in particles.iter_mut() {
            p.age += dt;
            p.velocity = (p.velocity + pull) * damping;
            p.position += p.velocity * dt;
        }
    } else {
        for p in particles.iter_mut() {
            p.age += dt;
            p.velocity = (p.velocity + pull) * damping;
            p.position += p.velocity * (dt * pace.sample(p.age / p.lifetime));
        }
    }
    particles.retain(|p| p.age < p.lifetime);
}

/// One of `colors`, or white.
pub fn tint(colors: &[Color], rng: &mut Rng) -> [u8; 4] {
    match colors {
        [] => [255; 4],
        [one] => one.to_rgba8(),
        many => many[(rng.f32() * many.len() as f32) as usize % many.len()].to_rgba8(),
    }
}

/// The settings that say when an emitter gives off how many particles.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub rate: f32,
    pub burst: usize,
    pub burst_every: f32,
    pub delay: f32,
    pub duration: f32,
    pub looping: bool,
}

impl Timing {
    /// Whether it gives off something `at` seconds after its start.
    fn emits(&self, at: f64) -> bool {
        self.looping || at < f64::from(self.delay) + f64::from(self.duration)
    }

    /// Whether the burst comes again and again.
    fn repeats(&self) -> bool {
        self.burst > 0 && self.burst_every > 0.0
    }

    /// How many bursts there are in all.
    fn bursts(&self) -> u64 {
        match self.burst {
            0 => 0,
            _ if !self.repeats() => 1,
            _ if self.looping => u64::MAX,
            _ => (self.duration / self.burst_every).ceil().max(1.0) as u64,
        }
    }

    /// How many bursts there were `at` seconds after the start: the first
    /// comes when the delay is over.
    fn bursts_by(&self, at: f64) -> u64 {
        let on = at - f64::from(self.delay);
        if on < 0.0 {
            return 0;
        }
        let again = if self.repeats() {
            (on / f64::from(self.burst_every)) as u64
        } else {
            0
        };
        self.bursts().min(again.saturating_add(1))
    }

    /// The most particles that are alive at once, which live `lifetime`.
    pub fn needed(&self, lifetime: f32, max: usize) -> usize {
        let long = self.duration.min(lifetime);
        let steady = (self.rate * long).ceil() as usize;
        let times = if self.repeats() {
            (long / self.burst_every).ceil() as usize + 1
        } else {
            1
        };
        let bursts = self.burst.saturating_mul(times);
        bursts.saturating_add(steady).saturating_add(2).min(max)
    }
}

/// How many particles an emitter spawns: queued bursts plus the rate's
/// share of time, carried between frames.
#[derive(Debug, Clone, Default)]
pub struct Emission {
    pending: usize,
    elapsed: f64,
    fraction: f64,
    stopped: bool,
    /// Bursts of the settings so far.
    bursts: u64,
    /// The same as the simulation counts them.
    ticked: u64,
    /// Some of its particles turn while they live.
    pub turns: bool,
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
    /// One that hasn't begun.
    pub fn new() -> Self {
        Self::default()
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

    /// Whether it hasn't begun.
    pub fn is_new(&self) -> bool {
        self.elapsed == 0.0
    }

    /// Whether nothing more comes by itself.
    pub fn is_over(&self, t: &Timing) -> bool {
        let more = self.bursts < t.bursts() || (t.rate > 0.0 && t.emits(self.elapsed));
        self.pending == 0 && (self.stopped || !more)
    }

    /// Counts one simulation tick of `dt` seconds, and says whether the
    /// last particle is gone by now, which lives `lifetime` at most.
    /// Counted in ticks and not seen in the pool, so the entity goes in the
    /// same tick on every machine, whatever its frame rate, with or without
    /// a window: entity ids are reused, and lockstep needs the same ones.
    pub fn tick(&mut self, dt: f64, t: &Timing, lifetime: f32) -> bool {
        let bursts = t.bursts_by(self.age);
        let bursting = bursts > self.ticked || bursts < t.bursts();
        self.ticked = bursts;
        let emits = !self.stopped && (bursting || (t.rate > 0.0 && t.emits(self.age)));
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

    /// A particle came from elsewhere.
    pub fn emitted(&mut self) {
        self.quiet = Some(0.0);
    }

    /// The particles to spawn after `dt` seconds, at most `free`.
    pub fn take(&mut self, dt: f32, t: &Timing, free: usize) -> usize {
        let (from, dt) = (self.elapsed, f64::from(dt));
        let to = from + dt;
        self.elapsed = to;
        let mut count = std::mem::take(&mut self.pending);
        if !self.stopped {
            let start = f64::from(t.delay);
            let end = if t.looping {
                to
            } else {
                to.min(start + f64::from(t.duration))
            };
            self.fraction += (end - from.max(start)).max(0.0) * f64::from(t.rate);
            count = count.saturating_add(self.fraction.floor() as usize);
            self.fraction -= self.fraction.floor();
            let bursts = t.bursts_by(to);
            let new = usize::try_from(bursts.saturating_sub(self.bursts)).unwrap_or(usize::MAX);
            count = count.saturating_add(t.burst.saturating_mul(new));
            self.bursts = bursts;
        }
        count.min(free)
    }
}

/// The settings both emitters reject: unordered or nonfinite ranges
/// (lifetime, speed, size, rotation, spin), a lifetime that isn't positive,
/// negative speed or size, bad rate, duration, drag or gravity, and empty
/// sprite sheets. The emitters panic with the message.
pub fn validate(
    ranges: [(f32, f32); 5],
    t: &Timing,
    drag: f32,
    stretch: f32,
    gravity_finite: bool,
    sheet: (u32, u32),
) -> Result<(), &'static str> {
    let Timing { rate, duration, .. } = *t;
    if !ranges.iter().all(|&(a, b)| a.is_finite() && b.is_finite() && a <= b) {
        return Err("particle ranges must be finite and ordered");
    }
    let [lifetime, speed, size, ..] = ranges;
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
    if !(t.delay.is_finite() && t.delay >= 0.0 && t.burst_every.is_finite() && t.burst_every >= 0.0) {
        return Err("a particle delay and the time between bursts must be finite and not negative");
    }
    if !(stretch.is_finite() && stretch >= 0.0) {
        return Err("particle stretch must be finite and not negative");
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
