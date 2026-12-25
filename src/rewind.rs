//! Going back in time: [`ctx.rewind`](crate::ctx::Ctx::rewind) keeps the last
//! seconds of the whole game, to step back while debugging, and for games in
//! which the player can.
//!
//! ```
//! use ponko::prelude::*;
//!
//! fn time_power(ctx: &mut Ctx) {
//!     if ctx.input.key_down(Key::R) {
//!         ctx.rewind.back(2); // twice as fast as it went
//!     }
//! }
//!
//! let game = Game::new("Undo that", 800, 600)
//!     .setup(|ctx| ctx.rewind.keep_seconds(10.0))
//!     .sim_system(time_power);
//! ```
//!
//! See [Rewind](https://ponko.dev/guide/rewind.html) in the guide.
//!
//! Maturity: [experimental](https://ponko.dev/guide/maturity.html#modules).
//!
//! Before each tick the world, the events and both physics worlds are copied,
//! as a rollback session does it. When the copies take more
//! memory than they may, the ones that are missed least go: the older, the
//! further apart they are.

#![deny(missing_docs)]

mod state;

pub(crate) use state::GameState;

use std::collections::VecDeque;
use std::ops::RangeInclusive;

/// What is kept in memory unless the game says otherwise.
const MEMORY: usize = 256 << 20;
/// The longest time that can be kept.
const LONGEST: f32 = 600.0;

/// The engine's crates.
const ENGINE: [&str; 10] = [
    "ponko",
    "ponko_anim",
    "ponko_aseprite",
    "ponko_audio",
    "ponko_base",
    "ponko_ecs",
    "ponko_ffi",
    "ponko_net",
    "ponko_reflect",
    "ponko_render",
];

/// The game before one tick.
struct Kept {
    state: Box<GameState>,
    bytes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Ask {
    Back(u32),
    To(u64),
}

/// Goes back in time: `ctx.rewind`. Off until
/// [`keep_seconds`](Self::keep_seconds).
///
/// ```
/// use ponko::prelude::*;
///
/// fn time_power(ctx: &mut Ctx) {
///     // Two ticks back with each tick, as long as it is held.
///     if ctx.input.key_down(Key::R) {
///         ctx.rewind.back(2);
///     }
/// }
/// let game = Game::new("Undo that", 800, 600)
///     .setup(|ctx| ctx.rewind.keep_seconds(10.0))
///     .sim_system(time_power);
/// # game.run_headless(2);
/// ```
///
/// Everything in the world goes back: entities with their ids, components,
/// the physics, unread events, the tick and with it `ctx.random()`. A
/// component must be `Clone` for that (the derive notices). Of the resources
/// only those that you name with
/// [`World::snapshot_resource`](ponko_ecs::World::snapshot_resource);
/// [`left_out`](Self::left_out) lists the others. What frames keep for
/// themselves stays as it is: the camera, the UI, a sound that plays.
pub struct Rewind {
    seconds: f32,
    memory: usize,
    /// Oldest first.
    kept: VecDeque<Kept>,
    bytes: usize,
    /// A state that isn't needed any more, whose memory the next one takes.
    spare: Option<Box<GameState>>,
    asked: Option<Ask>,
    /// The tick that comes next, if nothing sets the clock.
    next: u64,
    /// The world all of it is about.
    world: u64,
    /// After [`back`](Self::back): the tick the game stands at, and the one
    /// that was asked for, which wasn't kept if they differ.
    back: Option<(u64, u64)>,
    /// The game went back and no tick ran since.
    pub(crate) still: bool,
    problem: Option<String>,
    left_out: Vec<String>,
    told: Vec<String>,
    /// A tool turned it on, not the game, which needn't hear why it can't.
    for_tool: bool,
}

impl Default for Rewind {
    fn default() -> Self {
        Self {
            seconds: 0.0,
            memory: MEMORY,
            kept: VecDeque::new(),
            bytes: 0,
            spare: None,
            asked: None,
            next: 0,
            world: 0,
            back: None,
            still: false,
            problem: None,
            left_out: Vec::new(),
            told: Vec::new(),
            for_tool: false,
        }
    }
}

impl std::fmt::Debug for Rewind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Rewind")
            .field("seconds", &self.seconds)
            .field("ticks", &self.ticks())
            .field("bytes", &self.bytes)
            .field("problem", &self.problem)
            .finish_non_exhaustive()
    }
}

