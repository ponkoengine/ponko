//! 2D particles: the emitter types are public in [`d2`](crate::d2), the
//! shared curves in [`particles`](crate::particles).

#![deny(missing_docs)]

use crate::error::OrPanic as _;
use crate::particle_noise::Field;
use std::ops::{Add, AddAssign, Mul};
use std::sync::Arc;

use glam::Vec2;
use ponko_ecs::Component;

use crate::color::Color;
use crate::ecs::Transform2D;
use crate::random::Rng;
use crate::sprite_material::{BlendMode, SpriteMaterial};
use crate::texture::Texture;
use crate::time::{Passed, RealTime};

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

// ---------------------------------------------------------------- curves

/// A piecewise linear size multiplier over normalized lifetime. Keys must be finite,
/// strictly increasing, and in 0..=1; sampling clamps to the endpoints.
/// A clone shares the keys.
/// ```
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
    /// use ponko::particles::ParticleCurve;
    /// let c = ParticleCurve::new(vec![(0.0, 2.0)]);
    /// assert_eq!(c.sample(1.0), 2.0);
    /// ```
    #[track_caller]
    pub fn new(keys: Vec<(f32, f32)>) -> Self {
        Self::try_new(keys).or_panic()
    }
    /// [`new`](Self::new) with the panic as an error.
    pub(crate) fn try_new(keys: Vec<(f32, f32)>) -> Result<Self, &'static str> {
        check_keys(&keys)?;
        if !keys.iter().all(|k| k.1.is_finite()) {
            return Err("particle curve values must be finite");
        }
        Ok(Self(keys.into()))
    }
    /// Evaluates the curve; NaN samples the start.
    /// ```
    /// use ponko::particles::ParticleCurve;
    /// assert_eq!(ParticleCurve::default().sample(0.5), 1.0);
    /// ```
    pub fn sample(&self, t: f32) -> f32 {
        let (a, b, f) = segment(&self.0, t);
        a + (b - a) * f
    }
    /// The keys, `(normalized age, value)`, in order.
    /// ```
    /// use ponko::particles::ParticleCurve;
    /// assert_eq!(ParticleCurve::default().keys(), &[(0.0, 1.0)]);
    /// ```
    #[must_use]
    pub fn keys(&self) -> &[(f32, f32)] {
        &self.0
    }
    /// Whether it changes nothing.
    pub(crate) fn is_one(&self) -> bool {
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
    /// use ponko::prelude::*;
    /// use ponko::particles::ParticleGradient;
    /// let g = ParticleGradient::new(vec![(0.0, Color::WHITE)]);
    /// assert_eq!(g.sample(1.0), Color::WHITE);
    /// ```
    #[track_caller]
    pub fn new(keys: Vec<(f32, Color)>) -> Self {
        Self::try_new(keys).or_panic()
    }
    /// [`new`](Self::new) with the panic as an error.
    pub(crate) fn try_new(keys: Vec<(f32, Color)>) -> Result<Self, &'static str> {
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
    /// use ponko::prelude::*;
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

// ------------------------------------------------- shared simulation core

/// One living particle, in 2D (`Vec2`) or 3D (`Vec3`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Particle<V> {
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
/// use ponko::prelude::*;
/// use ponko::d2::ParticleEmitter;
/// use ponko::particles::ParticleSpawn;
///
/// let mut shells = ParticleEmitter::default();
/// let shell = ParticleSpawn::at(vec2(40.0, 10.0))
///     .with_velocity(vec2(120.0, -200.0))
///     .with_size(6.0)
///     .with_color(Color::rgb(0.9, 0.7, 0.2));
/// assert!(shells.emit(shell), "there was room for it");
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
    pub(crate) fn born(self, rng: &mut Rng, sizes: (f32, f32), finite: bool) -> Option<Particle<V>> {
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

/// Ages, turns and moves every particle by `dt`, then drops the expired ones
/// (keeping the others in order and the pool's storage). `pace` is by how
/// much their speed is multiplied over their life.
pub(crate) fn advance<V>(particles: &mut Vec<Particle<V>>, dt: f32, gravity: V, drag: f32, pace: &ParticleCurve)
where
    V: Copy + Add<Output = V> + Mul<f32, Output = V> + AddAssign,
{
    let damping = (-drag * dt).exp();
    let pull = gravity * dt;
    let steady = pace.is_one();
    for p in particles.iter_mut() {
        p.age += dt;
        p.rotation += p.spin * dt;
        p.velocity = (p.velocity + pull) * damping;
        let part = if steady {
            dt
        } else {
            dt * pace.sample(p.age / p.lifetime)
        };
        p.position += p.velocity * part;
    }
    particles.retain(|p| p.age < p.lifetime);
}

/// One of `colors`, or white.
pub(crate) fn tint(colors: &[Color], rng: &mut Rng) -> [u8; 4] {
    match colors {
        [] => [255; 4],
        [one] => one.to_rgba8(),
        many => many[(rng.f32() * many.len() as f32) as usize % many.len()].to_rgba8(),
    }
}

/// The settings that say when an emitter gives off how many particles.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Timing {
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
pub(crate) struct Emission {
    pending: usize,
    elapsed: f64,
    fraction: f64,
    stopped: bool,
    /// Bursts of the settings so far.
    bursts: u64,
    /// The same as the simulation counts them.
    ticked: u64,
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
pub(crate) fn validate(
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
pub(crate) fn sheet_frame(age: f32, sheet: (u32, u32)) -> u32 {
    let frames = sheet.0 * sheet.1;
    ((age * frames as f32).floor().max(0.0) as u32).min(frames - 1)
}

// ------------------------------------------------------------------ 2D

/// Where 2D particles start, in the entity's coordinates (y down, so "up"
/// is toward the top of the screen, `-Y`).
/// ```
/// use ponko::d2::ParticleShape;
/// let shape = ParticleShape::Cone { angle: 0.4 };
/// # let _ = shape;
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub enum ParticleShape2D {
    /// The origin, moving up.
    #[default]
    Point,
    /// Anywhere in a disc, moving outward. A negative radius becomes zero.
    Circle {
        /// Radius in local pixels.
        radius: f32,
    },
    /// The origin, moving in directions up to `angle` away from up.
    Cone {
        /// Half angle in radians, clamped to 0..=pi (pi: every direction).
        angle: f32,
    },
    /// Anywhere in a rectangle, moving up.
    Rect {
        /// Width and height in local pixels (absolute values are used).
        size: Vec2,
    },
}

/// Which way particles start moving, independent of the [`ParticleShape2D`]
/// they spawn from. Directions are in the entity's coordinates, like the
/// shape's.
/// ```
/// use ponko::prelude::*;
/// // Rain: anywhere in a wide strip, straight down.
/// let settings = ponko::d2::ParticleSettings::default()
///     .with_shape(ponko::d2::ParticleShape::Rect { size: vec2(1280.0, 10.0) })
///     .with_direction(ponko::d2::ParticleDirection::Axis(Vec2::Y));
/// # let _ = settings;
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub enum ParticleDirection2D {
    /// The shape's own direction: up for a point or a rectangle, outward for
    /// a circle, into the cone for a cone.
    #[default]
    Shape,
    /// All of them along this vector (any length but zero).
    Axis(Vec2),
    /// Any way.
    Random,
    /// Away from the origin; one born right there takes the shape's.
    Outward,
}

/// Swirls that push particles off their paths: smoke, embers, magic. Off
/// while `strength` is 0.
/// ```
/// use ponko::d2::{ParticleSettings, ParticleTurbulence};
/// let smoke = ParticleSettings::default().with_turbulence(ParticleTurbulence::new(40.0, 120.0));
/// # let _ = smoke;
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct ParticleTurbulence2D {
    /// The fastest the swirls push a particle, in pixels per second.
    pub strength: f32,
    /// How large the swirls are, in pixels.
    pub size: f32,
    /// How fast the swirls themselves move, like wind, in pixels per second.
    pub scroll: Vec2,
}
impl Default for ParticleTurbulence2D {
    fn default() -> Self {
        Self {
            strength: 0.0,
            size: 100.0,
            scroll: Vec2::ZERO,
        }
    }
}
impl ParticleTurbulence2D {
    /// Swirls `size` pixels large that push with up to `strength` pixels per
    /// second, and stay where they are.
    #[must_use]
    pub fn new(strength: f32, size: f32) -> Self {
        Self {
            strength,
            size,
            ..Self::default()
        }
    }

    /// Sets [`scroll`](Self::scroll).
    #[must_use]
    pub fn with_scroll(mut self, scroll: Vec2) -> Self {
        self.scroll = scroll;
        self
    }
}

/// Settings copied into a [`ParticleEmitter2D`]; change them by making a
/// new emitter. The same vocabulary as the 3D emitter's, in pixels.
/// All numeric inputs must be finite; ranges must be ordered and
/// nonnegative (rotation may be negative). Invalid settings panic in
/// [`ParticleEmitter2D::new`].
///
/// # Defaults and cost
///
/// [`Default`] emits 10 particles per second, looping, in world space, each
/// living 1 to 2 s with a speed of 50 to 100 px/s from a point, pulled down by
/// a gravity of 200 px/s², alpha blended, at `z` 0, with a pool of 1024 slots.
/// The pool is allocated once when the emitter is made: 44 bytes per slot, so
/// 44 KiB at the default, whatever the rate. Each frame costs a CPU update of
/// the live particles, and each live particle is one sprite in the batch (no
/// extra pass or draw call beyond a blend mode or material change).
/// ```
/// use ponko::d2::{ParticleEmitter, ParticleSettings};
/// use ponko::render::BlendMode;
/// let settings = ParticleSettings::default().with_rate(40.0).with_blend(BlendMode::Additive);
/// let emitter = ParticleEmitter::new(settings);
/// assert_eq!(emitter.live_count(), 0);
/// ```
///
/// New fields may be added in any release: start from [`Default`] and use
/// the `with_*` methods, or set the public fields of a `mut` value.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ParticleSettings2D {
    /// Continuous particles per second. Zero emits only bursts.
    pub rate: f32,
    /// Initial burst, emitted on the first frame (also for non-looping emitters).
    pub burst: usize,
    /// Seconds of continuous emission before stopping or looping.
    pub duration: f32,
    /// Go on after `duration`. The burst comes again only with
    /// [`burst_every`](Self::burst_every).
    pub looping: bool,
    /// Particle lifetime in seconds, minimum strictly positive.
    pub lifetime: (f32, f32),
    /// Initial speed in pixels per second.
    pub speed: (f32, f32),
    /// Spawn shape in emitter coordinates.
    pub shape: ParticleShape2D,
    /// Acceleration in pixels per second squared, in simulation
    /// coordinates (y down: positive `y` falls). Default `(0, 200)`.
    pub gravity: Vec2,
    /// Exponential velocity damping per second.
    pub drag: f32,
    /// Initial particle width in pixels (before local scale). The height
    /// follows the image's (or sheet frame's) aspect; square without one.
    pub size: (f32, f32),
    /// Initial rotation in radians, clockwise on screen.
    pub rotation: (f32, f32),
    /// Size multiplier over normalized lifetime.
    pub size_over_life: ParticleCurve,
    /// RGBA tint over normalized lifetime.
    pub color_over_life: ParticleGradient,
    /// Optional image; absent draws white squares.
    pub texture: Option<Texture>,
    /// Sprite sheet (columns, rows); frames advance row-major over lifetime.
    pub sheet: (u32, u32),
    /// How particles combine with what's behind them, as for sprites.
    pub blend: BlendMode,
    /// A sprite material (custom shader) for the particles; `None` draws
    /// the built-in look, texture × tint.
    pub material: Option<SpriteMaterial>,
    /// Draw order among sprites, tilemaps and other emitters: higher is on
    /// top, as [`Sprite::z`](crate::d2::Sprite::z).
    pub z: f32,
    /// Hard live-particle limit. Storage is allocated when the emitter is made.
    pub max_particles: usize,
    /// World or entity coordinates.
    pub space: ParticleSpace,
    /// Independent RNG seed; equal seeds and frame steps give equal simulation.
    pub seed: u64,
    /// Which way particles start, apart from where they do.
    pub direction: ParticleDirection2D,
    /// Swirls that push particles off their paths. Default off.
    pub turbulence: ParticleTurbulence2D,
    /// Seconds before it begins: smoke that follows a flash. Default 0.
    pub delay: f32,
    /// Seconds after which the burst comes again, for as long as the
    /// emitter goes on. 0 (the default): it comes once.
    pub burst_every: f32,
    /// Begin a looping emitter as if it had run for a while: smoke is there
    /// at once. Default off.
    pub prewarm: bool,
    /// How fast particles turn, in radians per second. Default 0.
    pub spin: (f32, f32),
    /// Speed multiplier over normalized lifetime.
    pub speed_over_life: ParticleCurve,
    /// Draws particles longer along their way, by the distance they cover
    /// in this many seconds: sparks, rain, tracers. The top of the image
    /// goes first. 0 (the default) is off.
    pub stretch: f32,
    /// Each particle takes one of these colors by chance, and
    /// [`color_over_life`](Self::color_over_life) is multiplied by it:
    /// confetti. Empty (the default) for white.
    pub colors: Arc<[Color]>,
}

impl Default for ParticleSettings2D {
    fn default() -> Self {
        Self {
            rate: 10.0,
            burst: 0,
            duration: 1.0,
            looping: true,
            lifetime: (1.0, 2.0),
            speed: (50.0, 100.0),
            shape: ParticleShape2D::Point,
            gravity: Vec2::new(0.0, 200.0),
            drag: 0.0,
            size: (4.0, 8.0),
            rotation: (0.0, 0.0),
            size_over_life: ParticleCurve::default(),
            color_over_life: ParticleGradient::default(),
            texture: None,
            sheet: (1, 1),
            blend: BlendMode::Alpha,
            material: None,
            z: 0.0,
            max_particles: 1024,
            space: ParticleSpace::World,
            seed: 1,
            direction: ParticleDirection2D::Shape,
            turbulence: ParticleTurbulence2D::default(),
            delay: 0.0,
            burst_every: 0.0,
            prewarm: false,
            spin: (0.0, 0.0),
            speed_over_life: ParticleCurve::default(),
            stretch: 0.0,
            colors: Arc::default(),
        }
    }
}

impl ParticleSettings2D {
    with_field! {
        /// Sets [`rate`](Self::rate), continuous particles per second.
        rate: f32 => with_rate;
        /// Sets [`burst`](Self::burst), the particles emitted on the first frame.
        burst: usize => with_burst;
        /// Sets [`duration`](Self::duration), seconds of continuous emission.
        duration: f32 => with_duration;
        /// Sets [`looping`](Self::looping).
        looping: bool => with_looping;
        /// Sets [`shape`](Self::shape), where particles spawn.
        shape: ParticleShape2D => with_shape;
        /// Sets [`gravity`](Self::gravity).
        gravity: Vec2 => with_gravity;
        /// Sets [`drag`](Self::drag), velocity damping per second.
        drag: f32 => with_drag;
        /// Sets [`size_over_life`](Self::size_over_life).
        size_over_life: ParticleCurve => with_size_over_life;
        /// Sets [`color_over_life`](Self::color_over_life).
        color_over_life: ParticleGradient => with_color_over_life;
        /// Sets [`blend`](Self::blend).
        blend: BlendMode => with_blend;
        /// Sets [`z`](Self::z), the draw order.
        z: f32 => with_z;
        /// Sets [`max_particles`](Self::max_particles), the live-particle limit.
        max_particles: usize => with_max_particles;
        /// Sets [`space`](Self::space).
        space: ParticleSpace => with_space;
        /// Sets [`seed`](Self::seed).
        seed: u64 => with_seed;
        /// Sets [`direction`](Self::direction).
        direction: ParticleDirection2D => with_direction;
        /// Sets [`turbulence`](Self::turbulence).
        turbulence: ParticleTurbulence2D => with_turbulence;
        /// Sets [`delay`](Self::delay): seconds before it begins.
        delay: f32 => with_delay;
        /// Sets [`burst_every`](Self::burst_every): seconds after which the burst comes again.
        burst_every: f32 => with_burst_every;
        /// Sets [`prewarm`](Self::prewarm): begin as if it had run for a while.
        prewarm: bool => with_prewarm;
        /// Sets [`speed_over_life`](Self::speed_over_life).
        speed_over_life: ParticleCurve => with_speed_over_life;
        /// Sets [`stretch`](Self::stretch): seconds of their way particles are drawn along.
        stretch: f32 => with_stretch;
    }

    /// Sets [`texture`](Self::texture).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// # fn f(spark: Texture) {
    /// let s = ponko::d2::ParticleSettings::default().with_texture(spark);
    /// assert_eq!(s.texture, Some(spark));
    /// assert_eq!(s.with_texture(None).texture, None);
    /// # }
    /// ```
    #[must_use]
    pub fn with_texture(mut self, texture: impl Into<Option<Texture>>) -> Self {
        self.texture = texture.into();
        self
    }

    /// Sets [`material`](Self::material).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// # fn f(glow: ponko::render::SpriteMaterial) {
    /// let s = ponko::d2::ParticleSettings::default().with_material(glow);
    /// assert_eq!(s.material, Some(glow));
    /// # }
    /// ```
    #[must_use]
    pub fn with_material(mut self, material: impl Into<Option<SpriteMaterial>>) -> Self {
        self.material = material.into();
        self
    }

    /// Sets [`lifetime`](Self::lifetime): seconds, from `min` to `max`.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let s = ponko::d2::ParticleSettings::default().with_lifetime(0.5, 1.5);
    /// assert_eq!(s.lifetime, (0.5, 1.5));
    /// ```
    #[must_use]
    pub fn with_lifetime(mut self, min: f32, max: f32) -> Self {
        self.lifetime = (min, max);
        self
    }

    /// Sets [`speed`](Self::speed): pixels per second, from `min` to `max`.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let s = ponko::d2::ParticleSettings::default().with_speed(10.0, 20.0);
    /// assert_eq!(s.speed, (10.0, 20.0));
    /// ```
    #[must_use]
    pub fn with_speed(mut self, min: f32, max: f32) -> Self {
        self.speed = (min, max);
        self
    }

    /// Sets [`size`](Self::size): pixels, from `min` to `max`.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let s = ponko::d2::ParticleSettings::default().with_size(1.0, 2.0);
    /// assert_eq!(s.size, (1.0, 2.0));
    /// ```
    #[must_use]
    pub fn with_size(mut self, min: f32, max: f32) -> Self {
        self.size = (min, max);
        self
    }

    /// Sets [`rotation`](Self::rotation): radians, from `min` to `max`.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let s = ponko::d2::ParticleSettings::default().with_rotation(-1.0, 1.0);
    /// assert_eq!(s.rotation, (-1.0, 1.0));
    /// ```
    #[must_use]
    pub fn with_rotation(mut self, min: f32, max: f32) -> Self {
        self.rotation = (min, max);
        self
    }

    /// Sets [`sheet`](Self::sheet): a sprite sheet of `columns` by `rows`.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let s = ponko::d2::ParticleSettings::default().with_sheet(4, 2);
    /// assert_eq!(s.sheet, (4, 2));
    /// ```
    #[must_use]
    pub fn with_sheet(mut self, columns: u32, rows: u32) -> Self {
        self.sheet = (columns, rows);
        self
    }

    /// Sets [`spin`](Self::spin): radians per second, from `min` to `max`.
    #[must_use]
    pub fn with_spin(mut self, min: f32, max: f32) -> Self {
        self.spin = (min, max);
        self
    }

    /// Sets [`colors`](Self::colors), of which each particle takes one.
    #[must_use]
    pub fn with_colors(mut self, colors: impl Into<Arc<[Color]>>) -> Self {
        self.colors = colors.into();
        self
    }

    pub(crate) fn timing(&self) -> Timing {
        Timing {
            rate: self.rate,
            burst: self.burst,
            burst_every: self.burst_every,
            delay: self.delay,
            duration: self.duration,
            looping: self.looping,
        }
    }
}

/// A 2D particle pool component, paired with a
/// [`d2::Transform`](crate::d2::Transform).
///
/// The engine advances it after the frame systems (the end of
/// [`Phase::Animate`](crate::game::Phase::Animate),
/// [`Systems::UPDATE_PARTICLES`](crate::game::Systems::UPDATE_PARTICLES)) and
/// draws it with the sprites
/// ([`Systems::DRAW_PARTICLES`](crate::game::Systems::DRAW_PARTICLES)): one
/// sprite per particle at the emitter's `z`, so particles sort with sprites
/// and tilemaps by `z`, and an emitter's particles keep their spawn order.
/// `run_headless` skips this visual frame phase (unless
/// [`Game::headless_frames`](crate::game::Game::headless_frames) is on).
/// Cloning copies the live particles and RNG state. Capped emission is
/// discarded.
/// ```
/// use ponko::prelude::*;
/// let mut world = World::new();
/// world.spawn((ponko::d2::Transform::default(), ponko::d2::ParticleEmitter::default()));
/// ```
#[derive(Debug, Component)]
pub struct ParticleEmitter2D {
    pub(crate) settings: ParticleSettings2D,
    pub(crate) particles: Vec<Particle<Vec2>>,
    rng: Rng,
    emission: Emission,
    /// Seconds it ran, for the swirls.
    clock: f64,
}

impl Clone for ParticleEmitter2D {
    fn clone(&self) -> Self {
        let mut particles = Vec::with_capacity(self.settings.max_particles);
        particles.extend_from_slice(&self.particles);
        Self {
            settings: self.settings.clone(),
            particles,
            rng: self.rng.clone(),
            emission: self.emission.clone(),
            clock: self.clock,
        }
    }
}

impl Default for ParticleEmitter2D {
    fn default() -> Self {
        Self::new(ParticleSettings2D::default())
    }
}

impl ParticleEmitter2D {
    /// Allocates the entire particle pool (`max_particles` slots, 44 bytes
    /// each) up front, so emitting never allocates.
    ///
    /// # Panics
    ///
    /// For invalid settings: a non-finite number, an unordered range, a
    /// lifetime that is not positive, a negative speed, size, rate or drag, a
    /// duration that is not positive, a non-finite shape or `z`, or a
    /// sprite-sheet grid with a zero side.
    ///
    /// ```
    /// use ponko::d2::{ParticleEmitter, ParticleSettings};
    /// let e = ParticleEmitter::new(ParticleSettings::default().with_max_particles(64));
    /// assert_eq!(e.live_count(), 0);
    /// ```
    #[track_caller]
    pub fn new(settings: ParticleSettings2D) -> Self {
        Self::check(&settings).or_panic();
        let s = &settings;
        Self {
            particles: Vec::with_capacity(s.max_particles),
            rng: Rng::new(s.seed),
            emission: Emission::new(),
            clock: 0.0,
            settings,
        }
    }

    /// Why [`new`](Self::new) would panic for `s`, if it would.
    pub(crate) fn check(s: &ParticleSettings2D) -> Result<(), &'static str> {
        validate(
            [s.lifetime, s.speed, s.size, s.rotation, s.spin],
            &s.timing(),
            s.drag,
            s.stretch,
            s.gravity.is_finite(),
            s.sheet,
        )?;
        let shape_ok = match s.shape {
            ParticleShape2D::Circle { radius } => radius.is_finite(),
            ParticleShape2D::Cone { angle } => angle.is_finite(),
            ParticleShape2D::Rect { size } => size.is_finite(),
            ParticleShape2D::Point => true,
        };
        if !shape_ok {
            return Err("invalid particle shape");
        }
        if let ParticleDirection2D::Axis(axis) = s.direction
            && !(axis.is_finite() && axis != Vec2::ZERO)
        {
            return Err("particle direction axis must be finite and not zero; \
                        use ParticleDirection::Shape for the shape's own direction");
        }
        let t = &s.turbulence;
        if !(t.strength.is_finite() && t.strength >= 0.0 && t.size.is_finite() && t.size > 0.0 && t.scroll.is_finite())
        {
            return Err("particle turbulence must be finite, its strength not negative and its size above 0");
        }
        if !s.z.is_finite() {
            return Err("particle z must be finite");
        }
        Ok(())
    }

    /// Queues particles for the next frame, capped at the pool size; works after a one-shot ends.
    /// ```
    /// let mut e = ponko::d2::ParticleEmitter::default();
    /// e.burst(20);
    /// ```
    pub fn burst(&mut self, count: usize) {
        self.emission.burst(count, self.settings.max_particles);
    }

    /// Ends the emission: the rate and the waiting bursts stop, the living
    /// particles finish. A later [`burst`](Self::burst) still works.
    ///
    /// ```
    /// use ponko::d2::{ParticleEmitter, ParticleSettings};
    /// let mut fire = ParticleEmitter::new(ParticleSettings::default());
    /// assert!(!fire.is_finished()); // it loops
    /// fire.stop();
    /// assert!(fire.is_finished()); // and had no particle yet
    /// ```
    pub fn stop(&mut self) {
        self.emission.stop();
    }

    /// Whether the effect is over: nothing more is emitted by itself (it
    /// doesn't loop or was [stopped](Self::stop), or its rate is 0), no
    /// burst is waiting and no particle is alive.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        let s = &self.settings;
        self.particles.is_empty() && self.emission.is_over(&s.timing())
    }

    /// Despawns the entity, with its children, once the effect is over: when
    /// it has emitted something, emits no more by itself, and the last
    /// particle had its time. An emitter that loops goes some time after
    /// [`stop`](Self::stop). For an effect that plays once
    /// [`Ctx::play_effect`](crate::ctx::Ctx::play_effect) is shorter.
    ///
    /// The simulation counts that time, so the entity goes in the same tick
    /// on every machine, and in a run without a window too.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::d2::{ParticleEmitter, ParticleSettings, Transform};
    ///
    /// let puff = ParticleSettings::default().with_rate(0.0).with_burst(12).with_lifetime(0.3, 0.6);
    /// let world = Game::new("t", 1, 1).run_headless_with(60, move |ctx| {
    ///     ctx.world.spawn((Transform::default(), ParticleEmitter::new(puff).then_despawn()));
    /// });
    /// assert_eq!(world.len(), 0);
    /// ```
    #[must_use]
    pub fn then_despawn(mut self) -> Self {
        self.emission.then_despawn = true;
        self
    }

    /// An emitter for [`Ctx::play_effect`](crate::ctx::Ctx::play_effect),
    /// with its particles in `pool`.
    pub(crate) fn effect(settings: &ParticleSettings2D, seed: u64, pool: Vec<Particle<Vec2>>) -> Self {
        let mut settings = settings.clone();
        settings.looping = false;
        Self {
            particles: pool,
            rng: Rng::new(settings.seed ^ seed),
            emission: Emission::new().despawning(),
            clock: 0.0,
            settings,
        }
    }

    /// Whether [`then_despawn`](Self::then_despawn) was asked for.
    pub(crate) fn then_despawns(&self) -> bool {
        self.emission.then_despawn
    }

    /// Whether the entity is to go, one simulation tick of `dt` seconds on.
    pub(crate) fn ends(&mut self, dt: f64) -> bool {
        let s = &self.settings;
        self.emission.then_despawn && self.emission.tick(dt, &s.timing(), s.lifetime.1)
    }

    /// Where the living particles are, in the coordinates of the emitter's
    /// [`space`](ParticleSettings2D::space).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::d2::{ParticleEmitter, ParticleSettings, Transform};
    /// let mut e = ParticleEmitter::new(ParticleSettings::default().with_rate(0.0).with_burst(5));
    /// e.update(0.0, &Transform::default());
    /// assert!(e.positions().all(|at| at == Vec2::ZERO));
    /// ```
    pub fn positions(&self) -> impl Iterator<Item = Vec2> + '_ {
        self.particles.iter().map(|p| p.position)
    }

    /// Seconds it has run. 0 for one that is new, and an emitter that was
    /// put in the place of another begins at 0 again.
    #[must_use]
    pub fn elapsed(&self) -> f64 {
        self.clock
    }

    /// Number of currently living particles.
    /// ```
    /// assert_eq!(ponko::d2::ParticleEmitter::default().live_count(), 0);
    /// ```
    #[must_use]
    pub fn live_count(&self) -> usize {
        self.particles.len()
    }

    /// The settings the emitter was made with.
    /// ```
    /// let e = ponko::d2::ParticleEmitter::default();
    /// assert_eq!(e.settings().max_particles, 1024);
    /// ```
    #[must_use]
    pub fn settings(&self) -> &ParticleSettings2D {
        &self.settings
    }

    /// Advances the pool by `dt` seconds: existing particles age and move,
    /// expired ones go, then this frame's rate and bursts spawn at
    /// `transform`. The engine calls it every frame; call it yourself to
    /// step an emitter by hand (tests, previews, a removed
    /// `UPDATE_PARTICLES`). A negative or nonfinite `dt` does nothing.
    /// ```
    /// use ponko::d2::{ParticleEmitter, ParticleSettings, Transform};
    /// let mut e = ParticleEmitter::new(ParticleSettings::default().with_rate(0.0).with_burst(5));
    /// e.update(0.0, &Transform::default());
    /// assert_eq!(e.live_count(), 5);
    /// ```
    pub fn update(&mut self, dt: f32, transform: &Transform2D) {
        if !dt.is_finite() || dt < 0.0 {
            return;
        }
        if self.settings.prewarm && self.settings.looping && self.emission.is_new() {
            let (steps, step) = warm_up(self.settings.delay + self.settings.lifetime.1);
            for _ in 0..steps {
                self.step(step, transform);
            }
        }
        self.step(dt, transform);
    }

    /// Adds one particle that starts as `particle` says, now; false if the
    /// pool is full, or for one that couldn't be seen.
    pub fn emit(&mut self, particle: ParticleSpawn<Vec2>) -> bool {
        let finite = particle.position.is_finite() && particle.velocity.is_finite();
        let born = particle.born(&mut self.rng, self.settings.size, finite);
        let Some(born) = born.filter(|_| self.particles.len() < self.settings.max_particles) else {
            return false;
        };
        self.particles.push(born);
        // An effect that goes when it is over waits for it.
        self.emission.emitted();
        true
    }

    fn step(&mut self, dt: f32, transform: &Transform2D) {
        let s = &self.settings;
        advance(&mut self.particles, dt, s.gravity, s.drag, &s.speed_over_life);
        self.clock += f64::from(dt);
        let turbulence = &s.turbulence;
        if turbulence.strength > 0.0 {
            // The swirls change while they stay: a slice through ones that
            // move through the screen.
            let scroll = turbulence.scroll.extend(turbulence.size * 0.3);
            let field = Field::new(1.0 / turbulence.size, scroll, self.clock, s.seed);
            let push = turbulence.strength * dt;
            for p in &mut self.particles {
                p.position += field.sample(p.position.extend(0.0)).truncate() * push;
            }
        }
        let free = s.max_particles - self.particles.len();
        let count = self.emission.take(dt, &s.timing(), free);
        let turn = Vec2::from_angle(transform.rotation);
        for _ in 0..count {
            let (position, shape) = spawn_shape2d(s.shape, &mut self.rng);
            let direction = match s.direction {
                ParticleDirection2D::Shape => shape,
                ParticleDirection2D::Axis(axis) => axis.normalize_or(shape),
                ParticleDirection2D::Random => Vec2::from_angle(self.rng.angle()),
                ParticleDirection2D::Outward => position.normalize_or(shape),
            };
            let velocity = direction * self.rng.range(s.speed.0, s.speed.1);
            let (position, velocity) = match s.space {
                ParticleSpace::World => (
                    transform.position + turn.rotate(position * transform.scale),
                    turn.rotate(velocity),
                ),
                ParticleSpace::Local => (position, velocity),
            };
            self.particles.push(Particle {
                position,
                velocity,
                age: 0.0,
                lifetime: self.rng.range(s.lifetime.0, s.lifetime.1),
                size: self.rng.range(s.size.0, s.size.1),
                rotation: self.rng.range(s.rotation.0, s.rotation.1),
                spin: self.rng.range(s.spin.0, s.spin.1),
                tint: tint(&s.colors, &mut self.rng),
                salt: 0,
            });
        }
    }

    /// The texture drawn and the batch style key (`sprite_material`).
    pub(crate) fn look(&self, white: Texture) -> (Texture, u32) {
        let s = &self.settings;
        (
            s.texture.unwrap_or(white),
            crate::sprite_material::style_key(s.blend, s.material),
        )
    }

    /// Calls `out` with each living particle as a sprite, in spawn order.
    pub(crate) fn for_each_sprite(
        &self,
        resized: &crate::texture::Resized,
        transform: &Transform2D,
        mut out: impl FnMut(crate::render::batch::SpriteInstance),
    ) {
        use crate::render::batch::{SpriteInstance, uv_region};
        let s = &self.settings;
        let (columns, rows) = s.sheet;
        let frame_uv = [1.0 / columns as f32, 1.0 / rows as f32];
        // Height over width of one frame; square without an image.
        let aspect = match s.texture {
            Some(t) => {
                let frame = resized.now(t).size() * Vec2::new(frame_uv[0], frame_uv[1]);
                if frame.x > 0.0 { frame.y / frame.x } else { 1.0 }
            }
            None => 1.0,
        };
        let local = s.space == ParticleSpace::Local;
        let turn = Vec2::from_angle(transform.rotation);
        let scale = if local {
            transform.scale.abs().max_element()
        } else {
            1.0
        };
        let spin = if local { transform.rotation } else { 0.0 };
        let animated = columns * rows > 1;
        for p in &self.particles {
            let age = p.age / p.lifetime;
            let position = if local {
                transform.position + turn.rotate(p.position * transform.scale)
            } else {
                p.position
            };
            let width = (p.size * s.size_over_life.sample(age) * scale).max(0.0);
            let mut color = s.color_over_life.sample(age);
            if p.tint != [255; 4] {
                let [r, g, b, a] = p.tint.map(|part| f32::from(part) / 255.0);
                color = Color::rgba(color.r * r, color.g * g, color.b * b, color.a * a);
            }
            let (mut height, mut angle) = (width * aspect, p.rotation + spin);
            let way = p.velocity * s.speed_over_life.sample(age);
            if s.stretch > 0.0 && way != Vec2::ZERO {
                height += way.length() * s.stretch * scale;
                angle = way.to_angle() + std::f32::consts::FRAC_PI_2 + spin;
            }
            let mut sprite = SpriteInstance::new(position.into(), [width, height], [0.5, 0.5], angle, color.to_rgba8());
            if animated {
                let frame = sheet_frame(age, s.sheet);
                let min = [
                    (frame % columns) as f32 * frame_uv[0],
                    (frame / columns) as f32 * frame_uv[1],
                ];
                sprite = sprite.with_uv(uv_region(min, frame_uv));
            }
            out(sprite);
        }
    }
}

