//! Cooldowns, repeating timers, "was true a moment ago" and entities that
//! go away by themselves: [`Cooldown`], [`Repeat`], [`Recent`] and
//! [`Lifetime`].
//!
//! **Maturity: tested**, no guide chapter. Game: none. Tests: `tests/timers.rs`,
//! `tests/cookbook_time.rs`. Platforms: Linux, macOS and Windows, headless (the workspace tests in
//! the list of checks). Graphics: not involved. Missing: a reference game that uses it.
//!
//! See [Time and timers](https://ponko.dev/guide/cookbook/time.html) in the guide.
//!
//! None of them has to be counted down. They hold the simulation time at
//! which something happens, and you ask them with `&ctx.time`: a pause holds
//! them, slow motion stretches them, and a replay or a rollback gives the
//! same answers. In a frame system the clock stands at the last tick, which
//! is right for a cooldown bar.
//!
//! `ctx.time.pause()` stops them with everything else. A pause menu that is
//! a [state](crate::state) of the game keeps the simulation running under
//! it: hold them there with [`Ctx::hold_timers`](crate::ctx::Ctx::hold_timers).
//!
//! All are plain data with serde: fields of your own components and
//! resources. A world save ([`Ctx::save_world`](crate::ctx::Ctx::save_world)) brings the
//! clock back with them, so a cooldown goes on where it was. In a save file
//! of your own, write [`Cooldown::left`] instead of the cooldown. Should the
//! clock have gone back all the same, a cooldown is ready rather than stuck.
//!
//! ```
//! use ponko::prelude::*;
//!
//! #[derive(Component)]
//! struct Gun { ready: Cooldown }
//!
//! fn shoot(ctx: &mut Ctx) {
//!     let firing = ctx.input.key_down(Key::Space);
//!     ctx.world.query::<&mut Gun>().for_each(|gun| {
//!         if firing && gun.ready.try_use(&ctx.time) {
//!             // Gone by itself after two seconds.
//!             ctx.commands.spawn((d2::Transform::default(), Lifetime::seconds(2.0)));
//!         }
//!     });
//! }
//! # Game::new("t", 1, 1).sim_system(shoot).run_headless_with(1, |ctx| { ctx.world.spawn((Gun { ready: Cooldown::new(0.25) },)); });
//! ```
#![deny(missing_docs)]

use ponko_ecs::{Component, Entity, World};
use serde::{Deserialize, Serialize};

use crate::ctx::Ctx;
use crate::time::Time;

/// What two times may differ by and still count as the same: far less than a
/// tick, far more than the rounding of `f32` seconds. Without it 0.1 s at
/// 60 ticks per second would end after 6 or after 7 ticks, by chance.
const SAME: f64 = 1e-4;

/// Most times [`Repeat::due`] reports at once; what is older is dropped.
const MAX_DUE: u32 = 32;

/// Seconds without a call that are a rest for a [`Repeat`] that was called
/// only once so far, so that nothing says how often its system runs.
const REST: f64 = 1.0;

/// Seconds as a time span: NaN and negative ones are 0.
fn span(seconds: f32) -> f32 {
    seconds.max(0.0)
}

/// Something that can be used again only after a while: a gun, a dash, a
/// moment of safety after a hit.
///
/// ```
/// use ponko::prelude::*;
///
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let mut dash = Cooldown::new(0.5);
///     assert!(dash.try_use(&ctx.time)); // starts ready
///     assert!(!dash.try_use(&ctx.time)); // and now it isn't, for half a second
///     assert_eq!(dash.left(&ctx.time), 0.5);
///     assert_eq!(dash.fraction(&ctx.time), 0.0); // for a bar: 1 is ready
/// });
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Cooldown {
    seconds: f32,
    /// The simulation time at which it is ready again; 0 if never used.
    #[serde(default)]
    ready_at: f64,
}