impl Rewind {
    /// Keeps the last `seconds` (at most 600) from the next tick on; 0 keeps
    /// nothing and frees the memory.
    ///
    /// It costs a copy of the world and the physics before every tick: the
    /// guide has [numbers](https://ponko.dev/guide/rewind.html#what-it-costs).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// ctx.rewind.keep_seconds(10.0);
    /// # }
    /// ```
    pub fn keep_seconds(&mut self, seconds: f32) {
        self.for_tool = false;
        self.seconds = if seconds > 0.0 { seconds.min(LONGEST) } else { 0.0 };
        if self.seconds == 0.0 {
            self.forget();
            self.spare = None;
            self.problem = None;
        }
    }

    /// What [`keep_seconds`](Self::keep_seconds) asked for; 0 while it is off.
    #[must_use]
    pub fn seconds(&self) -> f32 {
        self.seconds
    }

    /// How much memory it may take, in bytes (default 256 MB). With less than
    /// the seconds need, older ticks are kept further and further apart, and
    /// going back lands on the one before.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// ctx.rewind.memory_limit(64 << 20);
    /// # }
    /// ```
    pub fn memory_limit(&mut self, bytes: usize) {
        self.memory = bytes;
    }

    /// The memory it takes now, in bytes: an estimate, without what your
    /// components and resources hold on the heap themselves.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Goes back `ticks` ticks.
    ///
    /// In a simulation system it happens when the tick is over: the game is
    /// then what it was `ticks` ticks before this one began. Call it in every
    /// tick while a button is held, and time runs backwards at `ticks` times
    /// the speed. In a frame system it happens at the start of the next
    /// frame, also while the game is paused.
    ///
    /// Nothing happens at the oldest tick that is kept: the game stands there.
    /// Sounds that systems start while time runs backwards aren't heard.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// if ctx.input.action_down("rewind") {
    ///     ctx.rewind.back(2);
    /// }
    /// # }
    /// ```
    pub fn back(&mut self, ticks: u32) {
        self.asked = Some(Ask::Back(ticks));
    }

    /// Goes to the state before tick `tick`, or to the last one kept before
    /// it: see [`ticks`](Self::ticks) for what is there. When: as for
    /// [`back`](Self::back).
    ///
    /// While the game is paused this goes forwards too, up to where it was
    /// when it went back. Once a tick runs, what lay ahead is gone.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # struct Checkpoint(u64);
    /// # fn f(ctx: &mut Ctx) {
    /// let checkpoint = ctx.world.resource::<Checkpoint>().0; // was ctx.time.sim_tick()
    /// if ctx.input.action_pressed("retry") {
    ///     ctx.rewind.to(checkpoint);
    /// }
    /// # }
    /// ```
    pub fn to(&mut self, tick: u64) {
        self.asked = Some(Ask::To(tick));
    }

    /// The ticks it can go to, from the oldest to the newest; `None` if there
    /// are none.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # Game::new("t", 1, 1).setup(|ctx| ctx.rewind.keep_seconds(1.0)).sim_system(|ctx: &mut Ctx| {
    /// if let Some(ticks) = ctx.rewind.ticks() {
    ///     assert!(*ticks.end() <= ctx.time.sim_tick());
    /// }
    /// # }).run_headless(3);
    /// ```
    #[must_use]
    pub fn ticks(&self) -> Option<RangeInclusive<u64>> {
        Some(self.kept.front()?.state.tick..=self.kept.back()?.state.tick)
    }

    /// Whether time runs backwards: true in a tick that follows a
    /// [`back`](Self::back). For what a system does outside the world, like
    /// making a controller rumble; sounds are left out by themselves.
    #[must_use]
    pub fn is_rewinding(&self) -> bool {
        self.back.is_some()
    }

    /// Why nothing is kept, though it is on: a component that can't be
    /// copied, or a session with others over the network, who can't go back.
    #[must_use]
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// The game's resources that keep their values when it goes back, by the
    /// path of their type: name them with
    /// [`World::snapshot_resource`](ponko_ecs::World::snapshot_resource) if
    /// they are part of what happens. A list of sounds isn't, a score is.
    #[must_use]
    pub fn left_out(&self) -> &[String] {
        &self.left_out
    }

    /// [`keep_seconds`](Self::keep_seconds) for the editor and the like.
    pub(crate) fn keep_for_tool(&mut self, seconds: f32) {
        self.keep_seconds(seconds);
        self.for_tool = true;
    }

    /// The tick a tool that asks for `tick` will find the game before, or
    /// why it can't go anywhere.
    pub(crate) fn landing(&self, tick: u64) -> Result<u64, String> {
        if let Some(state) = self.at(tick) {
            return Ok(state.tick);
        }
        Err(match &self.problem {
            Some(problem) => format!("no tick is kept to go back to: {problem}"),
            None if self.seconds == 0.0 => {
                "no tick is kept to go back to: ask with `keep_seconds` first, then let the game run".into()
            }
            None => "no tick is kept to go back to yet: let the game run".into(),
        })
    }