/// How many steps of how many seconds make up for `seconds` that passed.
pub(crate) fn warm_up(seconds: f32) -> (u32, f32) {
    let steps = (seconds * 30.0).ceil().clamp(1.0, 300.0);
    (steps as u32, seconds / steps)
}

/// A start position and unit direction for `shape`.
fn spawn_shape2d(shape: ParticleShape2D, rng: &mut Rng) -> (Vec2, Vec2) {
    const UP: Vec2 = Vec2::NEG_Y;
    match shape {
        ParticleShape2D::Point => (Vec2::ZERO, UP),
        ParticleShape2D::Circle { radius } => {
            let d = Vec2::from_angle(rng.angle());
            (d * radius.max(0.0) * rng.f32().sqrt(), d)
        }
        ParticleShape2D::Cone { angle } => {
            let a = angle.clamp(0.0, std::f32::consts::PI);
            (Vec2::ZERO, Vec2::from_angle(rng.range(-a, a)).rotate(UP))
        }
        ParticleShape2D::Rect { size } => (Vec2::new(rng.range(-0.5, 0.5), rng.range(-0.5, 0.5)) * size.abs(), UP),
    }
}

impl crate::ctx::Ctx {
    /// Advances every 2D emitter by `dt` (on all cores when there are many).
    pub(crate) fn update_particles2d(&mut self, passed: Passed) {
        self.world
            .query::<(&mut ParticleEmitter2D, &Transform2D, Option<&RealTime>)>()
            .par_for_each(|(emitter, transform, real)| emitter.update(passed.of(real), transform));
    }

