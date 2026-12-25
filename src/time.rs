//! [`Time`], the clock service at `ctx.time`, and the fixed-timestep
//! accumulator behind it.
//!
//! **What lives here:** the frame clock (`frame_dt`, `elapsed`, `frame`,
//! `fps`), the simulation clock (`sim_dt`, `sim_tick`, `sim_time`,
//! `fixed_dt`, `fixed_steps`, `fixed_alpha`) and its controls (`pause`,
//! `resume`, `step`, `set_speed`), plus [`Time::turns`] for spreading work
//! over ticks.
//!
//! **When to call it:** anywhere a system has `ctx`. Reads are valid in
//! setup, simulation systems and frame systems; `dt()` follows the kind of
//! system that is running, `frame_dt()` and `sim_dt()` say which one they
//! mean, and `game_dt()` is a frame's part of the game's clock: 0 while it is
//! paused. The controls take effect from the next frame.
//!
//! **What it needs:** nothing. It works headless, without a window, GPU or
//! audio device, and only borrows `ctx.time`, so it can be read while a
//! query over `ctx.world` is alive.
//!
//! Kept free of any windowing types so it can be unit tested directly.
#![deny(missing_docs)]

use std::time::Duration;

use ponko_ecs::{Component, Entity};

/// Longest frame delta the engine will accept, in seconds.
///
/// A stall (dragging the window, a breakpoint, a slow asset load) would otherwise
/// produce one huge `dt` and a burst of fixed steps trying to "catch up"
/// (the classic spiral of death). Clamping trades a brief slowdown for stability.
pub(crate) const MAX_FRAME_DT: f64 = 0.25;

/// Default fixed update rate.
pub(crate) const DEFAULT_FIXED_HZ: u32 = 60;

/// Most simulation steps run in one frame, however fast the simulation runs.
/// The backlog is dropped.
pub(crate) const MAX_STEPS_PER_FRAME: u32 = 64;

/// How long the ticks of one frame may take before the frame starts no
/// further one: the default of
/// [`Game::max_sim_time_per_frame`](crate::game::Game::max_sim_time_per_frame).
/// A frame of a 60 Hz display.
pub(crate) const MAX_SIM_TIME_PER_FRAME: Duration = Duration::from_nanos(16_666_667);

/// Fast-forward may take up to this many times as long per frame: the player
/// asked for more ticks, at the cost of some frames.
const FAST_FORWARD_BUDGET: f64 = 4.0;

/// Runs up to `due` ticks and returns how many ran. A tick is started only
/// while those before it took less than `limit` (times the `speed`, up to
/// [`FAST_FORWARD_BUDGET`]), but the first always; `spent` tells how long
/// they took so far. Without this a simulation a little too slow for real
/// time runs ever more ticks per frame, up to [`MAX_FRAME_DT`]'s worth.
/// `tick` returns false when no tick can run now.
pub(crate) fn run_due(
    due: u32,
    limit: Duration,
    speed: f64,
    mut spent: impl FnMut() -> Duration,
    mut tick: impl FnMut() -> bool,
) -> u32 {
    let limit = limit.as_secs_f64() * speed.clamp(1.0, FAST_FORWARD_BUDGET);
    let mut ran = 0;
    while ran < due && (ran == 0 || spent().as_secs_f64() < limit) && tick() {
        ran += 1;
    }
    ran
}

/// Timing results for one rendered frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FrameTiming {
    /// Clamped seconds since the previous frame.
    pub dt: f32,
    /// The same in full precision: what [`Time::elapsed`] adds up, so the
    /// frame clock doesn't drift by `dt`'s rounding (about 2 ms in 10 hours
    /// of 60 Hz frames).
    pub seconds: f64,
    /// How many fixed steps the game should run this frame.
    pub fixed_steps: u32,
    /// How far (0..1) we are between the last fixed step and the next one.
    pub alpha: f32,
    /// Seconds the game's clock goes on: `seconds` at the simulation's
    /// speed, none while it is paused.
    pub game: f64,
}

/// Turns variable frame deltas into a whole number of fixed steps per frame.
#[derive(Debug, Clone)]
pub(crate) struct Clock {
    fixed_dt: f64,
    accumulator: f64,
}

impl Clock {
    pub fn new(fixed_hz: u32) -> Self {
        assert!(fixed_hz > 0, "fixed update rate must be at least 1 Hz");
        Self {
            fixed_dt: 1.0 / f64::from(fixed_hz),
            accumulator: 0.0,
        }
    }

    pub fn fixed_dt(&self) -> f64 {
        self.fixed_dt
    }

    /// Advances the clock by one frame that took `frame_dt` seconds, with
    /// simulated time running `speed` times as fast (0 = paused).
    pub fn advance(&mut self, frame_dt: f64, speed: f64) -> FrameTiming {
        let dt = frame_dt.clamp(0.0, MAX_FRAME_DT);
        self.accumulator += dt * speed;

        let mut steps = (self.accumulator / self.fixed_dt).floor();
        let mut game = dt * speed;
        if steps > f64::from(MAX_STEPS_PER_FRAME) {
            steps = f64::from(MAX_STEPS_PER_FRAME);
            self.accumulator = 0.0; // drop the backlog
            game = steps * self.fixed_dt;
        } else {
            self.accumulator -= steps * self.fixed_dt;
        }

        FrameTiming {
            dt: dt as f32,
            seconds: dt,
            fixed_steps: steps as u32,
            alpha: (self.accumulator / self.fixed_dt) as f32,
            game,
        }
    }
}