    fn forget(&mut self) {
        self.kept.clear();
        self.bytes = 0;
        self.back = None;
        self.asked = None;
    }

    /// Whether tick `tick` of the world `world` is to be kept, and then the
    /// memory to do it in. `alone`: nobody plays along over the network.
    pub(crate) fn begin(&mut self, tick: u64, world: u64, alone: bool) -> Option<Box<GameState>> {
        if self.seconds == 0.0 {
            return None;
        }
        if !alone {
            self.forget();
            self.problem = Some("the others in a network session can't go back".into());
            return None;
        }
        // A save was loaded, or a world put in the place of the last one.
        if tick != self.next || world != self.world {
            self.forget();
            self.world = world;
        }
        self.next = tick + 1;
        // Ahead of where the game went back to: another future now.
        while self.kept.back().is_some_and(|k| k.state.tick >= tick) {
            self.drop_at(self.kept.len() - 1);
        }
        Some(self.spare.take().unwrap_or_default())
    }

    /// Takes what [`begin`](Self::begin) gave out, with the game in it.
    /// `window`: how many ticks the seconds are.
    pub(crate) fn keep(&mut self, state: Box<GameState>, window: u64) {
        let (bytes, tick) = (state.heap_bytes(), state.tick);
        self.problem = None;
        self.bytes += bytes;
        self.kept.push_back(Kept { state, bytes });
        while self.kept.front().is_some_and(|k| k.state.tick + window < tick) {
            self.drop_at(0);
        }
        while self.bytes > self.memory && self.kept.len() > 1 {
            self.drop_at(self.least_missed());
        }
        if self.bytes > self.memory {
            self.forget();
            self.problem = Some(format!(
                "one tick takes {} MB, and the limit is {} MB",
                bytes.div_ceil(1 << 20),
                self.memory >> 20
            ));
        }
    }

    /// The world can't be copied, because of these components.
    pub(crate) fn cannot(&mut self, components: &[&str], unused: Box<GameState>) {
        self.forget();
        self.spare = Some(unused);
        let problem = format!("these components aren't `Clone`: {}", components.join(", "));
        if self.problem.as_ref() != Some(&problem) && !self.for_tool {
            ponko_base::say!(Warn, "ctx.rewind keeps nothing: {problem}; add `#[derive(Clone)]`");
        }
        self.problem = Some(problem);
    }

    /// The one between whose neighbors the gap would be the smallest for its
    /// age.
    fn least_missed(&self) -> usize {
        let tick = |i: usize| self.kept[i].state.tick;
        let now = tick(self.kept.len() - 1);
        let missed = |i: usize| (tick(i + 1) - tick(i - 1)) as f64 / (now - tick(i) + 30) as f64;
        (1..self.kept.len() - 1)
            .min_by(|&a, &b| missed(a).total_cmp(&missed(b)))
            .unwrap_or(0)
    }

    fn drop_at(&mut self, i: usize) {
        if let Some(kept) = self.kept.remove(i) {
            self.bytes -= kept.bytes;
            self.spare = Some(kept.state);
        }
    }

    /// How many ticks back the events have to be there.
    pub(crate) fn reach(&self, tick: u64) -> u32 {
        let oldest = self.kept.front().map_or(tick, |k| k.state.tick);
        u32::try_from(tick.saturating_sub(oldest)).map_or(u32::MAX, |reach| reach.saturating_add(2))
    }

    /// Whether the next tick is one of time running backwards.
    pub(crate) fn runs_back(&self) -> bool {
        self.back.is_some_and(|(stands, _)| stands == self.next)
    }

    /// Where the game is to go from before tick `now`, if it was asked to.
    /// `ran`: a tick ended just now, so what a system asked in it counts from
    /// before that tick.
    pub(crate) fn asked(&mut self, now: u64, ran: bool) -> Option<u64> {
        if self.asked.is_none() && !ran {
            return None; // no tick ran since the last time
        }
        let from = now.saturating_sub(ran.into());
        let back = self.back.take().filter(|&(stood, _)| stood == from);
        let oldest = self.kept.front()?.state.tick;
        let to = match self.asked.take()? {
            Ask::To(tick) => tick,
            Ask::Back(ticks) => {
                // On from what was asked for: where few ticks are kept, time
                // runs back in steps, but not faster.
                let wanted = back.map_or(from, |(_, wanted)| wanted);
                let wanted = wanted.saturating_sub(ticks.into()).max(oldest);
                self.back = Some((self.at(wanted)?.tick, wanted));
                wanted
            }
        };
        Some(to)
    }