    /// Adds every 2D emitter's particles to this frame's sprites.
    pub(crate) fn draw_particles2d(&mut self) {
        let mut emitters = self
            .world
            .query::<(&ParticleEmitter2D, &Transform2D, Option<&crate::sprite_mask::Masked>)>()
            .filter::<ponko_ecs::Without<crate::hierarchy::Hidden>>();
        if emitters.count() == 0 {
            return;
        }
        let white = self.gfx.white_texture();
        let (draw_list, resized) = (&mut self.gfx.draw_list, &self.gfx.resized);
        emitters.for_each(|(emitter, transform, masked)| {
            if emitter.particles.is_empty() {
                return;
            }
            draw_list.set_mask(masked.map_or(0, |m| m.chain));
            let (texture, style) = emitter.look(white);
            let z = emitter.settings.z;
            emitter.for_each_sprite(resized, transform, |sprite| {
                draw_list.push_styled(texture.id, style, z, sprite);
            });
        });
        draw_list.set_mask(0);
    }

    /// One frame of 2D particles without a GPU, for `ponko_bench`: advances
    /// every emitter by `dt`, draws them as `draw_particles` does, orders
    /// and batches the sprites as the renderer does, and forgets them.
    /// Returns the sprites and batches. Unstable (`bench-internals`).
    #[doc(hidden)]
    #[cfg(feature = "bench-internals")]
    pub fn bench_particle2d_frame(&mut self, dt: f32) -> (usize, usize) {
        self.update_particles2d(Passed::all(dt));
        self.draw_particles2d();
        let (sprites, batches) = self.gfx.draw_list.finish();
        let counts = (sprites.len(), batches.len());
        self.gfx.draw_list.clear();
        counts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emitter() -> ParticleEmitter2D {
        ParticleEmitter2D::new(ParticleSettings2D {
            rate: 10.0,
            lifetime: (1.0, 1.0),
            ..Default::default()
        })
    }

    #[test]
    fn emission_counts_rate_bursts_and_one_shot_end() {
        let once = ParticleSettings2D::default()
            .with_rate(20.0)
            .with_burst(2)
            .with_duration(0.25)
            .with_looping(false)
            .timing();
        let mut e = Emission::new();
        assert_eq!(e.take(0.5, &once, 100), 7);
        assert_eq!(e.take(0.5, &once, 100), 0);
        assert!(e.is_over(&once));
        e.burst(3, 100);
        assert_eq!(e.take(0.0, &once, 100), 3);
        let idle = ParticleSettings2D::default().with_rate(0.0).timing();
        e.burst(usize::MAX, 10);
        assert_eq!(e.take(0.0, &idle, 4), 4);
    }

    #[test]
    fn a_delayed_burst_comes_again_until_the_end() {
        let puffs = ParticleSettings2D::default()
            .with_rate(0.0)
            .with_burst(5)
            .with_burst_every(0.5)
            .with_delay(1.0)
            .with_duration(1.2)
            .with_looping(false)
            .timing();
        let mut e = Emission::new();
        let counts: Vec<usize> = (0..12).map(|_| e.take(0.25, &puffs, 100)).collect();
        // After 1, 1.5 and 2 seconds; 2.5 is past the end.
        assert_eq!(counts, [0, 0, 0, 5, 0, 5, 0, 5, 0, 0, 0, 0]);
        assert!(e.is_over(&puffs));
        assert_eq!(puffs.needed(0.6, 100), 5 * 3 + 2);
    }

    #[test]
    fn single_particles_start_as_asked_and_respect_the_limit() {
        let settings = ParticleSettings2D::default().with_rate(0.0).with_max_particles(1);
        let mut e = ParticleEmitter2D::new(settings.with_gravity(Vec2::ZERO));
        let shell = ParticleSpawn::at(Vec2::new(5.0, 6.0))
            .with_velocity(Vec2::X)
            .with_size(3.0)
            .with_spin(2.0);
        assert!(!e.emit(shell.with_lifetime(0.0)), "it would never be seen");
        assert!(e.emit(shell));
        assert!(!e.emit(shell), "the pool is full");
        e.update(0.5, &Transform2D::default());
        let p = e.particles[0];
        assert_eq!((p.position, p.size, p.rotation), (Vec2::new(5.5, 6.0), 3.0, 1.0));
    }

    #[test]
    fn a_prewarmed_emitter_is_full_at_once() {
        let settings = ParticleSettings2D::default().with_rate(50.0).with_lifetime(1.0, 1.0);
        let mut e = ParticleEmitter2D::new(settings.with_prewarm(true));
        e.update(0.0, &Transform2D::default());
        assert!(e.live_count() >= 45, "{}", e.live_count());
    }

    #[test]
    fn sheet_frames_advance_row_major_and_clamp() {
        assert_eq!(sheet_frame(0.0, (2, 2)), 0);
        assert_eq!(sheet_frame(0.5, (2, 2)), 2);
        assert_eq!(sheet_frame(1.0, (2, 2)), 3);
        assert_eq!(sheet_frame(-1.0, (2, 2)), 0);
    }

    #[test]
    fn rate_bursts_and_cap() {
        let mut e = emitter();
        let t = Transform2D::default();
        for _ in 0..5 {
            e.update(0.1, &t);
        }
        assert_eq!(e.live_count(), 5);
        e.burst(3);
        e.update(0.0, &t);
        assert_eq!(e.live_count(), 8);
        e.burst(usize::MAX);
        e.update(0.0, &t);
        assert_eq!(e.live_count(), e.settings.max_particles);
    }

    #[test]
    fn expired_particles_free_the_pool_without_reallocating() {
        let mut e = emitter();
        e.settings.rate = 0.0;
        let capacity = e.particles.capacity();
        e.burst(4);
        e.update(0.0, &Transform2D::default());
        e.update(1.0, &Transform2D::default());
        assert_eq!(e.live_count(), 0);
        e.burst(4);
        e.update(0.0, &Transform2D::default());
        assert_eq!(e.live_count(), 4);
        assert_eq!(e.particles.capacity(), capacity);
    }

    #[test]
    fn equal_seeds_repeat_and_other_seeds_differ() {
        let mut a = emitter();
        let mut b = emitter();
        for _ in 0..9 {
            a.update(0.1, &Transform2D::default());
            b.update(0.1, &Transform2D::default());
        }
        assert_eq!(a.particles, b.particles);
        let mut c = ParticleEmitter2D::new(ParticleSettings2D {
            seed: 91,
            shape: ParticleShape2D::Cone { angle: 1.0 },
            ..a.settings.clone()
        });
        let mut d = ParticleEmitter2D::new(ParticleSettings2D {
            shape: ParticleShape2D::Cone { angle: 1.0 },
            ..a.settings.clone()
        });
        c.update(0.9, &Transform2D::default());
        d.update(0.9, &Transform2D::default());
        assert_ne!(c.particles[0].velocity, d.particles[0].velocity);
    }

    #[test]
    fn gravity_and_drag_move_particles_down_and_slow_them() {
        let mut e = ParticleEmitter2D::new(ParticleSettings2D {
            rate: 0.0,
            burst: 1,
            speed: (0.0, 0.0),
            lifetime: (10.0, 10.0),
            gravity: Vec2::new(0.0, 100.0),
            ..Default::default()
        });
        e.update(0.0, &Transform2D::default());
        e.update(0.5, &Transform2D::default());
        let p = e.particles[0];
        assert_eq!(p.velocity, Vec2::new(0.0, 50.0));
        assert!(p.position.y > 0.0, "positive y falls (y down)");
        let mut dragged = ParticleEmitter2D::new(ParticleSettings2D {
            drag: 2.0,
            ..e.settings.clone()
        });
        dragged.update(0.0, &Transform2D::default());
        dragged.update(0.5, &Transform2D::default());
        assert!(dragged.particles[0].velocity.y < p.velocity.y);
    }

    #[test]
    fn shapes_obey_area_and_direction() {
        let mut rng = Rng::new(8);
        for _ in 0..200 {
            let (p, d) = spawn_shape2d(ParticleShape2D::Circle { radius: 2.0 }, &mut rng);
            assert!(p.length() <= 2.0 + 1e-5 && (d.length() - 1.0).abs() < 1e-5);
            let (p, d) = spawn_shape2d(ParticleShape2D::Cone { angle: 0.3 }, &mut rng);
            assert_eq!(p, Vec2::ZERO);
            assert!(d.dot(Vec2::NEG_Y) >= 0.3f32.cos() - 1e-5, "{d}");
            let (p, d) = spawn_shape2d(
                ParticleShape2D::Rect {
                    size: Vec2::new(2.0, -6.0),
                },
                &mut rng,
            );
            assert!(p.abs().cmple(Vec2::new(1.0, 3.0)).all());
            assert_eq!(d, Vec2::NEG_Y);
        }
        assert_eq!(
            spawn_shape2d(ParticleShape2D::Point, &mut rng),
            (Vec2::ZERO, Vec2::NEG_Y)
        );
    }

    #[test]
    fn world_particles_stay_put_and_local_ones_follow_the_emitter() {
        let settings = ParticleSettings2D {
            rate: 0.0,
            burst: 1,
            speed: (0.0, 0.0),
            gravity: Vec2::ZERO,
            size: (2.0, 2.0),
            ..Default::default()
        };
        let mut world = ParticleEmitter2D::new(settings.clone());
        let mut local = ParticleEmitter2D::new(settings.with_space(ParticleSpace::Local));
        let at = Transform2D::at(Vec2::new(10.0, 20.0));
        world.update(0.0, &at);
        local.update(0.0, &at);
        let moved = Transform2D::at(Vec2::new(100.0, 50.0)).scaled(3.0);
        let mut sprites = Vec::new();
        world.for_each_sprite(&Default::default(), &moved, |s| sprites.push(s));
        local.for_each_sprite(&Default::default(), &moved, |s| sprites.push(s));
        assert_eq!(sprites[0].pos, [10.0, 20.0]);
        assert_eq!(sprites[0].size, [2.0, 2.0]);
        assert_eq!(sprites[1].pos, [100.0, 50.0]);
        assert_eq!(sprites[1].size, [6.0, 6.0], "local particles scale with the emitter");
    }

    #[test]
    fn world_spawns_turn_with_the_emitter() {
        let mut e = ParticleEmitter2D::new(ParticleSettings2D {
            rate: 0.0,
            burst: 1,
            speed: (10.0, 10.0),
            ..Default::default()
        });
        // A quarter turn clockwise: up becomes right.
        e.update(0.0, &Transform2D::default().rotated(std::f32::consts::FRAC_PI_2));
        let v = e.particles[0].velocity;
        assert!((v - Vec2::new(10.0, 0.0)).length() < 1e-4, "{v}");
    }

    #[test]
    fn curves_gradients_and_sheets_shape_the_sprites() {
        let sheet = Texture::new(3, 64, 32);
        let mut e = ParticleEmitter2D::new(ParticleSettings2D {
            rate: 0.0,
            burst: 1,
            lifetime: (1.0, 1.0),
            size: (10.0, 10.0),
            size_over_life: ParticleCurve::new(vec![(0.0, 1.0), (1.0, 0.0)]),
            color_over_life: ParticleGradient::new(vec![(0.0, Color::WHITE), (1.0, Color::BLACK)]),
            texture: Some(sheet),
            sheet: (2, 1),
            ..Default::default()
        });
        e.update(0.0, &Transform2D::default());
        e.update(0.5, &Transform2D::default());
        let mut sprites = Vec::new();
        e.for_each_sprite(&Default::default(), &Transform2D::default(), |s| sprites.push(s));
        let s = sprites[0];
        assert_eq!(s.size, [5.0, 5.0], "half size at half life; frames are 32x32");
        assert_eq!(s.color[0], Color::rgb(0.5, 0.5, 0.5).to_rgba8()[0]);
        assert_eq!(
            s.uv,
            crate::render::batch::uv_region([0.5, 0.0], [0.5, 1.0]),
            "second frame"
        );
    }

    #[test]
    fn looks_follow_texture_blend_and_material() {
        let white = Texture::new(0, 1, 1);
        let plain = ParticleEmitter2D::default();
        assert_eq!(plain.look(white), (white, 0));
        let image = Texture::new(5, 8, 8);
        let glow = ParticleEmitter2D::new(
            ParticleSettings2D::default()
                .with_texture(image)
                .with_blend(BlendMode::Additive),
        );
        assert_eq!(glow.look(white), (image, BlendMode::Additive as u32));
    }

    #[test]
    fn zero_capacity_and_invalid_dt_are_harmless() {
        let mut e = ParticleEmitter2D::new(ParticleSettings2D {
            max_particles: 0,
            burst: usize::MAX,
            ..Default::default()
        });
        for dt in [0.0, 1.0, -1.0, f32::NAN, f32::INFINITY] {
            e.update(dt, &Transform2D::default());
        }
        assert_eq!(e.live_count(), 0);
    }

    #[test]
    fn clones_keep_particles_and_capacity() {
        let mut e = emitter();
        e.burst(3);
        e.update(0.0, &Transform2D::default());
        let c = e.clone();
        assert_eq!(c.particles, e.particles);
        assert!(c.particles.capacity() >= e.settings.max_particles);
    }

    #[test]
    fn drawn_particles_sort_with_sprites_by_z_and_batch_by_blend() {
        let mut ctx = crate::ctx::Ctx::new(1.0 / 60.0, Vec2::ZERO);
        ctx.set_headless(true);
        let crab = ctx.gfx.create_texture(2, 2, &[255; 16]);
        ctx.world
            .spawn((Transform2D::default(), crate::d2::Sprite::new(crab).with_z(1.0)));
        let sparks = |z: f32, blend: BlendMode| {
            let mut e = ParticleEmitter2D::new(
                ParticleSettings2D::default()
                    .with_rate(0.0)
                    .with_burst(3)
                    .with_z(z)
                    .with_blend(blend),
            );
            e.update(0.0, &Transform2D::default());
            e
        };
        ctx.world
            .spawn((Transform2D::default(), sparks(2.0, BlendMode::Additive)));
        ctx.world.spawn((Transform2D::default(), sparks(0.0, BlendMode::Alpha)));
        ctx.draw_world_sprites();
        ctx.draw_particles2d();
        let white = ctx.gfx.white_texture();
        let (sprites, batches) = ctx.gfx.draw_list.finish();
        assert_eq!(sprites.len(), 7, "one sprite and six particles");
        let looks: Vec<_> = batches
            .iter()
            .map(|b| (b.texture, b.material, b.end - b.start))
            .collect();
        assert_eq!(
            looks,
            [
                (white.id, 0, 3),
                (crab.id, 0, 1),
                (white.id, BlendMode::Additive as u32, 3)
            ],
            "below the sprite, the sprite, then the additive sparks on top"
        );
    }

    #[test]
    fn headless_frames_advance_and_draw_particles() {
        let mut world = crate::game::Game::new("particles 2d", 64, 64)
            .headless_frames(true)
            .run_headless_with(3, |ctx| {
                ctx.world.spawn((
                    Transform2D::default(),
                    ParticleEmitter2D::new(ParticleSettings2D::default().with_rate(0.0).with_burst(5)),
                ));
            });
        let mut live = 0;
        world.query::<&ParticleEmitter2D>().for_each(|e| live += e.live_count());
        assert_eq!(live, 5);
    }

    #[test]
    fn removing_update_particles_freezes_emitters() {
        let mut world = crate::game::Game::new("particles 2d", 64, 64)
            .headless_frames(true)
            .remove(crate::game::Systems::UPDATE_PARTICLES)
            .run_headless_with(3, |ctx| {
                ctx.world.spawn((
                    Transform2D::default(),
                    ParticleEmitter2D::new(ParticleSettings2D::default().with_burst(5)),
                ));
            });
        let mut live = 0;
        world.query::<&ParticleEmitter2D>().for_each(|e| live += e.live_count());
        assert_eq!(live, 0);
    }

    /// Adding a settings field breaks this on purpose: give it to the
    /// reflected JSON too, and to the C API (which has none of those after
    /// `seed` yet: `PonkoParticleSettings2D`, crates/ponko_ffi).
    #[test]
    fn the_json_mirrors_every_settings_field() {
        let ParticleSettings2D {
            rate: _,
            burst: _,
            duration: _,
            looping: _,
            lifetime: _,
            speed: _,
            shape: _,
            gravity: _,
            drag: _,
            size: _,
            rotation: _,
            size_over_life: _,
            color_over_life: _,
            texture: _,
            sheet: _,
            blend: _,
            material: _,
            z: _,
            max_particles: _,
            space: _,
            seed: _,
            direction: _,
            turbulence: _,
            delay: _,
            burst_every: _,
            prewarm: _,
            spin: _,
            speed_over_life: _,
            stretch: _,
            colors: _,
        } = ParticleSettings2D::default();
    }

    #[test]
    #[should_panic(expected = "particle ranges must be finite and ordered")]
    fn unordered_ranges_are_rejected() {
        ParticleEmitter2D::new(ParticleSettings2D::default().with_lifetime(2.0, 1.0));
    }

    #[test]
    #[should_panic(expected = "invalid particle sheet")]
    fn empty_sheets_are_rejected() {
        ParticleEmitter2D::new(ParticleSettings2D::default().with_sheet(0, 1));
    }

    #[test]
    #[should_panic(expected = "particle keys")]
    fn unordered_curve_keys_are_rejected() {
        ParticleCurve::new(vec![(1.0, 1.0), (0.0, 0.0)]);
    }
}
