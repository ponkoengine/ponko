//! CPU particle pools and lifetime curves. Pools retain their storage between frames.
use super::{Camera3D, Transform3D, linear};
use crate::color::Color;
use crate::error::OrPanic as _;
use crate::particle_noise::{Field, unit_vector};
use crate::particles2d::warm_up;
use crate::render::{InstanceBatch, InstanceBatchOptions, Mesh};
use crate::{random::Rng, texture::Texture};
use glam::{Mat4, Quat, Vec3};
use ponko_base::particles::{
    Emission, ParticleCurve, ParticleGradient, ParticleSpace as ParticleSpace3D, ParticleSpawn, Timing, advance,
    sheet_frame, tint, validate,
};
use ponko_ecs::{Component, World};
use std::sync::Arc;

/// Emission volume in the entity's coordinates; cone directions point along +Y.
/// ```
/// use ponko::prelude::*;
/// let shape = ponko::d3::ParticleShape::Cone { angle: 0.4 };
/// # let _ = shape;
/// ```
#[derive(Debug, Clone, Copy, Default)]
#[non_exhaustive]
pub enum ParticleShape3D {
    /// Origin, with velocity along +Y.
    #[default]
    Point,
    /// Uniform volume, with outward velocity. Negative radii become zero.
    Sphere {
        /// Radius in local units.
        radius: f32,
    },
    /// Origin, with directions uniformly distributed inside the cone.
    Cone {
        /// Half angle in radians, clamped to 0..=pi.
        angle: f32,
    },
    /// Uniform box volume, with velocity along +Y.
    Box {
        /// Width, height and depth in local units (absolute values are used).
        size: Vec3,
    },
}
/// Which way particles start moving, independent of the [`ParticleShape3D`]
/// they spawn from. Directions are in the entity's coordinates (turned into
/// the world's with the entity's rotation in world space), like the shape's.
/// ```
/// use ponko::prelude::*;
/// // Dust that starts anywhere in a room and drifts any way.
/// let settings = ponko::d3::ParticleSettings::default()
///     .with_shape(ponko::d3::ParticleShape::Box { size: Vec3::splat(10.0) })
///     .with_direction(ponko::d3::ParticleDirection::Random);
/// # let _ = settings;
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub enum ParticleDirection3D {
    /// The shape's own direction: +Y for a point or box, outward from the
    /// centre for a sphere, inside the cone for a cone.
    #[default]
    Shape,
    /// Every particle along this axis (any length but zero: it is
    /// normalized), for example `Vec3::NEG_Y` for snow.
    Axis(Vec3),
    /// Any direction, every one equally likely.
    Random,
    /// Away from the entity's origin, through the spot the particle spawned
    /// at. A particle that spawns at the origin itself (a point or cone
    /// shape) takes the shape's direction, so `Outward` changes nothing
    /// there.
    Outward,
}

/// A wander that bends the particles' paths: a smooth noise field, fixed in
/// space, moves each particle sideways as it passes through, so particles
/// that start together drift apart and none fly dead straight. Off by
/// default (`strength` 0: no cost, no change).
///
/// The field is a vector gradient noise (components in -1..=1) of the
/// particle's position (in world space for world-space particles, in the
/// entity's for local ones), which makes a particle's extra velocity at most
/// `strength` along each axis: after `t` seconds it is at most
/// `strength * t` off along each axis from where it would have been. The
/// emitter's seed picks the field, so equal seeds give equal particles.
/// ```
/// use ponko::prelude::*;
/// let wander = ponko::d3::ParticleTurbulence::new(0.5, 0.8).with_scroll(Vec3::new(0.3, 0.0, 0.0));
/// let settings = ponko::d3::ParticleSettings::default().with_turbulence(wander);
/// assert_eq!(settings.turbulence.strength, 0.5);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct ParticleTurbulence3D {
    /// The fastest the field moves a particle, in units per second along
    /// each axis. 0 (the default) switches turbulence off. Not negative.
    pub strength: f32,
    /// How finely the field varies, in features per world unit: 1 changes
    /// over about a unit, 0.1 over about ten. 0 makes the field the same
    /// everywhere. Not negative. Default 1.
    pub frequency: f32,
    /// How fast the field drifts through space, in world units per second
    /// (a wind the pattern rides on). Zero (the default) keeps it still; it
    /// then still bends paths, but the same spot always pushes the same way.
    pub scroll: Vec3,
}
impl Default for ParticleTurbulence3D {
    fn default() -> Self {
        Self {
            strength: 0.0,
            frequency: 1.0,
            scroll: Vec3::ZERO,
        }
    }
}
impl ParticleTurbulence3D {
    /// Turbulence of `strength` (units per second) over features about
    /// `1 / frequency` units wide, with a still field.
    ///
    /// ```
    /// let t = ponko::d3::ParticleTurbulence::new(2.0, 0.5);
    /// assert_eq!((t.strength, t.frequency), (2.0, 0.5));
    /// ```
    #[must_use]
    pub fn new(strength: f32, frequency: f32) -> Self {
        Self {
            strength,
            frequency,
            ..Self::default()
        }
    }

    /// Sets [`scroll`](Self::scroll): world units per second the field drifts.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let t = ponko::d3::ParticleTurbulence::new(1.0, 1.0).with_scroll(Vec3::X);
    /// assert_eq!(t.scroll, Vec3::X);
    /// ```
    #[must_use]
    pub fn with_scroll(mut self, scroll: Vec3) -> Self {
        self.scroll = scroll;
        self
    }

