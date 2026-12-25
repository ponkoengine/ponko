//! Sequences: one thing after another over a time, written the way it
//! happens. An intro, the phases of a boss, a tutorial, a shop scene.
//!
//! **Maturity: tested**, from the guide chapter `sequences.md`. Game: none yet. Tests:
//! `tests/sequences.rs`. Platforms: Linux, macOS and Windows, headless (the workspace tests in the
//! list of checks). Graphics: not needed.
//!
//! ```
//! use ponko::prelude::*;
//!
//! struct ControlsLocked;
//!
//! fn open_gate(ctx: &mut Ctx, hero: Entity, gate: Entity) {
//!     let intro = Sequence::new()
//!         .call(|ctx| ctx.world.insert_resource(ControlsLocked))
//!         .wait(0.5)
//!         .walk_to(hero, vec2(320.0, 180.0), 80.0)
//!         .together(|s| {
//!             s.sound("gate.ogg")
//!                 .tween(gate, Tween::move_by(vec2(0.0, -64.0)).seconds(1.5))
//!         })
//!         .call(|ctx| {
//!             ctx.world.remove_resource::<ControlsLocked>();
//!         });
//!     ctx.sequences.play("intro", &intro);
//! }
//! # let mut world = Game::new("t", 640, 360)
//! #     .setup(|ctx| {
//! #         let hero = ctx.world.spawn((d2::Transform::at(vec2(240.0, 180.0)),));
//! #         let gate = ctx.world.spawn((d2::Transform::at(vec2(400.0, 100.0)),));
//! #         open_gate(ctx, hero, gate);
//! #     })
//! #     .run_headless(200);
//! # let mut at: Vec<Vec2> = world.query::<&d2::Transform>().iter().map(|t| t.position).collect();
//! # at.sort_by(|a, b| a.x.total_cmp(&b.x));
//! # assert_eq!(at, [vec2(320.0, 180.0), vec2(400.0, 36.0)]);
//! # assert!(world.get_resource::<ControlsLocked>().is_none());
//! ```
//!
//! Each line starts when the one before it is over. A [`Sequence`] is a
//! plain value: build it once and [`play`](Sequences::play) it by name as
//! often as you like. By that name it is [paused](Sequences::pause),
//! [stopped](Sequences::stop) and [skipped](Sequences::skip), and the event
//! [`SequenceDone`] says when it is over.
//!
//! Skipping leaves the world as if everything had played: what is moving
//! jumps to its end, every `call` still runs, waits are dropped.
//!
//! Sequences run in the simulation, right before the physics: they stop in a pause, are slow in slow motion, and go the
//! same way in a replay. They are not part of a saved world: a game that
//! saves during a boss fight keeps the phase in a component and plays the
//! sequence of that phase after loading.
//!
//! See [Sequences](https://ponko.dev/guide/sequences.html) in the guide.

mod play;
mod walk;

use std::sync::Arc;

use ponko_ecs::Entity;
use serde::{Deserialize, Serialize};

pub(crate) use play::advance;
pub use play::{SequenceDone, SequenceSignal, Sequences};

use crate::ctx::Ctx;
use crate::state::States;
use crate::tween::{Tween, TweenValue};