/// Simulation clock state: speed, pause, single steps, tick count.
#[derive(Debug, Clone)]
struct SimClock {
    speed: f32,
    paused: bool,
    /// The state machines (a bit each) that are in a state of
    /// `Game::pause_in`.
    states: u64,
    pending_steps: u32,
    tick: u64,
    /// How many of this frame's steps were asked for with `step`.
    asked: u32,
    /// Fixed step in seconds, full precision.
    step: f64,
    /// Ticks the timers' clock is behind `tick`: those that ran while
    /// `Ctx::hold_timers` held it.
    held: u64,
    /// Ticks that ran, also those before the game went back in time.
    ran: u64,
}

/// The clocks of a game: `ctx.time`.
///
/// Two clocks run side by side. The *frame* clock follows the display: one
/// variable-length step per drawn frame. The *simulation* clock advances in
/// fixed steps ([`fixed_dt`](Self::fixed_dt)), zero or more per frame, so a
/// simulation gives the same result on every machine.
///
/// - **What lives here:** the frame clock (`frame_dt`, `elapsed`, `frame`,
///   `fps`), the simulation clock (`sim_dt`, `sim_tick`, `sim_time`,
///   `fixed_dt`, `fixed_steps`, `fixed_alpha`), its controls (`pause`,
///   `resume`, `step`, `set_speed`) and [`turns`](Self::turns).
/// - **When to call it:** in setup, simulation systems and frame systems.
///   `dt()` follows the kind of system that is running; `frame_dt()` and
///   `sim_dt()` say which one they mean. Controls apply from the next frame.
/// - **What it needs:** nothing; it works headless and borrows only
///   `ctx.time`.
///
/// ```
/// use ponko::prelude::*;
///
/// #[derive(Component)]
/// struct Pos(f32);
///
/// fn fall(ctx: &mut Ctx) {
///     // `ctx.time` is its own field, so it can be read inside a query.
///     for p in ctx.world.query::<&mut Pos>().iter() {
///         p.0 += 9.8 * ctx.time.sim_dt();
///     }
/// }
///
/// let mut world = Game::new("t", 1, 1).sim_system(fall).run_headless_with(60, |ctx| {
///     ctx.world.spawn((Pos(0.0),));
/// });
/// assert!((world.query::<&Pos>().iter().next().unwrap().0 - 9.8).abs() < 1e-3);
/// ```
#[derive(Debug, Clone)]
pub struct Time {
    /// `true` while simulation systems run: `dt()` then returns the fixed step.
    in_sim: bool,
    /// Fixed steps the running sim system covers (`IntoSystem::every`).
    sim_steps: u32,
    sim: SimClock,
    timing: FrameTiming,
    fixed_dt: f32,
    elapsed: f64,
    /// Seconds played.
    playtime: f64,
    game: GameClock,
    frame: u64,
    fps: f32,
}

/// The game's clock as frames see it.
#[derive(Debug, Clone, Copy, Default)]
struct GameClock {
    elapsed: f64,
    /// How far it went on this frame.
    dt: f64,
    /// Seconds it is ahead of the simulation, whose ticks were dropped or
    /// wait for other players: it stands until those are made up for.
    ahead: f64,
}

impl GameClock {
    fn begin_frame(&mut self, seconds: f64) {
        let made_up = self.ahead.min(seconds);
        self.ahead -= made_up;
        self.dt = seconds - made_up;
        self.elapsed += self.dt;
    }

    /// `seconds` of this frame's ticks don't run.
    fn dropped(&mut self, seconds: f64) {
        let back = self.dt.min(seconds);
        self.dt -= back;
        self.elapsed -= back;
        self.ahead += seconds - back;
    }
}

/// Goes on in real time while the game is paused or slowed down: the
/// character in a pause menu, the glow on a level-up screen, a player who
/// moves on in slow motion.
///
/// Whatever moves by itself in the world follows the game's clock
/// ([`Time::game_dt`]) and stops with [`Time::pause`]. An entity with this
/// component doesn't: its animation ([`Animator`](crate::anim::Animator),
/// [`CharacterAnimator`](crate::anim::CharacterAnimator),
/// [`Skeleton`](crate::skeleton2d::Skeleton),
/// [`SpriteAnimator`](crate::sheet::SpriteAnimator),
/// [`Animation`](crate::sheet::Animation),
/// [`AnimatedTile`](crate::tilemap::AnimatedTile)), its particles, its trail
/// and its [`AudioSource`](crate::d3::AudioSource) go on. It speaks for its
/// entity alone, not for the children. Physics and simulation systems run in
/// ticks, which a pause stops for everyone.
///
/// ```
/// use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx, crab: SpriteSheet) {
/// use ponko::sheet::Animation;
/// let wave = Animation::new(crab, 0..6, 10.0);
/// ctx.world.spawn((d2::Transform::at(vec2(80.0, 60.0)), crab.sprite(0), wave, RealTime));
/// # }
/// ```
///
/// Reflected as `RealTime`, so scenes, prefabs and saves can have it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Component, serde::Serialize, serde::Deserialize)]
pub struct RealTime;

/// How long what plays by itself goes on.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Passed {
    pub game: f32,
    pub real: f32,
}

impl Passed {
    /// The same for everything.
    pub(crate) fn all(dt: f32) -> Self {
        Self { game: dt, real: dt }
    }

