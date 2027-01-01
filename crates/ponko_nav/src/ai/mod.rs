//! Behaviour trees and utility scores that choose actions for a game's
//! agents. `ponko::ai` has the guide to them, and the system that runs them.

mod blackboard;
mod tree;
mod utility;

use std::collections::HashMap;
use std::sync::Arc;

use ponko_ecs::{Component, Entity, With, Without, World};
use serde::{Deserialize, Serialize};

pub use blackboard::{Blackboard, BlackboardKey, Value};
pub use tree::BehaviorTree;
pub use utility::{Consideration, Curve, best, combine, normalize};

use ponko_base::error::{Error, OrPanic as _};
use ponko_reflect::WorldReflect;
use tree::{Act, Acts, NodeState, Tick};

/// What a node, or an action, did.
///
/// Exhaustive on purpose, so a `match` on it needs no `_` arm: it is a
/// closed set (a behavior-tree node runs, succeeds or fails).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Not finished: carry on at the next think.
    #[default]
    Running,
    /// Done, and it worked.
    Success,
    /// Done, and it didn't.
    Failure,
}

/// The trees the game has loaded, by name: a resource, added by
/// [`add_tree`] and
/// `Assets::load_behavior_tree`.
///
/// Trees here may run each other as subtrees (`{"subtree": "name"}`): each
/// is kept as given and linked, with the trees it names put in place of
/// those nodes. Adding or replacing a tree links again every tree that uses
/// it, so a changed subtree reaches every tree that runs it.
#[derive(Default)]
pub struct BehaviorTrees {
    /// Linked: what brains run.
    trees: HashMap<&'static str, Arc<BehaviorTree>>,
    /// As given, to link again.
    sources: HashMap<&'static str, Arc<BehaviorTree>>,
    /// Bumped on every change, so brains look their tree up again only then.
    generation: u64,
    /// Trees whose file `Assets` reloads.
    files: std::collections::HashSet<&'static str>,
}

impl BehaviorTrees {
    /// Adds a tree under `name`, or replaces the one there: brains running
    /// it, or a tree that uses it as a subtree, start the new one at their
    /// next think. A subtree that isn't here yet is a node that fails until
    /// it is added.
    ///
    /// # Panics
    /// If the tree is, through its subtrees, part of itself (a cycle), with
    /// the names on the cycle; [`try_insert`](Self::try_insert) returns the
    /// error instead.
    #[track_caller]
    pub fn insert(&mut self, name: &str, tree: BehaviorTree) {
        self.try_insert(name, tree).or_panic();
    }

    /// [`insert`](Self::insert), returning the error instead of panicking.
    /// On an error nothing changes.
    ///
    /// ```
    /// use ponko::ai::{BehaviorTree, BehaviorTrees};
    /// let mut trees = BehaviorTrees::default();
    /// let tree = |json: &str| BehaviorTree::from_json(json).unwrap();
    /// trees.try_insert("patrol", tree(r#"{"root": {"do": "walk"}}"#)).unwrap();
    /// trees.try_insert("guard", tree(r#"{"root": {"subtree": "patrol"}}"#)).unwrap();
    /// assert_eq!(trees.get("guard").unwrap().actions()[0].name(), "walk");
    ///
    /// // A tree that runs itself, through another:
    /// let error = trees
    ///     .try_insert("patrol", tree(r#"{"root": {"subtree": "guard"}}"#))
    ///     .unwrap_err();
    /// assert!(error.to_string().contains("patrol -> guard -> patrol"), "{error}");
    /// ```
    ///
    /// # Errors
    /// [`ErrorKind::Invalid`](ponko_base::error::ErrorKind::Invalid) for a
    /// cycle, naming every tree on it;
    /// [`Limit`](ponko_base::error::ErrorKind::Limit) if a linked tree would have
    /// more than 65,535 nodes.
    /// A tree already shared (`Arc<BehaviorTree>`) goes in as it is.
    pub fn try_insert(&mut self, name: &str, tree: impl Into<Arc<BehaviorTree>>) -> Result<(), Error> {
        let name = BlackboardKey::named(name).name();
        let tree = tree.into();
        let mut sources = self.sources.clone();
        sources.insert(name, tree);
        // This tree, and every tree that uses it (its linked form names
        // every subtree below it, loaded or not).
        let mut relink: Vec<&'static str> = self
            .trees
            .iter()
            .filter(|(_, t)| t.subtrees().contains(&name))
            .map(|(&n, _)| n)
            .collect();
        relink.sort_unstable();
        // The new tree first, so a cycle is named from it.
        relink.retain(|n| *n != name);
        relink.insert(0, name);
        let resolve = |n: &str| sources.get(n).cloned();
        let mut linked = Vec::with_capacity(relink.len());
        for n in relink {
            let source = &sources[n];
            let tree = if source.subtrees().is_empty() {
                source.clone()
            } else {
                Arc::new(BehaviorTree::link(n, source, &resolve)?)
            };
            linked.push((n, tree));
        }
        self.trees.extend(linked);
        self.sources = sources;
        self.generation += 1;
        Ok(())
    }

