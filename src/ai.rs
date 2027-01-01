//! Use behaviour trees and utility scores to choose actions for game
//! agents. A [`BlackboardKey`] names an input or action shared with the
//! game's systems.
//!
//! ```
//! use ponko::ai::{BehaviorTree, Blackboard, BlackboardKey, Brain};
//! use std::sync::Arc;
//!
//! const HEALTH: BlackboardKey = BlackboardKey::new("health");
//! const FLEE: BlackboardKey = BlackboardKey::new("flee");
//!
//! let tree = Arc::new(BehaviorTree::from_json(r#"{"root": {"selector": [
//!     {"sequence": [{"check": "health", "below": 0.3}, {"do": "flee"}]},
//!     {"do": "patrol"}
//! ]}}"#).unwrap());
//! let (mut brain, mut board) = (Brain::new("guard"), Blackboard::new());
//! board.set(HEALTH, 0.2);
//! brain.think(&tree, &mut board, 0, 1.0 / 60.0);
//! // The game's own system does what the brain has decided on.
//! assert!(brain.doing(FLEE));
//! ```
//!
//! See [Game AI](https://ponko.dev/guide/ai.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
//!
//! An optional kit: nothing in the engine runs it, and a game that doesn't
//! use it pays nothing. Plain systems with a `match` on an enum are the
//! simplest AI and stay the first choice for an enemy with two or three
//! moods (see the guide's "Game AI" chapter for when the kit pays off).
//!
//! # Design
//!
//! - **Trees decide, systems act.** A [`BehaviorTree`] reads and writes
//!   only an agent's [`Blackboard`] and picks an *action* by name (or
//!   [several at once](#several-actions-at-once)). The
//!   game's own systems write the blackboard (senses: "the player is 4 m
//!   away"), and carry out the action ([`Brain::doing`]), reporting when it
//!   is done ([`Brain::succeed`], [`Brain::fail`]). The tree never touches
//!   the world, so thinking is a pure function of the blackboard: it runs
//!   on all cores, gives the same result on every machine, and is easy to
//!   test.
//! - **Data-driven.** Trees are JSON files loaded with
//!   [`Assets::load_behavior_tree`](crate::assets::Assets::load_behavior_tree);
//!   with [hot reload](crate::game::Game::hot_reload) on, saving the file
//!   swaps the tree in the running game (each agent starts it over), and a
//!   file that doesn't compile keeps the old tree and prints why.
//! - **Reflected.** [`Blackboard`] and [`Brain`] are reflected components,
//!   so the inspector shows and edits them, and world saves and the control
//!   endpoint see them as JSON. The inspector also shows the tree of the
//!   selected entity, with what each node did at the last think.
//! - **Deterministic.** Thinking happens in [`think`], a sim system the game
//!   adds, at fixed ticks; waits and cooldowns count ticks; a `utility` tie
//!   goes to the earlier child; `random` and `chance` draw from the game's
//!   [seed](crate::game::Game::seed), the brain's tick and its entity. The
//!   same seed, blackboards and signals give the same choices.
//! - **Saved.** A brain's JSON holds its memory (the running nodes, how far
//!   its waits and cooldowns are), so a world read back from a save carries
//!   on at the same running node, counting ticks on from the save.
//! - **Events.** A `wait_for` node waits for a [`Signal`], an event the game
//!   sends (or [`forward`]s from the engine's own): the brain doesn't poll a
//!   blackboard entry, and the signal wakes it whatever its period.
//! - **Level of detail.** A brain thinks every [`period`](Brain::period)
//!   ticks (staggered by entity, so a crowd spreads its thinking), and at
//!   once when its action ends or the game [wakes](Brain::wake) it. Far
//!   agents can think every 8th or 16th tick ([`lod_period`]).
//!
//! # The tree format
//!
//! ```json
//! {
//!   "blackboard": {"health": 1.0, "alert": false},
//!   "root": {"selector": [
//!     {"sequence": [{"check": "health", "below": 0.3}, {"do": "flee"}]},
//!     {"sequence": [{"check": "alert"}, {"do": "chase", "speed": 4.5}]},
//!     {"utility": [
//!       {"score": [{"key": "hunger", "from": 20, "to": 100, "curve": "quadratic"}], "do": "eat"},
//!       {"score": 0.2, "sequence": [{"do": "patrol"}, {"wait": 2}]}
//!     ]}
//!   ]}
//! }
//! ```
//!
//! `"blackboard"` gives starting values (set where an agent has none);
//! `"root"` is the top node. A node is an object with one *kind* field:
//!
//! | Node | Does |
//! |---|---|
//! | `{"sequence": [..]}` | its children in order until one doesn't succeed; that one's result |
//! | `{"selector": [..]}` | its children in order until one doesn't fail (a fallback list) |
//! | `{"utility": [..], "stick": 0.1}` | its children best score first until one doesn't fail; each child has a `"score"`; `stick` is added to the child that was running, against dithering |
//! | `{"parallel": [..], "success": "all", "failure": "any"}` | all its children at once; succeeds when that many succeeded (`"all"`, `"any"` or a count), fails when that many failed or all finished short; then stops the ones still running. Its children's actions run side by side; two children may not share an action name |
//! | `{"random": [..]}` | its children in a random order until one doesn't fail; a running child carries on |
//! | `{"invert": node}` | success and failure swapped |
//! | `{"succeed": node}` | success when the node finishes either way |
//! | `{"check": "key"}` | succeeds if the entry is true, a number other than 0, a point or an entity |
//! | `{"check": "key", "below" / "above" / "is": v}` | compares the entry with `v`, or with the entry named by `v` if it is a string |
//! | `{"set": "key", "to": v}` | writes the blackboard; succeeds |
//! | `{"do": "action", ...}` | asks the game for an action; runs until the game reports; other fields are its parameters ([`Brain::param`]) |
//! | `{"wait": seconds}` | runs for that long, then succeeds |
//! | `{"cooldown": seconds, "child": node}` | fails for that long after the child succeeded |
//! | `{"chance": p}` | succeeds with probability `p` (0 to 1), drawn each time it is reached |
//! | `{"wait_for": "signal", "timeout": s, "store": "key"}` | runs until the brain hears the [`Signal`]; then succeeds, writing the signal's value to `key`; fails after `timeout` seconds (if given; 0 asks only this think) |
//! | `{"subtree": "ai/patrol.json"}` | runs another tree (its root, with its blackboard defaults) by name; see [`BehaviorTrees`] |
//!
//! Any node may have a `"name"`, shown in the debug view. A score is a
//! number or a list of numbers and considerations,
//! `{"key", "from", "to", "curve", "invert"}` (see [`Consideration`] and
//! [`Curve`]), combined with [`combine`].
//!
//! Every think runs from the root, so a higher branch takes over as soon
//! as its check passes (a reactive tree). A `do` or `wait` that was running
//! carries on where it was when it is reached again at the next think;
//! one that wasn't reached is dropped, and starts over when reached later.
//! A running `sequence` resumes at its running step (the steps before it
//! don't run again), but asks its checks again first: a
//! `[check alert, do chase]` stops chasing once `alert` is false. A running
//! `parallel` likewise keeps its finished children's results but asks
//! its checks again: `{"parallel": [{"do": "aim"}, {"check": "alert"}]}`
//! aims while alert.
//!
//! # Several actions at once
//!
//! A `parallel` whose children hold `do` nodes runs their actions side by
//! side: `{"parallel": [{"do": "move", "to": [4, 2]}, {"do": "aim"}]}`
//! moves and aims. The design:
//!
//! - **An action is named by its name.** The game asks
//!   [`Brain::doing`]`(AIM)` and reports with
//!   [`Brain::succeed_action`]`(AIM)` / [`Brain::fail_action`], so a system
//!   that carries out one action needn't know what else runs. For that to
//!   be unambiguous, two children of a `parallel` that could run an action
//!   of the same name at once are refused when the tree compiles (rename
//!   one: `aim_left`, `aim_right`). Not refused: the same action in two
//!   branches that never run together (a selector's).
//! - **The single-action calls keep their meaning.** [`Brain::action`],
//!   [`started`](Brain::started), [`status`](Brain::status),
//!   [`param`](Brain::param), [`succeed`](Brain::succeed) and
//!   [`fail`](Brain::fail) are about the *first* action in tree order,
//!   which is the only one in a tree without such a `parallel`. So
//!   existing trees, systems and saves behave as before.
//!   [`Brain::actions`] lists them all, and [`started_action`](Brain::started_action)
//!   and [`action_param`](Brain::action_param) ask about one.
//! - **Each action ends on its own.** A reported action ends its `do`
//!   node; the others carry on. When the `parallel` itself ends (its
//!   policy decided, or a higher branch took over), every action below it
//!   is dropped, as one action was before.
//! - **No new cost for one action.** A brain keeps its actions in a small
//!   list held inline for up to two, reused at every think: no heap
//!   allocation per think, and none at all with two actions or fewer.
//!   Saves list the extra actions next to the first (`"also"` in the
//!   memory), so a save with one action reads and writes as before.
//!
//! Rejected: action *channels* (legs, hands, voice) declared by the tree,
//! where a new action on a channel replaces the old one. It needs a
//! schema every game would have to share, and the policy of a `parallel`
//! already says what runs together.
//!
//! # Use
//!
//! ```
//! use ponko::ai::{self, Blackboard, Brain, BlackboardKey};
//! use ponko::assets::MemorySource;
//! use ponko::prelude::*;
//!
//! const ALERT: BlackboardKey = BlackboardKey::new("alert");
//! const CHASE: BlackboardKey = BlackboardKey::new("chase");
//! const PATROL: BlackboardKey = BlackboardKey::new("patrol");
//!
//! let mut world = Game::new("guards", 640, 480)
//!     .sim_system(|ctx: &mut Ctx| {
//!         // Senses: a sim system that writes the blackboards.
//!         let alert = ctx.time.sim_tick() >= 10;
//!         ctx.world.query::<&mut Blackboard>().for_each(|bb| bb.set(ALERT, alert));
//!     })
//!     .sim_system(ai::think)
//!     .sim_system(|ctx: &mut Ctx| {
//!         // Actions: a sim system that does what each brain chose.
//!         ctx.world.query::<&mut Brain>().for_each(|brain| {
//!             if brain.doing(CHASE) { /* run at the player */ }
//!             if brain.doing(PATROL) { /* walk the route */ }
//!         });
//!     })
//!     .run_headless_with(20, |ctx| {
//!         ctx.assets.add_source(MemorySource::new("built-in").with(
//!             "ai/guard.json",
//!             r#"{"root": {"selector": [
//!                 {"sequence": [{"check": "alert"}, {"do": "chase"}]},
//!                 {"do": "patrol"}
//!             ]}}"#,
//!         ));
//!         ctx.assets.load_behavior_tree(&mut ctx.world, "ai/guard.json");
//!         ctx.world.spawn((Brain::new("ai/guard.json"), Blackboard::new()));
//!     });
//! let brain = world.query::<&Brain>().single().unwrap();
//! assert!(brain.doing(CHASE));
//! ```
#[cfg(feature = "inspector")]
pub(crate) mod debug_view;