    /// Seconds for an entity that has `real`, or hasn't.
    pub(crate) fn of(self, real: Option<&RealTime>) -> f32 {
        if real.is_some() { self.real } else { self.game }
    }
}

impl Time {
    /// `fixed_dt` in seconds, as f64 so `sim_time()` stays exact over long runs.
    pub(crate) fn new(fixed_dt: f64) -> Self {
        Self {
            in_sim: false,
            sim_steps: 1,
            sim: SimClock {
                speed: 1.0,
                paused: false,
                states: 0,
                pending_steps: 0,
                asked: 0,
                tick: 0,
                step: fixed_dt,
                held: 0,
                ran: 0,
            },
            timing: FrameTiming {
                dt: 0.0,
                seconds: 0.0,
                fixed_steps: 0,
                alpha: 0.0,
                game: 0.0,
            },
            fixed_dt: fixed_dt as f32,
            elapsed: 0.0,
            playtime: 0.0,
            game: GameClock::default(),
            frame: 0,
            fps: 0.0,
        }
    }

    /// Engine side: start a new frame with fresh timing.
    pub(crate) fn begin_frame(&mut self, timing: FrameTiming) {
        self.timing = timing;
        self.elapsed += timing.seconds;
        if !self.is_paused() {
            self.playtime += timing.seconds;
        }
        self.game.begin_frame(timing.game);
        self.frame += 1;
        if timing.dt > 0.0 {
            let instant = 1.0 / timing.dt;
            // Exponential smoothing so the number is readable, seeded by the first sample.
            self.fps = if self.fps == 0.0 {
                instant
            } else {
                self.fps + (instant - self.fps) * 0.05
            };
        }
    }

    /// How long the game was played: real time, without the
    /// [pauses](Self::pause). A save keeps it and loading goes on from it, so
    /// a load menu can show it ([`SaveSlot`](crate::storage::SaveSlot)). It
    /// counts from the start of the program: set it to zero where a new game
    /// begins.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use std::time::Duration;
    /// # fn new_game(ctx: &mut Ctx) {
    /// ctx.time.set_playtime(Duration::ZERO);
    /// assert_eq!(ctx.time.playtime(), Duration::ZERO);
    /// # }
    /// # Game::new("t", 1, 1).run_headless_with(0, |ctx| new_game(ctx));
    /// ```
    #[must_use]
    pub fn playtime(&self) -> std::time::Duration {
        std::time::Duration::try_from_secs_f64(self.playtime).unwrap_or_default()
    }

    /// Counts the [`playtime`](Self::playtime) from `played` on.
    pub fn set_playtime(&mut self, played: std::time::Duration) {
        self.playtime = played.as_secs_f64();
    }

    /// Engine side: how many of this frame's steps were asked for: those
    /// that take too long for one frame run in the next ones.
    pub(crate) fn asked_steps(&self) -> u32 {
        self.sim.asked
    }

    pub(crate) fn set_asked_steps(&mut self, asked: u32) {
        self.sim.asked = asked;
    }

    /// Engine side: how many of the frame's steps ran, when some couldn't.
    pub(crate) fn set_fixed_steps(&mut self, ran: u32) {
        let dropped = self.timing.fixed_steps.saturating_sub(ran);
        self.game.dropped(f64::from(dropped) * self.sim.step);
        self.timing.fixed_steps = ran;
    }

    /// Engine side: speed to feed the clock this frame (0 while paused).
    pub(crate) fn effective_sim_speed(&self) -> f64 {
        if self.is_paused() {
            0.0
        } else {
            f64::from(self.sim.speed)
        }
    }

    /// Engine side: uses up one requested single step; `false` if none was pending.
    pub(crate) fn take_one_step(&mut self) -> bool {
        let had = self.sim.pending_steps > 0;
        self.sim.pending_steps = self.sim.pending_steps.saturating_sub(1);
        had
    }

    /// Engine side: single steps requested since the last frame.
    pub(crate) fn take_pending_steps(&mut self) -> u32 {
        std::mem::take(&mut self.sim.pending_steps)
    }

    /// Queues `n` single steps for a paused game.
    pub(crate) fn queue_steps(&mut self, n: u64) {
        let n = u32::try_from(n).unwrap_or(u32::MAX);
        self.sim.pending_steps = self.sim.pending_steps.saturating_add(n);
    }

    /// Steps that are queued.
    pub(crate) fn queued_steps(&self) -> u64 {
        u64::from(self.sim.pending_steps)
    }

    /// Takes back up to `n` queued steps.
    pub(crate) fn drop_pending_steps(&mut self, n: u64) {
        let n = u32::try_from(n).unwrap_or(u32::MAX);
        self.sim.pending_steps = self.sim.pending_steps.saturating_sub(n);
    }

    /// The fixed step in seconds, full precision (`sim_time` is the tick
    /// times this).
    #[cfg(feature = "3d")]
    pub(crate) fn sim_step(&self) -> f64 {
        self.sim.step
    }

    pub(crate) fn advance_tick(&mut self) {
        self.sim.tick += 1;
        self.sim.ran += 1;
    }

    /// How many ticks ran. Unlike the tick, nothing but a tick changes it: a
    /// load or going back in time does not.
    pub(crate) fn ticks_ran(&self) -> u64 {
        self.sim.ran
    }

    /// The tick that ran was one a rollback plays again: it does not count.
    pub(crate) fn ran_again(&mut self) {
        self.sim.ran -= 1;
    }