    /// The tree called `name`, with its subtrees linked in.
    pub fn get(&self, name: &str) -> Option<&Arc<BehaviorTree>> {
        self.trees.get(name)
    }

    /// Whether `name` holds a tree compiled from the same JSON as `tree`.
    fn holds(&self, name: &str, tree: &BehaviorTree) -> bool {
        self.sources.get(name).is_some_and(|t| t.same_source(tree))
    }

    /// Notes that the file of `name` is watched, and gives those of its
    /// subtrees that were read from a file and aren't watched yet.
    #[doc(hidden)]
    pub fn watch(&mut self, name: &'static str) -> Vec<&'static str> {
        self.files.insert(name);
        let subtrees = self.get(name).map(|t| t.subtrees().to_vec()).unwrap_or_default();
        subtrees
            .into_iter()
            .filter(|s| !self.files.contains(s) && self.sources.contains_key(s))
            .collect()
    }

    /// Whether the file of `name` is watched.
    #[doc(hidden)]
    pub fn is_watched(&self, name: &str) -> bool {
        self.files.contains(name)
    }

    /// The names of every tree, sorted.
    pub fn names(&self) -> Vec<&'static str> {
        let mut names: Vec<_> = self.trees.keys().copied().collect();
        names.sort_unstable();
        names
    }

    /// How many trees there are.
    pub fn len(&self) -> usize {
        self.trees.len()
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.trees.is_empty()
    }
}

/// Adds `tree` to the world's [`BehaviorTrees`] under `name` (adding the
/// resource the first time), and reflects [`Brain`] and [`Blackboard`] so
/// the inspector and saves see them. For trees made in code or embedded in
/// the program; files go through
/// `Assets::load_behavior_tree`.
///
/// ```
/// use ponko::ai::{self, BehaviorTree, BehaviorTrees};
/// use ponko::prelude::*;
/// let mut world = World::new();
/// let tree = BehaviorTree::from_json(r#"{"root": {"do": "idle"}}"#).unwrap();
/// ai::add_tree(&mut world, "idle", tree);
/// assert!(world.resource::<BehaviorTrees>().get("idle").is_some());
/// ```
pub fn add_tree(world: &mut World, name: &str, tree: BehaviorTree) {
    world.reflect::<Brain>();
    world.reflect::<Blackboard>();
    if world.get_resource::<BehaviorTrees>().is_none() {
        world.insert_resource(BehaviorTrees::default());
    }
    world.resource_mut::<BehaviorTrees>().insert(name, tree);
}

/// Adds the tree of the JSON file `name`, and those of its subtrees that
/// aren't loaded yet; `read` gives their files.
#[doc(hidden)]
pub fn add_file(
    world: &mut World,
    name: &'static str,
    text: &str,
    read: &dyn Fn(&str) -> Result<String, Error>,
) -> Result<(), Error> {
    let tree = BehaviorTree::from_json(text)?;
    let mut found = Vec::new();
    read_subtrees(world, read, &tree, &mut vec![name], &mut found)?;
    for (sub, tree) in found {
        try_add_tree(world, sub, tree)?;
    }
    try_add_tree(world, name, tree)
}

