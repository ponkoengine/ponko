//! Particle effects: dust, sparks, smoke and pickup flashes from one
//! component.
//!
//! See [Particles](https://ponko.dev/guide/drawing.html#particles) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `drawing.md`. Game: Coin Dash and Ember Hop,
//! packaged and played by the list of checks (recorded on macOS). Tests: the 2D render tests
//! (`draw_order_render_test.rs`, `views2d_render_test.rs`, `atlas_render_test.rs`, ...). Platforms:
//! Linux, macOS and Windows, headless (the workspace tests in the list of checks). Graphics: the
//! packaged games run in a window on Linux (software Vulkan under Xvfb), macOS and Windows (DirectX
//! 12, WARP when there is no GPU); Coin Dash also runs in headless Chromium and WebKit on WebGL2;
//! offscreen render tests, required on Windows (DirectX 12 on the WARP software adapter) and run on
//! Linux and macOS only where a GPU is found. Missing: a run on Linux and Windows recorded under
//! `check-results/` for this release (#500, #528); the level is tested until it lands (#474).
//!
//! A [`d2::ParticleEmitter`](crate::d2::ParticleEmitter) next
//! to a [`d2::Transform`](crate::d2::Transform) spawns small sprites at a rate or in bursts, moves
//! them, and draws them in the sprite batch at the emitter's `z`, with the
//! sprite [`BlendMode`](crate::render::BlendMode)s and
//! [`SpriteMaterial`](crate::render::SpriteMaterial)s. The 3D emitter
//! (`d3::ParticleEmitter`, feature `3d`) shares its vocabulary and the
//! simulation code: [`ParticleCurve`], [`ParticleGradient`] and
//! [`ParticleSpace`], the types of this module, are the same in both.
//!
//! ```
//! use ponko::prelude::*;
//! use ponko::d2::{ParticleEmitter, ParticleSettings, ParticleShape};
//! use ponko::render::BlendMode;
//! use ponko::particles::ParticleGradient;
//!
//! let sparks = ParticleSettings::default()
//!     .with_rate(80.0)
//!     .with_shape(ParticleShape::Cone { angle: 0.4 })
//!     .with_speed(120.0, 240.0)
//!     .with_color_over_life(ParticleGradient::new(vec![
//!         (0.0, Color::rgb(1.0, 0.9, 0.4)),
//!         (1.0, Color::rgba(1.0, 0.3, 0.0, 0.0)),
//!     ]))
//!     .with_blend(BlendMode::Additive)
//!     .with_z(2.0);
//! let mut world = World::new();
//! world.spawn((ponko::d2::Transform::at(vec2(400.0, 300.0)), ParticleEmitter::new(sparks)));
//! ```
//!
//! For an effect that plays once and goes, one call:
//! [`Ctx::play_effect`](crate::ctx::Ctx::play_effect).

#![deny(missing_docs)]

#[doc(inline)]
pub use crate::particles2d::{ParticleCurve, ParticleGradient, ParticleSpace, ParticleSpawn};

mod file;
#[doc(inline)]
pub use file::EffectDirection;

use glam::Vec2;
use ponko_ecs::{Component, Entity};

use crate::ctx::Ctx;
use crate::d2;
#[cfg(feature = "3d")]
use crate::d3;
use crate::particles2d::Particle;
use crate::reflect::NotSaved;
#[cfg(feature = "3d")]
use glam::{Quat, Vec3};

/// Most pools kept for the next effects.
const MAX_SPARE: usize = 256;