    /// The tick of a loaded save, a rollback or a joined session: through
    /// `Ctx::set_sim_tick`, which tells the services that count ticks.
    pub(crate) fn set_sim_tick(&mut self, tick: u64) {
        self.sim.tick = tick;
    }

    /// Fixed steps one run of the system that runs now covers.
    pub(crate) fn sim_steps(&self) -> u32 {
        self.sim_steps
    }

    pub(crate) fn set_sim_steps(&mut self, steps: u32) {
        self.sim_steps = steps;
    }

    pub(crate) fn set_in_sim(&mut self, in_sim: bool) {
        self.in_sim = in_sim;
    }

    /// Whether a simulation system is running now.
    pub(crate) fn in_sim(&self) -> bool {
        self.in_sim
    }

    /// Seconds the running system should advance by: the shortcut that reads
    /// right in both kinds of system.
    ///
    /// In a frame system (and in setup) it is [`frame_dt`](Self::frame_dt).
    /// Inside a simulation system it is [`sim_dt`](Self::sim_dt). Use those
    /// two when the code should say which clock it means, for example a
    /// helper called from both kinds of system.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx, pos: &mut Vec2) {
    /// pos.x += 200.0 * ctx.time.dt(); // 200 pixels per second
    /// # }
    /// ```
    ///
    /// ```
    /// use ponko::prelude::*;
    /// // In a simulation system, `dt` is the fixed step.
    /// Game::new("t", 1, 1)
    ///     .fixed_hz(50)
    ///     .sim_system(|ctx: &mut Ctx| assert!((ctx.time.dt() - 0.02).abs() < 1e-6))
    ///     .run_headless(3);
    /// ```
    #[must_use]
    pub fn dt(&self) -> f32 {
        if self.in_sim { self.sim_dt() } else { self.timing.dt }
    }

    /// Seconds since the previous frame, in every kind of system. Clamped to
    /// at most 0.25 s so a hiccup never teleports objects. A headless run
    /// has one frame per tick, so there it is the fixed step.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn fade(ctx: &mut Ctx, alpha: &mut f32) {
    /// *alpha = (*alpha - ctx.time.frame_dt()).max(0.0); // real time, even in a sim system
    /// # }
    /// ```
    #[must_use]
    pub fn frame_dt(&self) -> f32 {
        self.timing.dt
    }

    /// Seconds the game's clock went on in this frame: the frame's time at
    /// the game's [`speed`](Self::speed), 0 while it is
    /// [paused](Self::pause), and as smooth as the display. For what a frame
    /// system moves in the world: a sway, a flicker, a bar over a head. What
    /// belongs to a menu goes by [`frame_dt`](Self::frame_dt).
    ///
    /// The engine's own animations, particles, water and shaders go by it,
    /// unless an entity has [`RealTime`]. Inside a simulation system it is
    /// [`sim_dt`](Self::sim_dt).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # #[derive(Component)] struct Lamp { swing: f32 }
    /// fn swing(ctx: &mut Ctx) {
    ///     let dt = ctx.time.game_dt(); // hangs still during a pause
    ///     ctx.world.query::<(&mut Lamp, &mut d2::Transform)>().for_each(|(lamp, t)| {
    ///         lamp.swing += dt;
    ///         t.rotation = (lamp.swing * 2.0).sin() * 0.2;
    ///     });
    /// }
    /// ```
    #[must_use]
    pub fn game_dt(&self) -> f32 {
        if self.in_sim {
            self.sim_dt()
        } else {
            self.game.dt as f32
        }
    }

    /// Seconds the game has run, without the pauses and at its speed: the
    /// sum of every frame's [`game_dt`](Self::game_dt). It is what 3D
    /// shaders read as `frame.time.x`. To count seconds in a simulation
    /// system, use [`sim_time`](Self::sim_time).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, lamp: &mut d2::PointLight) {
    /// lamp.intensity = 1.0 + 0.1 * (ctx.time.game_time() * 9.0).sin() as f32;
    /// # }
    /// ```
    #[must_use]
    pub fn game_time(&self) -> f64 {
        self.game.elapsed
    }

    /// What animations and particles go on by now.
    pub(crate) fn passed(&self) -> Passed {
        Passed {
            game: self.game_dt(),
            real: self.dt(),
        }
    }

    /// Simulated seconds one run of the current simulation system covers:
    /// the fixed step, times the interval of a system added with one
    /// ([`IntoSystem::every`](crate::game::IntoSystem::every)). Outside
    /// simulation systems it is one fixed step, the same as
    /// [`fixed_dt`](Self::fixed_dt).
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// fn slow(ctx: &mut Ctx) {
    ///     assert_eq!(ctx.time.sim_dt(), 4.0 * ctx.time.fixed_dt());
    /// }
    /// Game::new("t", 1, 1).add(Phase::AfterPhysics, slow.every(4)).run_headless(8);
    /// ```
    #[must_use]
    pub fn sim_dt(&self) -> f32 {
        self.fixed_dt * self.sim_steps as f32
    }

