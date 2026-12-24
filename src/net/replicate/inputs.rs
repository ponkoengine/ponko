//! Inputs and client-predicted entities: a client numbers its input every
//! tick, runs it at once through the step of each predicted component of
//! the entities it owns ([`Prediction`]), and repeats the inputs the server
//! hasn't applied in every packet. The server queues them per client
//! ([`InputQueue`]), runs each once through the same steps, and tells the
//! client the last one it applied, so the client can reconcile.

use std::any::Any;
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};

use ponko_ecs::{Component, Entity, World};

use super::ClientStats;
use super::PositionFn;
use super::bits::{BitReader, BitWriter};
use super::fields::{FieldSpec, Replicate, quantize_in_place, read_words, schema_of, schema_of_value, write_words};
use super::smoothing::{self, Fade};
use super::walk::{Grounds, InputClock, LevelView, later};
use super::wire::INPUT_REDUNDANCY;
use crate::net::{
    PeerId,
    parts::{InputPush, InputQueue, Prediction, Reconciled},
};

/// How much faster than its rate a client's inputs may come: its clock and
/// the server's differ a little.
const DRIFT: f64 = 1.01;
/// Seconds of inputs a client may be ahead of its rate: what arrives at
/// once after a hitch.
const AHEAD: f64 = 1.0;
/// Seconds of inputs that may wait without allowance; older ones are
/// skipped, so that the client doesn't stay behind.
const WAITING: f64 = 0.1;

/// The inputs a client may still have applied: it earns them with time, at
/// its tick rate, so each runs the simulation once per tick of its game and
/// sending more doesn't move it faster.
struct Allowance {
    /// The client's tick rate, from its `READY`.
    hz: f64,
    inputs: f64,
    /// The server's time ([`ServerTime`]) when the client joined, and the
    /// time since then that was counted.
    joined: ServerTime,
    counted: f64,
}

/// How far the server is, both ways of telling: a slow server's ticks lag
/// behind the clock, a headless one's run ahead of it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ServerTime {
    /// Seconds on the endpoint's clock.
    pub(crate) clock: f64,
    /// Seconds of ticks run.
    pub(crate) ticks: f64,
}

impl Allowance {
    fn new(hz: f64, now: ServerTime) -> Self {
        Self {
            hz,
            inputs: hz * AHEAD,
            joined: now,
            counted: 0.0,
        }
    }

    fn earn(&mut self, now: ServerTime) {
        let passed = (now.clock - self.joined.clock).max(now.ticks - self.joined.ticks);
        let new = (passed - self.counted).max(0.0);
        self.counted += new;
        self.inputs = (self.inputs + new * self.hz * DRIFT).min(self.hz * AHEAD);
    }

    /// The most inputs for one tick at `server_hz`: twice what arrives, to
    /// catch up after a hitch without a jump.
    fn per_tick(&self, server_hz: f64) -> usize {
        ((2.0 * self.hz / server_hz).ceil() as usize).max(2)
    }
}

/// Inputs a client keeps for resending until the server applies them.
const UNACKED: usize = 256;

/// Seconds a client's count of the level's time may be off.
const OFF: f64 = 0.5;

/// The type-erased input stream of a replication (one input type per game).
pub(crate) trait InputStream: Send + Sync {
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn name(&self) -> &str;
    fn specs(&self) -> &[FieldSpec];
    /// Kinds (by index) that are predicted, as a mask.
    fn predicted(&self) -> u64;

