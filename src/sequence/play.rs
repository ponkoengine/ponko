//! Playing sequences: what plays, and what a tick moves on.

use std::sync::Arc;

use ponko_ecs::{Entity, World};

use super::walk::Walk;
use super::{Sequence, Step, Tie, Who};
use crate::audio::Playing as PlayingSound;
use crate::ctx::Ctx;
use crate::hierarchy::EntityName;
use crate::timeline::WorldTimelines;
use crate::tween::Tween;

/// Times that differ by less are the same, as in [`timers`](crate::timers).
const SAME: f64 = 1e-4;

/// Most rounds of one loop in one tick.
const MOST_ROUNDS: u32 = 1000;

/// The sequences that play, by name:
/// [`Ctx::sequences`](crate::ctx::Ctx::sequences).
///
/// ```
/// use ponko::prelude::*;
///
/// fn intro_keys(ctx: &mut Ctx) {
///     if ctx.input.key_pressed(Key::Escape) {
///         ctx.sequences.skip("intro");
///     }
/// }
///
/// fn after_the_intro(ctx: &mut Ctx) {
///     let over = ctx.events.read::<SequenceDone>().iter().any(|done| done.name == "intro");
///     if over {
///         ctx.world.insert_resource("playing");
///     }
/// }
/// # let world = Game::new("t", 1, 1).sim_system(intro_keys).sim_system(after_the_intro)
/// #     .run_headless_with(60, |ctx| ctx.sequences.play("intro", &Sequence::new().wait(0.5)));
/// # assert_eq!(world.resource::<&str>(), &"playing");
/// ```
#[derive(Default)]
pub struct Sequences {
    runs: Vec<Run>,
    /// Stopped by name; what they were doing is still to be ended.
    stopped: Vec<Run>,
    /// How many were ever played: numbers them, and the tweens they start.
    count: u64,
    /// A step of a skipped one is running: what it says isn't shown.
    pub(crate) in_skipped: bool,
}

/// What [`Sequences`] holds between two ticks, for going back to it. The steps
/// themselves are shared, so a copy of what plays is small.
#[derive(Clone, Default)]
pub(crate) struct SequencesState {
    runs: Vec<Run>,
    stopped: Vec<Run>,
    count: u64,
}

impl SequencesState {
    /// Heap bytes held, without the steps.
    pub(crate) fn heap_bytes(&self) -> usize {
        (self.runs.capacity() + self.stopped.capacity()) * std::mem::size_of::<Run>()
    }
}

/// One sequence on its way.
#[derive(Clone)]
struct Run {
    id: u64,
    name: String,
    sequence: Arc<Sequence>,
    row: Row,
    begun: bool,
    paused: bool,
    /// What it does is held, because of `paused` or a pause of the timers.
    held: bool,
    skipping: bool,
}

/// Where in a row of steps it is.
#[derive(Clone, Default)]
struct Row {
    at: usize,
    now: Option<Now>,
}

/// The step that is on.
#[derive(Clone)]
enum Now {
    /// Seconds left.
    Wait(f64),
    Voice {
        left: f64,
        sound: Option<PlayingSound>,
    },
    /// Asks each tick.
    Until,
    Event(Option<u64>),
    Tween {
        on: Entity,
        id: u64,
    },
    Timeline {
        on: Entity,
        name: String,
    },
    Walk(Walk),
    Together(Vec<Branch>),
    Row(Box<Row>),
    Repeat {
        round: u32,
        row: Box<Row>,
    },
}

#[derive(Clone, Default)]
struct Branch {
    now: Option<Now>,
    /// Once it is over: the time that was left of the tick.
    over: Option<f64>,
}