    /// How many fixed-rate updates to run this frame (often 0, 1 or 2).
    ///
    /// Use this for logic that must behave identically on every machine,
    /// such as physics or deterministic simulations. Each step lasts exactly
    /// [`fixed_dt`](Self::fixed_dt) seconds. The rate is set with
    /// [`Game::fixed_hz`](crate::game::Game::fixed_hz) (default 60).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx, vel: &mut Vec2, pos: &mut Vec2) {
    /// for _ in 0..ctx.time.fixed_steps() {
    ///     vel.y += 980.0 * ctx.time.fixed_dt(); // gravity
    ///     *pos += *vel * ctx.time.fixed_dt();
    /// }
    /// # }
    /// ```
    ///
    /// In a frame system it is how many ran: fewer than were due when they
    /// took too long ([`Game::max_sim_time_per_frame`](crate::game::Game::max_sim_time_per_frame)).
    #[must_use]
    pub fn fixed_steps(&self) -> u32 {
        self.timing.fixed_steps
    }

    /// Length of one fixed step in seconds (e.g. `1.0 / 60.0`).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx) {
    /// let steps_per_second = 1.0 / ctx.time.fixed_dt();
    /// # }
    /// ```
    #[must_use]
    pub fn fixed_dt(&self) -> f32 {
        self.fixed_dt
    }

    /// How far (0.0 to 1.0) the current frame is between the last fixed step
    /// and the next. Use it to interpolate positions for perfectly smooth
    /// rendering of fixed-step objects.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx, prev: Vec2, curr: Vec2) {
    /// let draw_pos = prev.lerp(curr, ctx.time.fixed_alpha());
    /// # }
    /// ```
    #[must_use]
    pub fn fixed_alpha(&self) -> f32 {
        self.timing.alpha
    }

    /// Seconds on the frame clock since startup, the sum of every
    /// [`frame_dt`](Self::frame_dt). Use [`sim_time`](Self::sim_time)
    /// to time gameplay by simulation ticks.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// let world = Game::new("Clock", 1, 1)
    ///     .fixed_hz(10)
    ///     .headless_frames(true)
    ///     .system(|ctx: &mut Ctx| { ctx.world.insert_resource(ctx.time.elapsed()); })
    ///     .run_headless(2);
    /// assert!((*world.resource::<f64>() - 0.2).abs() < 1e-6);
    /// ```
    #[must_use]
    pub fn elapsed(&self) -> f64 {
        self.elapsed
    }

    /// Number of frames since the game started. The first frame is `1`.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx) {
    /// if ctx.time.frame() % 60 == 0 { println!("fps: {:.0}", ctx.time.fps()); }
    /// # }
    /// ```
    #[must_use]
    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// Smoothed frames per second.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx) {
    /// println!("{:.0} fps", ctx.time.fps());
    /// # }
    /// ```
    #[must_use]
    pub fn fps(&self) -> f32 {
        self.fps
    }

    /// Number of completed simulation ticks. Inside a simulation system,
    /// this is the current tick's zero-based index.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// let world = Game::new("Tick counter", 1, 1)
    ///     .sim_system(|ctx: &mut Ctx| ctx.world.resource_mut::<Vec<u64>>().push(ctx.time.sim_tick()))
    ///     .run_headless_with(3, |ctx| { ctx.world.insert_resource(Vec::<u64>::new()); });
    /// assert_eq!(world.resource::<Vec<u64>>(), &[0, 1, 2]);
    /// ```
    #[must_use]
    pub fn sim_tick(&self) -> u64 {
        self.sim.tick
    }

    /// Simulated seconds so far: `sim_tick() * fixed_dt()`.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let world = Game::new("t", 1, 1)
    ///     .fixed_hz(10)
    ///     .sim_system(|ctx: &mut Ctx| {
    ///         let expected = ctx.time.sim_tick() as f64 * ctx.time.fixed_dt() as f64;
    ///         assert!((ctx.time.sim_time() - expected).abs() < 1e-6);
    ///     })
    ///     .run_headless(5);
    /// let _ = world;
    /// ```
    #[must_use]
    pub fn sim_time(&self) -> f64 {
        self.sim.tick as f64 * self.sim.step
    }

    /// The clock of the [`timers`](crate::timers): `sim_time` without the
    /// ticks that ran while [`Ctx::hold_timers`](crate::ctx::Ctx::hold_timers) held it.
    pub(crate) fn timer_time(&self) -> f64 {
        self.sim.tick.saturating_sub(self.sim.held) as f64 * self.sim.step
    }

    /// The seconds of one tick, in full precision.
    pub(crate) fn fixed_step(&self) -> f64 {
        self.sim.step
    }

    /// From the world's `TimerClock`: through `Ctx::set_sim_tick`.
    pub(crate) fn set_held_ticks(&mut self, held: u64) {
        self.sim.held = held;
    }

    /// Pauses the game's clock: simulation systems and physics stop, and so
    /// does all that moves by itself in the world, such as animations,
    /// particles, water and shaders. Frame systems and drawing go on, and
    /// with them menus, music and the camera. Sounds that play are held, and
    /// ones started during the pause are heard. See [`RealTime`] for an
    /// entity that goes on, and
    /// [the guide](https://ponko.dev/guide/sim-clock.html#what-a-pause-stops).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// fn controls(ctx: &mut Ctx) {
    ///     if ctx.input.key_pressed(Key::Space) {
    ///         if ctx.time.is_paused() { ctx.time.resume() } else { ctx.time.pause() }
    ///     }
    ///     if ctx.input.key_pressed(Key::Period) {
    ///         ctx.time.step(); // advance one tick while paused
    ///     }
    /// }
    /// ```
    ///
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     assert!(!ctx.time.is_paused());
    ///     ctx.time.pause();
    ///     assert!(ctx.time.is_paused());
    /// });
    /// ```
    pub fn pause(&mut self) {
        self.sim.paused = true;
    }