pub use ponko_nav::ai::{
    BehaviorTree, BehaviorTrees, Blackboard, BlackboardKey, Brain, Consideration, Curve, Signal, Status, TraceLine,
    Value, add_tree, best, combine, lod_period, normalize,
};

use crate::ctx::Ctx;
use crate::error::OrPanic as _;
use ponko_ecs::World;
use ponko_nav::ai::{Now, add_file};

impl crate::assets::Assets {
    /// Loads a [behaviour tree](BehaviorTree) from a JSON file in
    /// `assets/` and adds it to the world's [`BehaviorTrees`] under its
    /// path, the name a [`Brain`] runs it by. With [hot
    /// reload](crate::game::Game::hot_reload) on, saving the file replaces
    /// the tree while the game runs (brains running it start it over); a
    /// file that doesn't compile keeps the old tree and prints why.
    ///
    /// ```
    /// use ponko::ai::{BehaviorTrees, Brain, Blackboard};
    /// use ponko::assets::MemorySource;
    /// use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.assets.add_source(MemorySource::new("built-in").with("ai/idle.json", r#"{"root": {"do": "idle"}}"#));
    ///     ctx.assets.load_behavior_tree(&mut ctx.world, "ai/idle.json");
    ///     ctx.world.spawn((Brain::new("ai/idle.json"), Blackboard::new()));
    ///     assert_eq!(ctx.world.resource::<BehaviorTrees>().names(), ["ai/idle.json"]);
    /// });
    /// ```
    ///
    /// # Panics
    /// If the file is missing or isn't a valid tree, with the engine's
    /// message naming the node and the problem.
    /// [`try_load_behavior_tree`](Self::try_load_behavior_tree) returns the
    /// error instead.
    #[track_caller]
    pub fn load_behavior_tree(&mut self, world: &mut World, path: &str) {
        self.try_load_behavior_tree(world, path).or_panic();
    }