/// A [`Sequence`] is over: an event. One that was
/// [stopped](Sequences::stop), or whose
/// [entity](Sequence::belongs_to) or [state](Sequence::while_in) is gone,
/// doesn't send it.
///
/// ```
/// use ponko::prelude::*;
///
/// fn after_the_intro(ctx: &mut Ctx) {
///     let done: Vec<SequenceDone> = ctx.events.read::<SequenceDone>().to_vec();
///     for done in done {
///         println!("{} is over, skipped: {}", done.name, done.skipped);
///     }
/// }
/// # Game::new("t", 1, 1).sim_system(after_the_intro).run_headless(1);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SequenceDone {
    /// The name it was [played](Sequences::play) by.
    pub name: String,
    /// Whether it was [skipped](Sequences::skip).
    pub skipped: bool,
}

/// A [`signal`](Sequence::signal) step was reached: an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SequenceSignal {
    /// The name the sequence was [played](Sequences::play) by.
    pub sequence: String,
    /// The signal's own name.
    pub name: String,
}

impl Sequences {
    /// Plays `sequence` from its start, under `name`. If one of that name is
    /// playing, it is stopped first.
    ///
    /// Its first step runs in the next tick, right before the physics.
    pub fn play(&mut self, name: impl Into<String>, sequence: &Sequence) {
        let name = name.into();
        self.stop(&name);
        self.count += 1;
        self.runs.push(Run {
            id: self.count,
            name,
            sequence: Arc::new(sequence.clone()),
            row: Row::default(),
            begun: false,
            paused: false,
            held: false,
            skipping: false,
        });
    }

    fn named(&mut self, name: &str) -> Option<&mut Run> {
        self.runs.iter_mut().find(|r| r.name == name)
    }

    /// Holds it where it is, with what it is moving, until
    /// [`resume`](Self::resume). Pausing the game holds all of them.
    pub fn pause(&mut self, name: &str) {
        if let Some(run) = self.named(name) {
            run.paused = true;
        }
    }

    /// Goes on after a [`pause`](Self::pause).
    pub fn resume(&mut self, name: &str) {
        if let Some(run) = self.named(name) {
            run.paused = false;
        }
    }

    /// Ends it here. What it is moving stays where it is, and nothing more
    /// of it runs.
    pub fn stop(&mut self, name: &str) {
        if let Some(i) = self.runs.iter().position(|r| r.name == name) {
            let run = self.runs.remove(i);
            self.stopped.push(run);
        }
    }

    /// [`stop`](Self::stop) for all of them: a level is loaded, the game
    /// starts again.
    pub fn stop_all(&mut self) {
        self.stopped.append(&mut self.runs);
    }

    /// Does everything that is left at once, in the next tick, also if it is
    /// paused: moves jump to their end, every
    /// [`call`](Sequence::call) and [`signal`](Sequence::signal) runs, and
    /// waits, conditions and sounds are left out. The world ends up as if it
    /// had played.
    pub fn skip(&mut self, name: &str) {
        if let Some(run) = self.named(name) {
            run.skipping = true;
        }
    }

    /// Whether one of that name is playing, paused or not.
    #[must_use]
    pub fn is_playing(&self, name: &str) -> bool {
        self.runs.iter().any(|r| r.name == name)
    }

    /// Stops the one with this number, if it still plays.
    pub(super) fn stop_run(&mut self, id: u64) {
        if let Some(i) = self.runs.iter().position(|r| r.id == id) {
            let run = self.runs.remove(i);
            self.stopped.push(run);
        }
    }

    /// Between two ticks: keeps what plays and where each one is.
    pub(crate) fn save_state(&self, into: &mut SequencesState) {
        into.runs.clone_from(&self.runs);
        into.stopped.clone_from(&self.stopped);
        into.count = self.count;
    }

    fn with_id(&mut self, id: u64) -> Option<&mut Run> {
        self.runs.iter_mut().find(|r| r.id == id)
    }
}

/// What the steps of a run need to know about it.
struct Tick<'a> {
    id: u64,
    name: &'a str,
    dt: f64,
    skipping: bool,
    host: Option<&'a super::Host>,
}