/// Steps that follow each other: see the [module](self).
///
/// Everything but the closures ([`call`](Self::call), [`until`](Self::until),
/// [`until_event`](Self::until_event), [`repeat_until`](Self::repeat_until)
/// and [`while_in`](Self::while_in)) is data, so a sequence can come from a
/// file. There, [`signal`](Self::signal) is what a `call` is in code, and
/// entities go by their [`EntityName`](crate::hierarchy::EntityName):
///
/// ```
/// use ponko::prelude::*;
///
/// let file = r#"[
///     { "wait": 0.5 },
///     { "walk": { "who": "Hero", "to": [320, 180], "speed": 80 } },
///     { "together": [
///         { "sound": "gate.ogg" },
///         { "tween": { "who": "Gate", "tween": { "steps": [{ "change": "position", "by": [0, -64] }] } } }
///     ] },
///     { "until_action": "confirm" },
///     { "signal": "controls back" }
/// ]"#;
/// let intro: Sequence = serde_json::from_str(file).unwrap();
/// # let same = Sequence::new().wait(0.5).walk_to("Hero", vec2(320.0, 180.0), 80.0);
/// # let same = same.together(|s| s.sound("gate.ogg").tween("Gate", Tween::move_by(vec2(0.0, -64.0)).ease(Ease::EASE)));
/// # let same = same.until_action("confirm").signal("controls back");
/// # let _ = (serde_json::to_string(&same).unwrap(), intro);
/// ```
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
#[must_use = "a sequence does nothing until `ctx.sequences.play` plays it"]
pub struct Sequence {
    #[serde(serialize_with = "with_closures_as_waits")]
    steps: Vec<Step>,
    #[serde(skip)]
    ties: Vec<Tie>,
    /// Runs the numbered steps of another language.
    #[serde(skip)]
    host: Option<Host>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Step {
    Wait(f32),
    UntilAction(String),
    Signal(String),
    Sound(String),
    Voice(String),
    Tween {
        who: Who,
        tween: Tween,
    },
    Timeline {
        who: Who,
        name: String,
    },
    Walk {
        who: Who,
        to: TweenValue,
        speed: f32,
    },
    /// Each of them at the same time.
    Together(Sequence),
    Then(Sequence),
    Repeat {
        /// 0 is for ever.
        #[serde(default)]
        times: u32,
        #[serde(skip)]
        until: Option<Condition>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        until_host: Option<u32>,
        steps: Sequence,
    },
    /// A `Call` and an `Until` of another language, by number.
    Host(u32),
    UntilHost(u32),
    #[serde(skip)]
    Call(Call),
    #[serde(skip)]
    Until(Condition),
    #[serde(skip)]
    UntilEvent(Listener),
}

/// What a sequence ends with before its time.
#[derive(Debug, Clone)]
enum Tie {
    Entity(Entity),
    /// Asks the state to stop the sequence of that number when it is left.
    State(StateTie),
}

/// A closure of the game, shared by the copies of a sequence.
macro_rules! closure {
    ($name:ident, $what:ty) => {
        #[derive(Clone)]
        struct $name(Arc<$what>);

        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(stringify!($name))
            }
        }
    };
}

closure!(Call, dyn Fn(&mut Ctx) + Send + Sync);
closure!(Condition, dyn Fn(&mut Ctx) -> bool + Send + Sync);
// Where in the events it has looked; `None` starts there.
closure!(Listener, dyn Fn(&mut Ctx, &mut Option<u64>) -> bool + Send + Sync);
closure!(Host, dyn Fn(&mut Ctx, u32) -> bool + Send + Sync);
closure!(StateTie, dyn Fn(&mut Ctx, u64) + Send + Sync);

/// Who a step is about: an [`Entity`], or the
/// [`EntityName`](crate::hierarchy::EntityName) of one, looked up when the
/// step starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Who {
    /// That name.
    Named(String),
    /// That one.
    Entity(Entity),
}

impl From<Entity> for Who {
    fn from(e: Entity) -> Self {
        Self::Entity(e)
    }
}

impl From<&str> for Who {
    fn from(name: &str) -> Self {
        Self::Named(name.to_owned())
    }
}

impl From<String> for Who {
    fn from(name: String) -> Self {
        Self::Named(name)
    }
}

/// Closures can't be written down: a wait of no time is left in their place.
fn with_closures_as_waits<S: serde::Serializer>(steps: &[Step], serializer: S) -> Result<S::Ok, S::Error> {
    let nothing = Step::Wait(0.0);
    serializer.collect_seq(steps.iter().map(|s| match s {
        Step::Call(_) | Step::Until(_) | Step::UntilEvent(_) => &nothing,
        s => s,
    }))
}

impl Sequence {
    /// One without steps: put them behind it.
    pub fn new() -> Self {
        Self::default()
    }

    fn step(mut self, step: Step) -> Self {
        self.steps.push(step);
        self
    }