    /// The same, with every number made usable: non-finite counts as 0 and
    /// negative strength and frequency as 0.
    fn sanitized(self) -> Self {
        let clean = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        Self {
            strength: clean(self.strength),
            frequency: clean(self.frequency),
            scroll: finite_vec(self.scroll),
        }
    }
}
/// `v` with every non-finite component replaced by 0.
fn finite_vec(v: Vec3) -> Vec3 {
    Vec3::new(
        if v.x.is_finite() { v.x } else { 0.0 },
        if v.y.is_finite() { v.y } else { 0.0 },
        if v.z.is_finite() { v.z } else { 0.0 },
    )
}
/// Particle compositing, always depth tested with depth writes disabled.
/// ```
/// use ponko::prelude::*;
/// let blend = ponko::d3::ParticleBlend::Additive;
/// # let _ = blend;
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum ParticleBlend3D {
    /// Ordinary alpha compositing. The particles of every alpha emitter
    /// are sorted far to near together, so two emitters' particles mix
    /// correctly where they overlap, and drawn among the see-through
    /// models in that order, so glass in front of a particle tints it.
    #[default]
    Alpha,
    /// Emitted light adds to the scene, weighted by alpha. An additive
    /// emitter is drawn whole, where its centre falls among the alpha
    /// particles and the see-through models (light adds up the same in
    /// any order, but glass in front of it still dims it).
    Additive,
}
/// Settings copied into an emitter. Most are fixed once it is made: make a new
/// emitter to change them. The ones that follow a game's weather and time of
/// day change on a live emitter with [`ParticleEmitter3D::set_rate`],
/// [`set_gravity`](ParticleEmitter3D::set_gravity),
/// [`set_color_over_life`](ParticleEmitter3D::set_color_over_life) and
/// [`set_turbulence`](ParticleEmitter3D::set_turbulence), keeping its living
/// particles and its place in the emission.
/// All numeric inputs must be finite; ranges must be ordered and nonnegative
/// (rotation may be negative). Invalid settings panic in `ParticleEmitter3D::new`.
///
/// # Defaults and cost
///
/// [`Default`] emits 10 particles per second, looping, in world space, each
/// living 1 to 2 s with a speed of 1 to 2 units/s from a point, pulled down
/// by a gravity of 9.81 units/s², 0.1 to 0.2 units wide, alpha blended, with
/// a pool of 1024 slots and soft particles off. The pool is allocated once
/// when the emitter is made: 52 bytes per slot, so 52 KiB at the default,
/// whatever the rate. Each live particle is one camera-facing quad in an
/// instanced draw; a particle that stands still costs no upload. Alpha
/// particles are sorted far to near together; `softness` above 0 reads the
/// scene's depth, which costs a copy of the frame (see
/// [`softness`](Self::softness)).
/// ```
/// use ponko::prelude::*;
/// let settings = ponko::d3::ParticleSettings::default().with_rate(40.0).with_blend(ponko::d3::ParticleBlend::Additive);
/// let emitter = ponko::d3::ParticleEmitter::new(settings);
/// assert_eq!(emitter.live_count(), 0);
/// ```
///
/// New fields may be added in any release: start from [`Default`] and use
/// the `with_*` methods, or set the public fields of a `mut` value.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ParticleSettings3D {
    /// Continuous particles per second. Zero emits only bursts.
    pub rate: f32,
    /// Initial burst, emitted on the first frame (also for non-looping emitters).
    pub burst: usize,
    /// Seconds of continuous emission before stopping or looping.
    pub duration: f32,
    /// Repeat continuous emission after `duration`; initial burst does not repeat.
    pub looping: bool,
    /// Particle lifetime in seconds, minimum strictly positive.
    pub lifetime: (f32, f32),
    /// Initial speed in units per second.
    pub speed: (f32, f32),
    /// Spawn shape in emitter coordinates.
    pub shape: ParticleShape3D,
    /// Acceleration in simulation coordinates.
    pub gravity: Vec3,
    /// Exponential velocity damping per second.
    pub drag: f32,
    /// Initial billboard width and height in world units (before local scale).
    pub size: (f32, f32),
    /// Initial rotation around the billboard normal, in radians.
    pub rotation: (f32, f32),
    /// Size multiplier over normalized lifetime.
    pub size_over_life: ParticleCurve,
    /// RGBA tint over normalized lifetime.
    pub color_over_life: ParticleGradient,
    /// Optional image; absent uses white.
    pub texture: Option<Texture>,
    /// Sprite sheet (columns, rows); frames advance row-major over lifetime.
    pub sheet: (u32, u32),
    /// How billboards combine with the scene.
    pub blend: ParticleBlend3D,
    /// Hard live-particle limit. Storage is allocated when the emitter is made.
    pub max_particles: usize,
    /// World or entity coordinates.
    pub space: ParticleSpace3D,
    /// Independent RNG seed; equal seeds and frame steps give equal simulation.
    pub seed: u64,
    /// Soft particles: over this many world units in front of the scene
    /// behind them, particles fade out, so smoke meets a wall or the
    /// ground without a hard edge. 0 (the default) is off; negative and
    /// non-finite values count as 0. It reads the scene's depth, which
    /// costs a copy of the frame (the transparent pass). Target cameras
    /// draw particles without it.
    pub softness: f32,
    /// Which way particles start, apart from where ([`shape`](Self::shape)).
    /// The default, [`ParticleDirection3D::Shape`], is the shape's own.
    pub direction: ParticleDirection3D,
    /// Noise that bends the particles' paths. Off by default.
    pub turbulence: ParticleTurbulence3D,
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
    /// Draws every particle as this model, lit and with a shadow, instead of
    /// a flat image: debris, shell casings, leaves. Its size is `size`,
    /// it starts turned any way, [`spin`](Self::spin) tumbles it, and its
    /// materials are tinted by the colors. With [`stretch`](Self::stretch)
    /// its +Y points along its way. `texture`, `blend` and `softness` don't
    /// count then. Not for models with a skeleton.
    pub mesh: Option<Mesh>,
}
impl Default for ParticleSettings3D {
    fn default() -> Self {
        Self {
            rate: 10.0,
            burst: 0,
            duration: 1.0,
            looping: true,
            lifetime: (1.0, 2.0),
            speed: (1.0, 2.0),
            shape: ParticleShape3D::Point,
            gravity: Vec3::new(0.0, -9.81, 0.0),
            drag: 0.0,
            size: (0.1, 0.2),
            rotation: (0.0, 0.0),
            size_over_life: ParticleCurve::default(),
            color_over_life: ParticleGradient::default(),
            texture: None,
            sheet: (1, 1),
            blend: ParticleBlend3D::Alpha,
            max_particles: 1024,
            space: ParticleSpace3D::World,
            seed: 1,
            softness: 0.0,
            direction: ParticleDirection3D::Shape,
            turbulence: ParticleTurbulence3D {
                strength: 0.0,
                frequency: 1.0,
                scroll: Vec3::ZERO,
            },
            delay: 0.0,
            burst_every: 0.0,
            prewarm: false,
            spin: (0.0, 0.0),
            speed_over_life: ParticleCurve::default(),
            stretch: 0.0,
            colors: Arc::default(),
            mesh: None,
        }
    }
}
impl ParticleSettings3D {
    with_fields! {
        /// Sets [`rate`](Self::rate), continuous particles per second.
        rate: f32 => with_rate;
        /// Sets [`burst`](Self::burst), the particles emitted on the first frame.
        burst: usize => with_burst;
        /// Sets [`duration`](Self::duration), seconds of continuous emission.
        duration: f32 => with_duration;
        /// Sets [`looping`](Self::looping).
        looping: bool => with_looping;
        /// Sets [`shape`](Self::shape), where particles spawn.
        shape: ParticleShape3D => with_shape;
        /// Sets [`gravity`](Self::gravity).
        gravity: Vec3 => with_gravity;
        /// Sets [`drag`](Self::drag), velocity damping per second.
        drag: f32 => with_drag;
        /// Sets [`size_over_life`](Self::size_over_life).
        size_over_life: ParticleCurve => with_size_over_life;
        /// Sets [`color_over_life`](Self::color_over_life).
        color_over_life: ParticleGradient => with_color_over_life;
        /// Sets [`texture`](Self::texture).
        texture: Option<Texture> => with_texture;
        /// Sets [`blend`](Self::blend).
        blend: ParticleBlend3D => with_blend;
        /// Sets [`max_particles`](Self::max_particles), the live-particle limit.
        max_particles: usize => with_max_particles;
        /// Sets [`space`](Self::space).
        space: ParticleSpace3D => with_space;
        /// Sets [`seed`](Self::seed).
        seed: u64 => with_seed;
        /// Sets [`softness`](Self::softness): world units over which
        /// particles fade in front of the scene.
        softness: f32 => with_softness;
        /// Sets [`direction`](Self::direction), which way particles start.
        direction: ParticleDirection3D => with_direction;
        /// Sets [`turbulence`](Self::turbulence), the noise that bends paths.
        turbulence: ParticleTurbulence3D => with_turbulence;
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
        /// Sets [`mesh`](Self::mesh): a model for every particle.
        mesh: Option<Mesh> => with_mesh;
    }

    /// Sets [`lifetime`](Self::lifetime): seconds, from `min` to `max`.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let s = ponko::d3::ParticleSettings::default().with_lifetime(0.5, 1.5);
    /// assert_eq!(s.lifetime, (0.5, 1.5));
    /// ```
    #[must_use]
    pub fn with_lifetime(mut self, min: f32, max: f32) -> Self {
        self.lifetime = (min, max);
        self
    }

    /// Sets [`speed`](Self::speed): units per second, from `min` to `max`.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let s = ponko::d3::ParticleSettings::default().with_speed(10.0, 20.0);
    /// assert_eq!(s.speed, (10.0, 20.0));
    /// ```
    #[must_use]
    pub fn with_speed(mut self, min: f32, max: f32) -> Self {
        self.speed = (min, max);
        self
    }