/// One tick of every sequence.
pub(crate) fn advance(ctx: &mut Ctx) {
    clean_up(ctx);
    if ctx.sequences.runs.is_empty() {
        return;
    }
    let all_held = ctx.timers_held();
    // One that is played by a step of another starts in the next tick.
    let ids: Vec<u64> = ctx.sequences.runs.iter().map(|r| r.id).collect();
    for id in ids {
        let Some(run) = ctx.sequences.with_id(id) else { continue };
        let hold = all_held || (run.paused && !run.skipping);
        if hold && run.held {
            continue;
        }
        // Its place stays in the list, so its own steps can pause, stop and
        // skip it.
        let mut row = std::mem::take(&mut run.row);
        let (sequence, name) = (run.sequence.clone(), run.name.clone());
        let begun = std::mem::replace(&mut run.begun, true);
        if hold != std::mem::replace(&mut run.held, hold) {
            hold_row(ctx, &mut row, hold);
        }
        let mut over = false;
        if !hold {
            if !begun {
                for tie in &sequence.ties {
                    if let Tie::State(tie) = tie {
                        (tie.0)(ctx, id);
                    }
                }
            }
            let gone = |t: &Tie| matches!(t, Tie::Entity(e) if !ctx.world.is_alive(*e));
            if sequence.ties.iter().any(gone) {
                ctx.sequences.stop_run(id);
            } else {
                let mut tick = Tick {
                    id,
                    name: &name,
                    dt: ctx.time.fixed_step(),
                    skipping: ctx.sequences.with_id(id).is_some_and(|r| r.skipping),
                    host: sequence.host.as_ref(),
                };
                // What a tick adds is time that passed since the last one:
                // none before the first.
                let left = if begun { tick.dt } else { 0.0 };
                over = tick.row(ctx, &sequence.steps, &mut row, left).is_some();
            }
        }
        // It may have been stopped by what it did.
        let Sequences { runs, stopped, .. } = &mut ctx.sequences;
        if let Some(run) = runs.iter_mut().chain(stopped).find(|r| r.id == id) {
            run.row = row;
        }
        if over && let Some(i) = ctx.sequences.runs.iter().position(|r| r.id == id) {
            let skipped = ctx.sequences.runs.remove(i).skipping;
            ctx.events.send(SequenceDone { name, skipped });
        }
    }
    clean_up(ctx);
}

/// Goes back to what [`Sequences::save_state`] kept. With `runs_again` a voice
/// that plays goes on: the same ticks follow, and don't start it twice. Else
/// one that isn't on yet, then, is cut off.
pub(crate) fn go_back(ctx: &mut Ctx, to: &SequencesState, runs_again: bool) {
    let now = &mut ctx.sequences;
    if !runs_again && !now.runs.is_empty() {
        let (mut heard, mut kept) = (Vec::new(), Vec::new());
        now.runs.iter_mut().for_each(|run| voices(&mut run.row, &mut heard));
        to.runs.iter().for_each(|run| voices(&mut run.row.clone(), &mut kept));
        for sound in heard.into_iter().filter(|sound| !kept.contains(sound)) {
            ctx.audio.stop(sound);
        }
    }
    let now = &mut ctx.sequences;
    now.runs.clone_from(&to.runs);
    now.stopped.clone_from(&to.stopped);
    now.count = to.count;
}

/// The voices that are on in a row.
fn voices(row: &mut Row, all: &mut Vec<PlayingSound>) {
    if let Some(now) = &mut row.now {
        voices_of(now, all);
    }
}

fn voices_of(now: &mut Now, all: &mut Vec<PlayingSound>) {
    match now {
        Now::Voice { sound, .. } => all.extend(*sound),
        _ => inside(now, &mut |now| voices_of(now, all)),
    }
}

/// Ends what the stopped ones were doing.
fn clean_up(ctx: &mut Ctx) {
    for mut run in std::mem::take(&mut ctx.sequences.stopped) {
        if let Some(now) = &mut run.row.now {
            stop_step(ctx, now);
        }
    }
}