/// Reads the files of `tree`'s subtrees that aren't loaded yet, and theirs,
/// into `found`, deepest first. `stack`: the files being read, for cycles.
fn read_subtrees(
    world: &World,
    read: &dyn Fn(&str) -> Result<String, Error>,
    tree: &BehaviorTree,
    stack: &mut Vec<&'static str>,
    found: &mut Vec<(&'static str, BehaviorTree)>,
) -> Result<(), Error> {
    for &sub in tree.subtrees() {
        if let Some(at) = stack.iter().position(|n| *n == sub) {
            let mut chain = stack[at..].to_vec();
            chain.push(sub);
            return Err(Error::new(
                ponko_base::error::ErrorKind::Invalid,
                format!(
                    "behaviour tree {}: subtree cycle: {} (a tree can't contain itself)",
                    stack[0],
                    chain.join(" -> ")
                ),
            ));
        }
        let loaded = world
            .get_resource::<BehaviorTrees>()
            .is_some_and(|t| t.sources.contains_key(sub));
        if loaded || found.iter().any(|(n, _)| *n == sub) {
            continue;
        }
        let text = read(sub).map_err(|e| e.context(format!("subtree of {}", stack.last().copied().unwrap_or(sub))))?;
        let subtree = BehaviorTree::from_json(&text).map_err(|e| e.context(sub).with_path(sub))?;
        stack.push(sub);
        read_subtrees(world, read, &subtree, stack, found)?;
        stack.pop();
        found.push((sub, subtree));
    }
    Ok(())
}

/// [`add_tree`], returning the error; a tree compiled from the same JSON as
/// the one there changes nothing (brains running it carry on).
fn try_add_tree(world: &mut World, name: &'static str, tree: BehaviorTree) -> Result<(), Error> {
    if world
        .get_resource::<BehaviorTrees>()
        .is_some_and(|t| t.holds(name, &tree))
    {
        return Ok(());
    }
    world.reflect::<Brain>();
    world.reflect::<Blackboard>();
    if world.get_resource::<BehaviorTrees>().is_none() {
        world.insert_resource(BehaviorTrees::default());
    }
    world.resource_mut::<BehaviorTrees>().try_insert(name, tree)
}

/// An agent's mind: which [tree](BehaviorTree) it runs, how often it
/// thinks, and the action it is doing. Put it on an entity with a
/// [`Blackboard`]; `ai::think` runs it.
///
/// Its JSON (inspector, saves) is `{"tree": "ai/guard.json", "period": 1,
/// "action": "patrol", "status": "running", "memory": {..}}`; `action` is
/// for reading only. `memory` (once it has thought) holds the running
/// nodes, by index, and how far its waits and cooldowns are: a brain read
/// back with it carries on where it was, counting its ticks on from the
/// save, if its tree is the same ([`BehaviorTree::fingerprint`]); without
/// it, or with another tree, it starts its tree over.
#[derive(Component, Clone, Debug)]
pub struct Brain {
    tree_name: &'static str,
    /// The tree the node states are for.
    bound: Option<Arc<BehaviorTree>>,
    /// The [`BehaviorTrees`] generation `bound` was looked up in.
    generation: u64,
    period: u32,
    thinks: u32,
    states: Vec<NodeState>,
    /// The running `do` nodes, in tree order, with what the game said
    /// about each.
    actions: Acts,
    wake: bool,
    /// Added to the sim tick to give the brain's own tick, which waits,
    /// cooldowns, think periods and random numbers count in: 0, unless the
    /// brain was read back from a save.
    offset: u64,
    /// The brain's tick at the last think pass, for saves.
    clock: u64,
    /// Read back from a save: its tree's memory, used when it finds that
    /// tree. Until then its tick stays the one after the save.
    restore: Option<Box<Memory>>,
    /// Signals heard since the last think.
    signals: Vec<(BlackboardKey, Option<Value>)>,
    /// The seed for `random` and `chance` nodes when the game runs the
    /// brain itself ([`think`](Self::think)); `ai::think` uses the
    /// game's.
    seed: u64,
}

impl Brain {
    /// A brain that runs the tree called `tree` (for a file, its path under
    /// `assets/`), thinking every tick.
    pub fn new(tree: &str) -> Brain {
        Brain {
            tree_name: BlackboardKey::named(tree).name(),
            bound: None,
            generation: u64::MAX,
            period: 1,
            thinks: 0,
            states: Vec::new(),
            actions: Acts::new(),
            wake: false,
            offset: 0,
            clock: 0,
            restore: None,
            signals: Vec::new(),
            seed: ponko_base::random::DEFAULT_SEED,
        }
    }

    /// This brain, drawing the random numbers of `random` and `chance`
    /// nodes from `seed` when you run it yourself ([`think`](Self::think)):
    /// give each agent its own. The `ai::think` system ignores it and
    /// uses the game's seed and the entity.
    pub fn with_seed(mut self, seed: u64) -> Brain {
        self.set_seed(seed);
        self
    }

    /// Sets the seed of [`with_seed`](Self::with_seed).
    pub fn set_seed(&mut self, seed: u64) {
        self.seed = seed;
    }

    /// The seed of [`with_seed`](Self::with_seed).
    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// Hears `signal`: a `wait_for` node waiting for it succeeds at the
    /// next think, which comes at the next tick whatever the period. A
    /// signal its tree doesn't wait for wakes it all the same. Signals
    /// heard are forgotten after that think; the same signal twice before
    /// it counts once. `ai::think` delivers the [`Signal`] events
    /// sent to a brain this way.
    ///
    /// ```
    /// use ponko::ai::{BehaviorTree, Blackboard, Brain, BlackboardKey};
    /// use std::sync::Arc;
    /// let tree = Arc::new(BehaviorTree::from_json(r#"{"root": {"sequence": [
    ///     {"wait_for": "door_opened"}, {"do": "enter"}
    /// ]}}"#).unwrap());
    /// let (mut brain, mut bb) = (Brain::new("guest"), Blackboard::new());
    /// brain.think(&tree, &mut bb, 0, 0.1);
    /// assert_eq!(brain.action(), None); // waiting
    /// brain.signal(BlackboardKey::new("door_opened"));
    /// brain.think(&tree, &mut bb, 1, 0.1);
    /// assert!(brain.doing(BlackboardKey::new("enter")));
    /// ```
    pub fn signal(&mut self, signal: BlackboardKey) {
        hear(&mut self.signals, signal, None);
        self.wake = true;
    }

    /// [`signal`](Self::signal) with a value, which a `wait_for` node with
    /// `"store": "key"` writes to the blackboard (who shouted, where).
    pub fn signal_with(&mut self, signal: BlackboardKey, value: impl Into<Value>) {
        hear(&mut self.signals, signal, Some(value.into()));
        self.wake = true;
    }

    /// This brain, thinking every `period` ticks (see [`set_period`](Self::set_period)).
    pub fn with_period(mut self, period: u32) -> Brain {
        self.set_period(period);
        self
    }

    /// Thinks every `period` ticks (1 is every tick; 0 counts as 1). Brains
    /// with the same period think on different ticks, spread by entity. A
    /// brain still thinks at once when its action ends or it is
    /// [woken](Self::wake); its action carries on between thinks.
    pub fn set_period(&mut self, period: u32) {
        self.period = period.max(1);
    }

    /// How many ticks apart it thinks.
    pub fn period(&self) -> u32 {
        self.period
    }

    /// The name of the tree it runs.
    pub fn tree(&self) -> &'static str {
        self.tree_name
    }

    /// Whether it has found its tree (it does at its first think after the
    /// tree is loaded).
    pub fn has_tree(&self) -> bool {
        self.bound.is_some()
    }

    /// The action it is doing, if any; with [several at
    /// once](Self::actions), the first in tree order.
    pub fn action(&self) -> Option<BlackboardKey> {
        self.key_of(self.actions.first()?)
    }

    /// Every action it is doing, in tree order: one, or several when a
    /// `parallel` node runs `do` nodes side by side (move and aim). Their
    /// names differ (a tree where two could share one is refused).
    ///
    /// ```
    /// use ponko::ai::{BehaviorTree, Blackboard, Brain, BlackboardKey};
    /// use std::sync::Arc;
    /// const MOVE: BlackboardKey = BlackboardKey::new("move");
    /// const AIM: BlackboardKey = BlackboardKey::new("aim");
    /// let tree = Arc::new(BehaviorTree::from_json(r#"{"root": {"parallel": [
    ///     {"do": "move", "to": [4, 2]}, {"do": "aim"}
    /// ]}}"#).unwrap());
    /// let (mut brain, mut bb) = (Brain::new("soldier"), Blackboard::new());
    /// brain.think(&tree, &mut bb, 0, 0.1);
    /// assert_eq!(brain.actions().collect::<Vec<_>>(), [MOVE, AIM]);
    /// assert!(brain.doing(MOVE) && brain.doing(AIM));
    /// // Each is reported on its own; the other carries on.
    /// brain.fail_action(AIM);
    /// brain.think(&tree, &mut bb, 1, 0.1);
    /// assert_eq!(brain.actions().collect::<Vec<_>>(), []); // all must succeed
    /// ```
    pub fn actions(&self) -> impl Iterator<Item = BlackboardKey> + '_ {
        self.actions.iter().filter_map(|a| self.key_of(a))
    }

    fn key_of(&self, act: &Act) -> Option<BlackboardKey> {
        self.bound.as_ref()?.action_of(act.node as usize)
    }

    /// The running action called `action`.
    fn act(&self, action: BlackboardKey) -> Option<&Act> {
        let tree = self.bound.as_ref()?;
        self.actions
            .iter()
            .find(|a| tree.action_of(a.node as usize) == Some(action))
    }

    /// Whether it is doing `action`.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::ai::{Brain, BlackboardKey};
    /// const FLEE: BlackboardKey = BlackboardKey::new("flee");
    /// # fn act(ctx: &mut Ctx) {
    /// ctx.world.query::<&mut Brain>().for_each(|brain| {
    ///     if brain.doing(FLEE) {
    ///         // run away; when safe:
    ///         brain.succeed();
    ///     }
    /// });
    /// # }
    /// ```
    pub fn doing(&self, action: BlackboardKey) -> bool {
        self.act(action).is_some()
    }

    /// Whether its action started at this tick's think: the moment to
    /// pick a destination or play a sound once. With several actions, the
    /// first; [`started_action`](Self::started_action) asks about one.
    pub fn started(&self) -> bool {
        self.actions.first().is_some_and(|a| a.started)
    }

    /// Whether it is doing `action` and that started at this tick's think.
    pub fn started_action(&self, action: BlackboardKey) -> bool {
        self.act(action).is_some_and(|a| a.started)
    }

    /// What the game reported for the current action (the first, with
    /// several): [`Running`](Status::Running) until
    /// [`succeed`](Self::succeed) or [`fail`](Self::fail), and while it
    /// does none.
    pub fn status(&self) -> Status {
        self.actions.first().map_or(Status::Running, |a| a.report)
    }

    /// The parameter `key` of the current action (its `do` node's other
    /// fields: `{"do": "chase", "speed": 4.5}`); with several actions, of
    /// the first ([`action_param`](Self::action_param) names one).
    pub fn param(&self, key: BlackboardKey) -> Option<Value> {
        let tree = self.bound.as_ref()?;
        let node = self.actions.first()?.node as usize;
        tree.params(node).iter().find(|(k, _)| *k == key).map(|&(_, v)| v)
    }

    /// The parameter `key` of the running action `action`.
    pub fn action_param(&self, action: BlackboardKey, key: BlackboardKey) -> Option<Value> {
        let tree = self.bound.as_ref()?;
        let node = self.act(action)?.node as usize;
        tree.params(node).iter().find(|(k, _)| *k == key).map(|&(_, v)| v)
    }

    /// The parameter `key` of the current action, if it is a number.
    pub fn param_num(&self, key: BlackboardKey) -> Option<f32> {
        self.param(key).and_then(Value::as_num)
    }

    /// Reports the current action done and worked: the tree goes on at the
    /// next tick's think, whatever the period. With several actions, the
    /// first; [`succeed_action`](Self::succeed_action) names one.
    pub fn succeed(&mut self) {
        self.report(0, Status::Success);
    }

    /// Reports the current action done and failed (the target is gone, no
    /// path): the tree goes on at the next tick's think. With several
    /// actions, the first; [`fail_action`](Self::fail_action) names one.
    pub fn fail(&mut self) {
        self.report(0, Status::Failure);
    }

    /// Reports the running action `action` done and worked (nothing if it
    /// isn't doing it); its other actions carry on.
    pub fn succeed_action(&mut self, action: BlackboardKey) {
        if let Some(n) = self.position(action) {
            self.report(n, Status::Success);
        }
    }

    /// Reports the running action `action` done and failed (nothing if it
    /// isn't doing it); its other actions carry on.
    pub fn fail_action(&mut self, action: BlackboardKey) {
        if let Some(n) = self.position(action) {
            self.report(n, Status::Failure);
        }
    }

    fn position(&self, action: BlackboardKey) -> Option<usize> {
        let tree = self.bound.as_ref()?;
        self.actions
            .iter()
            .position(|a| tree.action_of(a.node as usize) == Some(action))
    }

    /// Sets the report of the `n`th running action, and wakes the brain.
    fn report(&mut self, n: usize, status: Status) {
        if let Some(act) = self.actions.get_mut(n) {
            act.report = status;
            self.wake = true;
        }
    }

    /// Thinks at the next tick, whatever the period (something it should
    /// react to happened: a noise, a hit).
    pub fn wake(&mut self) {
        self.wake = true;
    }

    /// How many times it has thought.
    pub fn thinks(&self) -> u32 {
        self.thinks
    }

    /// Whether `ai::think` would run it at sim tick `tick` for an entity of
    /// index `index`: when woken, before it has a tree, or when
    /// `(tick + index)` is a multiple of its period. For code that runs
    /// brains itself ([`Brain::think`]) and wants the same spread.
    pub fn due(&self, index: u32, tick: u64) -> bool {
        self.due_within(index, tick, 1)
    }

    /// Whether it became due in the last `ticks` ticks up to `tick`: what a
    /// run that comes only every so many ticks has to catch up on.
    fn due_within(&self, index: u32, tick: u64, ticks: u64) -> bool {
        self.wake
            || self.bound.is_none()
            || u64::from(self.period) <= ticks
            || self.clock_at(tick).wrapping_add(u64::from(index)) % u64::from(self.period) < ticks
    }

    /// The brain's own tick at sim tick `tick`: the same, unless it was
    /// read back from a save, where it goes on from the tick it was saved
    /// at.
    fn clock_at(&self, tick: u64) -> u64 {
        match &self.restore {
            Some(memory) => memory.clock.wrapping_add(1),
            None => tick.wrapping_add(self.offset),
        }
    }

    /// Starts a think pass at sim tick `tick`: a brain read back from a
    /// save goes on at the tick after the one it was saved at.
    fn pass(&mut self, tick: u64) -> u64 {
        self.offset = self.clock_at(tick).wrapping_sub(tick);
        self.clock = tick.wrapping_add(self.offset);
        self.clock
    }

    /// Thinks once with `tree`: runs it from the root over `bb`, at sim tick
    /// `tick` of `dt` seconds. `ai::think` does this for every due brain; call
    /// it yourself to run brains outside the world (a tool, a test, a
    /// native game's own storage). A tree other than the last one starts
    /// over, and sets its blackboard defaults.
    ///
    /// ```
    /// use ponko::ai::{BehaviorTree, Blackboard, Brain, BlackboardKey};
    /// use std::sync::Arc;
    /// let tree = Arc::new(BehaviorTree::from_json(r#"{"root": {"sequence": [
    ///     {"do": "aim"}, {"do": "fire"}
    /// ]}}"#).unwrap());
    /// let (mut brain, mut bb) = (Brain::new("gun"), Blackboard::new());
    /// brain.think(&tree, &mut bb, 0, 1.0 / 60.0);
    /// assert!(brain.doing(BlackboardKey::new("aim")) && brain.started());
    /// brain.succeed();
    /// brain.think(&tree, &mut bb, 1, 1.0 / 60.0);
    /// assert!(brain.doing(BlackboardKey::new("fire")));
    /// ```
    pub fn think(&mut self, tree: &Arc<BehaviorTree>, bb: &mut Blackboard, tick: u64, dt: f32) {
        let now = self.pass(tick);
        if self.bound.as_ref().is_none_or(|b| b.id() != tree.id()) {
            self.bind(tree.clone(), bb);
        }
        self.run(tree, bb, now, dt, self.seed, 0);
    }

    /// One think with the tree it is bound to, at the brain's tick `now`.
    /// `seed` and `who` pick the random stream (with `now`).
    fn run(&mut self, tree: &BehaviorTree, bb: &mut Blackboard, now: u64, dt: f32, seed: u64, who: u64) {
        self.thinks = self.thinks.wrapping_add(1);
        self.wake = false;
        // The actions running now stay in front while the tree runs, and
        // the ones running after it go behind them: no allocation.
        let prev = self.actions.len();
        let mut t = Tick {
            states: &mut self.states,
            bb,
            thinks: self.thinks,
            now,
            dt,
            actions: &mut self.actions,
            prev,
            signals: &self.signals,
            seed,
            who,
            rng: None,
        };
        tree.tick(0, &mut t);
        self.actions.drain(..prev);
        self.signals.clear();
    }

    fn bind(&mut self, tree: Arc<BehaviorTree>, bb: &mut Blackboard) {
        for (key, value) in tree.defaults() {
            bb.set_default(key, value);
        }
        self.states.clear();
        self.states.resize(tree.len(), NodeState::NEW);
        self.actions.clear();
        // A new tree: think at once, not at the next period.
        self.wake = true;
        if let Some(memory) = self.restore.take()
            && memory.fits(&tree)
        {
            // The tree it was saved with: carry on where it was.
            for &(node, seen, status, at) in &memory.nodes {
                self.states[node as usize] = NodeState {
                    at,
                    seen,
                    status,
                    ..NodeState::NEW
                };
            }
            self.thinks = memory.thinks;
            if let Some(node) = memory.running {
                self.actions.push(Act {
                    node,
                    report: memory.status,
                    started: false,
                });
            }
            self.actions.extend(memory.also.iter().map(|&(node, report)| Act {
                node,
                report,
                started: false,
            }));
            self.wake = memory.wake;
            for (name, value) in &memory.heard {
                let signal = BlackboardKey::named(name);
                if !self.signals.iter().any(|(k, _)| *k == signal) {
                    self.signals.push((signal, *value));
                }
            }
        }
        self.bound = Some(tree);
    }

    /// What it would need to carry on after a save: `None` before it has
    /// found its tree (unless it still holds a save's).
    fn memory(&self) -> Option<Memory> {
        let Some(tree) = &self.bound else {
            return self.restore.as_deref().cloned();
        };
        let nodes = self
            .states
            .iter()
            .enumerate()
            .filter(|(_, s)| s.seen != NodeState::NEW.seen || s.at != 0)
            .map(|(i, s)| (i as u16, s.seen, s.status, s.at))
            .collect();
        Some(Memory {
            tree: format!("{:016x}", tree.fingerprint()),
            clock: self.clock,
            thinks: self.thinks,
            running: self.actions.first().map(|a| a.node),
            status: self.status(),
            also: self.actions.iter().skip(1).map(|a| (a.node, a.report)).collect(),
            wake: self.wake,
            heard: self.signals.iter().map(|(k, v)| (k.name().into(), *v)).collect(),
            nodes,
        })
    }

    fn unbind(&mut self) {
        self.bound = None;
        self.states.clear();
        self.actions.clear();
    }

    /// The tree as the debug view shows it: every node in order, with its
    /// depth, its label, what it did at the last think (`None` if the
    /// think didn't reach it) and, for a child of a `utility` node, its
    /// score then. Empty before the brain has found its tree.
    ///
    /// ```
    /// use ponko::ai::{BehaviorTree, Blackboard, Brain, Status};
    /// use std::sync::Arc;
    /// let tree = Arc::new(BehaviorTree::from_json(r#"{"root": {"selector": [
    ///     {"check": "alert"}, {"do": "patrol"}
    /// ]}}"#).unwrap());
    /// let mut brain = Brain::new("guard");
    /// brain.think(&tree, &mut Blackboard::new(), 0, 0.1);
    /// let lines: Vec<_> = brain.trace().iter().map(|l| (l.depth, l.label, l.status)).collect();
    /// assert_eq!(lines, [
    ///     (0, "selector", Some(Status::Running)),
    ///     (1, "check alert", Some(Status::Failure)),
    ///     (1, "do patrol", Some(Status::Running)),
    /// ]);
    /// ```
    pub fn trace(&self) -> Vec<TraceLine<'_>> {
        let Some(tree) = &self.bound else {
            return Vec::new();
        };
        tree.nodes
            .iter()
            .zip(&self.states)
            .map(|(node, state)| TraceLine {
                depth: node.depth as usize,
                label: &node.label,
                status: (state.seen == self.thinks).then_some(state.status),
                score: (state.scored == self.thinks).then_some(state.score),
            })
            .collect()
    }
}

