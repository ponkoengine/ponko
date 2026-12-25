//! Tweens: something in the world goes from one value to another over a
//! time, in one line. A coin pops and fades, a door slides open, a lamp
//! comes on.
//!
//! **Maturity: tested**, from the guide chapter `tweens.md`. Game: none of the reference games; the
//! 2D template uses it. Tests: `tests/tweens.rs`. Platforms: Linux, macOS and Windows, headless
//! (the workspace tests in the list of checks). Graphics: not covered by an image test of its own.
//!
//! ```
//! use ponko::prelude::*;
//!
//! fn take_coin(ctx: &mut Ctx, coin: Entity) {
//!     let pop = Tween::scale(1.4).seconds(0.08).ease(Ease::BACK_OUT);
//!     ctx.world.tween(coin, pop.then(Tween::alpha(0.0).seconds(0.15)).then_despawn());
//! }
//!
//! fn start_platform(ctx: &mut Ctx, platform: Entity) {
//!     let up = Tween::move_by(vec2(0.0, -80.0)).seconds(2.0).ease(Ease::IN_OUT);
//!     ctx.world.tween(platform, up.there_and_back().repeat());
//! }
//! # let mut world = Game::new("t", 640, 360)
//! #     .setup(|ctx| {
//! #         let white = ctx.gfx.create_texture(1, 1, &[255; 4]);
//! #         let coin = ctx.world.spawn((d2::Transform::default(), Sprite::new(white)));
//! #         take_coin(ctx, coin);
//! #         let platform = ctx.world.spawn((d2::Transform::at(vec2(9.0, 0.0)),));
//! #         start_platform(ctx, platform);
//! #     })
//! #     .run_headless(120);
//! # let left: Vec<Vec2> = world.query::<&d2::Transform>().iter().map(|t| t.position).collect();
//! # assert_eq!(left.len(), 1, "the coin is gone");
//! # assert!((left[0] - vec2(9.0, -80.0)).length() < 0.1, "{left:?}");
//! ```
//!
//! A [`Tween`] is a plain value: build it once, give it to as many entities
//! as you like with [`tween`](WorldTweens::tween), keep it in a file. What
//! plays is on the entity, in its [`Tweens`], so saves, prefabs and levels
//! have it, and a tween that was half way when the player saved goes on from
//! there.
//!
//! Tweens run in the simulation, before the physics: they stop in a pause,
//! are slow in slow motion, and give the same positions in a replay. Frames
//! draw them smoothly in between. On an entity with
//! [`RealTime`](crate::time::RealTime) they run with the frames instead, also
//! while the game is paused.
//!
//! For the nodes of a menu there is [`UiTween`](crate::ui::UiTween), with
//! the same words and the same [`Ease`].
//!
//! See [Tweens](https://ponko.dev/guide/tweens.html) in the guide.

mod play;
mod property;

use std::sync::Arc;

use ponko_ecs::{Commands, Component, Entity, World};
use serde::{Deserialize, Serialize};

pub use play::{TweenDone, Tweens};
pub(crate) use play::{
    advance_frame, advance_tick, draw_smoothly, finish_numbered, hold_numbered, play_numbered, plays_numbered,
    stop_numbered,
};
pub use ponko_base::ease::{Bezier, Ease};
pub use property::{TweenValue, Tweened};
pub(crate) use property::{component_json, mix, numbers, put_numbers, read_transform, split, write};

use crate::ctx::Ctx;