    /// Runs `work`: gives the controls back, shows a line of text, shakes
    /// the camera, spawns the boss. It takes no time.
    ///
    /// It also runs when the sequence is skipped, so the world ends up the
    /// same.
    pub fn call(self, work: impl Fn(&mut Ctx) + Send + Sync + 'static) -> Self {
        self.step(Step::Call(Call(Arc::new(work))))
    }

    /// Sends a [`SequenceSignal`] with this name: a `call` for sequences
    /// that come from a file, where the game's code reads the event.
    pub fn signal(self, name: impl Into<String>) -> Self {
        self.step(Step::Signal(name.into()))
    }

    /// Waits for `seconds`.
    pub fn wait(self, seconds: f32) -> Self {
        self.step(Step::Wait(seconds))
    }

    /// Waits until `condition` is true. It is asked once per tick, first in
    /// the tick after the step before it: so one press of a button closes
    /// one line of a dialogue and not two.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// #[derive(Component)]
    /// struct Enemy;
    ///
    /// let wave = Sequence::new()
    ///     .call(|ctx| { ctx.world.spawn((Enemy,)); })
    ///     .until(|ctx| ctx.world.query::<&Enemy>().count() == 0)
    ///     .signal("wave over");
    /// ```
    pub fn until(self, condition: impl Fn(&mut Ctx) -> bool + Send + Sync + 'static) -> Self {
        self.step(Step::Until(Condition(Arc::new(condition))))
    }