    /// Server: `count` inputs from `peer`'s packet, numbered from `first`.
    fn receive(&mut self, peer: PeerId, first: u16, count: usize, r: &mut BitReader<'_>) -> Option<()>;
    /// Server: the last input applied for `peer`.
    fn ack(&self, peer: PeerId) -> Option<u16>;
    /// Server: `peer` joined; its game runs `hz` ticks a second.
    fn joined(&mut self, peer: PeerId, hz: f64, now: ServerTime);
    /// Server: applies waiting inputs to the entities their senders own,
    /// and the host's own input to the host's. `hz` is the server's rate.
    fn server_tick(&mut self, world: &mut World, owned: &[(PeerId, Entity)], now: ServerTime, hz: f64);
    /// Server: `peer` left.
    fn forget(&mut self, peer: PeerId);

    /// Client: numbers this tick's input, predicts our entities with it,
    /// and writes the inputs the server hasn't applied into `w`.
    fn client_tick(&mut self, world: &mut World, mine: &[Entity], w: &mut BitWriter);
    /// Client: the server applied inputs up to `ack`.
    fn client_acked(&mut self, ack: u16);
    #[cfg(any(feature = "physics", feature = "physics3d"))]
    /// Client: the number of the next input.
    fn next_seq(&self) -> u16;
    /// Client: whether input `seq` was made already.
    fn made(&self, seq: u16) -> bool;

    /// The level the steps ask, if some do.
    fn grounds(&mut self) -> Option<&mut Grounds>;
    /// Some step was declared to ask the level.
    fn ask_level(&mut self);
    /// Whether steps ask the level: then state packets tell when the inputs
    /// were applied.
    fn asks_level(&self) -> bool;
    /// This side runs `hz` ticks a second; on the server, `tick` of them
    /// since the level began.
    fn set_time(&mut self, tick: u32, hz: f64);
    /// Server: when `peer`'s last input was applied, in ticks of its game.
    fn applied_at(&self, peer: PeerId) -> u32;
    /// Client: the server applied input `ack` at `tick`; without one, `tick`
    /// is now.
    fn told_time(&mut self, ack: Option<u16>, tick: u32);
    /// Client: the time of the next input, in seconds since the level began.
    fn next_time(&self) -> f64;
    /// Client: the server's state of predicted kind `kind` of our entity `e`.
    #[allow(clippy::too_many_arguments)]
    fn client_state(
        &mut self,
        world: &mut World,
        e: Entity,
        kind: usize,
        words: &[u32],
        ack: Option<u16>,
        epoch: u16,
        stats: &mut ClientStats,
    );
    /// Client: `e` isn't ours any more (or is gone): stop predicting it.
    fn client_release(&mut self, world: &mut World, e: Entity);
    /// Forgets all runtime state (a new session).
    fn reset(&mut self);

    /// Corrections of predicted kind `kind` fade; false if it isn't one.
    fn smooth(&mut self, kind: usize, fade: Fade) -> bool;
    /// How far apart two places are is measured by `position`.
    fn measure_by(&mut self, position: PositionFn);
    /// Client: what was corrected since this was last emptied: the kind, the
    /// entity and how far.
    fn corrections(&mut self) -> &mut Vec<(usize, Entity, f32)>;
    /// Smoothed kinds have their simulated value again.
    fn undraw(&self, world: &mut World);
    /// Smoothed kinds get the value to draw.
    fn draw(&self, world: &mut World, alpha: f32, dt: f32);
}

fn unlocked(grounds: &mut Mutex<Grounds>) -> &mut Grounds {
    grounds.get_mut().unwrap_or_else(PoisonError::into_inner)
}

/// One predicted component kind, typed on the input.
pub(crate) trait PredictedKind<I>: Send + Sync {
    fn kind(&self) -> usize;
    fn server_step(&self, world: &mut World, e: Entity, input: &I, level: &LevelView<'_>, scratch: &mut Vec<u32>);
    fn client_predict(
        &self,
        world: &mut World,
        e: Entity,
        input: (&I, u16),
        level: &LevelView<'_>,
        scratch: &mut Vec<u32>,
    );
    #[allow(clippy::too_many_arguments)]
    fn client_state(
        &self,
        world: &mut World,
        e: Entity,
        words: &[u32],
        ack: Option<u16>,
        epoch: u16,
        unsent: Unapplied<'_, I>,
        grounds: &mut Grounds,
        scratch: &mut Vec<u32>,
        stats: &mut ClientStats,
    ) -> Option<f32>;
    fn release(&self, world: &mut World, e: Entity);
    /// Its corrections fade, and it is drawn between its ticks.
    fn smooth(&mut self, _fade: Fade) {}
    /// After a tick of `e`.
    fn ticked(&self, _world: &mut World, _e: Entity) {}
    fn undraw(&self, _world: &mut World) {}
    fn draw(&self, _world: &mut World, _alpha: f32, _dt: f32) {}
}

/// The inputs a client sent that the server hasn't applied yet (oldest
/// first, numbered without gaps), and the number of the next one.
#[derive(Clone, Copy)]
pub(crate) struct Unapplied<'a, I> {
    pub(crate) position: Option<&'a PositionFn>,
    pub(crate) inputs: &'a VecDeque<(u16, I)>,
    pub(crate) next_seq: u16,
    pub(crate) clock: InputClock,
}

impl<I> Unapplied<'_, I> {
    /// Where `e` is, as the game measures.
    pub(crate) fn place(&self, world: &World, e: Entity) -> Option<glam::Vec3> {
        self.position.and_then(|p| p(world, e))
    }