impl Cooldown {
    /// Ready now, and `seconds` after each use. With 0 it is always ready.
    #[must_use]
    pub fn new(seconds: f32) -> Self {
        Self {
            seconds: span(seconds),
            ready_at: 0.0,
        }
    }

    /// Whether it can be used.
    #[must_use]
    pub fn ready(&self, time: &Time) -> bool {
        self.left(time) == 0.0
    }

    /// Uses it if it is ready, and says whether it was: the one call a gun
    /// needs.
    #[must_use = "says whether it was ready; `start` starts it without asking"]
    pub fn try_use(&mut self, time: &Time) -> bool {
        let ready = self.ready(time);
        if ready {
            self.start(time);
        }
        ready
    }

    /// Starts it from the beginning, ready or not.
    pub fn start(&mut self, time: &Time) {
        self.ready_at = time.timer_time() + f64::from(self.seconds);
    }

    /// Makes it ready.
    pub fn reset(&mut self) {
        self.ready_at = 0.0;
    }

    /// Seconds until it is ready; 0 if it is.
    #[must_use]
    pub fn left(&self, time: &Time) -> f32 {
        let left = self.ready_at - time.timer_time();
        // More than a whole cooldown: the clock went back.
        if left <= SAME || left > f64::from(self.seconds) + SAME {
            0.0
        } else {
            left as f32
        }
    }

    /// How far it is: 0 just used, 1 ready. For a bar or a button.
    #[must_use]
    pub fn fraction(&self, time: &Time) -> f32 {
        match self.left(time) {
            0.0 => 1.0,
            left => (1.0 - left / self.seconds).clamp(0.0, 1.0),
        }
    }

    /// How long it takes, in seconds.
    #[must_use]
    pub fn seconds(&self) -> f32 {
        self.seconds
    }

    /// Changes how long it takes. The time that has passed since the last
    /// use counts: 0.4 s into a cooldown of 1 s, `set_seconds(0.5)` leaves
    /// 0.1 s.
    pub fn set_seconds(&mut self, seconds: f32) {
        let seconds = span(seconds);
        if self.ready_at > 0.0 {
            self.ready_at += f64::from(seconds) - f64::from(self.seconds);
        }
        self.seconds = seconds;
    }
}

/// Something that happens again and again: a spawner, a poison's bite.
///
/// ```
/// use ponko::prelude::*;
///
/// #[derive(Component)]
/// struct Spawner { every: Repeat }
/// #[derive(Component)]
/// struct Critter;
///
/// let mut world = Game::new("t", 1, 1)
///     .sim_system(|ctx: &mut Ctx| {
///         ctx.world.query::<&mut Spawner>().for_each(|spawner| {
///             for _ in 0..spawner.every.due(&ctx.time) {
///                 ctx.commands.spawn((Critter,));
///             }
///         });
///     })
///     .run_headless_with(301, |ctx| {
///         ctx.world.spawn((Spawner { every: Repeat::new(2.0) },));
///     });
/// assert_eq!(world.query::<&Critter>().count(), 2); // after 2 and after 4 seconds
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Repeat {
    seconds: f32,
    /// Seconds from the first call to the first time.
    delay: f32,
    /// The simulation time of the next one; 0 before the first call.
    #[serde(default)]
    next: f64,
    /// The simulation time of the last call.
    #[serde(default)]
    asked: f64,
    /// Seconds between the last two calls; 0 before the second.
    #[serde(default)]
    step: f64,
}

impl Repeat {
    /// Every `seconds`, the first time `seconds` after the first call of
    /// [`due`](Self::due).
    ///
    /// # Panics
    /// If `seconds` isn't more than 0: it would happen without end.
    #[must_use]
    #[track_caller]
    pub fn new(seconds: f32) -> Self {
        assert!(
            seconds > 0.0,
            "Repeat::new: the seconds between two times must be more than 0, not {seconds}"
        );
        Self {
            seconds,
            delay: seconds,
            next: 0.0,
            asked: 0.0,
            step: 0.0,
        }
    }