/// What [`Ctx::play_effect`] keeps between effects.
#[derive(Default)]
pub(crate) struct Effects {
    /// Played so far: each gets other random numbers.
    played: u64,
    pools2d: Vec<Vec<Particle<Vec2>>>,
    #[cfg(feature = "3d")]
    pools3d: Vec<Vec<Particle<Vec3>>>,
    riding2d: Vec<(Entity, On<d2::Transform>)>,
    #[cfg(feature = "3d")]
    riding3d: Vec<(Entity, On<d3::Transform>)>,
    /// The effect files played so far; `None` for one that can't be. Emptied
    /// when a prefab file changes.
    pub(crate) files: std::collections::HashMap<String, Option<std::rc::Rc<file::EffectFile>>>,
    /// The emitters of the file played last.
    placed: Vec<file::Placed>,
    /// Files played in the wrong dimension, which was said.
    #[cfg(feature = "3d")]
    said: std::collections::HashSet<String>,
    /// The particles that are models.
    #[cfg(feature = "3d")]
    pub(crate) models: crate::three::particles::ModelParticles,
}

/// Room for `needed` particles: a pool of an effect that is over, or a new one.
fn take_pool<P>(pools: &mut Vec<Vec<P>>, needed: usize) -> Vec<P> {
    match pools.iter().rposition(|p| p.capacity() >= needed) {
        Some(i) => pools.swap_remove(i),
        None => Vec::with_capacity(needed),
    }
}

fn give_pool<P>(pools: &mut Vec<Vec<P>>, mut pool: Vec<P>) {
    if pools.len() < MAX_SPARE {
        pool.clear();
        pools.push(pool);
    }
}

/// An effect that follows an entity: not an `Attached`, which goes away
/// with its parent.
#[derive(Debug, Clone, Copy, Component)]
#[component(no_reflect)]
struct Rides2D(On<d2::Transform>);
/// [`Rides2D`] in 3D.
#[cfg(feature = "3d")]
#[derive(Debug, Clone, Copy, Component)]
#[component(no_reflect)]
struct Rides3D(On<d3::Transform>);

#[derive(Debug, Clone, Copy)]
struct On<T> {
    to: Entity,
    offset: T,
}

mod sealed {
    use super::*;
    pub trait Sealed {
        type At: Copy;
        type Direction;
        fn spawn(&self, ctx: &mut Ctx, at: Self::At) -> Entity;
        /// `at` turned so that the effect's "up" points along `direction`.
        fn turned(at: Self::At, direction: Self::Direction) -> Self::At;
        /// Places the effect at `at`, in the space of `to` if there is one.
        fn place(ctx: &mut Ctx, effect: Entity, at: Self::At, to: Option<Entity>);
    }
}
use sealed::Sealed;

/// The settings [`Ctx::play_effect`] plays:
/// [`d2::ParticleSettings`](crate::d2::ParticleSettings) and
/// `d3::ParticleSettings`, and the name of an effect file.
pub trait EffectSettings: Sealed {}
impl EffectSettings for d2::ParticleSettings {}
#[cfg(feature = "3d")]
impl EffectSettings for d3::ParticleSettings {}