/// One node of [`Brain::trace`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TraceLine<'a> {
    /// How deep it is (the root is 0).
    pub depth: usize,
    /// What it is: `"do chase (speed: 4.5)"`, `"check health below 0.3"`.
    pub label: &'a str,
    /// What it did at the last think, if the think reached it.
    pub status: Option<Status>,
    /// Its score at the last think, for a child of a `utility` node.
    pub score: Option<f32>,
}

impl Serialize for Brain {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        BrainJson {
            tree: self.tree_name.to_owned(),
            period: self.period,
            seed: self.seed,
            action: self.action().map(|k| k.name().to_owned()),
            actions: if self.actions.len() > 1 {
                self.actions().map(|k| k.name().to_owned()).collect()
            } else {
                Vec::new()
            },
            status: self.status(),
            memory: self.memory(),
        }
        .serialize(s)
    }
}

impl<'de> Deserialize<'de> for Brain {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Brain, D::Error> {
        let json = BrainJson::deserialize(d)?;
        let mut brain = Brain::new(&json.tree).with_period(json.period).with_seed(json.seed);
        brain.restore = json.memory.map(Box::new);
        Ok(brain)
    }
}

#[derive(ponko_macros::Describe, Serialize, Deserialize)]
struct BrainJson {
    /// The behavior tree it runs, by the name the game gave it.
    tree: String,
    /// Think every this many ticks.
    #[field(range = 1.0..=60.0, unit = "ticks")]
    #[serde(default = "one")]
    period: u32,
    #[field(read_only)]
    #[serde(default = "default_seed", skip_serializing_if = "is_default_seed")]
    seed: u64,
    /// What it is doing.
    #[field(read_only)]
    #[serde(default)]
    action: Option<String>,
    /// Every action, when it does several at once.
    #[field(read_only)]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    actions: Vec<String>,
    /// How it goes with that.
    #[field(read_only)]
    #[serde(default)]
    status: Status,
    /// Where it is in its tree, to go on from there.
    #[field(read_only)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    memory: Option<Memory>,
}