/// One or more values on their way: see the [module](self).
///
/// Made by what it changes: [`move_to`](Self::move_to),
/// [`scale`](Self::scale), [`alpha`](Self::alpha), [`field`](Self::field),
/// ... It takes a quarter of a second and slows down as it arrives, unless
/// [`seconds`](Self::seconds) and [`ease`](Self::ease) say otherwise. It
/// starts from where the value is, unless [`from`](Self::from) does.
///
/// [`then`](Self::then) puts another one behind it, [`with`](Self::with)
/// beside it.
///
/// ```
/// use ponko::prelude::*;
///
/// let squash = Tween::scale(vec2(1.3, 0.7)).seconds(0.1);
/// let back = Tween::scale(1.0).seconds(0.4).ease(Ease::ELASTIC_OUT);
/// let land = squash.then(back);
/// assert_eq!(land.length(), 0.5);
/// ```
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tween {
    /// In the order they start.
    steps: Vec<Step>,
    /// How often it plays; 0 is for ever.
    #[serde(skip_serializing_if = "is_one")]
    times: Times,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    there_and_back: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    then_despawn: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    name: String,
    /// Which step was added last.
    #[serde(skip)]
    last: usize,
    #[serde(skip)]
    on_end: Option<Callback>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Times(u32);

impl Default for Times {
    fn default() -> Self {
        Self(1)
    }
}

fn is_one(times: &Times) -> bool {
    times.0 == 1
}

/// One value's way.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Step {
    #[serde(serialize_with = "property::without_closures")]
    change: Change,
    /// Where it goes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    to: Option<TweenValue>,
    /// Or how far from where it starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    by: Option<TweenValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    from: Option<TweenValue>,
    /// When it starts, from the start of the tween.
    #[serde(default, skip_serializing_if = "is_zero")]
    at: f32,
    #[serde(default = "quarter")]
    seconds: f32,
    #[serde(default)]
    ease: Ease,
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

fn quarter() -> f32 {
    0.25
}

/// What a step changes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Change {
    /// Nothing: it only takes its time.
    Wait,
    Position,
    Rotation,
    Scale,
    /// Red, green and blue.
    Color,
    Alpha,
    /// `Component.field`.
    Field(String),
    /// A field of the material it wears.
    #[cfg(feature = "3d")]
    Material(String),
    /// The game's own.
    #[serde(skip)]
    Call(Setter),
}

/// Takes the value each time it moves on.
#[derive(Clone)]
#[allow(clippy::type_complexity)] // said once, here
pub(crate) struct Setter(Arc<dyn Fn(&mut Ctx, Entity, TweenValue) + Send + Sync>);

#[derive(Clone)]
#[allow(clippy::type_complexity)]
struct Callback(Arc<dyn Fn(&mut Ctx, Entity) + Send + Sync>);

impl std::fmt::Debug for Setter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Setter")
    }
}

impl std::fmt::Debug for Callback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Callback")
    }
}

impl PartialEq for Setter {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl PartialEq for Callback {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Tween {
    fn one(change: Change, to: Option<TweenValue>, by: Option<TweenValue>) -> Self {
        Self {
            steps: vec![Step {
                change,
                to,
                by,
                from: None,
                at: 0.0,
                seconds: quarter(),
                ease: Ease::OUT,
            }],
            ..Self::default()
        }
    }

    fn to(change: Change, to: impl Into<TweenValue>) -> Self {
        Self::one(change, Some(to.into()), None)
    }

    /// Moves to `place`: a [`Vec2`](glam::Vec2) in 2D, a
    /// [`Vec3`](glam::Vec3) in 3D. For what is attached to something, a
    /// place in its parent's space.
    #[must_use]
    pub fn move_to(place: impl Into<TweenValue>) -> Self {
        Self::to(Change::Position, place)
    }

    /// Moves by `way` from where it is when it starts.
    #[must_use]
    pub fn move_by(way: impl Into<TweenValue>) -> Self {
        Self::one(Change::Position, None, Some(way.into()))
    }

    /// Turns to `rotation`: an angle in radians in 2D, a
    /// [`Quat`](glam::Quat) in 3D (the short way round). A plain angle in 3D
    /// is one about the up axis.
    #[must_use]
    pub fn rotate_to(rotation: impl Into<TweenValue>) -> Self {
        Self::to(Change::Rotation, rotation)
    }

    /// Turns by an angle in radians, more than a whole turn if you like. In
    /// 3D that is about the up axis (a door); give a [`Vec3`](glam::Vec3) for
    /// another one, as long as the angle: `Vec3::X * 0.5`.
    #[must_use]
    pub fn rotate_by(turn: impl Into<TweenValue>) -> Self {
        Self::one(Change::Rotation, None, Some(turn.into()))
    }