fn stop_step(ctx: &mut Ctx, now: &mut Now) {
    match now {
        Now::Tween { on, id } => crate::tween::stop_numbered(&mut ctx.world, *on, *id),
        Now::Timeline { on, name } => ctx.world.stop_timeline(*on, name),
        Now::Walk(walk) => walk.stand(ctx),
        Now::Voice { sound, .. } => {
            if let Some(sound) = sound.take() {
                ctx.audio.stop(sound);
            }
        }
        _ => inside(now, &mut |now| stop_step(ctx, now)),
    }
}

fn hold_row(ctx: &mut Ctx, row: &mut Row, hold: bool) {
    if let Some(now) = &mut row.now {
        hold_step(ctx, now, hold);
    }
}

fn hold_step(ctx: &mut Ctx, now: &mut Now, hold: bool) {
    match now {
        Now::Tween { on, id } => crate::tween::hold_numbered(&mut ctx.world, *on, *id, hold),
        Now::Timeline { on, name } => crate::timeline::hold(&mut ctx.world, *on, name, hold),
        Now::Walk(walk) if hold => walk.stand(ctx),
        Now::Walk(walk) => walk.go_again(),
        Now::Voice { sound: Some(sound), .. } => ctx.audio.hold(*sound, hold),
        _ => inside(now, &mut |now| hold_step(ctx, now, hold)),
    }
}

/// The steps that are on inside of a step.
fn inside(now: &mut Now, each: &mut dyn FnMut(&mut Now)) {
    match now {
        Now::Together(branches) => branches.iter_mut().filter_map(|b| b.now.as_mut()).for_each(each),
        Now::Row(row) | Now::Repeat { row, .. } => row.now.iter_mut().for_each(each),
        _ => {}
    }
}