/// A brain's memory in a save: enough to carry on at the same running
/// node, at the same point of its waits and cooldowns.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Memory {
    /// The tree's [fingerprint](BehaviorTree::fingerprint), in hex: the
    /// memory is used only with the same tree.
    tree: String,
    /// The brain's tick at the save.
    clock: u64,
    thinks: u32,
    /// The running `do` node (the first, with several).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    running: Option<u16>,
    /// What the game reported for it.
    #[serde(default)]
    status: Status,
    /// The other running `do` nodes, with their reports, when it does
    /// several actions at once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    also: Vec<(u16, Status)>,
    #[serde(default)]
    wake: bool,
    /// Signals it hasn't thought about yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    heard: Vec<(String, Option<Value>)>,
    /// `[node, think last ticked in, status, tick or bits]` for every node
    /// with something to remember.
    nodes: Vec<(u16, u32, Status, u64)>,
}

impl Memory {
    fn fits(&self, tree: &BehaviorTree) -> bool {
        self.tree == format!("{:016x}", tree.fingerprint())
            && self
                .running
                .iter()
                .chain(self.also.iter().map(|(n, _)| n))
                .all(|&n| (n as usize) < tree.len() && tree.action_of(n as usize).is_some())
            && self.nodes.iter().all(|&(n, ..)| (n as usize) < tree.len())
    }
}