    /// The last state before tick `tick`, or the oldest.
    pub(crate) fn at(&self, tick: u64) -> Option<&GameState> {
        let after = self.kept.partition_point(|k| k.state.tick <= tick);
        self.kept.get(after.saturating_sub(1)).map(|k| &*k.state)
    }

    /// Whether the state before tick `tick` itself is there.
    pub(crate) fn has(&self, tick: u64) -> bool {
        self.at(tick).is_some_and(|state| state.tick == tick)
    }

    /// The game stands before tick `tick` now.
    pub(crate) fn went_to(&mut self, tick: u64) {
        self.next = tick;
        self.still = true;
    }

    /// Notes which resources stay as they are.
    pub(crate) fn note_left_out<'a>(&mut self, names: impl Iterator<Item = &'a str>) {
        self.left_out.clear();
        // The engine names its own that matter.
        let theirs = names.filter(|name| {
            let crate_name = name.split("::").next().unwrap_or(name);
            !ENGINE.contains(&crate_name)
        });
        self.left_out.extend(theirs.map(str::to_string));
    }

    /// Says once, after going back, what didn't.
    pub(crate) fn tell_left_out(&mut self) {
        if !cfg!(debug_assertions) || self.told == self.left_out {
            return;
        }
        self.told.clone_from(&self.left_out);
        ponko_base::say!(
            Info,
            "the game went back in time; these resources didn't: {} (`ctx.world.snapshot_resource::<T>()` takes one along)",
            self.left_out.join(", ")
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keep(rewind: &mut Rewind, tick: u64, bytes: usize) {
        let mut state = rewind.begin(tick, 1, true).expect("it is on");
        state.tick = tick;
        rewind.keep(state, 100);
        // An empty state weighs nothing.
        let last = rewind.kept.back_mut().expect("just kept");
        rewind.bytes = rewind.bytes - last.bytes + bytes;
        last.bytes = bytes;
    }

    fn on() -> Rewind {
        let mut rewind = Rewind::default();
        rewind.keep_seconds(1.0);
        rewind
    }

    #[test]
    fn the_seconds_and_the_memory_are_limits() {
        let mut rewind = on();
        for tick in 0..300 {
            keep(&mut rewind, tick, 0);
        }
        assert_eq!(rewind.ticks(), Some(199..=299));
        assert_eq!(rewind.kept.len(), 101);

        let mut rewind = on();
        rewind.memory_limit(20 * 1000);
        for tick in 0..300 {
            keep(&mut rewind, tick, 1000);
        }
        let ticks: Vec<u64> = rewind.kept.iter().map(|k| k.state.tick).collect();
        assert!((19..=21).contains(&ticks.len()), "{ticks:?}");
        assert!(ticks[0] < 230, "still far back: {ticks:?}");
        let gaps: Vec<u64> = ticks.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert!(
            gaps[gaps.len() - 1] <= 3 && gaps.iter().all(|gap| *gap < 25),
            "{gaps:?}"
        );
    }

    #[test]
    fn time_runs_back_at_the_speed_asked_for_also_between_what_is_kept() {
        let mut rewind = on();
        for tick in 0..=60 {
            keep(&mut rewind, tick, 0);
        }
        // Only every tenth is left.
        rewind.kept.retain(|k| k.state.tick % 10 == 0);
        let mut now = 60;
        let mut stood = Vec::new();
        for _ in 0..40 {
            // A tick runs, in which a system asks.
            now += 1;
            rewind.back(2);
            let to = rewind.asked(now, true).unwrap();
            now = rewind.at(to).unwrap().tick;
            rewind.went_to(now);
            assert!(rewind.runs_back());
            stood.push(now);
        }
        assert_eq!(stood[..6], [50, 50, 50, 50, 50, 40]);
        assert_eq!(stood[29], 0, "60 ticks in 30");
        assert_eq!(stood[39], 0, "and there it stands");
        rewind.asked = None;
        assert_eq!(rewind.asked(now + 1, true), None);
        assert!(!rewind.runs_back());
    }

    #[test]
    fn a_clock_that_was_set_or_another_world_begins_anew() {
        let mut rewind = on();
        (0..10).for_each(|tick| keep(&mut rewind, tick, 0));
        keep(&mut rewind, 500, 0);
        assert_eq!(rewind.ticks(), Some(500..=500));
        rewind.begin(501, 2, true);
        assert_eq!(rewind.ticks(), None);
        assert!(rewind.begin(502, 2, false).is_none() && rewind.problem().is_some());
    }
}