    /// The same with the first time after `delay` seconds; 0 is at once.
    #[must_use]
    pub fn after(self, delay: f32) -> Self {
        Self {
            delay: span(delay),
            next: 0.0,
            ..self
        }
    }

    /// How many times it was due since the last call: usually 0, sometimes
    /// 1, and more when ticks are longer than the seconds in between (at
    /// most 32). Call it every tick and do the thing that many times.
    ///
    /// Time in which nobody asked isn't made up for: a spawner whose entity
    /// was [`Disabled`](crate::hierarchy::Disabled) for a minute, or whose
    /// system didn't run in the shop, goes on with one at most and then in
    /// its rhythm. A system that runs only every few ticks loses none.
    #[must_use = "says how many times to do it"]
    pub fn due(&mut self, time: &Time) -> u32 {
        let now = time.timer_time();
        let every = f64::from(self.seconds);
        if every <= 0.0 {
            return 0; // only from a file: `new` refuses it
        }
        // The first call, or the clock went back.
        if self.next == 0.0 || self.next - now > every.max(f64::from(self.delay)) + SAME {
            self.next = now + f64::from(self.delay);
            self.asked = now;
            self.step = 0.0;
        }
        let since = now - self.asked;
        // Longer than a slow tick or the system's period: it rested.
        let usual = if self.step > 0.0 { self.step * 2.0 } else { REST };
        let rested = since > every && since > usual + SAME;
        if since > 0.0 {
            (self.asked, self.step) = (now, since);
        }
        if rested && self.next <= now + SAME {
            self.next = now + every;
            return 1;
        }
        let mut due = 0;
        while self.next <= now + SAME {
            if due == MAX_DUE {
                self.next = now + every;
                break;
            }
            due += 1;
            self.next += every;
        }
        due
    }

    /// Starts over, as if it had just been made.
    pub fn restart(&mut self) {
        self.next = 0.0;
    }
}

/// Whether something was true a moment ago: jumping just after the ledge
/// ("coyote time"), a jump pressed just before landing.
///
/// ```
/// use ponko::prelude::*;
///
/// #[derive(Component, Default)]
/// struct Hero { grounded: Recent, jump: Recent }
///
/// fn jump(ctx: &mut Ctx) {
///     let (on_floor, pressed) = (true, ctx.input.key_pressed(Key::Space));
///     ctx.world.query::<&mut Hero>().for_each(|hero| {
///         hero.grounded.set(&ctx.time, on_floor);
///         hero.jump.set(&ctx.time, pressed);
///         if hero.jump.within(&ctx.time, 0.12) && hero.grounded.within(&ctx.time, 0.1) {
///             hero.jump.clear(); // or the next ticks would jump again
///             hero.grounded.clear();
///             // ... up
///         }
///     });
/// }
/// # Game::new("t", 1, 1).sim_system(jump).run_headless_with(2, |ctx| { ctx.world.spawn((Hero::default(),)); });
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Recent {
    /// The simulation time at which it was last true.
    last: Option<f64>,
}

impl Recent {
    /// Never true so far.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Notes whether it is true now. False changes nothing: it stays true
    /// for as long as [`within`](Self::within) allows.
    pub fn set(&mut self, time: &Time, now: bool) {
        if now {
            self.mark(time);
        }
    }

    /// Notes that it is true now.
    pub fn mark(&mut self, time: &Time) {
        self.last = Some(time.timer_time());
    }

    /// Whether it was true at some point in the last `seconds`. With 0:
    /// whether it is true in this tick.
    #[must_use]
    pub fn within(&self, time: &Time, seconds: f32) -> bool {
        let Some(last) = self.last else { return false };
        // Before `last`: the clock went back.
        (-SAME..=f64::from(span(seconds)) + SAME).contains(&(time.timer_time() - last))
    }

    /// Forgets it. Do it when you used it, so one press isn't two jumps.
    pub fn clear(&mut self) {
        self.last = None;
    }
}