/// Adds `signal` to what a brain heard, once (the latest value wins).
fn hear(heard: &mut Vec<(BlackboardKey, Option<Value>)>, signal: BlackboardKey, value: Option<Value>) {
    match heard.iter_mut().find(|(k, _)| *k == signal) {
        Some(entry) => entry.1 = value.or(entry.1),
        None => heard.push((signal, value)),
    }
}

/// An event that wakes brains and ends their `wait_for` nodes: send it with
/// `ctx.events.send(Signal::to(guard, NOISE))` (or
/// [`broadcast`](Self::broadcast) for every brain) from a system before
/// `ai::think`, or turn the engine's own events into signals with
/// `ai::forward`. Brains whose tree doesn't wait for it don't hear it.
///
/// ```
/// use ponko::ai::{self, Blackboard, Brain, BlackboardKey, Signal};
/// use ponko::assets::MemorySource;
/// use ponko::prelude::*;
///
/// const ALARM: BlackboardKey = BlackboardKey::new("alarm");
/// let mut world = Game::new("t", 1, 1)
///     .sim_system(|ctx: &mut Ctx| {
///         if ctx.time.sim_tick() == 5 {
///             ctx.events.send(Signal::broadcast(ALARM));
///         }
///     })
///     .sim_system(ai::think)
///     .run_headless_with(6, |ctx| {
///         ctx.assets.add_source(MemorySource::new("m").with("ai/guard.json",
///             r#"{"root": {"selector": [
///                 {"sequence": [{"wait_for": "alarm"}, {"set": "alerted", "to": true}]},
///                 {"do": "sleep"}
///             ]}}"#));
///         ctx.assets.load_behavior_tree(&mut ctx.world, "ai/guard.json");
///         // Thinks every 100 ticks, but the alarm wakes it at once.
///         ctx.world.spawn((Brain::new("ai/guard.json").with_period(100), Blackboard::new()));
///     });
/// let bb = world.query::<&Blackboard>().single().unwrap();
/// assert!(bb.flag(BlackboardKey::new("alerted")));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Signal {
    /// The brain's entity; `None` for every brain.
    pub target: Option<Entity>,
    /// What happened.
    pub name: BlackboardKey,
    /// A value a `wait_for` node with `"store"` writes to the blackboard.
    pub value: Option<Value>,
}