    /// The level at the moment of input `seq`.
    pub(crate) fn level<'g>(&self, grounds: &'g mut Grounds, seq: u16) -> LevelView<'g> {
        grounds.at(self.clock.tick(seq), self.clock.hz)
    }
}

/// The step a predicted kind runs for one input, on both sides.
pub(crate) type Step<S, I> = Arc<dyn Fn(&mut S, &I, &LevelView<'_>) + Send + Sync>;

/// Component on a client's own predicted entity: its prediction, and the
/// authority epoch it was started under.
#[derive(Component)]
#[component(no_reflect)]
pub(crate) struct PredictionState<S: Send + Sync + 'static, I: Send + Sync + 'static> {
    prediction: Prediction<S, I>,
    epoch: u16,
    /// The first input predicted on this entity.
    start: u16,
}

pub(crate) struct Predicted<S, I> {
    pub(crate) kind: usize,
    pub(crate) step: Step<S, I>,
    words: usize,
    fade: Option<Fade>,
}

impl<S: Replicate, I> Predicted<S, I> {
    pub(crate) fn new(kind: usize, step: Step<S, I>) -> Self {
        Self {
            kind,
            step,
            words: schema_of::<S>().len(),
            fade: None,
        }
    }
}

/// `step`, then the rounding the wire does: both sides keep the state
/// exactly as it travels, so a prediction can match the server bit for bit.
fn step_quantized<S: Replicate, I>(
    step: &Step<S, I>,
    s: &mut S,
    input: &I,
    level: &LevelView<'_>,
    scratch: &mut [u32],
) {
    step(s, input, level);
    quantize_in_place(s, scratch);
}

impl<S, I> PredictedKind<I> for Predicted<S, I>
where
    S: Replicate + Component + PartialEq,
    I: Replicate,
{
    fn kind(&self) -> usize {
        self.kind
    }

    fn server_step(&self, world: &mut World, e: Entity, input: &I, level: &LevelView<'_>, scratch: &mut Vec<u32>) {
        scratch.resize(self.words, 0);
        if let Some(s) = world.get_mut::<S>(e) {
            step_quantized(&self.step, s, input, level, scratch);
        }
    }

    fn client_predict(
        &self,
        world: &mut World,
        e: Entity,
        (input, seq): (&I, u16),
        level: &LevelView<'_>,
        scratch: &mut Vec<u32>,
    ) {
        scratch.resize(self.words, 0);
        let Some(ps) = world.get_mut::<PredictionState<S, I>>(e) else {
            return;
        };
        let step = &self.step;
        let got = ps
            .prediction
            .predict(input.clone(), |s, i| step_quantized(step, s, i, level, scratch));
        debug_assert_eq!(got, seq, "predictions follow the input stream's numbers");
        let state = ps.prediction.state().clone();
        if let Some(s) = world.get_mut::<S>(e) {
            *s = state;
        }
    }

    fn client_state(
        &self,
        world: &mut World,
        e: Entity,
        words: &[u32],
        ack: Option<u16>,
        epoch: u16,
        unsent: Unapplied<'_, I>,
        grounds: &mut Grounds,
        scratch: &mut Vec<u32>,
        stats: &mut ClientStats,
    ) -> Option<f32> {
        scratch.resize(self.words, 0);
        let mut server = world.get::<S>(e).cloned().unwrap_or_default();
        read_words(&mut server, words);
        let step = &self.step;
        let fresh = world.get::<PredictionState<S, I>>(e).is_none_or(|ps| ps.epoch != epoch);
        if fresh {
            // Ours from now on (or again, after a handoff): from the
            // server's state, replay what it hasn't applied yet, so the
            // prediction is exact from the start.
            let pending = unsent
                .inputs
                .iter()
                .filter(|(seq, _)| ack.is_none_or(|a| crate::net::parts::seq_newer(*seq, a)));
            let start = pending.clone().next().map_or(unsent.next_seq, |(seq, _)| *seq);
            let mut prediction = Prediction::<S, I>::new(server).starting_at(start);
            for (seq, input) in pending {
                let level = unsent.level(grounds, *seq);
                prediction.predict(input.clone(), |s, i| step_quantized(step, s, i, &level, scratch));
            }
            let state = prediction.state().clone();
            world.insert(
                e,
                PredictionState {
                    prediction,
                    epoch,
                    start,
                },
            );
            if let Some(s) = world.get_mut::<S>(e) {
                *s = state;
            } else {
                world.insert(e, state);
            }
            world.remove::<smoothing::Drawn<S>>(e);
            return None;
        }
        let ack = ack?;
        let ps = world.get_mut::<PredictionState<S, I>>(e)?;
        if crate::net::parts::seq_diff(ack, ps.start) < 0 {
            return None; // nothing applied since predicting started
        }
        // It replays the inputs after `ack`, in order.
        let mut seq = ack;
        let corrected = match ps.prediction.reconcile(ack, server, |s, i| {
            seq = seq.wrapping_add(1);
            step_quantized(step, s, i, &unsent.level(grounds, seq), scratch);
        }) {
            Reconciled::Confirmed => {
                stats.confirmed += 1;
                false
            }
            Reconciled::Corrected { replayed, .. } => {
                stats.corrections += 1;
                stats.replayed += replayed as u64;
                true
            }
            Reconciled::Ignored => false,
        };
        let state = ps.prediction.state().clone();
        let from = unsent.place(world, e);
        let was = std::mem::replace(world.get_mut::<S>(e)?, state.clone());
        if !corrected {
            return None;
        }
        let distance = match (from, unsent.place(world, e)) {
            (Some(from), Some(to)) => from.distance(to),
            _ => smoothing::farthest_float(&was, &state),
        };
        if let Some(fade) = self.fade {
            smoothing::corrected(world, e, &was, &state, distance, fade);
        }
        Some(distance)
    }

    fn release(&self, world: &mut World, e: Entity) {
        world.remove::<PredictionState<S, I>>(e);
        world.remove::<smoothing::Drawn<S>>(e);
    }

    fn smooth(&mut self, fade: Fade) {
        self.fade = Some(fade);
    }

    fn ticked(&self, world: &mut World, e: Entity) {
        if self.fade.is_some() {
            smoothing::ticked::<S>(world, e);
        }
    }

    fn undraw(&self, world: &mut World) {
        if self.fade.is_some() {
            smoothing::undraw::<S>(world);
        }
    }

    fn draw(&self, world: &mut World, alpha: f32, dt: f32) {
        if let Some(fade) = self.fade {
            smoothing::draw::<S>(world, alpha, dt, fade);
        }
    }
}

/// The input stream of input type `I`.
pub(crate) struct Inputs<I: Replicate> {
    name: String,
    specs: Vec<FieldSpec>,
    pub(crate) steps: Vec<Box<dyn PredictedKind<I>>>,
    // Client.
    pub(crate) pending: Option<I>,
    next_seq: u16,
    unacked: VecDeque<(u16, I)>,
    // Server.
    queues: BTreeMap<PeerId, InputQueue<I>>,
    allowances: BTreeMap<PeerId, Allowance>,
    pub(crate) current: BTreeMap<PeerId, I>,
    /// The host's own input for the next tick.
    pub(crate) local: Option<I>,
    /// "Nothing pressed": what a tick without an input sends, and what
    /// received inputs are read into (`I::default()` for Rust types; a
    /// zeroed value of the declared layout for inputs declared from C).
    pub(crate) proto: I,
    scratch: Vec<u32>,
    step_scratch: Vec<u32>,
    /// Behind a lock only to be `Sync`: it is never locked.
    grounds: Mutex<Grounds>,
    asks_level: bool,
    /// The server's ticks since the level began, and this side's rate.
    now: (u32, f64),
    /// Server: each client's last applied input, and as which tick of its game.
    applied: BTreeMap<PeerId, (u16, u32)>,
    /// Client: the time of its own inputs.
    clock: InputClock,
    position: Option<PositionFn>,
    corrected: Vec<(usize, Entity, f32)>,
}

impl<I: Replicate> Inputs<I> {
    /// Server: now, in ticks of a game with `hz`.
    fn now_at(&self, hz: f64) -> u32 {
        (f64::from(self.now.0) * hz / self.now.1).round() as u32
    }

    pub(crate) fn new() -> Self {
        Self::with_proto(
            crate::reflect::short_name(std::any::type_name::<I>()).to_string(),
            I::default(),
        )
    }

    /// An input stream named `name` whose empty input is `proto`.
    pub(crate) fn with_proto(name: String, proto: I) -> Self {
        Self {
            name,
            specs: schema_of_value(&proto),
            steps: Vec::new(),
            pending: None,
            next_seq: 0,
            unacked: VecDeque::new(),
            queues: BTreeMap::new(),
            allowances: BTreeMap::new(),
            current: BTreeMap::new(),
            local: None,
            proto,
            scratch: Vec::new(),
            step_scratch: Vec::new(),
            grounds: Mutex::default(),
            asks_level: false,
            now: (0, 60.0),
            applied: BTreeMap::new(),
            clock: InputClock::default(),
            position: None,
            corrected: Vec::new(),
        }
    }

    /// Applies `input`, given in the tick `tick` of a game with `hz`.
    fn apply(
        &mut self,
        world: &mut World,
        owned: &[(PeerId, Entity)],
        peer: PeerId,
        input: &I,
        (tick, hz): (u32, f64),
    ) {
        let level = unlocked(&mut self.grounds).at(tick, hz);
        for &(owner, e) in owned {
            if owner == peer {
                for step in &self.steps {
                    step.server_step(world, e, input, &level, &mut self.step_scratch);
                }
            }
        }
    }
}

impl<I: Replicate> InputStream for Inputs<I> {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn name(&self) -> &str {
        &self.name
    }
    fn specs(&self) -> &[FieldSpec] {
        &self.specs
    }
    fn predicted(&self) -> u64 {
        self.steps.iter().fold(0, |m, s| m | 1 << s.kind())
    }

    fn receive(&mut self, peer: PeerId, first: u16, count: usize, r: &mut BitReader<'_>) -> Option<()> {
        if count > INPUT_REDUNDANCY {
            return None;
        }
        self.scratch.resize(self.specs.len(), 0);
        let queue = self.queues.entry(peer).or_default();
        for i in 0..count {
            for (word, spec) in self.scratch.iter_mut().zip(&self.specs) {
                *word = r.read(u32::from(spec.bits))?;
            }
            let mut input = self.proto.clone();
            read_words(&mut input, &self.scratch);
            let _: InputPush = queue.push(first.wrapping_add(i as u16), input);
        }
        Some(())
    }

    fn ack(&self, peer: PeerId) -> Option<u16> {
        self.queues.get(&peer)?.ack()
    }

    fn grounds(&mut self) -> Option<&mut Grounds> {
        self.asks_level.then(|| unlocked(&mut self.grounds))
    }

    fn ask_level(&mut self) {
        self.asks_level = true;
    }

    fn asks_level(&self) -> bool {
        self.asks_level
    }

    fn set_time(&mut self, tick: u32, hz: f64) {
        self.now = (tick, hz);
        self.clock.hz = hz;
    }

    fn applied_at(&self, peer: PeerId) -> u32 {
        let hz = self.allowances.get(&peer).map_or(self.now.1, |a| a.hz);
        match (self.applied.get(&peer), self.ack(peer)) {
            (Some(&(seq, tick)), Some(ack)) => later(tick, seq, ack),
            _ => self.now_at(hz),
        }
    }

    fn told_time(&mut self, ack: Option<u16>, tick: u32) {
        match ack {
            Some(ack) => self.clock.told(ack, tick),
            // A guess until it applied one.
            None => self.clock.told(self.next_seq, tick),
        }
    }

    fn next_time(&self) -> f64 {
        f64::from(self.clock.tick(self.next_seq)) / self.clock.hz
    }

    fn joined(&mut self, peer: PeerId, hz: f64, now: ServerTime) {
        self.applied.remove(&peer);
        self.allowances.insert(peer, Allowance::new(hz, now));
    }

    fn server_tick(&mut self, world: &mut World, owned: &[(PeerId, Entity)], now: ServerTime, hz: f64) {
        // Remote clients: each input once, in order.
        let mut allowances = std::mem::take(&mut self.allowances);
        for (&peer, allowance) in &mut allowances {
            allowance.earn(now);
            for _ in 0..allowance.per_tick(hz) {
                if allowance.inputs < 1.0 {
                    break;
                }
                let Some((seq, input)) = self.queues.get_mut(&peer).and_then(InputQueue::pop) else {
                    break;
                };
                allowance.inputs -= 1.0;
                // Its game's ticks count on evenly, however its packets come,
                // so that it can count them too. It is set right if it is
                // half a second off: after a hitch, or in a new level.
                let now = self.now_at(allowance.hz);
                let next = self.applied.get(&peer).map_or(now, |&(last, t)| later(t, last, seq));
                let off = f64::from(next.abs_diff(now)) > allowance.hz * OFF;
                let tick = if off { now } else { next };
                self.applied.insert(peer, (seq, tick));
                self.apply(world, owned, peer, &input, (tick, allowance.hz));
                self.current.insert(peer, input);
            }
            if let Some(queue) = self.queues.get_mut(&peer) {
                let may_wait = (allowance.inputs + allowance.hz * WAITING) as usize + INPUT_REDUNDANCY;
                while queue.len() > may_wait {
                    queue.skip();
                }
            }
        }
        self.allowances = allowances;
        // The host's own player: one input every tick ("nothing pressed"
        // when the game set none), as an offline game would.
        let mut input = self.local.take().unwrap_or_else(|| self.proto.clone());
        self.scratch.resize(self.specs.len(), 0);
        quantize_in_place(&mut input, &mut self.scratch);
        self.apply(world, owned, PeerId::HOST, &input, self.now);
        self.current.insert(PeerId::HOST, input);
        for &(_, e) in owned {
            self.steps.iter().for_each(|step| step.ticked(world, e));
        }
    }

    fn forget(&mut self, peer: PeerId) {
        self.queues.remove(&peer);
        self.allowances.remove(&peer);
        self.applied.remove(&peer);
        self.current.remove(&peer);
    }

    fn client_tick(&mut self, world: &mut World, mine: &[Entity], w: &mut BitWriter) {
        // Predict with the input as the server will get it.
        let mut input = self.pending.take().unwrap_or_else(|| self.proto.clone());
        self.scratch.resize(self.specs.len(), 0);
        quantize_in_place(&mut input, &mut self.scratch);
        let seq = self.next_seq;
        self.next_seq = seq.wrapping_add(1);
        let level = unlocked(&mut self.grounds).at(self.clock.tick(seq), self.clock.hz);
        for &e in mine {
            for step in &self.steps {
                step.client_predict(world, e, (&input, seq), &level, &mut self.step_scratch);
                step.ticked(world, e);
            }
        }
        if self.unacked.len() == UNACKED {
            self.unacked.pop_front();
        }
        self.unacked.push_back((seq, input));
        let count = self.unacked.len().min(INPUT_REDUNDANCY);
        w.write_varint(count as u64);
        if count == 0 {
            return;
        }
        let from = self.unacked.len() - count;
        w.write(u32::from(self.unacked[from].0), 16);
        self.scratch.resize(self.specs.len(), 0);
        for (_, input) in self.unacked.iter().skip(from) {
            write_words(input, &mut self.scratch);
            for (word, spec) in self.scratch.iter().zip(&self.specs) {
                w.write(*word, u32::from(spec.bits));
            }
        }
    }

    #[cfg(any(feature = "physics", feature = "physics3d"))]
    fn next_seq(&self) -> u16 {
        self.next_seq
    }

    fn made(&self, seq: u16) -> bool {
        crate::net::parts::seq_newer(self.next_seq, seq)
    }

    fn client_acked(&mut self, ack: u16) {
        while let Some(&(seq, _)) = self.unacked.front() {
            if crate::net::parts::seq_diff(seq, ack) > 0 {
                break;
            }
            self.unacked.pop_front();
        }
    }

    fn client_state(
        &mut self,
        world: &mut World,
        e: Entity,
        kind: usize,
        words: &[u32],
        ack: Option<u16>,
        epoch: u16,
        stats: &mut ClientStats,
    ) {
        for step in &self.steps {
            if step.kind() == kind {
                let distance = step.client_state(
                    world,
                    e,
                    words,
                    ack,
                    epoch,
                    Unapplied {
                        position: self.position.as_ref(),
                        inputs: &self.unacked,
                        next_seq: self.next_seq,
                        clock: self.clock,
                    },
                    unlocked(&mut self.grounds),
                    &mut self.step_scratch,
                    stats,
                );
                // Nobody drains it where no tick begins; 64 are plenty.
                if let Some(distance) = distance.filter(|_| self.corrected.len() < 64) {
                    self.corrected.push((kind, e, distance));
                }
            }
        }
    }

    fn client_release(&mut self, world: &mut World, e: Entity) {
        for step in &self.steps {
            step.release(world, e);
        }
    }

    fn reset(&mut self) {
        self.pending = None;
        self.next_seq = 0;
        self.unacked.clear();
        self.queues.clear();
        self.allowances.clear();
        self.applied.clear();
        self.clock = InputClock::new(self.clock.hz);
        self.current.clear();
        self.local = None;
        self.corrected.clear();
    }

    fn smooth(&mut self, kind: usize, fade: Fade) -> bool {
        let mut found = false;
        for step in self.steps.iter_mut().filter(|s| s.kind() == kind) {
            step.smooth(fade);
            found = true;
        }
        found
    }

    fn measure_by(&mut self, position: PositionFn) {
        self.position = Some(position);
    }

    fn corrections(&mut self) -> &mut Vec<(usize, Entity, f32)> {
        &mut self.corrected
    }

    fn undraw(&self, world: &mut World) {
        self.steps.iter().for_each(|step| step.undraw(world));
    }

    fn draw(&self, world: &mut World, alpha: f32, dt: f32) {
        self.steps.iter().for_each(|step| step.draw(world, alpha, dt));
    }
}