    /// Scales to `scale`: one number for all directions, or a vector.
    #[must_use]
    pub fn scale(scale: impl Into<TweenValue>) -> Self {
        Self::to(Change::Scale, scale)
    }

    /// Tints it `color`: a sprite, a model, a light, a text, a tile map, a 2D
    /// skeleton, a 3D line or decal. How see-through it is stays: that is
    /// [`alpha`](Self::alpha).
    #[must_use]
    pub fn color(color: crate::color::Color) -> Self {
        Self::to(Change::Color, color)
    }

    /// Fades it to `alpha`: 0 can't be seen, 1 hides what's behind.
    #[must_use]
    pub fn alpha(alpha: f32) -> Self {
        Self::to(Change::Alpha, alpha)
    }

    /// Any number, vector or colour in any component a scene file can hold,
    /// by its name there: `"PointLight.intensity"`, or
    /// `"Health.shield"` of a component of your own that derives `Serialize`
    /// and `Deserialize`. Unlike [`value`](Self::value) it can be saved half
    /// way. It costs more: the component is written out and read back each
    /// tick, which is nothing for ten and too much for ten thousand.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use serde::{Deserialize, Serialize};
    ///
    /// #[derive(Component, Serialize, Deserialize)]
    /// struct Shield { power: f32 }
    ///
    /// let mut world = Game::new("t", 1, 1).run_headless_with(30, |ctx| {
    /// #   ctx.world.reflect::<Shield>(); // by itself in a game
    ///     let ship = ctx.world.spawn((Shield { power: 0.0 },));
    ///     ctx.world.tween(ship, Tween::field("Shield.power", 100.0).seconds(0.5));
    /// });
    /// assert_eq!(world.query::<&Shield>().iter().next().unwrap().power, 100.0);
    /// ```
    #[must_use]
    pub fn field(path: impl Into<String>, to: impl Into<TweenValue>) -> Self {
        Self::to(Change::Field(path.into()), to)
    }

    /// A value of the material the entity wears
    /// ([`ModelMaterial`](crate::render::ModelMaterial)): `"roughness"`,
    /// `"metallic"`, `"normal_strength"`, `"color"`, `"emissive"`, or
    /// `"custom0"` to `"custom3"` of a shader of your own. Everything that
    /// wears this material changes with it: make one of its own for the one
    /// that should.
    #[cfg(feature = "3d")]
    #[must_use]
    pub fn material(field: impl Into<String>, to: impl Into<TweenValue>) -> Self {
        Self::to(Change::Material(field.into()), to)
    }

    /// Any value of a component, set by your closure. Fast, and it reaches
    /// what a [`field`](Self::field) can't, but closures aren't saved: a
    /// loaded game goes on without this part.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// #[derive(Component)]
    /// struct Heat(f32);
    ///
    /// let mut world = Game::new("t", 1, 1).run_headless_with(15, |ctx| {
    ///     let oven = ctx.world.spawn((Heat(0.0),));
    ///     let warm = Tween::value(20.0, 220.0, |heat: &mut Heat, v| heat.0 = v);
    ///     ctx.world.tween(oven, warm.seconds(0.5).ease(Ease::LINEAR));
    /// });
    /// let heat = world.query::<&Heat>().iter().next().unwrap().0;
    /// assert!((heat - 120.0).abs() < 0.1, "half way: {heat}");
    /// ```
    #[must_use]
    pub fn value<C: Component, V: Tweened>(from: V, to: V, set: impl Fn(&mut C, V) + Send + Sync + 'static) -> Self {
        Self::run(from, to, move |ctx, e, v| {
            if let Some(c) = ctx.world.get_mut::<C>(e) {
                set(c, v);
            }
        })
    }