impl Signal {
    /// `name`, for the brain of entity `target`.
    pub fn to(target: Entity, name: BlackboardKey) -> Signal {
        Signal {
            target: Some(target),
            name,
            value: None,
        }
    }

    /// `name`, for every brain that waits for it.
    pub fn broadcast(name: BlackboardKey) -> Signal {
        Signal {
            target: None,
            name,
            value: None,
        }
    }

    /// This signal, carrying `value` (who made the noise, where).
    pub fn with(mut self, value: impl Into<Value>) -> Signal {
        self.value = Some(value.into());
        self
    }
}

fn one() -> u32 {
    1
}

fn default_seed() -> u64 {
    ponko_base::random::DEFAULT_SEED
}

// By reference: that is how serde asks.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_default_seed(seed: &u64) -> bool {
    *seed == ponko_base::random::DEFAULT_SEED
}

/// The tick brains think in.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct Now {
    /// How many ticks the game has run.
    pub tick: u64,
    /// How many of them one run of the system covers.
    pub ticks: u64,
    /// The seconds of a tick.
    pub dt: f32,
    /// The game's seed.
    pub seed: u64,
}

/// Runs every due [`Brain`] of `world`, which heard `signals`.
#[doc(hidden)]
pub fn think(world: &mut World, now: Now, signals: &[Signal]) {
    if world.get_resource::<BehaviorTrees>().is_none() {
        return;
    }
    let Now { tick, ticks, dt, seed } = now;
    let mut bare = Vec::new();
    world
        .query::<Entity>()
        .filter::<(With<Brain>, Without<Blackboard>)>()
        .for_each(|e| bare.push(e));
    for e in bare {
        world.insert(e, Blackboard::new());
    }
    world.resource_scope::<BehaviorTrees, _>(|world, trees| {
        world
            .query::<(Entity, &mut Brain, &mut Blackboard)>()
            .par_for_each(|(e, brain, bb)| {
                for act in &mut brain.actions {
                    act.started = false;
                }
                let now = brain.pass(tick);
                if brain.generation != trees.generation {
                    brain.generation = trees.generation;
                    match trees.get(brain.tree_name) {
                        Some(tree) => {
                            if brain.bound.as_ref().is_none_or(|b| !Arc::ptr_eq(b, tree)) {
                                brain.bind(tree.clone(), bb);
                            }
                        }
                        None => brain.unbind(),
                    }
                }
                if let Some(tree) = &brain.bound {
                    for s in signals {
                        if s.target.is_none_or(|t| t == e) && tree.signals().contains(&s.name) {
                            hear(&mut brain.signals, s.name, s.value);
                            brain.wake = true;
                        }
                    }
                }
                if !brain.due_within(e.index(), tick, ticks) {
                    return;
                }
                // Taken out and put back: no reference count traffic
                // between cores.
                if let Some(tree) = brain.bound.take() {
                    brain.run(&tree, bb, now, dt, seed, e.to_bits());
                    brain.bound = Some(tree);
                }
            });
    });
}