    /// [`load_behavior_tree`](Self::load_behavior_tree), returning the
    /// error instead of panicking; hot reload is the same.
    ///
    /// # Errors
    /// [`NotFound`](crate::error::ErrorKind::NotFound) or
    /// [`Io`](crate::error::ErrorKind::Io) if the file can't be read, and
    /// [`BehaviorTree::from_json`]'s errors, with `path`. A failed load adds
    /// nothing and doesn't watch the file.
    pub fn try_load_behavior_tree(&mut self, world: &mut World, path: &str) -> Result<(), crate::error::Error> {
        let name = BlackboardKey::named(path).name();
        let sources = self.asset_sources.clone();
        self.load_data(
            world,
            path,
            crate::assets::text_loader(move |world: &mut World, text: &str| {
                let read = |sub: &str| sources.find(sub).and_then(|f| f.into_text(sub));
                add_file(world, name, text, &read)
            }),
        )?;
        // Watch the subtrees' files too, so editing one reloads it (and
        // every tree that runs it).
        for sub in world.resource_mut::<BehaviorTrees>().watch(name) {
            if !world.resource::<BehaviorTrees>().is_watched(sub) {
                self.try_load_behavior_tree(world, sub)?;
            }
        }
        Ok(())
    }
}

/// A sim system that turns each `T` event into a [`Signal`] with `map`
/// (or none, for `None`): engine events (a hit, a trigger entered, a sound
/// heard) end `wait_for` nodes without a system of your own. Add it before
/// [`think`].
///
/// ```
/// use ponko::ai::{self, BlackboardKey, Signal};
/// use ponko::prelude::*;
///
/// struct Shot { by: Entity, at: Entity }
/// const SHOT_AT: BlackboardKey = BlackboardKey::new("shot_at");
/// Game::new("t", 1, 1)
///     .sim_system(ai::forward(|shot: &Shot| Some(Signal::to(shot.at, SHOT_AT).with(shot.by))))
///     .sim_system(ai::think)
///     .run_headless(1);
/// ```
pub fn forward<T: 'static>(map: impl Fn(&T) -> Option<Signal> + 'static) -> impl FnMut(&mut Ctx) + 'static {
    let mut out = Vec::new();
    move |ctx: &mut Ctx| {
        out.extend(ctx.events.read::<T>().iter().filter_map(&map));
        for signal in out.drain(..) {
            ctx.events.send(signal);
        }
    }
}

/// The sim system that runs every due [`Brain`] on its entity's
/// [`Blackboard`], on all cores: add it with `.sim_system(ai::think)`,
/// after the systems that write blackboards and before those that act.
///
/// A brain thinks when its [period](Brain::period) comes round, when its
/// action ended, when it was [woken](Brain::wake) or its tree changed. A
/// brain whose entity has no blackboard gets an empty one. A brain whose
/// tree isn't loaded does nothing. Without any [`BehaviorTrees`] it
/// returns at once.
///
/// Added with an interval (`ai::think.every(4)`), the seconds of a tree and
/// the periods of the brains stay what they are, rounded up to its runs.
pub fn think(ctx: &mut Ctx) {
    // Brains count in sim ticks, so a second is the same number of them
    // however many a run of this system covers.
    let now = Now {
        tick: ctx.time.sim_tick(),
        ticks: u64::from(ctx.time.sim_steps()),
        dt: ctx.time.fixed_dt(),
        seed: ctx.seed,
    };
    ponko_nav::ai::think(&mut ctx.world, now, ctx.events.read::<Signal>());
}