/// Despawns its entity after a time, with everything attached to it: a
/// bullet, a corpse, a floating number. Nothing to do for the game: the
/// engine takes them away at the end of the tick
/// ([`systems::expire_lifetimes`](crate::systems::expire_lifetimes)).
///
/// The time counts from the end of the tick the entity is first there, so
/// a prefab or a scene can hold one too (`"Lifetime": {"seconds": 2.0}`).
///
/// While its entity is [`Disabled`](crate::hierarchy::Disabled) it stays, but
/// its time runs: once enabled again it goes at the end of that tick if its
/// time is over.
///
/// In a networked game the server's despawn counts: a client's copy of a
/// server entity isn't taken away by its `Lifetime`.
///
/// ```
/// use ponko::prelude::*;
///
/// let mut world = Game::new("t", 1, 1).run_headless_with(121, |ctx| {
///     ctx.world.spawn((d2::Transform::default(), Lifetime::seconds(2.0)));
///     ctx.world.spawn((d2::Transform::default(), Lifetime::seconds(5.0).fade(0.3)));
/// });
/// assert_eq!(world.query::<&Lifetime>().count(), 1);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Component)]
#[repr(C)] // shared with C/C++ (`PonkoLifetime`)
pub struct Lifetime {
    /// How long it lives.
    #[field(range = 0.0..=60.0, unit = "s")]
    seconds: f32,
    /// How long it fades out at the end of its life.
    #[serde(default)]
    #[field(range = 0.0..=10.0, unit = "s")]
    fade: f32,
    /// The simulation time of its end; 0 until the engine first sees it.
    #[serde(default)]
    #[field(read_only, unit = "s")]
    until: f64,
}

impl Lifetime {
    /// Gone after `seconds`. With 0 it goes at the end of the tick.
    #[must_use]
    pub fn seconds(seconds: f32) -> Self {
        Self {
            seconds: span(seconds),
            fade: 0.0,
            until: 0.0,
        }
    }

    /// Fades its [`Sprite`](crate::d2::Sprite) out over the last `seconds`.
    #[must_use]
    pub fn fade(self, seconds: f32) -> Self {
        Self {
            fade: span(seconds),
            ..self
        }
    }

    /// Seconds until it goes.
    #[must_use]
    pub fn left(&self, time: &Time) -> f32 {
        if self.until == 0.0 {
            return self.seconds;
        }
        (self.until - time.timer_time()).clamp(0.0, f64::from(self.seconds)) as f32
    }

    /// Whether the engine still has to set when it ends: it is new, or the
    /// clock went back.
    fn starts(&self, now: f64) -> bool {
        self.until == 0.0 || self.until - now > f64::from(self.seconds) + SAME
    }
}

/// Where the timers' clock stands: a resource, so saves, rollbacks and
/// players who join have it. In the world from the first time it is held.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct TimerClock {
    /// Ticks that ran while it was held.
    held: u64,
    hold: bool,
}

/// Reflects [`TimerClock`], so saves hold it: on first use, so that other
/// games don't list it among their resources.
fn reflect(world: &mut World) {
    crate::reflect::WorldReflect::reflect_resource::<TimerClock>(world);
}

/// `save` is about to be loaded, which may hold the resource.
pub(crate) fn before_world_load(world: &mut World, save: &serde_json::Value) {
    if save["resources"].get("TimerClock").is_some() {
        reflect(world);
    }
}

/// A tick is over: counts it if the clock was held.
pub(crate) fn tick_ran(world: &mut World) {
    if let Some(clock) = world.get_resource_mut::<TimerClock>() {
        clock.held += u64::from(clock.hold);
    }
}

/// A headless tick in which the game is paused: no time passes for them.
pub(crate) fn tick_paused(world: &mut World) {
    if world.get_resource::<TimerClock>().is_none() {
        reflect(world);
        world.insert_resource(TimerClock::default());
    }
    let clock = world.resource_mut::<TimerClock>();
    clock.held += u64::from(!clock.hold);
}