    /// Waits until somebody sends an event of type `T` for which `is_it` is
    /// true. Events from before this step don't count.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// struct Jumped { height: f32 }
    ///
    /// let lesson = Sequence::new()
    ///     .signal("show how to jump")
    ///     .until_event(|jump: &Jumped| jump.height > 1.0)
    ///     .signal("well done");
    /// ```
    pub fn until_event<T: Send + Sync + 'static>(self, is_it: impl Fn(&T) -> bool + Send + Sync + 'static) -> Self {
        self.step(Step::UntilEvent(Listener(Arc::new(move |ctx, looked| {
            let sent = ctx.events.sent::<T>();
            let from = looked.replace(sent).unwrap_or(sent);
            ctx.events.since::<T>(from).iter().any(&is_it)
        }))))
    }

    /// Waits until the player presses the button of this
    /// [action](crate::actions).
    pub fn until_action(self, action: impl Into<String>) -> Self {
        self.step(Step::UntilAction(action.into()))
    }

    /// Plays `tween` on `who` and waits until it ends. One that
    /// [repeats](Tween::repeat) for ever is started and not waited for.
    pub fn tween(self, who: impl Into<Who>, tween: Tween) -> Self {
        self.step(Step::Tween { who: who.into(), tween })
    }

    /// Plays the [timeline](crate::timeline) `name` on `who`, one of its
    /// [`Timelines`](crate::timeline::Timelines) or a file, and waits until
    /// it ends. One that loops is started and not waited for. Skipping the
    /// sequence [skips](crate::timeline::WorldTimelines::skip_timeline) it.
    pub fn timeline(self, who: impl Into<Who>, name: impl Into<String>) -> Self {
        self.step(Step::Timeline {
            who: who.into(),
            name: name.into(),
        })
    }

    /// Makes `who` walk to `place` (a [`Vec2`](glam::Vec2) in 2D, a
    /// [`Vec3`](glam::Vec3) in 3D) and waits until it is there. `speed` is
    /// in units of the world per second.
    ///
    /// A `Character` walks with its feet on the ground, so in a platformer
    /// only the X of `place` counts; it wins over what the game's own
    /// systems set as its velocity. A `NavAgent` finds its way around
    /// walls. Anything else moves in a straight line.
    ///
    /// Something that is in the way doesn't hold up the scene: who comes no
    /// nearer for a second is put at `place`, as skipping does.
    pub fn walk_to(self, who: impl Into<Who>, place: impl Into<TweenValue>, speed: f32) -> Self {
        self.step(Step::Walk {
            who: who.into(),
            to: place.into(),
            speed,
        })
    }

    /// Plays a sound file and goes on at once.
    pub fn sound(self, file: impl Into<String>) -> Self {
        self.step(Step::Sound(file.into()))
    }

    /// Plays a sound file and waits until it is over: a spoken line.
    /// Skipping cuts it off.
    pub fn voice(self, file: impl Into<String>) -> Self {
        self.step(Step::Voice(file.into()))
    }

    /// Everything `steps` adds starts at the same time, and it goes on when
    /// the last one of them is over. [`then`](Self::then) in there makes one
    /// of several steps in a row.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// # fn f(hero: Entity, friend: Entity) -> Sequence {
    /// Sequence::new().together(|s| {
    ///     s.walk_to(hero, vec2(100.0, 0.0), 60.0)
    ///         .then(Sequence::new().wait(0.4).walk_to(friend, vec2(80.0, 0.0), 60.0))
    /// })
    /// # }
    /// ```
    pub fn together(self, steps: impl FnOnce(Sequence) -> Sequence) -> Self {
        let steps = steps(Self::new());
        self.step(Step::Together(steps))
    }

    /// The steps of another sequence, one after the other.
    pub fn then(self, other: Sequence) -> Self {
        self.step(Step::Then(other))
    }

    /// Does `steps` `times` times; 0 is for ever, which is how a boss
    /// fights until its sequence is stopped. When the sequence is skipped,
    /// an endless one ends with the round it is in.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let attack = Sequence::new().repeat(3, |s| s.signal("shoot").wait(0.2)).wait(2.0);
    /// let boss = Sequence::new().signal("roar").wait(1.0).repeat(0, |s| s.then(attack));
    /// ```
    pub fn repeat(self, times: u32, steps: impl FnOnce(Sequence) -> Sequence) -> Self {
        let steps = steps(Self::new());
        self.step(Step::Repeat {
            times,
            until: None,
            until_host: None,
            steps,
        })
    }

    /// Does `steps` again and again until `condition` is true. It is asked
    /// before each round; the round that runs is played to its end.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// #[derive(Component)]
    /// struct Health(f32);
    ///
    /// fn fight(boss: Entity) -> Sequence {
    ///     let weak = move |ctx: &mut Ctx| ctx.world.get::<Health>(boss).is_none_or(|h| h.0 < 50.0);
    ///     Sequence::new()
    ///         .repeat_until(weak, |s| s.signal("shoot").wait(1.0))
    ///         .signal("second phase")
    ///         .repeat(0, |s| s.signal("charge").wait(0.6))
    ///         .belongs_to(boss)
    /// }
    /// ```
    pub fn repeat_until(
        self,
        condition: impl Fn(&mut Ctx) -> bool + Send + Sync + 'static,
        steps: impl FnOnce(Sequence) -> Sequence,
    ) -> Self {
        let steps = steps(Self::new());
        self.step(Step::Repeat {
            times: 0,
            until: Some(Condition(Arc::new(condition))),
            until_host: None,
            steps,
        })
    }

    /// For the C API: runs the steps `{"host": 3}` and `{"until_host": 3}`.
    #[doc(hidden)]
    pub fn hosted(mut self, run: impl Fn(&mut Ctx, u32) -> bool + Send + Sync + 'static) -> Self {
        self.host = Some(Host(Arc::new(run)));
        self
    }

    /// Stops the whole sequence when `entity` is gone: the attacks of a boss
    /// that was beaten.
    pub fn belongs_to(mut self, entity: Entity) -> Self {
        self.ties.push(Tie::Entity(entity));
        self
    }

    /// Stops the whole sequence when the game leaves `state`, as
    /// [`Ctx::on_exit`] does: the intro of a level the player quit. It goes
    /// on under a state that is pushed over it.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// # #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    /// # enum Screen { Title, Playing }
    /// let intro = Sequence::new().wait(3.0).signal("go").while_in(Screen::Playing);
    /// ```
    pub fn while_in<S: States>(mut self, state: S) -> Self {
        self.ties.push(Tie::State(StateTie(Arc::new(move |ctx, id| {
            ctx.on_exit(state.clone(), move |ctx| ctx.sequences.stop_run(id));
        }))));
        self
    }
}