/// The think period for an agent `distance` away from what matters (the
/// camera, the player): the period of the first band whose distance it is
/// within, or `beyond` past them all. Bands go from near to far.
///
/// ```
/// use ponko::ai::lod_period;
/// let bands = [(20.0, 1), (60.0, 4)];
/// assert_eq!(lod_period(5.0, &bands, 16), 1);
/// assert_eq!(lod_period(30.0, &bands, 16), 4);
/// assert_eq!(lod_period(500.0, &bands, 16), 16);
/// ```
pub fn lod_period(distance: f32, bands: &[(f32, u32)], beyond: u32) -> u32 {
    bands
        .iter()
        .find(|(d, _)| distance <= *d)
        .map_or(beyond, |&(_, p)| p)
        .max(1)
}

#[cfg(test)]
mod size_tests {
    use super::*;

    /// The guide's game AI chapter ("Do you need it?") gives these sizes:
    /// a brain is 152 bytes plus 24 a node, a blackboard 24 bytes plus 40 an
    /// entry. Update the chapter with them.
    #[test]
    fn brains_and_blackboards_take_the_sizes_the_guide_gives() {
        assert_eq!(std::mem::size_of::<Brain>(), 152, "a brain");
        assert_eq!(std::mem::size_of::<NodeState>(), 24, "a brain's state per node");
        assert_eq!(std::mem::size_of::<Blackboard>(), 24, "a blackboard");
        assert_eq!(std::mem::size_of::<(BlackboardKey, Value)>(), 40, "a blackboard entry");
    }
}