pub(crate) fn held_ticks(world: &World) -> u64 {
    world.get_resource::<TimerClock>().map_or(0, |c| c.held)
}

/// The world came from `save`. One without the resource was never held, but
/// a load leaves resources alone that the save doesn't have.
pub(crate) fn clock_loaded(world: &mut World, save: &serde_json::Value) {
    if save["resources"].get("TimerClock").is_none() {
        world.remove_resource::<TimerClock>();
    }
}

/// # Holding timers
impl Ctx {
    /// Stops the clock of the [`timers`](crate::timers) (every
    /// [`Cooldown`], [`Repeat`], [`Recent`] and [`Lifetime`]) or lets it go
    /// on: for a state of the game under which the simulation runs, such as
    /// the time between two waves, without the guns loading meanwhile. A pause
    /// needs none of it: [`Game::pause_in`](crate::game::Game::pause_in) and
    /// `ctx.time.pause()` hold them too.
    ///
    /// Call it once when the rest begins and once when it ends, or every
    /// tick. [`ctx.physics.pause()`](https://ponko.dev/guide/sim-clock.html)
    /// holds the bodies.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// # #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    /// # enum Screen { Wave, Shop }
    /// let game = Game::new("t", 1, 1)
    ///     .state(Screen::Wave)
    ///     .on_enter(Screen::Shop, |ctx| ctx.hold_timers(true))
    ///     .on_exit(Screen::Shop, |ctx| ctx.hold_timers(false));
    /// # game.run_headless(1);
    /// ```
    pub fn hold_timers(&mut self, hold: bool) {
        match self.world.get_resource_mut::<TimerClock>() {
            Some(clock) => clock.hold = hold,
            None if hold => {
                reflect(&mut self.world);
                self.world.insert_resource(TimerClock { held: 0, hold });
            }
            None => {}
        }
    }

    /// Whether [`hold_timers`](Self::hold_timers) holds the timers' clock.
    #[must_use]
    pub fn timers_held(&self) -> bool {
        self.world.get_resource::<TimerClock>().is_some_and(|c| c.hold)
    }
}

/// The system behind [`systems::expire_lifetimes`](crate::systems::expire_lifetimes).
pub(crate) fn expire_lifetimes(ctx: &mut Ctx) {
    let now = ctx.time.timer_time();
    // No tick of theirs passes while they are held.
    let dt = if ctx.timers_held() { 0.0 } else { ctx.time.fixed_dt() };
    let mut gone = std::mem::take(&mut ctx.spare_expired);
    let mut fading = false;
    ctx.world
        .query::<(Entity, &mut Lifetime)>()
        .filter::<ponko_ecs::Without<crate::net::Replica>>()
        .for_each(|(e, life)| {
            if life.starts(now) {
                life.until = now + f64::from(life.seconds);
            }
            let left = life.until - now;
            if left <= SAME {
                gone.push(e);
            }
            fading |= left < f64::from(life.fade);
        });
    if fading {
        ctx.world
            .query::<(&Lifetime, &mut crate::d2::Sprite)>()
            .filter::<ponko_ecs::Without<crate::net::Replica>>()
            .for_each(|(life, sprite)| {
                let left = (life.until - now) as f32;
                if left < life.fade {
                    // From what it was a tick ago, so the game may change
                    // the alpha as well.
                    sprite.color.a *= (left / (left + dt).min(life.fade)).clamp(0.0, 1.0);
                }
            });
    }
    // By entity: the order the ids are reused in must not depend on how the
    // world happens to store them (lockstep, a player who joined late).
    gone.sort_unstable();
    for e in gone.drain(..) {
        despawn_all(&mut ctx.world, e);
    }
    ctx.spare_expired = gone;
}

/// Despawns `e` and what hangs off it.
pub(crate) fn despawn_all(world: &mut World, e: Entity) {
    if world.has::<crate::hierarchy::Children>(e) {
        crate::hierarchy::WorldHierarchy::despawn_recursive(world, e);
    } else {
        world.despawn(e);
    }
}