    /// Lets simulation systems run again after [`pause`](Self::pause). A
    /// state of [`Game::pause_in`](crate::game::Game::pause_in) pauses on
    /// until it is left.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.time.pause();
    ///     ctx.time.resume();
    ///     assert!(!ctx.time.is_paused());
    /// });
    /// ```
    pub fn resume(&mut self) {
        self.sim.paused = false;
    }

    /// `true` while the simulation is paused.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     assert!(!ctx.time.is_paused()); // a game starts running
    ///     ctx.time.pause();
    ///     assert!(ctx.time.is_paused());
    /// });
    /// ```
    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.sim.paused || self.paused_by_state()
    }

    /// Whether [`pause`](Self::pause) pauses, by the game or a tool.
    pub(crate) fn paused_by_hand(&self) -> bool {
        self.sim.paused
    }

    /// Whether a state of [`Game::pause_in`](crate::game::Game::pause_in) pauses.
    pub(crate) fn paused_by_state(&self) -> bool {
        self.sim.states != 0
    }

    /// Engine side: state machine number `index` pauses, or doesn't.
    pub(crate) fn pause_by_state(&mut self, index: usize, on: bool) {
        let bit = 1 << index.min(63);
        if on {
            self.sim.states |= bit;
        } else {
            self.sim.states &= !bit;
        }
    }

    /// Runs exactly one extra simulation tick next frame. Meant for stepping
    /// through a paused simulation; each call adds one tick.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.time.pause();
    ///     ctx.time.step(); // one more tick, then paused again
    ///     ctx.time.step(); // calls add up
    ///     assert!(ctx.time.is_paused());
    /// });
    /// ```
    pub fn step(&mut self) {
        self.sim.pending_steps = self.sim.pending_steps.saturating_add(1);
    }

    /// [`step`](Self::step) `ticks` times, in one go (the control
    /// endpoint's `sim.step`, which may ask for billions).
    pub(crate) fn step_by(&mut self, ticks: u32) {
        self.sim.pending_steps = self.sim.pending_steps.saturating_add(ticks);
    }

    /// Sets how fast the game's clock runs: `1.0` real time, `4.0` four times
    /// as fast, `0.5` half speed. Animations, particles and the rest of the
    /// world that moves by itself go along
    /// ([`game_dt`](Self::game_dt)); sounds keep their pitch. Ticks stay the same length (the fixed step),
    /// so results don't depend on speed; only how many ticks run per frame
    /// changes. If the simulation can't keep up, it runs slower than asked,
    /// within [`Game::max_sim_time_per_frame`](crate::game::Game::max_sim_time_per_frame).
    ///
    /// # Panics
    /// If `speed` is negative, NaN or infinite.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// ctx.time.set_speed(16.0); // fast-forward
    /// # }
    /// ```
    #[track_caller]
    pub fn set_speed(&mut self, speed: f32) {
        assert!(
            speed.is_finite() && speed >= 0.0,
            "Time::set_speed: speed must be a finite number >= 0 (got {speed})"
        );
        self.sim.speed = speed;
    }

    /// Current simulation speed (see [`set_speed`](Self::set_speed)).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     assert_eq!(ctx.time.speed(), 1.0);
    ///     ctx.time.set_speed(4.0);
    ///     assert_eq!(ctx.time.speed(), 4.0);
    /// });
    /// ```
    #[must_use]
    pub fn speed(&self) -> f32 {
        self.sim.speed
    }

    /// Splits per-entity work over `every` ticks: entities take turns, so
    /// each tick updates 1/`every` of them. For costly logic that's fine at
    /// a lower rate per entity (path planning, AI decisions). Take it before
    /// the query; it is `Copy`, so it works in `par_for_each` too.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// #[derive(Component)]
    /// struct Brain { plans: u32 }
    ///
    /// fn plan(ctx: &mut Ctx) {
    ///     let turn = ctx.time.turns(4);
    ///     ctx.world.query::<(Entity, &mut Brain)>().par_for_each(|(e, b)| {
    ///         if turn.includes(e) {
    ///             b.plans += 1; // each entity plans every 4th tick
    ///         }
    ///     });
    /// }
    ///
    /// let mut world = Game::new("t", 1, 1).sim_system(plan).run_headless_with(40, |ctx| {
    ///     for _ in 0..10 { ctx.world.spawn((Brain { plans: 0 },)); }
    /// });
    /// assert!(world.query::<&Brain>().iter().all(|b| b.plans == 10));
    /// ```
    ///
    /// # Panics
    /// If `every` is 0.
    #[track_caller]
    pub fn turns(&self, every: u32) -> Turns {
        assert!(every > 0, "Time::turns: `every` must be at least 1");
        Turns {
            every,
            now: (self.sim.tick % u64::from(every)) as u32,
            dt: self.dt() * every as f32,
        }
    }
}

/// Which entities update this tick, from [`Time::turns`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Turns {
    every: u32,
    now: u32,
    dt: f32,
}

impl Turns {
    /// `true` if `entity`'s turn is this tick.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, e: Entity) {
    /// if ctx.time.turns(8).includes(e) { /* expensive update */ }
    /// # }
    /// ```
    #[inline]
    #[must_use]
    pub fn includes(self, entity: Entity) -> bool {
        entity.index() % self.every == self.now
    }