impl Tick<'_> {
    /// Whether the sequence still plays: a step may have stopped it, or
    /// asked to skip the rest.
    fn plays_on(&mut self, ctx: &mut Ctx) -> bool {
        let run = ctx.sequences.with_id(self.id);
        self.skipping |= run.as_ref().is_some_and(|r| r.skipping);
        run.is_some_and(|r| !r.paused || r.skipping)
    }

    /// Goes on with a row of steps for `left` seconds. What is left of them
    /// when the row is over, or `None` while it isn't.
    fn row(&mut self, ctx: &mut Ctx, steps: &[Step], row: &mut Row, mut left: f64) -> Option<f64> {
        while let Some(step) = steps.get(row.at) {
            left = self.step(ctx, step, &mut row.now, left)?;
            row.now = None;
            row.at += 1;
            if !self.plays_on(ctx) {
                return None;
            }
        }
        Some(left)
    }

    /// The same for one step, which starts if it isn't on yet.
    fn step(&mut self, ctx: &mut Ctx, step: &Step, now: &mut Option<Now>, left: f64) -> Option<f64> {
        let Some(on) = now else {
            *now = match self.begin(ctx, step) {
                Some(on) => Some(on),
                None => return Some(left),
            };
            return match now {
                // They look around from the next tick on.
                Some(Now::Until | Now::Event(_)) if !self.skipping => None,
                // It has started; the time of this tick is behind it.
                Some(Now::Tween { .. } | Now::Timeline { .. }) if !self.skipping => None,
                Some(on) => self.go_on(ctx, step, on, left),
                None => None,
            };
        };
        self.go_on(ctx, step, on, left)
    }

    /// Starts a step. `None` if there is nothing to wait for.
    fn begin(&mut self, ctx: &mut Ctx, step: &Step) -> Option<Now> {
        Some(match step {
            Step::Call(work) => {
                self.work(ctx, |ctx| (work.0)(ctx));
                return None;
            }
            Step::Host(number) => {
                self.host(ctx, *number);
                return None;
            }
            Step::Signal(name) => {
                ctx.events.send(SequenceSignal {
                    sequence: self.name.to_owned(),
                    name: name.clone(),
                });
                return None;
            }
            Step::Sound(file) => {
                self.sound(ctx, file);
                return None;
            }
            Step::Voice(file) => {
                let (sound, seconds) = self.sound(ctx, file)?;
                Now::Voice {
                    left: f64::from(seconds),
                    sound: Some(sound),
                }
            }
            Step::Wait(seconds) => Now::Wait(f64::from(seconds.max(0.0))),
            Step::Until(_) | Step::UntilAction(_) | Step::UntilHost(_) => Now::Until,
            Step::UntilEvent(listener) => {
                let mut looked = None;
                (listener.0)(ctx, &mut looked);
                Now::Event(looked)
            }
            Step::Tween { who, tween } => {
                let on = self.find(&mut ctx.world, who)?;
                return self.tween(ctx, on, tween);
            }
            Step::Timeline { who, name } => {
                let on = self.find(&mut ctx.world, who)?;
                ctx.world.play_timeline(on, name);
                if !crate::timeline::plays_to_its_end(ctx, on, name) {
                    return None;
                }
                Now::Timeline { on, name: name.clone() }
            }
            Step::Walk { who, to, speed } => {
                let who = self.find(&mut ctx.world, who)?;
                Now::Walk(Walk::new(who, *to, *speed))
            }
            Step::Together(steps) => Now::Together(steps.steps.iter().map(|_| Branch::default()).collect()),
            Step::Then(_) => Now::Row(Box::default()),
            Step::Repeat { .. } => Now::Repeat {
                round: 0,
                row: Box::default(),
            },
        })
    }

    fn go_on(&mut self, ctx: &mut Ctx, step: &Step, now: &mut Now, left: f64) -> Option<f64> {
        match (step, now) {
            (_, Now::Wait(seconds)) => self.pass(seconds, left),
            (_, Now::Voice { left: seconds, sound }) => {
                let over = self.pass(seconds, left);
                if self.skipping
                    && let Some(sound) = sound.take()
                {
                    ctx.audio.stop(sound);
                }
                over
            }
            (_, Now::Until | Now::Event(_)) if self.skipping => Some(left),
            (Step::Until(condition), _) => (condition.0)(ctx).then_some(0.0),
            (Step::UntilHost(number), _) => self.host(ctx, *number).then_some(0.0),
            (Step::UntilAction(action), _) => ctx.input.action_pressed(action.as_str()).then_some(0.0),
            (Step::UntilEvent(listener), Now::Event(looked)) => (listener.0)(ctx, looked).then_some(0.0),
            (_, Now::Tween { on, id }) => {
                if self.skipping {
                    crate::tween::finish_numbered(ctx, *on, *id);
                    return Some(left);
                }
                (!crate::tween::plays_numbered(&ctx.world, *on, *id)).then_some(0.0)
            }
            (_, Now::Timeline { on, name }) => {
                if self.skipping {
                    crate::timeline::finish(ctx, *on, name);
                    return Some(left);
                }
                (!ctx.world.is_timeline_playing(*on, name)).then_some(0.0)
            }
            (_, Now::Walk(walk)) => {
                if self.skipping {
                    walk.arrive(ctx);
                    return Some(left);
                }
                walk.step(ctx, self.dt).then_some(0.0)
            }
            (Step::Together(steps), Now::Together(branches)) => {
                for (step, branch) in steps.steps.iter().zip(branches.iter_mut()) {
                    if branch.over.is_none() {
                        branch.over = self.step(ctx, step, &mut branch.now, left);
                        if !self.plays_on(ctx) {
                            return None;
                        }
                    } else {
                        branch.over = Some(left); // it has been over for all of this tick
                    }
                }
                let least = |least: Option<f64>, b: &Branch| Some(least?.min(b.over?));
                branches.iter().fold(Some(left), least)
            }
            (Step::Then(steps), Now::Row(row)) => self.row(ctx, &steps.steps, row, left),
            (step @ Step::Repeat { .. }, Now::Repeat { round, row }) => self.rounds(ctx, step, round, row, left),
            // A step and what is on are always of a kind.
            _ => Some(left),
        }
    }

    fn rounds(&mut self, ctx: &mut Ctx, step: &Step, round: &mut u32, row: &mut Row, mut left: f64) -> Option<f64> {
        let Step::Repeat {
            times,
            until,
            until_host,
            steps,
        } = step
        else {
            return Some(left);
        };
        // One that never ends and takes no time would never let go.
        let most = if *times == 0 { 1 } else { MOST_ROUNDS };
        let mut idle = 0;
        loop {
            if row.at == 0 && row.now.is_none() {
                let enough = if *times > 0 {
                    *round >= *times
                } else {
                    self.skipping
                        || until.as_ref().is_some_and(|c| (c.0)(ctx))
                        || until_host.is_some_and(|n| self.host(ctx, n))
                };
                if enough {
                    return Some(left);
                }
            }
            if idle >= most {
                return None;
            }
            let after = self.row(ctx, &steps.steps, row, left)?;
            if after >= left {
                idle += 1;
            }
            left = after;
            *round = round.saturating_add(1);
            *row = Row::default();
        }
    }

    /// Runs a numbered step; one nobody runs is over.
    fn host(&self, ctx: &mut Ctx, number: u32) -> bool {
        let Some(host) = self.host else { return true };
        self.work(ctx, |ctx| (host.0)(ctx, number))
    }

    /// Runs what a step does in the game.
    fn work<T>(&self, ctx: &mut Ctx, work: impl FnOnce(&mut Ctx) -> T) -> T {
        ctx.sequences.in_skipped = self.skipping;
        let done = work(ctx);
        ctx.apply_commands();
        ctx.sequences.in_skipped = false;
        done
    }

    /// Lets time pass.
    fn pass(&self, seconds: &mut f64, left: f64) -> Option<f64> {
        if self.skipping {
            return Some(left);
        }
        if *seconds > left + SAME {
            *seconds -= left;
            return None;
        }
        Some((left - *seconds).max(0.0))
    }

    fn sound(&self, ctx: &mut Ctx, file: &str) -> Option<(PlayingSound, f32)> {
        if self.skipping {
            return None;
        }
        match ctx.audio.try_load_sound(file) {
            Ok(sound) => Some((ctx.audio.play(sound), sound.seconds())),
            Err(why) => {
                ponko_base::say!(Warn, "the sequence \"{}\" goes on without {file}: {why}", self.name);
                None
            }
        }
    }

    fn tween(&self, ctx: &mut Ctx, on: Entity, tween: &Tween) -> Option<Now> {
        ctx.sequences.count += 1;
        let id = ctx.sequences.count;
        crate::tween::play_numbered(&mut ctx.world, on, tween.clone(), id);
        (!tween.is_endless()).then_some(Now::Tween { on, id })
    }

    fn find(&self, world: &mut World, who: &Who) -> Option<Entity> {
        let found = match who {
            Who::Entity(e) => world.is_alive(*e).then_some(*e),
            // The oldest one, so it is the same in every run.
            Who::Named(name) => world
                .query::<(Entity, &EntityName)>()
                .iter()
                .filter(|(_, n)| n.as_str() == name)
                .map(|(e, _)| e)
                .min(),
        };
        if found.is_none() {
            ponko_base::say!(
                Warn,
                "the sequence \"{}\" goes on without {who}: it isn't in the world",
                self.name
            );
        }
        found
    }
}

impl std::fmt::Display for Who {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Named(name) => write!(f, "\"{name}\""),
            Self::Entity(e) => write!(f, "{e:?}"),
        }
    }
}

impl std::fmt::Debug for Sequences {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.runs.iter().map(|r| &r.name)).finish()
    }
}