    /// Sets [`size`](Self::size): billboard size, from `min` to `max`.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let s = ponko::d3::ParticleSettings::default().with_size(1.0, 2.0);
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
    /// let s = ponko::d3::ParticleSettings::default().with_rotation(-1.0, 1.0);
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
    /// let s = ponko::d3::ParticleSettings::default().with_sheet(4, 2);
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

type Particle = ponko_base::particles::Particle<Vec3>;

/// A CPU particle pool component, paired with `Transform3D`. Simulation runs
/// after frame systems; no meshes are required.
///
/// `run_headless` skips this visual frame phase. Cloning copies the live
/// particles and RNG state. Capped emission is discarded.
/// ```
/// use ponko::prelude::*;
/// let mut world = World::new();
/// world.spawn((ponko::d3::Transform::default(), ponko::d3::ParticleEmitter::default()));
/// ```
#[derive(Debug, Component)]
pub struct ParticleEmitter3D {
    settings: ParticleSettings3D,
    pub(crate) particles: Vec<Particle>,
    rng: Rng,
    emission: Emission,
    /// Seconds simulated: where the turbulence field has scrolled to.
    clock: f64,
}
impl Clone for ParticleEmitter3D {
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
impl Default for ParticleEmitter3D {
    fn default() -> Self {
        Self::new(ParticleSettings3D::default())
    }
}
impl ParticleEmitter3D {
    /// Allocates the entire particle pool (`max_particles` slots, 52 bytes
    /// each) up front, so emitting never allocates.
    ///
    /// # Panics
    ///
    /// For invalid settings: a non-finite number, an unordered range, a
    /// lifetime that is not positive, a negative speed, size, rate or drag, a
    /// duration that is not positive, a non-finite shape, a direction axis
    /// that is zero or not finite, turbulence with a non-finite or negative
    /// strength or frequency or a non-finite scroll, or a sprite-sheet grid
    /// with a zero side.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let e = ponko::d3::ParticleEmitter::new(ponko::d3::ParticleSettings::default().with_max_particles(64));
    /// assert_eq!(e.live_count(), 0);
    /// ```
    #[track_caller]
    pub fn new(settings: ParticleSettings3D) -> Self {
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

    /// What [`new`](Self::new) would panic about, if anything.
    pub(crate) fn check(s: &ParticleSettings3D) -> Result<(), String> {
        validate(
            [s.lifetime, s.speed, s.size, s.rotation, s.spin],
            &s.timing(),
            s.drag,
            s.stretch,
            s.gravity.is_finite(),
            s.sheet,
        )?;
        let (finite, what) = match s.shape {
            ParticleShape3D::Sphere { radius } => (radius.is_finite(), "sphere: radius"),
            ParticleShape3D::Cone { angle } => (angle.is_finite(), "cone: angle"),
            ParticleShape3D::Box { size } => (size.is_finite(), "box: size"),
            _ => (true, ""),
        };
        if !finite {
            return Err(format!("particle {what} must be finite; replace NaN or infinity"));
        }
        if let ParticleDirection3D::Axis(axis) = s.direction
            && !(axis.is_finite() && axis != Vec3::ZERO)
        {
            return Err("particle direction axis must be finite and not zero; \
                        use ParticleDirection::Shape for the shape's own direction"
                .into());
        }
        let t = &s.turbulence;
        if !(t.strength.is_finite() && t.strength >= 0.0 && t.frequency.is_finite() && t.frequency >= 0.0) {
            return Err("particle turbulence strength and frequency must be finite and not negative".into());
        }
        if !t.scroll.is_finite() {
            return Err("particle turbulence scroll must be finite; replace NaN or infinity".into());
        }
        Ok(())
    }

    /// Queues particles for the next frame, capped at the pool size; works after a one-shot ends.
    /// ```
    /// use ponko::prelude::*;
    /// let mut e = ponko::d3::ParticleEmitter::default();
    /// e.burst(20);
    /// ```
    pub fn burst(&mut self, count: usize) {
        self.emission.burst(count, self.settings.max_particles);
    }

    /// Ends the emission: the rate and the waiting bursts stop, the living
    /// particles finish. A later [`burst`](Self::burst) still works.
    ///
    /// ```
    /// use ponko::d3::{ParticleEmitter, ParticleSettings};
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
    /// use ponko::d3::{ParticleEmitter, ParticleSettings, Transform};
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
    pub(crate) fn effect(settings: &ParticleSettings3D, seed: u64, pool: Vec<Particle>) -> Self {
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

    /// Moves world-space particles by `-delta` (see `origin::shift`);
    /// local ones follow their entity already.
    pub(crate) fn shift_origin(&mut self, delta: Vec3) {
        if self.settings.space == ParticleSpace3D::World {
            for p in &mut self.particles {
                p.position -= delta;
            }
        }
    }

    /// Where the living particles are, in the coordinates of the emitter's
    /// [`space`](ParticleSettings3D::space).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::d3::{ParticleEmitter, ParticleSettings, Transform};
    /// let mut e = ParticleEmitter::new(ParticleSettings::default().with_rate(0.0).with_burst(5));
    /// e.update(0.0, &Transform::default());
    /// assert!(e.positions().all(|at| at == Vec3::ZERO));
    /// ```
    pub fn positions(&self) -> impl Iterator<Item = Vec3> + '_ {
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
    /// use ponko::prelude::*;
    /// assert_eq!(ponko::d3::ParticleEmitter::default().live_count(), 0);
    /// ```
    pub fn live_count(&self) -> usize {
        self.particles.len()
    }

    /// The settings the emitter was made with.
    /// ```
    /// use ponko::prelude::*;
    /// let e = ponko::d3::ParticleEmitter::new(ponko::d3::ParticleSettings::default().with_softness(1.5));
    /// assert_eq!(e.settings().softness, 1.5);
    /// ```
    #[must_use]
    pub fn settings(&self) -> &ParticleSettings3D {
        &self.settings
    }

    /// Changes [`rate`](ParticleSettings3D::rate) on the live emitter, for an
    /// effect that follows the weather or the time of day. The particles
    /// alive stay, and the emission goes on from where it was: no burst, no
    /// gap, nothing reallocated. A negative or non-finite rate counts as 0
    /// (bursts only).
    /// ```
    /// use ponko::prelude::*;
    /// let mut e = ponko::d3::ParticleEmitter::default();
    /// e.set_rate(250.0);
    /// assert_eq!(e.settings().rate, 250.0);
    /// e.set_rate(-1.0);
    /// assert_eq!(e.settings().rate, 0.0);
    /// ```
    pub fn set_rate(&mut self, rate: f32) {
        self.settings.rate = if rate.is_finite() { rate.max(0.0) } else { 0.0 };
    }

    /// Changes [`gravity`](ParticleSettings3D::gravity) on the live emitter:
    /// the particles alive feel it from the next frame on. A non-finite
    /// component counts as 0.
    /// ```
    /// use ponko::prelude::*;
    /// let mut e = ponko::d3::ParticleEmitter::default();
    /// e.set_gravity(Vec3::new(0.0, -0.5, 0.0));
    /// assert_eq!(e.settings().gravity.y, -0.5);
    /// ```
    pub fn set_gravity(&mut self, gravity: Vec3) {
        self.settings.gravity = finite_vec(gravity);
    }

    /// Changes [`color_over_life`](ParticleSettings3D::color_over_life) on
    /// the live emitter: the particles alive take the new colors at their
    /// current age, from the next frame drawn.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::particles::ParticleGradient;
    /// let mut e = ponko::d3::ParticleEmitter::default();
    /// e.set_color_over_life(ParticleGradient::new(vec![(0.0, Color::WHITE), (1.0, Color::BLACK)]));
    /// assert_eq!(e.settings().color_over_life.keys().len(), 2);
    /// ```
    pub fn set_color_over_life(&mut self, gradient: ParticleGradient) {
        self.settings.color_over_life = gradient;
    }

    /// Changes [`turbulence`](ParticleSettings3D::turbulence) on the live
    /// emitter (gusts, a calm after the storm). A negative or non-finite
    /// strength or frequency counts as 0, a non-finite scroll component as 0.
    /// ```
    /// use ponko::prelude::*;
    /// let mut e = ponko::d3::ParticleEmitter::default();
    /// e.set_turbulence(ponko::d3::ParticleTurbulence::new(1.5, 0.5));
    /// assert_eq!(e.settings().turbulence.strength, 1.5);
    /// ```
    pub fn set_turbulence(&mut self, turbulence: ParticleTurbulence3D) {
        self.settings.turbulence = turbulence.sanitized();
    }

    /// Lets `dt` seconds pass for an emitter at `transform`. The engine does
    /// it for every emitter of the world; call it for one you keep yourself,
    /// or to look at a moment of an effect.
    ///
    /// ```
    /// use ponko::d3::{ParticleEmitter, ParticleSettings, Transform};
    /// let mut smoke = ParticleEmitter::new(ParticleSettings::default());
    /// for _ in 0..60 {
    ///     smoke.update(1.0 / 60.0, &Transform::default());
    /// }
    /// assert!(smoke.live_count() > 5);
    /// ```
    pub fn update(&mut self, dt: f32, transform: &Transform3D) {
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
    pub fn emit(&mut self, particle: ParticleSpawn<Vec3>) -> bool {
        let finite = particle.position.is_finite() && particle.velocity.is_finite();
        let born = particle.born(&mut self.rng, self.settings.size, finite);
        let Some(born) = born.filter(|_| self.particles.len() < self.settings.max_particles) else {
            return false;
        };
        self.emission.turns |= born.spin != 0.0;
        self.particles.push(born);
        // An effect that goes when it is over waits for it.
        self.emission.emitted();
        true
    }

    fn step(&mut self, dt: f32, transform: &Transform3D) {
        let s = &self.settings;
        let spins = s.spin != (0.0, 0.0);
        self.emission.turns |= spins;
        let turns = self.emission.turns;
        advance(&mut self.particles, dt, s.gravity, s.drag, &s.speed_over_life, turns);
        self.clock += f64::from(dt);
        if s.turbulence.strength > 0.0 {
            let field = Field::new(s.turbulence.frequency, s.turbulence.scroll, self.clock, s.seed);
            let push = s.turbulence.strength * dt;
            for p in &mut self.particles {
                p.position += field.sample(p.position) * push;
            }
        }
        let free = s.max_particles - self.particles.len();
        let count = self.emission.take(dt, &s.timing(), free);
        for _ in 0..count {
            let (position, shape_direction) = spawn_shape(s.shape, &mut self.rng);
            let direction = match s.direction {
                ParticleDirection3D::Axis(axis) => axis.normalize_or(Vec3::Y),
                ParticleDirection3D::Random => {
                    let y = self.rng.range(-1.0, 1.0);
                    unit_vector(&mut self.rng, y)
                }
                ParticleDirection3D::Outward if position.length_squared() > 1e-12 => position.normalize(),
                _ => shape_direction,
            };
            let velocity = direction * self.rng.range(s.speed.0, s.speed.1);
            let (position, velocity) = if s.space == ParticleSpace3D::World {
                (
                    transform.matrix().transform_point3(position),
                    transform.rotation * velocity,
                )
            } else {
                (position, velocity)
            };
            self.particles.push(Particle {
                position,
                velocity,
                age: 0.0,
                lifetime: self.rng.range(s.lifetime.0, s.lifetime.1),
                size: self.rng.range(s.size.0, s.size.1),
                rotation: self.rng.range(s.rotation.0, s.rotation.1),
                // Drawn only if asked for: the numbers after it stay the same.
                spin: if spins { self.rng.range(s.spin.0, s.spin.1) } else { 0.0 },
                tint: tint(&s.colors, &mut self.rng),
                salt: if s.mesh.is_some() { self.rng.u64() as u32 } else { 0 },
            });
        }
    }
}
fn spawn_shape(shape: ParticleShape3D, rng: &mut Rng) -> (Vec3, Vec3) {
    match shape {
        ParticleShape3D::Point => (Vec3::ZERO, Vec3::Y),
        ParticleShape3D::Sphere { radius } => {
            let y = rng.range(-1.0, 1.0);
            let d = unit_vector(rng, y);
            (d * radius.max(0.0) * rng.f32().cbrt(), d)
        }
        ParticleShape3D::Cone { angle } => {
            let y = rng.range(angle.clamp(0.0, std::f32::consts::PI).cos(), 1.0);
            (Vec3::ZERO, unit_vector(rng, y))
        }
        ParticleShape3D::Box { size } => (
            Vec3::new(rng.range(-0.5, 0.5), rng.range(-0.5, 0.5), rng.range(-0.5, 0.5)) * size.abs(),
            Vec3::Y,
        ),
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct ParticleInstance {
    pub position_size: [f32; 4],
    pub color: [f32; 4],
    pub rotation_sheet: [f32; 4],
    /// x: the emitter's softness (0: none); yzw: how far, and which way, it
    /// is stretched.
    pub params: [f32; 4],
}
#[derive(Clone, Copy)]
pub(crate) struct ParticleRun {
    pub first: u32,
    pub count: u32,
    pub texture: Option<u32>,
    pub blend: ParticleBlend3D,
}
/// One emitter's particles in [`ParticleFrame::staged`] this frame.
#[derive(Clone, Copy)]
struct Staged {
    first: u32,
    count: u32,
    texture: Option<u32>,
    blend: ParticleBlend3D,
}
#[derive(Default)]
pub(crate) struct ParticleFrame {
    /// Every particle, far to near: what is drawn.
    pub instances: Vec<ParticleInstance>,
    /// Each of `instances`' view depth along the camera's forward, as it
    /// was sorted (an additive emitter's particles: its centre's), so
    /// never rising. The renderer places the particles among the
    /// see-through models by it.
    pub depths: Vec<f32>,
    /// Stretches of `instances` of one image and blend, far to near.
    pub runs: Vec<ParticleRun>,
    pub right: [f32; 4],
    pub up: [f32; 4],
    /// Where every position in this frame (particles, ribbons, lines, 3D
    /// text) is measured from: the render origin of camera-relative
    /// rendering (`Graphics::set_camera_relative`) for the main view, else
    /// zero. Set before collecting; the renderer draws the frame with the
    /// camera measured from it too.
    pub origin: Vec3,
    /// Whether a particle is soft (see `ParticleSettings3D::softness`).
    pub soft: bool,
    /// Ribbons and lines, drawn with the particles.
    pub strips: super::strips::StripFrame,
    /// 3D text, drawn after them (collected by `Ctx::collect_text3d`).
    pub texts: super::text_frame::TextFrame,
    /// Each emitter's particles, emitter by emitter, and where they are.
    staged: Vec<ParticleInstance>,
    emitters: Vec<Staged>,
    /// What is sorted: an alpha particle (its emitter and index in
    /// `staged`) or a whole additive emitter (index `u32::MAX`), and its
    /// view depth.
    items: Vec<(u32, u32, f32)>,
    /// One key per item: its view depth, far first, then the item.
    keys: Vec<u64>,
    /// The sort's second buffer (see `depth_sort`).
    scratch: Vec<u64>,
}
/// All particles that show one model, in one batch that is filled again
/// every frame.
struct ModelBatch {
    mesh: Mesh,
    /// Made with the first particle.
    batch: Option<InstanceBatch>,
    transforms: Vec<Mat4>,
    colors: Vec<Color>,
}

/// The models of the particles that are models.
#[derive(Default)]
pub(crate) struct ModelParticles(Vec<ModelBatch>);

impl ModelParticles {
    /// Puts the models of every emitter where its particles are.
    pub fn follow(&mut self, world: &World, gfx: &mut crate::gfx::Graphics) {
        for of in &mut self.0 {
            of.transforms.clear();
            of.colors.clear();
        }
        let emitters = world.query_ref::<(&ParticleEmitter3D, &Transform3D)>();
        for (emitter, t) in emitters.filter::<ponko_ecs::Without<crate::hierarchy::Hidden>>().iter() {
            let Some(mesh) = emitter.settings.mesh.filter(|_| !emitter.particles.is_empty()) else {
                continue;
            };
            let at = self.0.iter().position(|of| of.mesh == mesh).unwrap_or_else(|| {
                self.0.push(ModelBatch {
                    mesh,
                    batch: None,
                    transforms: Vec::new(),
                    colors: Vec::new(),
                });
                self.0.len() - 1
            });
            let of = &mut self.0[at];
            for p in &emitter.particles {
                let (at, color) = emitter.model_at(p, t);
                of.transforms.push(at);
                of.colors.push(color);
            }
        }
        self.0.retain_mut(|of| {
            let batch = match of.batch {
                Some(batch) => batch,
                None if !gfx.can_be_a_particle(of.mesh) => return false,
                None => {
                    let options = InstanceBatchOptions::default().with_cell_size(1000.0);
                    *of.batch.insert(gfx.create_instance_batch(of.mesh, &[], options))
                }
            };
            if of.transforms.is_empty() && gfx.instance_batch_len(batch) == Some(0) {
                return true;
            }
            let there = gfx.update_instance_batch_colors(batch, &of.transforms, &of.colors);
            if !there {
                // The game freed the model.
                gfx.free(batch);
            }
            there
        });
    }
}

impl crate::gfx::Graphics {
    /// Whether `mesh` is there and has no skeleton.
    fn can_be_a_particle(&self, mesh: Mesh) -> bool {
        let skin = self.assets3d.skins.get(mesh.slot() as usize);
        skin.is_none_or(Option::is_none) && self.assets3d.live_bounds(mesh.id).is_some()
    }
}

impl ParticleEmitter3D {
    /// Where the model of particle `p` is, and its color.
    fn model_at(&self, p: &Particle, t: &Transform3D) -> (Mat4, Color) {
        let s = &self.settings;
        let local = s.space == ParticleSpace3D::Local;
        let age = p.age / p.lifetime;
        let size = (p.size * s.size_over_life.sample(age)).max(1e-5);
        let way = p.velocity * s.speed_over_life.sample(age);
        let (turn, scale) = if s.stretch > 0.0 && way != Vec3::ZERO {
            let turn = Quat::from_rotation_arc(Vec3::Y, way.normalize());
            (turn, Vec3::new(size, size + way.length() * s.stretch, size))
        } else {
            let mut rng = Rng::new(u64::from(p.salt));
            let (axis, start) = (rng.unit_vec3(), rng.angle());
            (Quat::from_axis_angle(axis, start + p.rotation), Vec3::splat(size))
        };
        let at = Mat4::from_scale_rotation_translation(scale, turn, p.position);
        let color = tinted(s.color_over_life.sample(age), p.tint);
        (if local { t.matrix() * at } else { at }, color)
    }
}

/// `color` with a particle's own.
fn tinted(color: Color, by: [u8; 4]) -> Color {
    if by == [255; 4] {
        return color;
    }
    let [r, g, b, a] = by.map(|part| f32::from(part) / 255.0);
    Color::rgba(color.r * r, color.g * g, color.b * b, color.a * a)
}

/// `depth` as bits that order like it, farthest first (negative depths,
/// behind the camera, last).
fn far_first(depth: f32) -> u32 {
    let bits = depth.to_bits();
    let ordered = if bits >> 31 == 1 { !bits } else { bits | 1 << 31 };
    !ordered
}
impl ParticleFrame {
    /// The camera's forward direction the depths are measured along
    /// (from `right` and `up`).
    pub fn forward(&self) -> Vec3 {
        Vec3::from_slice(&self.up[..3]).cross(Vec3::from_slice(&self.right[..3]))
    }

    /// Takes `camera`'s axes: what [`Self::forward`] says, also when no
    /// particles are collected.
    pub fn set_camera(&mut self, camera: &Camera3D) {
        self.right = (camera.rotation * Vec3::X).extend(0.0).to_array();
        self.up = (camera.rotation * Vec3::Y).extend(0.0).to_array();
    }

    /// Nothing to draw (keeping the storage).
    pub fn clear(&mut self) {
        self.instances.clear();
        self.depths.clear();
        self.runs.clear();
        self.soft = false;
        self.strips.vertices.clear();
        self.strips.runs.clear();
    }

    /// Collects every emitter's particles for `camera`, sorted far to near
    /// by view depth: the particles of all alpha emitters together, each
    /// additive emitter as a whole at its centre's depth. Particles of one
    /// image and blend that end up next to each other share a draw.
    pub fn collect(&mut self, world: &mut World, camera: &Camera3D) {
        self.instances.clear();
        self.depths.clear();
        self.runs.clear();
        self.staged.clear();
        self.emitters.clear();
        self.items.clear();
        self.keys.clear();
        self.soft = false;
        // Everything is built measured from the origin: a particle's
        // corners, a ribbon's sides and a glyph's corners are small steps
        // from a point, which `f32` keeps only near zero.
        let origin = self.origin;
        let camera = &super::collect::camera_from(camera, origin);
        self.strips.collect(world, camera, origin);
        self.set_camera(camera);
        let (eye, forward) = (camera.position, camera.forward());
        let depth = |p: Vec3| (p - eye).dot(forward);
        let (staged, emitters, items, keys) = (&mut self.staged, &mut self.emitters, &mut self.items, &mut self.keys);
        let mut soft = false;
        world
            .query::<(&ParticleEmitter3D, &Transform3D)>()
            .filter::<ponko_ecs::Without<crate::hierarchy::Hidden>>()
            .for_each(|(e, t)| {
                if e.particles.is_empty() || e.settings.mesh.is_some() {
                    return;
                }
                let first = staged.len();
                let s = &e.settings;
                let softness = if s.softness.is_finite() {
                    s.softness.max(0.0)
                } else {
                    0.0
                };
                soft |= softness > 0.0;
                let matrix = super::collect::transform_from(t, origin).matrix();
                let local = s.space == ParticleSpace3D::Local;
                let scale = if local { t.scale.abs().max_element() } else { 1.0 };
                let index = emitters.len() as u32;
                let alpha = s.blend == ParticleBlend3D::Alpha;
                let mut center = Vec3::ZERO;
                for p in &e.particles {
                    let age = p.age / p.lifetime;
                    let position = if local {
                        matrix.transform_point3(p.position)
                    } else {
                        p.position - origin
                    };
                    center += position;
                    if alpha {
                        let d = depth(position);
                        keys.push(u64::from(far_first(d)) << 32 | items.len() as u64);
                        items.push((index, staged.len() as u32, d));
                    }
                    let size = p.size * s.size_over_life.sample(age) * scale;
                    let way = if s.stretch > 0.0 {
                        let way = p.velocity * (s.speed_over_life.sample(age) * s.stretch);
                        if local { matrix.transform_vector3(way) } else { way }
                    } else {
                        Vec3::ZERO
                    };
                    staged.push(ParticleInstance {
                        position_size: position.extend(size.max(0.0)).to_array(),
                        color: linear(tinted(s.color_over_life.sample(age), p.tint)),
                        rotation_sheet: [
                            p.rotation,
                            sheet_frame(age, s.sheet) as f32,
                            s.sheet.0 as f32,
                            s.sheet.1 as f32,
                        ],
                        params: [softness, way.x, way.y, way.z],
                    });
                }
                if !alpha {
                    center /= e.particles.len() as f32;
                    let d = depth(center);
                    keys.push(u64::from(far_first(d)) << 32 | items.len() as u64);
                    items.push((index, u32::MAX, d));
                }
                emitters.push(Staged {
                    first: first as u32,
                    count: e.particles.len() as u32,
                    texture: s.texture.map(|t| t.id),
                    blend: s.blend,
                });
            });
        self.soft = soft;
        super::depth_sort::sort_keys(&mut self.keys, &mut self.scratch);
        for &key in &self.keys {
            let (emitter, particle, depth) = self.items[(key & u64::from(u32::MAX)) as usize];
            let e = self.emitters[emitter as usize];
            let range = if particle == u32::MAX {
                e.first as usize..(e.first + e.count) as usize
            } else {
                particle as usize..particle as usize + 1
            };
            let first = self.instances.len() as u32;
            let count = range.len() as u32;
            self.instances.extend_from_slice(&self.staged[range]);
            self.depths.resize(self.instances.len(), depth);
            match self.runs.last_mut() {
                Some(run) if run.texture == e.texture && run.blend == e.blend && run.first + run.count == first => {
                    run.count += count;
                }
                _ => self.runs.push(ParticleRun {
                    first,
                    count,
                    texture: e.texture,
                    blend: e.blend,
                }),
            }
        }
    }
}
#[cfg(test)]
impl ParticleEmitter3D {
    /// An emitter of `settings` whose particles stand still at `points`.
    pub(crate) fn at_points_for_test(settings: ParticleSettings3D, points: &[Vec3]) -> Self {
        let mut e = Self::new(ParticleSettings3D {
            rate: 0.0,
            burst: points.len(),
            speed: (0.0, 0.0),
            ..settings
        });
        e.update(0.0, &Transform3D::default());
        for (p, &at) in e.particles.iter_mut().zip(points) {
            p.position = at;
        }
        e
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn emitter() -> ParticleEmitter3D {
        ParticleEmitter3D::new(ParticleSettings3D {
            rate: 10.0,
            lifetime: (1.0, 1.0),
            ..Default::default()
        })
    }

    #[test]
    fn particles_rate_bursts_and_cap() {
        let mut e = emitter();
        let t = Transform3D::default();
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
    fn particles_expire_and_reuse_the_pool() {
        let mut e = emitter();
        e.settings.rate = 0.0;
        let capacity = e.particles.capacity();
        e.burst(4);
        e.update(0.0, &Transform3D::default());
        e.update(1.0, &Transform3D::default());
        assert_eq!(e.live_count(), 0);
        e.burst(4);
        e.update(0.0, &Transform3D::default());
        assert_eq!(e.live_count(), 4);
        assert_eq!(e.particles.capacity(), capacity);
    }

    #[test]
    fn particles_curves_interpolate_and_clamp() {
        let c = ParticleCurve::new(vec![(0.0, 0.0), (0.5, 2.0), (1.0, 0.0)]);
        assert_eq!(c.sample(0.25), 1.0);
        assert_eq!(c.sample(-1.0), 0.0);
        assert_eq!(c.sample(2.0), 0.0);
        let g = ParticleGradient::new(vec![(0.0, Color::BLACK), (1.0, Color::WHITE)]);
        assert_eq!(g.sample(0.5).r, 0.5);
    }

    #[test]
    fn particles_seed_repeats() {
        let mut a = emitter();
        let mut b = emitter();
        for _ in 0..9 {
            a.update(0.1, &Transform3D::default());
            b.update(0.1, &Transform3D::default());
        }
        assert_eq!(a.particles, b.particles);
        let mut c = ParticleEmitter3D::new(ParticleSettings3D {
            seed: 91,
            ..a.settings.clone()
        });
        c.update(0.9, &Transform3D::default());
        assert_ne!(a.particles[0].velocity, c.particles[0].velocity);
    }
    #[test]
    fn particles_one_shot_stops_rate_but_accepts_new_bursts() {
        let mut e = ParticleEmitter3D::new(ParticleSettings3D {
            looping: false,
            duration: 0.25,
            rate: 20.0,
            burst: 2,
            lifetime: (10.0, 10.0),
            ..Default::default()
        });
        e.update(0.5, &Transform3D::default());
        assert_eq!(e.live_count(), 7);
        e.update(0.5, &Transform3D::default());
        assert_eq!(e.live_count(), 7);
        e.burst(3);
        e.update(0.0, &Transform3D::default());
        assert_eq!(e.live_count(), 10);
        assert!(e.clone().particles.capacity() >= e.settings.max_particles);
    }

    #[test]
    fn particles_local_follows_transform_world_stays_put_and_runs_sort() {
        let mut world = World::new();
        let mut local = ParticleEmitter3D::new(ParticleSettings3D {
            space: ParticleSpace3D::Local,
            rate: 0.0,
            burst: 1,
            size: (1.0, 1.0),
            ..Default::default()
        });
        let mut global = ParticleEmitter3D::new(ParticleSettings3D {
            rate: 0.0,
            burst: 1,
            ..Default::default()
        });
        let at = Transform3D::at(Vec3::new(0.0, 0.0, -2.0));
        local.update(0.0, &at);
        global.update(0.0, &at);
        world.spawn((
            Transform3D {
                position: Vec3::new(3.0, 0.0, -8.0),
                scale: Vec3::splat(2.0),
                ..Default::default()
            },
            local,
        ));
        world.spawn((Transform3D::at(Vec3::X * 100.0), global));
        let mut camera = Camera3D::new(glam::Vec2::splat(64.0));
        camera.position = Vec3::ZERO;
        let mut frame = ParticleFrame::default();
        frame.collect(&mut world, &camera);
        // One image and blend: the two emitters share a draw, far first.
        assert_eq!(frame.runs.len(), 1);
        assert_eq!(frame.runs[0].count, 2);
        let far = frame.instances[0];
        let near = frame.instances[1];
        assert_eq!(far.position_size, [3.0, 0.0, -8.0, 2.0]);
        assert_eq!(&near.position_size[..3], &[0.0, 0.0, -2.0]);
    }

    #[test]
    fn particles_shapes_obey_volume_and_direction() {
        let mut rng = Rng::new(8);
        for _ in 0..100 {
            let (p, d) = spawn_shape(ParticleShape3D::Sphere { radius: 2.0 }, &mut rng);
            assert!(p.length() <= 2.0 && (d.length() - 1.0).abs() < 1e-5);
            let (p, d) = spawn_shape(ParticleShape3D::Cone { angle: 0.3 }, &mut rng);
            assert_eq!(p, Vec3::ZERO);
            assert!(d.y >= 0.3f32.cos() - 1e-6);
            let (p, d) = spawn_shape(
                ParticleShape3D::Box {
                    size: Vec3::new(2.0, 4.0, 6.0),
                },
                &mut rng,
            );
            assert!(p.abs().cmple(Vec3::new(1.0, 2.0, 3.0)).all());
            assert_eq!(d, Vec3::Y);
        }
    }

    #[test]
    fn particles_headless_skips_visual_frame_simulation() {
        let mut world = crate::game::Game::new("particles test", 1, 1).run_headless_with(2, |ctx| {
            ctx.world.spawn((
                Transform3D::default(),
                ParticleEmitter3D::new(ParticleSettings3D {
                    rate: 0.0,
                    burst: 3,
                    ..Default::default()
                }),
            ));
        });
        let mut count = 0;
        world
            .query::<&ParticleEmitter3D>()
            .for_each(|e| count += e.live_count());
        assert_eq!(count, 0);
    }

    #[test]
    #[should_panic(expected = "particle keys")]
    fn particles_reject_unordered_curve_keys() {
        ParticleCurve::new(vec![(1.0, 1.0), (0.0, 0.0)]);
    }

    #[test]
    fn particles_zero_capacity_and_invalid_dt_are_harmless() {
        let mut e = ParticleEmitter3D::new(ParticleSettings3D {
            max_particles: 0,
            burst: usize::MAX,
            ..Default::default()
        });
        for dt in [0.0, 1.0, -1.0, f32::NAN, f32::INFINITY] {
            e.update(dt, &Transform3D::default());
        }
        assert_eq!(e.live_count(), 0);
    }
    #[test]
    fn particles_sort_by_view_depth_even_off_axis() {
        let mut camera = Camera3D::new(glam::Vec2::splat(64.0));
        camera.position = Vec3::ZERO;
        camera.look_at(Vec3::NEG_Z);
        let mut world = World::new();
        let mut e = ParticleEmitter3D::new(ParticleSettings3D {
            rate: 0.0,
            burst: 2,
            ..Default::default()
        });
        e.update(0.0, &Transform3D::default());
        e.particles[0].position = Vec3::new(4.0, 0.0, -4.0);
        e.particles[1].position = Vec3::new(0.0, 0.0, -5.0);
        let mut first = e.clone();
        first.particles.truncate(1);
        let mut second = e.clone();
        second.particles.remove(0);
        let mut frame = ParticleFrame::default();
        let id = world.spawn((Transform3D::default(), e));
        frame.collect(&mut world, &camera);
        assert_eq!(frame.instances[0].position_size[2], -5.0);
        world.despawn(id);
        world.spawn((Transform3D::default(), first));
        world.spawn((Transform3D::default(), second));
        frame.collect(&mut world, &camera);
        assert_eq!(frame.instances[frame.runs[0].first as usize].position_size[2], -5.0);
    }

    #[test]
    fn alpha_particles_of_all_emitters_sort_together_and_additive_emitters_stay_whole() {
        let mut camera = Camera3D::new(glam::Vec2::splat(64.0));
        camera.position = Vec3::ZERO;
        camera.look_at(Vec3::NEG_Z);
        let at = |z: f32| Vec3::new(0.0, 0.0, z);
        let alpha = ParticleSettings3D::default();
        let image = Texture::new(7, 1, 1);
        let mut world = World::new();
        // Red: z -2 and -8 (centre -5); green: -4 (another image, soft);
        // glow: additive, -1 and -11 (centre -6).
        world.spawn((
            Transform3D::default(),
            ParticleEmitter3D::at_points_for_test(alpha.clone(), &[at(-2.0), at(-8.0)]),
        ));
        world.spawn((
            Transform3D::default(),
            ParticleEmitter3D::at_points_for_test(
                alpha.clone().with_texture(Some(image)).with_softness(2.0),
                &[at(-4.0)],
            ),
        ));
        world.spawn((
            Transform3D::default(),
            ParticleEmitter3D::at_points_for_test(
                alpha.clone().with_blend(ParticleBlend3D::Additive),
                &[at(-1.0), at(-11.0)],
            ),
        ));
        let mut frame = ParticleFrame::default();
        frame.collect(&mut world, &camera);
        let zs: Vec<f32> = frame.instances.iter().map(|i| i.position_size[2]).collect();
        assert_eq!(zs, [-8.0, -1.0, -11.0, -4.0, -2.0]);
        // Each particle's sort depth, never rising: the additive emitter's
        // two at its centre's.
        assert_eq!(frame.depths, [8.0, 6.0, 6.0, 4.0, 2.0]);
        let runs: Vec<(u32, u32, Option<u32>, ParticleBlend3D)> = frame
            .runs
            .iter()
            .map(|r| (r.first, r.count, r.texture, r.blend))
            .collect();
        assert_eq!(
            runs,
            [
                (0, 1, None, ParticleBlend3D::Alpha),
                (1, 2, None, ParticleBlend3D::Additive),
                (3, 1, Some(7), ParticleBlend3D::Alpha),
                (4, 1, None, ParticleBlend3D::Alpha),
            ]
        );
        assert!(frame.soft);
        assert_eq!(frame.instances[3].params[0], 2.0);
        assert_eq!(frame.instances[0].params[0], 0.0);
        // Particles behind the camera sort after (nearer than) those in front.
        let mut behind = World::new();
        behind.spawn((
            Transform3D::default(),
            ParticleEmitter3D::at_points_for_test(alpha, &[at(3.0), at(-3.0)]),
        ));
        frame.collect(&mut behind, &camera);
        assert_eq!(frame.instances[0].position_size[2], -3.0);
        assert!(!frame.soft);
    }

    #[test]
    fn particle_collection_reuses_its_storage() {
        let mut camera = Camera3D::new(glam::Vec2::splat(64.0));
        camera.position = Vec3::ZERO;
        let mut world = World::new();
        let points: Vec<Vec3> = (0..64).map(|i| Vec3::new(0.0, 0.0, -(i as f32))).collect();
        world.spawn((
            Transform3D::default(),
            ParticleEmitter3D::at_points_for_test(ParticleSettings3D::default(), &points),
        ));
        let mut frame = ParticleFrame::default();
        frame.collect(&mut world, &camera);
        let ((), allocations) = crate::three::lights::tests::count_allocations(|| frame.collect(&mut world, &camera));
        assert_eq!(allocations, 0, "a second frame of the same particles allocates nothing");
    }

    // ---- directions, turbulence and a live emitter's rate -------------------

    /// The directions of `n` particles just spawned from `settings`, with
    /// nothing else moving them: speed 1, no gravity.
    fn start_directions(settings: ParticleSettings3D, n: usize, at: &Transform3D) -> Vec<(Vec3, Vec3)> {
        let mut e = ParticleEmitter3D::new(ParticleSettings3D {
            rate: 0.0,
            burst: n,
            max_particles: n,
            speed: (1.0, 1.0),
            gravity: Vec3::ZERO,
            drag: 0.0,
            lifetime: (10.0, 10.0),
            ..settings
        });
        e.update(0.0, at);
        assert_eq!(e.live_count(), n);
        e.particles.iter().map(|p| (p.position, p.velocity)).collect()
    }

    /// Whether directions point every way alike: their mean is near zero and
    /// each octant and each band of heights holds its share.
    fn looks_uniform(dirs: &[Vec3]) -> bool {
        let n = dirs.len() as f32;
        let mean = dirs.iter().copied().sum::<Vec3>() / n;
        let octant = |sx: f32, sy: f32, sz: f32| {
            dirs.iter()
                .filter(|d| d.x * sx > 0.0 && d.y * sy > 0.0 && d.z * sz > 0.0)
                .count() as f32
                / n
        };
        let octants_even = [-1.0, 1.0].iter().all(|&x| {
            [-1.0, 1.0]
                .iter()
                .all(|&y| [-1.0, 1.0].iter().all(|&z| (octant(x, y, z) - 0.125).abs() < 0.02))
        });
        let high = dirs.iter().filter(|d| d.y > 0.5).count() as f32 / n;
        mean.length() < 0.04 && octants_even && (high - 0.25).abs() < 0.03
    }

    const BOX: ParticleShape3D = ParticleShape3D::Box {
        size: Vec3::new(4.0, 2.0, 6.0),
    };

    #[test]
    fn random_direction_starts_particles_every_way_alike() {
        let at = Transform3D::default();
        let random = ParticleSettings3D::default()
            .with_shape(BOX)
            .with_direction(ParticleDirection3D::Random);
        let dirs: Vec<Vec3> = start_directions(random, 8000, &at).iter().map(|d| d.1).collect();
        assert!(dirs.iter().all(|d| (d.length() - 1.0).abs() < 1e-4));
        assert!(looks_uniform(&dirs), "random directions are uniform");
        // Negative control: the same statistic rejects what the shapes did
        // before (a box and a point all go up, a cone leans up).
        for (name, shape) in [
            ("box", BOX),
            ("point", ParticleShape3D::Point),
            ("cone", ParticleShape3D::Cone { angle: 1.0 }),
        ] {
            let shaped: Vec<Vec3> = start_directions(ParticleSettings3D::default().with_shape(shape), 8000, &at)
                .iter()
                .map(|d| d.1)
                .collect();
            assert!(!looks_uniform(&shaped), "the {name}'s own directions are not uniform");
        }
    }

    #[test]
    fn axis_direction_starts_every_particle_along_the_axis_whatever_its_length() {
        let at = Transform3D::default();
        let along = |direction| {
            start_directions(
                ParticleSettings3D::default().with_shape(BOX).with_direction(direction),
                500,
                &at,
            )
        };
        for (_, v) in along(ParticleDirection3D::Axis(Vec3::new(0.0, -7.0, 0.0))) {
            assert!((v - Vec3::NEG_Y).length() < 1e-5, "{v}");
        }
        // Negative control: the box's own direction is +Y.
        for (_, v) in along(ParticleDirection3D::Shape) {
            assert_eq!(v, Vec3::Y);
        }
        // The axis is the entity's: turned with it in world space.
        let turned = Transform3D {
            rotation: glam::Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
            ..Default::default()
        };
        let moved = start_directions(
            ParticleSettings3D::default().with_direction(ParticleDirection3D::Axis(Vec3::X)),
            10,
            &turned,
        );
        assert!(moved.iter().all(|(_, v)| (*v - Vec3::Y).length() < 1e-5));
    }

    #[test]
    fn outward_direction_leaves_the_centre_through_the_spawn_point() {
        let at = Transform3D::default();
        let settings = ParticleSettings3D::default().with_shape(BOX);
        for (position, velocity) in
            start_directions(settings.clone().with_direction(ParticleDirection3D::Outward), 2000, &at)
        {
            assert!((velocity.length() - 1.0).abs() < 1e-4);
            assert!(
                (velocity - position.normalize()).length() < 1e-4,
                "{position} {velocity}"
            );
        }
        // Negative control: without it the box's particles all go up, so
        // most do not leave along the line from the centre.
        let off = start_directions(settings, 2000, &at)
            .iter()
            .filter(|(p, v)| (*v - p.normalize()).length() > 0.1)
            .count();
        assert!(off > 1500, "{off}");
        // A particle at the centre has no outward: the shape's direction.
        let point = start_directions(
            ParticleSettings3D::default().with_direction(ParticleDirection3D::Outward),
            10,
            &at,
        );
        assert!(point.iter().all(|(_, v)| *v == Vec3::Y));
    }

    #[test]
    fn the_default_direction_and_turbulence_change_nothing_from_before() {
        // A hash of every particle's numbers after 70 frames of each shape in
        // both spaces, from a transform that moves, turns and scales, taken
        // from the engine before directions and turbulence existed. It hashes
        // the floats' bits, so it holds only where it was recorded (macOS on
        // Apple silicon): another platform's math functions may round a last
        // bit differently (on Linux arm64 the same run gives
        // 9_692_473_537_506_698_075). Everywhere, the settings below must
        // give the default's hash.
        let default = simulation_hash(ParticleSettings3D::default());
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            const BEFORE: u64 = 459_871_957_231_516_590;
            assert_eq!(default, BEFORE);
        }
        // Strength 0 is off whatever else it says.
        let off = ParticleTurbulence3D::new(0.0, 7.0).with_scroll(Vec3::new(3.0, 1.0, 2.0));
        assert_eq!(
            simulation_hash(ParticleSettings3D::default().with_turbulence(off)),
            default
        );
        assert_eq!(
            simulation_hash(ParticleSettings3D::default().with_direction(ParticleDirection3D::Shape)),
            default
        );
        // Negative control: the hash does notice turbulence and directions.
        let on = ParticleTurbulence3D::new(1.0, 1.0);
        assert_ne!(
            simulation_hash(ParticleSettings3D::default().with_turbulence(on)),
            default
        );
        assert_ne!(
            simulation_hash(ParticleSettings3D::default().with_direction(ParticleDirection3D::Random)),
            default
        );
    }

    /// FNV-1a of every living particle's numbers after a fixed run of each
    /// shape in each space, `base` giving the settings they share.
    fn simulation_hash(base: ParticleSettings3D) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        let mut feed = |v: f32| {
            hash ^= u64::from(v.to_bits());
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        };
        let shapes = [
            ParticleShape3D::Point,
            ParticleShape3D::Sphere { radius: 1.5 },
            ParticleShape3D::Cone { angle: 0.7 },
            ParticleShape3D::Box {
                size: Vec3::new(2.0, 4.0, 6.0),
            },
        ];
        let turned = Transform3D {
            position: Vec3::new(1.0, 2.0, 3.0),
            rotation: glam::Quat::from_rotation_z(0.9),
            scale: Vec3::new(1.0, 2.0, 0.5),
        };
        for (i, shape) in shapes.into_iter().enumerate() {
            for local in [false, true] {
                let mut e = ParticleEmitter3D::new(ParticleSettings3D {
                    rate: 90.0,
                    burst: 5,
                    shape,
                    drag: 0.4,
                    speed: (0.5, 3.0),
                    rotation: (-1.0, 1.0),
                    space: if local {
                        ParticleSpace3D::Local
                    } else {
                        ParticleSpace3D::World
                    },
                    seed: 11 + i as u64,
                    ..base.clone()
                });
                for _ in 0..70 {
                    e.update(1.0 / 60.0, &turned);
                }
                for p in &e.particles {
                    for v in [
                        p.position.x,
                        p.position.y,
                        p.position.z,
                        p.velocity.x,
                        p.velocity.y,
                        p.velocity.z,
                        p.age,
                        p.lifetime,
                        p.size,
                        p.rotation,
                    ] {
                        feed(v);
                    }
                }
                feed(e.particles.len() as f32);
            }
        }
        hash
    }

    /// Two emitters of the same seed, one with `turbulence`, run side by side.
    fn straight_and_bent(turbulence: ParticleTurbulence3D, frames: usize) -> (ParticleEmitter3D, ParticleEmitter3D) {
        let settings = ParticleSettings3D {
            rate: 120.0,
            lifetime: (0.5, 1.5),
            speed: (0.5, 2.0),
            shape: ParticleShape3D::Cone { angle: 0.4 },
            gravity: Vec3::ZERO,
            seed: 5,
            ..Default::default()
        };
        let mut straight = ParticleEmitter3D::new(settings.clone());
        let mut bent = ParticleEmitter3D::new(settings.with_turbulence(turbulence));
        for _ in 0..frames {
            straight.update(1.0 / 60.0, &Transform3D::default());
            bent.update(1.0 / 60.0, &Transform3D::default());
        }
        (straight, bent)
    }

    #[test]
    fn turbulence_bends_particles_off_their_straight_path_by_a_bounded_amount() {
        let strength = 0.8;
        let (straight, bent) = straight_and_bent(ParticleTurbulence3D::new(strength, 0.7), 90);
        assert_eq!(straight.live_count(), bent.live_count(), "the same particles live");
        assert!(bent.live_count() > 50);
        let mut worst = 0.0f32;
        let mut mean = 0.0;
        for (a, b) in straight.particles.iter().zip(&bent.particles) {
            assert_eq!(a.age, b.age);
            let off = (b.position - a.position).abs();
            // At most `strength` of extra speed along each axis since birth.
            let bound = strength * a.age + 1e-4;
            assert!(off.max_element() <= bound, "off {off} after {} s", a.age);
            worst = worst.max(off.max_element() / bound);
            mean += off.length() / bent.live_count() as f32;
        }
        assert!(mean > 0.05, "the particles do bend: {mean}");
        assert!(worst > 0.3, "some bend a good part of what is allowed: {worst}");
        // Negative control: without turbulence the path is exactly straight.
        let (straight, unbent) = straight_and_bent(ParticleTurbulence3D::new(0.0, 0.7), 90);
        assert_eq!(straight.particles, unbent.particles);
    }

    #[test]
    fn turbulence_field_is_smooth_bounded_and_looks_like_noise() {
        let field = Field::new(1.0, Vec3::ZERO, 0.0, 3);
        let mut sum = Vec3::ZERO;
        let mut sum_sq = Vec3::ZERO;
        let mut n = 0.0;
        let mut steepest = 0.0f32;
        for x in 0..20 {
            for y in 0..20 {
                for z in 0..20 {
                    let p = Vec3::new(x as f32, y as f32, z as f32) * 0.37 + Vec3::splat(0.11);
                    let v = field.sample(p);
                    assert!(v.abs().max_element() <= 1.0, "{v}");
                    sum += v;
                    sum_sq += v * v;
                    n += 1.0;
                    // Neighbours a hair apart are a hair apart (smooth).
                    let w = field.sample(p + Vec3::splat(1e-3));
                    steepest = steepest.max((w - v).abs().max_element());
                }
            }
        }
        let mean = sum / n;
        let spread = (sum_sq / n - mean * mean).max(Vec3::ZERO).powf(0.5);
        assert!(mean.abs().max_element() < 0.05, "centred: {mean}");
        assert!(spread.min_element() > 0.15, "not flat: {spread}");
        assert!(steepest < 0.02, "smooth: {steepest}");
        // Negative control for "smooth": white noise jumps between neighbours.
        let mut rng = Rng::new(1);
        assert!((0..100).any(|_| (rng.range(-1.0, 1.0) - rng.range(-1.0, 1.0)).abs() > 0.5));
    }

    #[test]
    fn turbulence_field_scrolls_along_its_scroll_and_depends_on_the_seed() {
        let at = |scroll: Vec3, seconds: f64, seed: u64| Field::new(0.8, scroll, seconds, seed);
        let scroll = Vec3::new(1.5, -0.5, 0.25);
        let p = Vec3::new(2.3, -1.7, 0.4);
        // The pattern rides the scroll: what was at `p` is at `p + scroll * t` later.
        let now = at(scroll, 0.0, 9).sample(p);
        let later = at(scroll, 3.0, 9).sample(p + scroll * 3.0);
        assert!((now - later).length() < 1e-3, "{now} {later}");
        // It moved: the same spot changes, and a still field does not.
        assert!((at(scroll, 3.0, 9).sample(p) - now).length() > 0.05);
        assert_eq!(at(Vec3::ZERO, 3.0, 9).sample(p), at(Vec3::ZERO, 0.0, 9).sample(p));
        // Another seed, another field; the same seed, the same.
        assert_ne!(at(scroll, 0.0, 10).sample(p), now);
        assert_eq!(at(scroll, 0.0, 9).sample(p), now);
        // Long runs stay exact: a day in, the field is as smooth as at the start.
        let day = at(scroll, 86_400.0, 9);
        let (a, b) = (day.sample(p), day.sample(p + Vec3::splat(1e-3)));
        assert!((a - b).abs().max_element() < 0.02);
    }

    #[test]
    fn turbulence_and_directions_repeat_with_a_seed() {
        let settings = ParticleSettings3D::default()
            .with_shape(BOX)
            .with_direction(ParticleDirection3D::Random)
            .with_turbulence(ParticleTurbulence3D::new(1.0, 0.5).with_scroll(Vec3::X));
        let run = |seed: u64| {
            let mut e = ParticleEmitter3D::new(settings.clone().with_seed(seed));
            for _ in 0..40 {
                e.update(0.05, &Transform3D::default());
            }
            e.particles
        };
        assert_eq!(run(4), run(4));
        assert_ne!(run(4), run(5));
    }

    #[test]
    fn simulating_with_turbulence_and_random_directions_allocates_nothing_in_steady_state() {
        let mut e = ParticleEmitter3D::new(
            ParticleSettings3D::default()
                .with_rate(500.0)
                .with_lifetime(0.2, 0.4)
                .with_max_particles(400)
                .with_shape(BOX)
                .with_direction(ParticleDirection3D::Random)
                .with_turbulence(ParticleTurbulence3D::new(1.0, 0.5).with_scroll(Vec3::X)),
        );
        let at = Transform3D::default();
        for _ in 0..60 {
            e.update(1.0 / 60.0, &at);
        }
        assert!(e.live_count() > 100);
        let ((), allocations) = crate::three::lights::tests::count_allocations(|| {
            for _ in 0..60 {
                e.update(1.0 / 60.0, &at);
            }
        });
        assert_eq!(allocations, 0);
    }

    #[test]
    fn a_live_emitters_rate_changes_without_a_burst_or_a_gap() {
        let at = Transform3D::default();
        let mut e = ParticleEmitter3D::new(ParticleSettings3D {
            rate: 16.0,
            lifetime: (100.0, 100.0),
            max_particles: 1000,
            ..Default::default()
        });
        let pool = (e.particles.as_ptr(), e.particles.capacity());
        // 128 frames of 1/128 s (exact in floating point) make a second.
        let step = |e: &mut ParticleEmitter3D| {
            let before = e.live_count();
            e.update(1.0 / 128.0, &at);
            e.live_count() - before
        };
        // Spawned per frame, over a second at 16/s and a second at 64/s.
        let mut slow = Vec::new();
        let mut fast = Vec::new();
        for _ in 0..128 {
            slow.push(step(&mut e));
        }
        e.set_rate(64.0);
        for _ in 0..128 {
            fast.push(step(&mut e));
        }
        assert_eq!(slow.iter().sum::<usize>(), 16);
        assert_eq!(fast.iter().sum::<usize>(), 64, "the new rate from the first frame on");
        assert!(slow.iter().chain(&fast).all(|&n| n <= 1), "no burst");
        // No gap: one particle every other frame at 64/s, never two frames
        // without one.
        let mut dry = 0;
        for &n in &fast {
            dry = if n == 0 { dry + 1 } else { 0 };
            assert!(dry <= 1, "a gap in the new rate's emission");
        }
        assert_eq!((e.particles.as_ptr(), e.particles.capacity()), pool, "no reallocation");
    }

    #[test]
    fn a_rate_change_keeps_the_emitters_place_in_the_emission() {
        let at = Transform3D::default();
        let mut e = ParticleEmitter3D::new(ParticleSettings3D {
            rate: 8.0,
            lifetime: (100.0, 100.0),
            ..Default::default()
        });
        // Half a particle's worth at 8/s (1/16 s), then the other half at
        // 16/s (1/32 s): exactly one. A rebuilt emitter would lose the half.
        e.update(0.0625, &at);
        assert_eq!(e.live_count(), 0);
        e.set_rate(16.0);
        e.update(0.03125, &at);
        assert_eq!(e.live_count(), 1);
        // Negative control: an emitter made anew at 16/s has no half to add.
        let mut remade = ParticleEmitter3D::new(ParticleSettings3D {
            rate: 16.0,
            ..Default::default()
        });
        remade.update(0.03125, &at);
        assert_eq!(remade.live_count(), 0);
        // Rate 0 pauses without a debt: back up, nothing comes at once.
        e.set_rate(0.0);
        e.update(5.0, &at);
        assert_eq!(e.live_count(), 1);
        e.set_rate(16.0);
        e.update(0.03125, &at);
        assert_eq!(e.live_count(), 1, "half a particle owed");
        e.update(0.03125, &at);
        assert_eq!(e.live_count(), 2);
    }

    #[test]
    fn live_setters_make_bad_numbers_harmless_and_allocate_nothing() {
        let at = Transform3D::default();
        let mut e = emitter();
        e.update(0.5, &at);
        let live = e.live_count();
        let gradient = ParticleGradient::new(vec![(0.0, Color::BLACK), (1.0, Color::WHITE)]);
        let turbulence = ParticleTurbulence3D::new(1.0, 2.0);
        let ((), allocations) = crate::three::lights::tests::count_allocations(|| {
            e.set_rate(30.0);
            e.set_gravity(Vec3::new(0.0, -1.0, 0.0));
            e.set_turbulence(turbulence);
            e.update(0.001, &at);
        });
        assert_eq!(allocations, 0);
        e.set_color_over_life(gradient.clone());
        assert_eq!(e.settings().color_over_life, gradient);
        assert_eq!((e.settings().rate, e.settings().gravity.y), (30.0, -1.0));
        assert_eq!(e.settings().turbulence.strength, 1.0);
        assert!(e.live_count() >= live, "the living stay");
        for bad in [-5.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            e.set_rate(bad);
            assert_eq!(e.settings().rate, 0.0, "{bad}");
        }
        e.set_gravity(Vec3::new(f32::NAN, 2.0, f32::INFINITY));
        assert_eq!(e.settings().gravity, Vec3::new(0.0, 2.0, 0.0));
        e.set_turbulence(ParticleTurbulence3D::new(f32::NAN, -1.0).with_scroll(Vec3::new(f32::NAN, 1.0, 0.0)));
        let t = e.settings().turbulence;
        assert_eq!(
            (t.strength, t.frequency, t.scroll),
            (0.0, 0.0, Vec3::new(0.0, 1.0, 0.0))
        );
        e.update(0.1, &at);
        assert!(
            e.particles
                .iter()
                .all(|p| p.position.is_finite() && p.velocity.is_finite())
        );
    }

    #[test]
    fn live_gravity_and_colors_reach_the_particles_already_alive() {
        let at = Transform3D::default();
        let mut e = ParticleEmitter3D::new(ParticleSettings3D {
            rate: 0.0,
            burst: 1,
            speed: (0.0, 0.0),
            lifetime: (10.0, 10.0),
            ..Default::default()
        });
        e.update(0.0, &at);
        e.update(0.5, &at);
        let falling = e.particles[0].velocity.y;
        assert!(falling < -4.0, "{falling}");
        e.set_gravity(Vec3::ZERO);
        e.update(0.5, &at);
        assert_eq!(e.particles[0].velocity.y, falling, "gravity is off from now on");
        e.set_gravity(Vec3::new(0.0, 4.0, 0.0));
        e.update(0.5, &at);
        assert_eq!(e.particles[0].velocity.y, falling + 2.0);
        // The colors: drawn with the new gradient at the same age.
        let mut world = World::new();
        let mut camera = Camera3D::new(glam::Vec2::splat(64.0));
        camera.position = Vec3::ZERO;
        let id = world.spawn((Transform3D::default(), e));
        let mut frame = ParticleFrame::default();
        frame.collect(&mut world, &camera);
        let before = frame.instances[0].color;
        world
            .get_mut::<ParticleEmitter3D>(id)
            .expect("the emitter")
            .set_color_over_life(ParticleGradient::new(vec![(0.0, Color::rgb(1.0, 0.0, 0.0))]));
        frame.collect(&mut world, &camera);
        let after = frame.instances[0].color;
        assert_ne!(before, after);
        assert_eq!(after, linear(Color::rgb(1.0, 0.0, 0.0)));
    }

    #[test]
    #[should_panic(expected = "direction axis")]
    fn a_zero_direction_axis_is_rejected() {
        ParticleEmitter3D::new(ParticleSettings3D::default().with_direction(ParticleDirection3D::Axis(Vec3::ZERO)));
    }

    #[test]
    #[should_panic(expected = "turbulence strength and frequency")]
    fn negative_turbulence_is_rejected() {
        ParticleEmitter3D::new(ParticleSettings3D::default().with_turbulence(ParticleTurbulence3D::new(-1.0, 1.0)));
    }

    #[test]
    #[should_panic(expected = "turbulence scroll")]
    fn a_non_finite_turbulence_scroll_is_rejected() {
        ParticleEmitter3D::new(
            ParticleSettings3D::default().with_turbulence(ParticleTurbulence3D::new(1.0, 1.0).with_scroll(Vec3::new(
                f32::NAN,
                0.0,
                0.0,
            ))),
        );
    }
}