/// The two dimensions, which differ in their types and in which way is up.
macro_rules! effects_in {
    ($d:ident, $Rides:ident, $Vec:ty, $pools:ident, $riding:ident, $turn:expr, $compose:expr) => {
        impl Sealed for $d::ParticleSettings {
            type At = $d::Transform;
            type Direction = $Vec;

            #[track_caller]
            fn spawn(&self, ctx: &mut Ctx, at: Self::At) -> Entity {
                crate::error::OrPanic::or_panic($d::ParticleEmitter::check(self));
                ctx.effects.played += 1;
                let seed = ctx.effects.played.wrapping_mul(0x9E37_79B9_7F4A_7C15);
                let room = self.timing().needed(self.lifetime.1, self.max_particles);
                let pool = take_pool(&mut ctx.effects.$pools, room);
                let emitter = $d::ParticleEmitter::effect(self, seed, pool);
                ctx.world.spawn_derived((at, emitter, NotSaved))
            }

            fn turned(at: Self::At, direction: $Vec) -> Self::At {
                match direction.try_normalize() {
                    Some(direction) => $d::Transform {
                        rotation: $turn(direction),
                        ..at
                    },
                    None => at,
                }
            }

            fn place(ctx: &mut Ctx, effect: Entity, at: Self::At, to: Option<Entity>) {
                let parent = to.and_then(|to| ctx.world.get::<$d::Transform>(to).copied());
                if let (Some(to), Some(_)) = (to, parent) {
                    ctx.world.insert(effect, $Rides(On { to, offset: at }));
                }
                let at = parent.map_or(at, |parent| $compose(&parent, &at));
                if let Some(t) = ctx.world.get_mut::<$d::Transform>(effect) {
                    *t = at;
                }
            }
        }

        impl Rider for $Rides {
            fn follow(ctx: &mut Ctx) {
                let mut riding = std::mem::take(&mut ctx.effects.$riding);
                ctx.world
                    .query::<(Entity, &$Rides)>()
                    .for_each(|(e, on)| riding.push((e, on.0)));
                for (e, on) in riding.drain(..) {
                    match ctx.world.get::<$d::Transform>(on.to).copied() {
                        Some(parent) => {
                            if let Some(t) = ctx.world.get_mut::<$d::Transform>(e) {
                                *t = $compose(&parent, &on.offset);
                            }
                        }
                        // It finishes where it was.
                        None => {
                            ctx.world.remove::<$Rides>(e);
                        }
                    }
                }
                ctx.effects.$riding = riding;
            }

            fn end(ctx: &mut Ctx, dt: f64) {
                let mut gone = std::mem::take(&mut ctx.spare_expired);
                ctx.world
                    .query::<(Entity, &mut $d::ParticleEmitter)>()
                    .filter::<ponko_ecs::Without<crate::net::Replica>>()
                    .for_each(|(e, emitter)| {
                        if emitter.ends(dt) {
                            gone.push(e);
                        }
                    });
                // The order ids are reused in, as for lifetimes.
                gone.sort_unstable();
                for e in gone.drain(..) {
                    if let Some(emitter) = ctx.world.get_mut::<$d::ParticleEmitter>(e) {
                        let pool = std::mem::take(&mut emitter.particles);
                        give_pool(&mut ctx.effects.$pools, pool);
                    }
                    crate::timers::despawn_all(&mut ctx.world, e);
                }
                ctx.spare_expired = gone;
            }
        }
    };
}

/// What the systems do for the effects of one dimension.
trait Rider {
    fn follow(ctx: &mut Ctx);
    fn end(ctx: &mut Ctx, dt: f64);
}

effects_in!(
    d2,
    Rides2D,
    Vec2,
    pools2d,
    riding2d,
    // Up is -Y, a quarter turn before +X.
    |direction: Vec2| direction.to_angle() + std::f32::consts::FRAC_PI_2,
    |parent: &d2::Transform, offset: &d2::Transform| d2::Transform {
        scale: offset.scale,
        ..parent.to_world(offset)
    }
);
#[cfg(feature = "3d")]
effects_in!(
    d3,
    Rides3D,
    Vec3,
    pools3d,
    riding3d,
    |direction: Vec3| Quat::from_rotation_arc(Vec3::Y, direction),
    crate::attach::compose3d
);

/// Places the effects that follow an entity. Before the emitters advance.
pub(crate) fn move_effects(ctx: &mut Ctx) {
    Rides2D::follow(ctx);
    #[cfg(feature = "3d")]
    Rides3D::follow(ctx);
}

/// Despawns the emitters that are over and asked for it. Each tick.
pub(crate) fn end_effects(ctx: &mut Ctx) {
    let dt = ctx.time.fixed_step();
    Rides2D::end(ctx, dt);
    #[cfg(feature = "3d")]
    Rides3D::end(ctx, dt);
}