    /// Time since an entity's previous turn: `every` times `ctx.time.dt()`.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let turn = ctx.time.turns(4);
    /// assert_eq!(turn.dt(), ctx.time.dt() * 4.0);
    /// # }
    /// ```
    #[must_use]
    pub fn dt(self) -> f32 {
        self.dt
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays ten seconds of a game whose ticks take `tick` and drawing `draw`
    /// milliseconds. Returns the frame rate and the game's speed.
    fn play(tick: u64, draw: u64, speed: f64) -> (f64, f64) {
        let mut clock = Clock::new(60);
        let (mut now, mut frame_dt) = (Duration::ZERO, Duration::ZERO);
        let (mut frames, mut ticks) = (0.0, 0);
        while now < Duration::from_secs(10) {
            let due = clock.advance(frame_dt.as_secs_f64(), speed).fixed_steps;
            let spent = std::cell::Cell::new(Duration::ZERO);
            ticks += run_due(
                due,
                MAX_SIM_TIME_PER_FRAME,
                speed,
                || spent.get(),
                || {
                    spent.set(spent.get() + Duration::from_millis(tick));
                    true
                },
            );
            frame_dt = spent.get() + Duration::from_millis(draw);
            now += frame_dt;
            frames += 1.0;
        }
        let seconds = now.as_secs_f64();
        (frames / seconds, f64::from(ticks) / 60.0 / seconds)
    }

    #[test]
    fn a_simulation_slower_than_real_time_slows_down_and_keeps_its_frame_rate() {
        // Ticks of 20 ms, 60 a second: too much. It was 3 frames a second.
        let (fps, speed) = play(20, 2, 1.0);
        assert!(
            (44.0..47.0).contains(&fps) && (0.74..0.78).contains(&speed),
            "{fps} {speed}"
        );
        // One that keeps up drops nothing, also at 20 frames a second and in
        // fast-forward.
        for (tick, draw, times) in [(5, 5, 1.0), (4, 40, 1.0), (3, 3, 4.0), (1, 20, 8.0)] {
            let (_, speed) = play(tick, draw, times);
            assert!((speed / times - 1.0).abs() < 0.01, "{tick} {draw} {times}: {speed}");
        }
    }

    #[test]
    fn one_step_per_frame_when_rates_match() {
        let mut clock = Clock::new(60);
        let total: u32 = (0..600).map(|_| clock.advance(1.0 / 60.0, 1.0).fixed_steps).sum();
        // Float rounding may defer one step to the next frame, never more.
        assert!((599..=600).contains(&total), "got {total}");
    }

    #[test]
    fn fast_frames_accumulate_into_steps() {
        let mut clock = Clock::new(60);
        let total: u32 = (0..240).map(|_| clock.advance(1.0 / 240.0, 1.0).fixed_steps).sum();
        assert!((59..=60).contains(&total), "got {total}");
    }

    #[test]
    fn slow_frame_runs_multiple_steps() {
        let mut clock = Clock::new(60);
        let t = clock.advance(3.5 / 60.0, 1.0);
        assert_eq!(t.fixed_steps, 3);
        assert!((t.alpha - 0.5).abs() < 1e-4);
    }

    #[test]
    fn huge_frame_is_clamped() {
        let mut clock = Clock::new(60);
        let t = clock.advance(10.0, 1.0);
        assert_eq!(t.dt, MAX_FRAME_DT as f32);
        assert_eq!(t.fixed_steps, 15);
    }

    #[test]
    fn negative_dt_is_treated_as_zero() {
        let mut clock = Clock::new(60);
        let t = clock.advance(-1.0, 1.0);
        assert_eq!(t.dt, 0.0);
        assert_eq!(t.fixed_steps, 0);
    }

    #[test]
    fn speed_scales_steps() {
        let mut clock = Clock::new(60);
        let total: u32 = (0..60).map(|_| clock.advance(1.0 / 60.0, 4.0).fixed_steps).sum();
        assert!((239..=240).contains(&total), "got {total}");
    }

    #[test]
    fn zero_speed_pauses() {
        let mut clock = Clock::new(60);
        let total: u32 = (0..60).map(|_| clock.advance(1.0 / 60.0, 0.0).fixed_steps).sum();
        assert_eq!(total, 0);
    }

    #[test]
    fn steps_per_frame_are_capped_and_backlog_dropped() {
        let mut clock = Clock::new(60);
        let t = clock.advance(0.25, 100.0); // would be 1500 steps
        assert_eq!(t.fixed_steps, MAX_STEPS_PER_FRAME);
        assert_eq!(t.alpha, 0.0);
        let t = clock.advance(1.0 / 60.0, 1.0);
        assert_eq!(t.fixed_steps, 1, "no catch-up burst after the cap");
    }

    #[test]
    #[should_panic(expected = "at least 1 Hz")]
    fn zero_hz_panics() {
        Clock::new(0);
    }

    fn frame(dt: f32) -> FrameTiming {
        FrameTiming {
            dt,
            seconds: f64::from(dt),
            fixed_steps: 1,
            alpha: 0.5,
            game: f64::from(dt),
        }
    }

    #[test]
    fn the_games_clock_follows_the_speed_and_stands_in_a_pause() {
        let mut clock = Clock::new(60);
        let mut time = Time::new(clock.fixed_dt());
        let mut run = |time: &mut Time, seconds: f64| {
            let before = time.game_time();
            for _ in 0..(seconds * 144.0) as u32 {
                let timing = clock.advance(1.0 / 144.0, time.effective_sim_speed());
                time.begin_frame(timing);
            }
            time.game_time() - before
        };
        assert!((run(&mut time, 1.0) - 1.0).abs() < 1e-6);
        time.set_speed(0.25);
        assert!((run(&mut time, 1.0) - 0.25).abs() < 1e-6);
        assert!(
            (time.game_dt() - 0.25 / 144.0).abs() < 1e-6,
            "smooth: a part in every frame"
        );
        time.pause();
        assert_eq!(run(&mut time, 1.0), 0.0);
        assert_eq!((time.game_dt(), time.frame_dt()), (0.0, 1.0 / 144.0));
    }

    #[test]
    fn the_games_clock_waits_with_a_simulation_that_waits() {
        let mut clock = Clock::new(60);
        let mut time = Time::new(clock.fixed_dt());
        let mut before = 0.0;
        for _ in 0..288 {
            time.begin_frame(clock.advance(1.0 / 144.0, 1.0));
            time.set_fixed_steps(0);
            assert!(time.game_time() >= before, "never back");
            before = time.game_time();
        }
        assert!(before <= 1.0 / 60.0 + 1e-6, "a tick ahead at most: {before}");
    }

    #[test]
    fn dt_follows_the_running_system_and_the_explicit_pair_does_not() {
        let mut time = Time::new(1.0 / 50.0);
        time.begin_frame(frame(0.004));
        // A frame system: `dt` is the frame's.
        assert_eq!(time.dt(), 0.004);
        assert_eq!(time.frame_dt(), 0.004);
        assert_eq!(time.sim_dt(), 1.0 / 50.0);
        // A simulation system: `dt` is the step; the explicit pair is unchanged.
        time.set_in_sim(true);
        assert_eq!(time.dt(), 1.0 / 50.0);
        assert_eq!(time.frame_dt(), 0.004);
        assert_eq!(time.sim_dt(), 1.0 / 50.0);
        // `system.every(3)`: one run covers three steps.
        time.set_sim_steps(3);
        assert_eq!(time.dt(), 3.0 / 50.0);
        assert_eq!(time.sim_dt(), 3.0 / 50.0);
        assert_eq!(time.fixed_dt(), 1.0 / 50.0);
    }

    #[test]
    fn frames_add_up_and_ticks_count_simulated_time() {
        let mut time = Time::new(0.25);
        time.begin_frame(frame(0.5));
        time.begin_frame(frame(0.25));
        assert_eq!(time.frame(), 2);
        assert!((time.elapsed() - 0.75).abs() < 1e-9);
        assert_eq!(time.fixed_alpha(), 0.5);
        time.advance_tick();
        time.advance_tick();
        assert_eq!(time.sim_tick(), 2);
        assert_eq!(time.sim_time(), 0.5);
    }

    /// Ten hours of 144 Hz frames feeding a 60 Hz simulation: every step
    /// is taken (none lost, none extra), the frame clock adds up to ten
    /// hours to the microsecond, and the interpolation fraction repeats
    /// exactly as it did in the first second.
    #[test]
    fn ten_hours_of_frames_lose_no_step_and_keep_interpolation_exact() {
        const HZ: u64 = 144;
        let frames = 10 * 3600 * HZ;
        let mut clock = Clock::new(60);
        let mut time = Time::new(clock.fixed_dt());
        let dt = 1.0 / HZ as f64;
        let mut steps = 0u64;
        let mut first = Vec::new();
        let mut last = Vec::new();
        for n in 0..frames {
            let timing = clock.advance(dt, 1.0);
            time.begin_frame(timing);
            steps += u64::from(timing.fixed_steps);
            if n < HZ {
                first.push(timing.alpha);
            } else if n >= frames - HZ {
                last.push(timing.alpha);
            }
        }
        // 60 steps for every 144 frames, exactly: rounding may hold one
        // step back to the next frame, never lose it.
        let expected = frames * 60 / HZ;
        assert!(steps == expected || steps + 1 == expected, "{steps} of {expected}");
        // 1.0 when the last step was held back by rounding.
        assert!((0.0..=1.0).contains(&time.fixed_alpha()), "{}", time.fixed_alpha());
        let simulated = steps as f64 / 60.0 + f64::from(time.fixed_alpha()) / 60.0;
        assert!((simulated - 36_000.0).abs() < 1e-6, "{simulated}");
        // Summing the frames in f64 stays within microseconds (3 µs here);
        // summing their f32 `dt`s, as before, was off by 0.27 ms (1.9 ms at
        // 60 Hz).
        assert!((time.elapsed() - 36_000.0).abs() < 2e-5, "{}", time.elapsed());
        // The same frames in the same place of the 144:60 cycle, ten hours
        // apart: the same fractions.
        let worst = first.iter().zip(&last).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(worst < 1e-5, "alpha drifted by {worst}");
    }

    #[test]
    fn single_steps_are_used_up_one_at_a_time() {
        let mut time = Time::new(1.0 / 60.0);
        time.pause();
        assert_eq!(time.effective_sim_speed(), 0.0);
        time.step();
        time.step();
        assert!(time.take_one_step());
        assert_eq!(time.take_pending_steps(), 1);
        assert!(!time.take_one_step());
        time.resume();
        assert_eq!(time.effective_sim_speed(), 1.0);
    }
}