    /// Any value at all: your closure gets it each tick, with the entity it
    /// plays on. For what belongs to no component: a resource, the volume of
    /// a bus. Not saved, like [`value`](Self::value).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, boss: Entity) {
    /// let slow = Tween::run(1.0, 0.3, |ctx, _, speed| ctx.time.set_speed(speed));
    /// ctx.world.tween(boss, slow.seconds(0.2));
    /// # }
    /// ```
    #[must_use]
    pub fn run<V: Tweened>(from: V, to: V, set: impl Fn(&mut Ctx, Entity, V) + Send + Sync + 'static) -> Self {
        let set = Setter(Arc::new(move |ctx, e, v| set(ctx, e, V::from_value(v))));
        Self::to(Change::Call(set), to).from(from)
    }

    /// Nothing, for `seconds`: a gap before what comes [`then`](Self::then).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let late = Tween::wait(0.5).then(Tween::alpha(0.0).seconds(1.0));
    /// assert_eq!(late.length(), 1.5);
    /// ```
    #[must_use]
    pub fn wait(seconds: f32) -> Self {
        Self::one(Change::Wait, None, None).seconds(seconds)
    }

    /// How long it takes; 0 is at once. In a chain it is the one added last
    /// that this, [`ease`](Self::ease) and [`from`](Self::from) are about.
    #[must_use]
    pub fn seconds(mut self, seconds: f32) -> Self {
        if let Some(step) = self.steps.get_mut(self.last) {
            step.seconds = positive(seconds);
        }
        self
    }

    /// How it speeds up and slows down on its way.
    #[must_use]
    pub fn ease(mut self, ease: Ease) -> Self {
        if let Some(step) = self.steps.get_mut(self.last) {
            step.ease = ease;
        }
        self
    }

    /// Starts from `from` instead of where the value is. If it has to wait
    /// for its turn, it waits there.
    #[must_use]
    pub fn from(mut self, from: impl Into<TweenValue>) -> Self {
        if let Some(step) = self.steps.get_mut(self.last) {
            step.from = Some(from.into());
        }
        self
    }

    /// `next` starts when everything so far has ended. The parts of `next`
    /// play once: [`repeat`](Self::repeat), [`times`](Self::times) and
    /// [`there_and_back`](Self::there_and_back) are about a whole tween, so
    /// say them at the end.
    #[must_use]
    pub fn then(self, next: Tween) -> Self {
        let start = self.length();
        self.at(start, next)
    }

    /// `other` starts together with the one added last.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let away = Tween::move_by(vec2(0.0, -40.0)).seconds(0.6).with(Tween::alpha(0.0).seconds(0.6));
    /// assert_eq!(away.length(), 0.6);
    /// ```
    #[must_use]
    pub fn with(self, other: Tween) -> Self {
        let start = self.steps.get(self.last).map_or(0.0, |s| s.at);
        self.at(start, other)
    }

    /// `other` starts `seconds` after the start.
    #[must_use]
    pub fn at(mut self, seconds: f32, other: Tween) -> Self {
        let start = positive(seconds);
        for (i, mut step) in other.steps.into_iter().enumerate() {
            step.at += start;
            let index = self.steps.partition_point(|s| s.at <= step.at);
            // The last one of the other's is the last one of both.
            if i == other.last {
                self.last = index;
            } else if index <= self.last {
                self.last += 1;
            }
            self.steps.insert(index, step);
        }
        self.then_despawn |= other.then_despawn;
        self.on_end = self.on_end.or(other.on_end);
        if self.name.is_empty() {
            self.name = other.name;
        }
        self
    }

    /// Starts again whenever it ends, from the values it first started from,
    /// until it is stopped.
    #[must_use]
    pub fn repeat(self) -> Self {
        self.times(0)
    }

    /// Plays `times` times. 0 is for ever, as [`repeat`](Self::repeat) says.
    #[must_use]
    pub fn times(mut self, times: u32) -> Self {
        self.times = Times(times);
        self
    }

    /// Plays forward and then backward, so it ends where it began. Twice as
    /// long, and that counts as one time.
    #[must_use]
    pub fn there_and_back(mut self) -> Self {
        self.there_and_back = true;
        self
    }