impl Ctx {
    /// Plays a particle effect once, at a point or a transform: dust on
    /// landing, sparks on a hit. Its entity goes away by itself when the
    /// last particle is gone. What it looks like is in an effect file, made
    /// in the editor:
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, feet: Vec2, wall: Vec2, hero: Entity) {
    /// ctx.play_effect("effects/dust.json", feet);
    /// ctx.play_effect("effects/sparks.json", feet).facing(wall);
    /// ctx.play_effect("effects/glow.json", Vec2::ZERO).attached_to(hero);
    /// # }
    /// ```
    ///
    /// An effect file is a prefab whose entities have emitters; all of them
    /// play. It is read once ([`load_effect`](Self::load_effect) does so
    /// ahead), and again when it changes while the game runs. For one that is
    /// missing nothing is played, and the console says so once.
    ///
    /// Or it is in settings made in code; keep them in a resource, as you
    /// keep textures.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::d2::{ParticleSettings, ParticleShape};
    ///
    /// struct Effects { dust: ParticleSettings }
    ///
    /// fn land(ctx: &mut Ctx, feet: Vec2) {
    ///     let dust = ctx.world.resource::<Effects>().dust.clone(); // cheap
    ///     ctx.play_effect(&dust, feet);
    /// }
    ///
    /// let world = Game::new("t", 1, 1).run_headless_with(60, |ctx| {
    ///     let dust = ParticleSettings::default()
    ///         .with_rate(0.0)
    ///         .with_burst(12)
    ///         .with_shape(ParticleShape::Cone { angle: 1.2 })
    ///         .with_lifetime(0.2, 0.5);
    ///     ctx.world.insert_resource(Effects { dust });
    ///     land(ctx, vec2(40.0, 80.0));
    /// });
    /// assert_eq!(world.len(), 0);
    /// ```
    ///
    /// - The same settings look a little different each time, and the same in
    ///   each replay.
    /// - Settings that loop play for one `duration`.
    /// - The effect isn't in saves, and its memory is used again for the
    ///   next ones.
    /// - It is output, not part of the simulation: its entity has an id of
    ///   its own kind ([`World::spawn_derived`](ponko_ecs::World::spawn_derived))
    ///   and isn't in the world hash. So a player may see an effect that
    ///   others don't, in a lockstep or rollback session too.
    ///
    /// # Panics
    /// For settings `ParticleEmitter::new` refuses.
    #[track_caller]
    pub fn play_effect<S: EffectSettings + ?Sized>(
        &mut self,
        settings: &S,
        at: impl Into<S::At>,
    ) -> PlayedEffect<'_, S> {
        let at = at.into();
        let entity = settings.spawn(self, at);
        PlayedEffect {
            ctx: self,
            entity,
            at,
            to: None,
        }
    }
}

/// An effect that [`Ctx::play_effect`] has just begun: turn it, attach it,
/// or let it be.
pub struct PlayedEffect<'a, S: EffectSettings + ?Sized> {
    ctx: &'a mut Ctx,
    entity: Entity,
    at: S::At,
    to: Option<Entity>,
}

impl<S: EffectSettings + ?Sized> PlayedEffect<'_, S> {
    /// Turns the effect so that its "up" points along `direction`: the way
    /// a cone sprays, such as a wall's normal for sparks. A direction of
    /// length 0 turns nothing.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::d2::{ParticleSettings, ParticleShape};
    /// # Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    /// let sparks = ParticleSettings::default().with_burst(9).with_shape(ParticleShape::Cone { angle: 0.4 });
    /// ctx.play_effect(&sparks, vec2(10.0, 10.0)).facing(Vec2::X); // to the right
    /// # });
    /// ```
    pub fn facing(mut self, direction: impl Into<S::Direction>) -> Self {
        self.at = S::turned(self.at, direction.into());
        S::place(self.ctx, self.entity, self.at, self.to);
        self
    }

    /// Lets the effect follow `entity`; where it was to play is then an
    /// offset in that entity's space. If the entity goes away, the effect
    /// finishes where it was. An entity without a transform is not followed.
    pub fn attached_to(mut self, entity: Entity) -> Self {
        self.to = Some(entity);
        S::place(self.ctx, self.entity, self.at, self.to);
        self
    }

    /// The effect's entity, to [stop](crate::d2::ParticleEmitter::stop) it
    /// or despawn it early. That of the first emitter for a file, and
    /// [`Entity::NOBODY`] for a file that can't be played.
    #[must_use]
    pub fn entity(&self) -> Entity {
        self.entity
    }
}