    /// Despawns the entity at the end, with what is attached to it.
    #[must_use]
    pub fn then_despawn(mut self) -> Self {
        self.then_despawn = true;
        self
    }

    /// Runs `then` at the end. It isn't saved: where a loaded game must go
    /// on as well, give the tween a [`name`](Self::named) and read
    /// [`TweenDone`].
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, door: Entity, clunk: Sound) {
    /// let open = Tween::move_by(vec3(0.0, 2.5, 0.0)).seconds(1.2).ease(Ease::IN_OUT);
    /// ctx.world.tween(door, open.on_end(move |ctx, _| { ctx.audio.play(clunk); }));
    /// # }
    /// ```
    #[must_use]
    pub fn on_end(mut self, then: impl Fn(&mut Ctx, Entity) + Send + Sync + 'static) -> Self {
        self.on_end = Some(Callback(Arc::new(then)));
        self
    }

    /// Gives it a name: the one in its [`TweenDone`], and for
    /// [`stop_tween`](WorldTweens::stop_tween).
    #[must_use]
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// Whether it [repeats](Self::repeat) for ever.
    #[must_use]
    pub fn is_endless(&self) -> bool {
        self.times.0 == 0
    }

    /// How long it plays one time, in seconds (one way of a
    /// [`there_and_back`](Self::there_and_back)).
    #[must_use]
    pub fn length(&self) -> f32 {
        self.steps.iter().map(|s| s.at + s.seconds).fold(0.0, f32::max)
    }
}

fn positive(seconds: f32) -> f32 {
    if seconds.is_finite() { seconds.max(0.0) } else { 0.0 }
}

/// Plays [`Tween`]s on the entities of a [`World`].
///
/// Comes in with `use ponko::prelude::*;`.
pub trait WorldTweens {
    /// Plays `tween` on `e`. What it changes it takes over: another tween
    /// that was moving the same thing leaves it where it is and goes on with
    /// the rest of its own. Different things move side by side. Does nothing
    /// if `e` is gone.
    ///
    /// An entity that moves gets a
    /// [`SmoothMotion`](crate::smooth::SmoothMotion), so frames between two
    /// ticks draw it in between.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// let mut door = None;
    /// let world = Game::new("t", 1, 1).run_headless_with(60, |ctx| {
    ///     let e = ctx.world.spawn((d2::Transform::default(),));
    ///     ctx.world.tween(e, Tween::move_to(vec2(0.0, 50.0)).seconds(1.0));
    ///     door = Some(e);
    /// });
    /// assert_eq!(world.get::<d2::Transform>(door.unwrap()).unwrap().position, vec2(0.0, 50.0));
    /// ```
    fn tween(&mut self, e: Entity, tween: Tween);

    /// Stops the tweens called `name` on `e`, where they are.
    fn stop_tween(&mut self, e: Entity, name: &str);

    /// Stops every tween on `e`, where it is.
    fn stop_tweens(&mut self, e: Entity);

    /// Whether a tween plays on `e`.
    fn is_tweening(&self, e: Entity) -> bool;
}

/// [`WorldTweens::tween`] for systems that can't change the world directly.
///
/// Comes in with `use ponko::prelude::*;`.
pub trait CommandsTweens {
    /// Plays `tween` on `e` when the commands are applied.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// #[derive(Component)]
    /// struct Hurt;
    ///
    /// fn flash(ctx: &mut Ctx) {
    ///     ctx.world.query::<(Entity, &Hurt)>().for_each(|(e, _)| {
    ///         ctx.commands.tween(e, Tween::color(Color::WHITE).from(Color::RED).seconds(0.2));
    ///         ctx.commands.remove::<Hurt>(e);
    ///     });
    /// }
    /// # Game::new("t", 1, 1).sim_system(flash).run_headless(1);
    /// ```
    fn tween(&mut self, e: Entity, tween: Tween);
}

impl CommandsTweens for Commands {
    fn tween(&mut self, e: Entity, tween: Tween) {
        self.add(move |world: &mut World| WorldTweens::tween(world, e, tween));
    }
}
