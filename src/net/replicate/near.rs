//! Things a player pushes and throws ([`Replication::predicted_near`]): near
//! this machine's own characters a client simulates them itself, with its
//! physics, and pulls them to where the server has them.
//!
//! The server's news of a thing is about the past: it says which input it
//! had applied by then ([`Trace`] keeps where the thing was here at that
//! input). So only what really differs is corrected, not the way there and
//! back, and the correction moves the present by as much.

use std::collections::{BTreeMap, VecDeque};

use glam::{Quat, Vec3};
use ponko_ecs::{Component, ComponentId, Entity, World};

#[allow(unused_imports)] // for the documentation
use super::Replication;
use super::kinds::Kind;
use super::{NetId, Replica};
use crate::collision::BodyKind;
use crate::net::parts::seq_diff;

/// Inputs a thing's way is kept for: two seconds at 60 a second.
const KEPT: usize = 128;
/// Inputs the server may apply earlier or later than evenly.
const UNEVEN: i16 = 3;
/// Seconds in which about two thirds of a difference are corrected.
const PULL: f32 = 0.1;
/// Seconds a thing takes to go over to what the server shows.
const FADE: f64 = 0.25;
/// Seconds a thing lies still before the server has it again.
const STILL: f32 = 0.25;
/// Seconds a thing out of reach stays ahead at most: a throw.
const FLIGHT: f32 = 3.0;
/// Seconds the server has to answer what the game changed here.
const ANSWER: f64 = 0.25;
/// The server's places of a thing that tell how fast it is.
const PLACES: usize = 4;

/// Component on what is simulated here: what the server says isn't shown.
#[derive(Component)]
#[component(no_reflect)]
pub(crate) struct Ahead;

/// Component on a client's thing that is moved by physics on the server.
#[derive(Component)]
#[component(no_reflect)]
struct Loose;

/// One declared kind of thing.
pub(crate) struct Reach {
    pub(super) radius: f32,
    list: List,
}

/// Finds the things of one kind that another machine owns.
type List = Box<dyn Fn(&mut World, &mut Vec<Entity>) + Send + Sync>;

impl Reach {
    pub(super) fn of<T: Component>(radius: f32) -> Self {
        Self {
            radius,
            list: Box::new(|world, out| {
                world
                    .query::<(Entity, &T, &Replica)>()
                    .for_each(|(e, _, r)| out.extend((!r.is_mine()).then_some(e)));
            }),
        }
    }

    /// The things with a component registered at run time.
    pub(super) fn of_raw(id: ComponentId, radius: f32) -> Self {
        Self {
            radius,
            list: Box::new(move |world, out| {
                let from = out.len();
                world
                    .query::<(Entity, &Replica)>()
                    .for_each(|(e, r)| out.extend((!r.is_mine()).then_some(e)));
                let raw = world.raw_ref();
                let mut kept = from;
                for i in from..out.len() {
                    if raw.get_dynamic(out[i], id).is_some() {
                        out[kept] = out[i];
                        kept += 1;
                    }
                }
                out.truncate(kept);
            }),
        }
    }
}

/// Where a thing is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pose {
    at: Vec3,
    turn: Quat,
}

/// A thing here, at the end of the tick that made an input.
#[derive(Clone, Copy, Debug)]
struct Step {
    seq: u16,
    pose: Pose,
    speed: Vec3,
}

/// The way a thing went here, and where the server had it.
#[derive(Debug)]
struct Trace {
    /// The unit of what counts as far.
    radius: f32,
    steps: VecDeque<Step>,
    /// The newest places from the server, by its tick.
    server: VecDeque<(u64, Pose)>,
    /// Seconds it was far off.
    off: f32,
}

/// What to change now.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pull {
    by: Vec3,
    turn: Quat,
    faster: Vec3,
    stop: bool,
}

/// One tick of the server and this side.
#[derive(Clone, Copy, Debug)]
pub(super) struct Heard {
    /// The last input the server applied.
    pub(super) ack: u16,
    /// The tick it says so in, and its ticks a second.
    pub(super) tick: u64,
    pub(super) hz: f64,
    pub(super) dt: f32,
}

impl Trace {
    fn new(radius: f32) -> Self {
        Self {
            radius,
            steps: VecDeque::new(),
            server: VecDeque::new(),
            off: 0.0,
        }
    }

    fn heard(&mut self, tick: u64, pose: Pose) {
        if self.server.back().is_some_and(|s| s.0 >= tick) {
            return;
        }
        if self.server.len() == PLACES {
            self.server.pop_front();
        }
        self.server.push_back((tick, pose));
    }

    fn step(&mut self, step: Step) {
        if self.steps.len() == KEPT {
            self.steps.pop_front();
        }
        self.steps.push_back(step);
    }

    /// Whether the server's thing lies still at `tick`.
    fn lies(&self, tick: u64) -> bool {
        self.server.back().is_none_or(|s| tick >= s.0 + UNEVEN as u64)
    }

    /// How fast the server's thing is.
    fn speed(&self, heard: &Heard) -> Vec3 {
        match (self.server.front(), self.server.back()) {
            (Some(a), Some(b)) if b.0 > a.0 && !self.lies(heard.tick) => {
                (b.1.at - a.1.at) * (heard.hz / (b.0 - a.0) as f64) as f32
            }
            _ => Vec3::ZERO,
        }
    }

    /// Where it was here when the server had it where it is by its news:
    /// the nearest place it went through about then.
    fn then(&self, ack: u16, at: Vec3) -> Option<Step> {
        let about = |s: &&Step| seq_diff(s.seq, ack).abs() <= UNEVEN;
        let mut best: Option<(f32, Step)> = None;
        let mut last: Option<Step> = None;
        for step in self.steps.iter().filter(about) {
            let from = last.replace(*step).unwrap_or(*step);
            let way = step.pose.at - from.pose.at;
            let t = ((at - from.pose.at).dot(way) / way.length_squared().max(f32::EPSILON)).clamp(0.0, 1.0);
            let there = from.pose.at + way * t;
            let far = there.distance(at);
            if best.is_none_or(|b| far < b.0) {
                let pose = Pose { at: there, ..step.pose };
                best = Some((far, Step { pose, ..*step }));
            }
        }
        best.map(|b| b.1)
    }

    /// What differs between the server's news and this side's own past, as
    /// far as it is corrected in this tick. The past moves along, so that
    /// nothing is corrected twice.
    fn pull(&mut self, heard: &Heard) -> Option<Pull> {
        let server = self.server.back()?.1;
        // Only what happened here since it was simulated here.
        if seq_diff(heard.ack, self.steps.front()?.seq) < 0 {
            return None;
        }
        let then = self.then(heard.ack, server.at)?;
        let (off, lies) = (server.at - then.pose.at, self.lies(heard.tick));
        let far = off.length();
        self.off = if far > self.radius * 0.3 {
            self.off + heard.dt
        } else {
            0.0
        };
        let mut turn = server.turn * then.pose.turn.inverse();
        if turn.w < 0.0 {
            turn = -turn;
        }
        let turned = turn.to_axis_angle().1.abs();
        // While it moves, the ticks of two machines never quite agree.
        let fine = self.radius * if lies { 0.002 } else { 0.02 };
        if far <= fine && turned <= if lies { 0.01 } else { 0.1 } {
            return None;
        }
        // A teleport, or something it hit only here.
        let stop = far > self.radius * 4.0 || (lies && self.off > 0.5);
        let part = if stop { 1.0 } else { (heard.dt / PULL).min(1.0) };
        let mut faster = self.speed(heard) - then.speed;
        if stop || far <= self.radius * 0.1 {
            faster = Vec3::ZERO;
        }
        let pull = Pull {
            by: off * part,
            turn: Quat::IDENTITY.slerp(turn, part),
            faster: faster * part,
            stop,
        };
        for step in &mut self.steps {
            step.pose.at += pull.by;
            step.pose.turn = (pull.turn * step.pose.turn).normalize();
            step.speed += pull.faster;
        }
        if stop {
            self.off = 0.0;
        }
        Some(pull)
    }
}

/// A thing in reach of a character here.
struct Thing {
    trace: Trace,
    /// Its body is simulated here.
    ahead: bool,
    /// Seconds since it was in reach, and since it moved.
    away: f32,
    still: f32,
    /// The input it lies still since.
    rests_since: u16,
    /// What the game changed here, by kind, and after which input: the
    /// server has yet to agree.
    changed: Vec<(usize, u16)>,
    /// Which components it has, and their words, as this side last saw them.
    present: u64,
    words: Vec<u32>,
}

/// A thing on its way from where it was simulated to what the server shows.
struct Fading {
    e: Entity,
    from: Pose,
    off: Option<Pose>,
    until: f64,
}

/// The newest record of an entity.
pub(super) struct Record<'a> {
    pub(super) present: u64,
    pub(super) words: &'a [u32],
}

/// The things near this machine's characters.
#[derive(Default)]
pub(super) struct Near {
    things: BTreeMap<Entity, Thing>,
    fading: Vec<Fading>,
    /// Where the things were shown a tick ago, for their speed.
    shown: Vec<(Entity, Vec3)>,
    /// Some things are declared.
    on: bool,
    // Scratch.
    list: Vec<Entity>,
    now: Vec<(Entity, Vec3)>,
    scratch: Vec<u32>,
}

/// Whether what the server says of kind `k` waits: the game changed it here
/// after the input the server had applied.
fn waits(changed: &[(usize, u16)], k: usize, ack: Option<u16>) -> bool {
    let of = changed.iter().find(|c| c.0 == k);
    // It acts on an input in the tick after it.
    of.is_some_and(|&(_, seq)| ack.is_none_or(|ack| seq_diff(ack, seq) < 2))
}

impl Near {
    /// The server's record of `e` came with `ack`: whether kind `k` is left as
    /// it is here.
    pub(super) fn keeps(
        &mut self,
        e: Entity,
        k: usize,
        kind: &Kind,
        record: &Record<'_>,
        news: (u64, Option<u16>),
    ) -> bool {
        let Some(thing) = self.things.get_mut(&e) else {
            return false;
        };
        if kind.is_transform() {
            if record.present & (1 << k) != 0 {
                let pose = pose_of_words(kind, &record.words[kind.offset..kind.offset + kind.words()]);
                pose.inspect(|&pose| thing.trace.heard(news.0, pose));
            }
            return thing.ahead;
        }
        if waits(&thing.changed, k, news.1) {
            return true;
        }
        thing.changed.retain(|c| c.0 != k);
        // What it will have here in a moment.
        let bit = 1 << k;
        thing.present = thing.present & !bit | record.present & bit;
        let words = kind.offset..kind.offset + kind.words();
        thing.words[words.clone()].copy_from_slice(&record.words[words]);
        false
    }

    /// Whether kind `kind` of `e`, this player's own, is where the game puts
    /// the body it pushes with. The server's word of it is about the past.
    pub(super) fn steers(&self, world: &World, e: Entity, kind: &Kind) -> bool {
        self.on && kind.is_transform() && body(world, e) == Some(BodyKind::Kinematic)
    }

    /// Before the systems of a tick: things go where the server has them, and
    /// those in reach of `mine` are simulated from now on.
    pub(super) fn begin(&mut self, world: &mut World, reaches: &[Reach], mine: &[Vec3], heard: Option<Heard>, dt: f32) {
        self.on = true;
        if let Some(heard) = heard {
            for (&e, thing) in self.things.iter_mut().filter(|(_, t)| t.ahead) {
                if let Some(pull) = thing.trace.pull(&heard) {
                    follow(world, e, pull);
                }
            }
        }
        self.now.clear();
        for reach in reaches {
            self.list.clear();
            (reach.list)(world, &mut self.list);
            for i in 0..self.list.len() {
                let e = self.list[i];
                let ahead = self.things.get(&e).is_some_and(|t| t.ahead);
                if !ahead && body(world, e) == Some(BodyKind::Dynamic) {
                    set_body(world, e, BodyKind::Kinematic);
                    world.insert(e, Loose);
                }
                let Some(pose) = pose_of(world, e) else { continue };
                self.now.push((e, pose.at));
                let far = how_far(mine, pose.at);
                if far > reach.radius && !self.things.contains_key(&e) {
                    continue;
                }
                let thing = self.things.entry(e).or_insert_with(|| Thing::new(reach.radius));
                thing.away = if far > reach.radius * 1.25 {
                    thing.away + dt
                } else {
                    0.0
                };
                if thing.away == 0.0
                    && !thing.ahead
                    && world.has::<Loose>(e)
                    && body(world, e) == Some(BodyKind::Kinematic)
                {
                    let i = self.now.len() - 1;
                    let same = self.shown.get(i).filter(|s| s.0 == e);
                    let was = same.or_else(|| self.shown.iter().find(|s| s.0 == e));
                    let speed = was.map_or(Vec3::ZERO, |s| (pose.at - s.1) / dt);
                    set_body(world, e, BodyKind::Dynamic);
                    thing.go(world, e, Some(speed));
                }
            }
        }
        std::mem::swap(&mut self.now, &mut self.shown);
    }

    /// After the systems of a tick, before the input `seq` is made: notes
    /// where things are and what the game changed, and lets go of those that
    /// are done. `shown` is the server's time now; `record` has the server's newest word of an id, as of its
    /// tick `tick`.
    pub(super) fn end<'a>(
        &mut self,
        world: &mut World,
        (reaches, mine): (&[Reach], &[Vec3]),
        kinds: &[Kind],
        (seq, ack, tick): (u16, Option<u16>, u64),
        (now, dt, shown): (f64, f32, Option<f64>),
        record: impl Fn(NetId) -> Option<Record<'a>>,
    ) {
        // What the game put in reach just now: a thing that is thrown.
        for reach in reaches {
            self.list.clear();
            (reach.list)(world, &mut self.list);
            for &e in &self.list {
                if !self.things.contains_key(&e)
                    && pose_of(world, e).is_some_and(|p| how_far(mine, p.at) <= reach.radius)
                {
                    self.things.insert(e, Thing::new(reach.radius));
                }
            }
        }
        let fading = &mut self.fading;
        let scratch = &mut self.scratch;
        self.things.retain(|&e, thing| {
            let id = world.get::<Replica>(e).map(Replica::id);
            let Some(record) = id.and_then(&record) else {
                return false;
            };
            thing.note(world, e, kinds, seq, &record, scratch);
            // Whatever the server didn't answer it didn't do.
            let late = (ANSWER / f64::from(dt)) as i16;
            thing.changed.retain(|&(k, since)| {
                let answered = ack.is_some_and(|ack| seq_diff(ack, since) > late);
                if answered {
                    thing.present = thing.present & !(1 << k) | record.present & (1 << k);
                    let words = kinds[k].offset..kinds[k].offset + kinds[k].words();
                    thing.words[words.clone()].copy_from_slice(&record.words[words.clone()]);
                    if record.present & (1 << k) == 0 {
                        kinds[k].access.remove(world, e);
                    } else {
                        kinds[k].access.write(world, e, &record.words[words]);
                    }
                }
                !answered
            });
            let dynamic = body(world, e) == Some(BodyKind::Dynamic);
            if thing.ahead && !dynamic {
                // Somebody holds it now, or it hangs on a wall.
                thing.ahead = false;
                world.remove::<Ahead>(e);
                world.remove::<Loose>(e);
            } else if dynamic && !thing.ahead {
                // The game let go of it in this tick.
                world.insert(e, Loose);
                thing.go(world, e, None);
            }
            let Some(pose) = pose_of(world, e) else { return false };
            if !thing.ahead {
                return thing.away == 0.0 || !thing.changed.is_empty();
            }
            if thing.trace.server.is_empty()
                && let Some((k, kind)) = kinds.iter().enumerate().find(|k| k.1.is_transform())
                && record.present & (1 << k) != 0
                && let Some(pose) = pose_of_words(kind, &record.words[kind.offset..kind.offset + kind.words()])
            {
                thing.trace.heard(tick.saturating_sub(UNEVEN as u64), pose);
            }
            let speed = speed(world, e);
            thing.trace.step(Step { seq, pose, speed });
            let slow = speed.length() < thing.trace.radius * 0.02;
            if !slow || thing.still == 0.0 {
                thing.rests_since = seq;
            }
            thing.still = if slow { thing.still + dt } else { 0.0 };
            // The server's news are late, and what is shown of them later
            // still: there it may be on its way to where it lies here.
            let heard_of_it = ack.is_some_and(|ack| seq_diff(ack, thing.rests_since) >= 0);
            let shows_it = kinds
                .iter()
                .filter(|k| k.is_transform())
                .all(|k| shown.is_none_or(|now| k.access.shows_newest(world, e, now)));
            let done =
                thing.away > FLIGHT || (thing.still > STILL && heard_of_it && shows_it) || thing.trace.off > STILL;
            if thing.away == 0.0 || !done || !thing.changed.is_empty() {
                return true;
            }
            stop(world, e);
            set_body(world, e, BodyKind::Kinematic);
            world.remove::<Ahead>(e);
            fading.retain(|f| f.e != e);
            fading.push(Fading {
                e,
                from: pose,
                off: None,
                until: now + FADE,
            });
            let (k, kind) = kinds.iter().enumerate().find(|k| k.1.is_transform()).unzip();
            if let (Some(k), Some(kind)) = (k, kind)
                && !kind.access.is_interpolated()
                && record.present & (1 << k) != 0
            {
                let words = &record.words[kind.offset..kind.offset + kind.words()];
                kind.access.write(world, e, words);
                fading.pop();
            }
            false
        });
    }

    /// After interpolated things got what the server says they were: those
    /// that were simulated until just now come from where they were.
    pub(super) fn fade(&mut self, world: &mut World, now: f64) {
        self.fading.retain_mut(|f| {
            let left = ((f.until - now) / FADE).min(1.0) as f32;
            if left <= 0.0 || !world.is_alive(f.e) || world.has::<Ahead>(f.e) {
                return false;
            }
            let Some(shown) = pose_of(world, f.e) else { return false };
            let off = *f.off.get_or_insert(Pose {
                at: f.from.at - shown.at,
                turn: f.from.turn * shown.turn.inverse(),
            });
            let part = left * left * (3.0 - 2.0 * left);
            let pose = Pose {
                at: shown.at + off.at * part,
                turn: (Quat::IDENTITY.slerp(off.turn, part) * shown.turn).normalize(),
            };
            set_pose(world, f.e, pose);
            true
        });
    }
}

impl Thing {
    fn new(radius: f32) -> Self {
        Self {
            trace: Trace::new(radius),
            ahead: false,
            away: 0.0,
            still: 0.0,
            rests_since: 0,
            changed: Vec::new(),
            present: 0,
            words: Vec::new(),
        }
    }

    /// Its body is simulated here from now on.
    fn go(&mut self, world: &mut World, e: Entity, at: Option<Vec3>) {
        self.ahead = true;
        self.still = 0.0;
        self.trace = Trace::new(self.trace.radius);
        world.insert(e, Ahead);
        if let Some(speed) = at {
            push(world, e, speed, false);
        }
    }

    /// Notes what the game changed since the last tick.
    fn note(&mut self, world: &World, e: Entity, kinds: &[Kind], seq: u16, record: &Record<'_>, now: &mut Vec<u32>) {
        if self.words.is_empty() {
            self.present = record.present;
            self.words.extend_from_slice(record.words);
        }
        now.clear();
        now.resize(self.words.len(), 0);
        for (k, kind) in kinds.iter().enumerate() {
            if kind.is_transform() || kind.access.is_interpolated() {
                continue;
            }
            let (bit, words) = (1 << k, kind.offset..kind.offset + kind.words());
            let has = kind.access.read(world, e, &mut now[words.clone()]);
            if has == (self.present & bit != 0) && (!has || now[words.clone()] == self.words[words.clone()]) {
                continue;
            }
            self.present ^= if has == (self.present & bit != 0) { 0 } else { bit };
            self.words[words.clone()].copy_from_slice(&now[words]);
            self.changed.retain(|c| c.0 != k);
            self.changed.push((k, seq));
        }
    }
}

/// How far `at` is from the nearest of `mine`.
fn how_far(mine: &[Vec3], at: Vec3) -> f32 {
    mine.iter().map(|m| m.distance(at)).fold(f32::INFINITY, f32::min)
}

fn pose_of_words(kind: &Kind, words: &[u32]) -> Option<Pose> {
    #[cfg(feature = "3d")]
    if kind.type_id == Some(std::any::TypeId::of::<crate::d3::Transform>()) {
        let mut t = crate::d3::Transform::default();
        super::fields::read_words(&mut t, words);
        return Some(Pose {
            at: t.position,
            turn: t.rotation,
        });
    }
    let mut t = crate::d2::Transform::default();
    (kind.type_id == Some(std::any::TypeId::of::<crate::d2::Transform>())).then(|| {
        super::fields::read_words(&mut t, words);
        Pose {
            at: t.position.extend(0.0),
            turn: Quat::from_rotation_z(t.rotation),
        }
    })
}

fn pose_of(world: &World, e: Entity) -> Option<Pose> {
    #[cfg(feature = "3d")]
    if let Some(t) = world.get::<crate::d3::Transform>(e) {
        return Some(Pose {
            at: t.position,
            turn: t.rotation,
        });
    }
    world.get::<crate::d2::Transform>(e).map(|t| Pose {
        at: t.position.extend(0.0),
        turn: Quat::from_rotation_z(t.rotation),
    })
}

fn set_pose(world: &mut World, e: Entity, pose: Pose) {
    #[cfg(feature = "3d")]
    if let Some(t) = world.get_mut::<crate::d3::Transform>(e) {
        (t.position, t.rotation) = (pose.at, pose.turn);
        return;
    }
    if let Some(t) = world.get_mut::<crate::d2::Transform>(e) {
        t.position = pose.at.truncate();
        t.rotation = pose.turn.to_scaled_axis().z;
    }
}

fn body(world: &World, e: Entity) -> Option<BodyKind> {
    #[cfg(feature = "physics3d")]
    if let Some(body) = world.get::<crate::d3::RigidBody>(e) {
        return Some(body.kind);
    }
    #[cfg(feature = "physics")]
    if let Some(body) = world.get::<crate::d2::RigidBody>(e) {
        return Some(body.kind);
    }
    None
}

#[allow(clippy::needless_return)] // needed when 2D physics is in the build too
fn set_body(world: &mut World, e: Entity, kind: BodyKind) {
    #[cfg(feature = "physics3d")]
    if let Some(body) = world.get_mut::<crate::d3::RigidBody>(e) {
        body.kind = kind;
        return;
    }
    #[cfg(feature = "physics")]
    if let Some(body) = world.get_mut::<crate::d2::RigidBody>(e) {
        body.kind = kind;
    }
}

fn speed(world: &World, e: Entity) -> Vec3 {
    #[cfg(feature = "physics3d")]
    if let Some(v) = world.get::<crate::d3::Velocity>(e) {
        return v.linear;
    }
    #[cfg(feature = "physics")]
    if let Some(v) = world.get::<crate::d2::Velocity>(e) {
        return v.linear.extend(0.0);
    }
    Vec3::ZERO
}

/// Makes `e` faster `by` as much, or, unless it goes on, as fast as `by`.
#[allow(clippy::needless_return)] // needed when 2D physics is in the build too
fn push(world: &mut World, e: Entity, by: Vec3, goes_on: bool) {
    #[cfg(feature = "physics3d")]
    if world.has::<crate::d3::RigidBody>(e) {
        let mut v = world.get::<crate::d3::Velocity>(e).copied().unwrap_or_default();
        if !goes_on {
            v = crate::d3::Velocity::default();
        }
        v.linear += by;
        world.insert(e, v);
        return;
    }
    #[cfg(feature = "physics")]
    if world.has::<crate::d2::RigidBody>(e) {
        let mut v = world.get::<crate::d2::Velocity>(e).copied().unwrap_or_default();
        if !goes_on {
            v = crate::d2::Velocity::default();
        }
        v.linear += by.truncate();
        world.insert(e, v);
    }
}

fn stop(world: &mut World, e: Entity) {
    push(world, e, Vec3::ZERO, false);
}

fn follow(world: &mut World, e: Entity, pull: Pull) {
    let Some(pose) = pose_of(world, e) else { return };
    let to = Pose {
        at: pose.at + pull.by,
        turn: (pull.turn * pose.turn).normalize(),
    };
    set_pose(world, e, to);
    if pull.stop || pull.faster != Vec3::ZERO {
        push(world, e, pull.faster, !pull.stop);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(x: f32) -> Pose {
        Pose {
            at: Vec3::X * x,
            turn: Quat::IDENTITY,
        }
    }
    fn heard(ack: u16, tick: u64) -> Heard {
        Heard {
            ack,
            tick,
            hz: 60.0,
            dt: 1.0 / 60.0,
        }
    }
    #[test]
    fn a_kind_from_c_lists_the_same_things_as_one_from_rust() {
        #[derive(Component, Clone, Copy)]
        #[component(no_reflect)]
        struct Barrel(#[allow(dead_code)] u32);
        let mut world = World::new();
        let replica = |id, mine| Replica {
            id: NetId::from_index(id),
            owner: None,
            epoch: 0,
            mine,
        };
        let barrel = world.spawn((Barrel(1), replica(1, false)));
        world.spawn((Barrel(2), replica(2, true)));
        world.spawn((replica(3, false),));
        world.spawn((Barrel(4),));
        let id = world.register::<Barrel>();
        for reach in [Reach::of::<Barrel>(1.0), Reach::of_raw(id, 1.0)] {
            // What another kind listed before stays.
            let mut list = vec![Entity::from_bits(0)];
            (reach.list)(&mut world, &mut list);
            assert_eq!(list[1..], [barrel]);
        }
    }

    /// A thing that went 0.1 a tick for 30 ticks.
    fn rolled() -> Trace {
        let mut trace = Trace::new(1.5);
        for seq in 0..30 {
            trace.step(Step {
                seq,
                pose: pose(f32::from(seq) * 0.1),
                speed: Vec3::X * 6.0,
            });
        }
        trace
    }

    #[test]
    fn news_of_the_past_that_agree_correct_nothing() {
        let mut trace = rolled();
        for tick in 10..14 {
            trace.heard(tick, pose(tick as f32 * 0.1));
        }
        assert_eq!(trace.pull(&heard(13, 13)), None);
        assert_eq!(
            trace.pull(&heard(12, 13)),
            None,
            "a tick of the server without an input"
        );
    }

    #[test]
    fn a_difference_is_corrected_once_however_long_the_way_is() {
        let mut trace = rolled();
        let mut moved = Vec3::ZERO;
        for tick in 0..60 {
            trace.heard(
                13,
                Pose {
                    at: Vec3::new(1.3, 0.0, 0.2),
                    ..pose(0.0)
                },
            );
            if let Some(pull) = trace.pull(&heard(13, 13 + tick)) {
                assert!(!pull.stop);
                moved += pull.by;
            }
        }
        assert!(moved.distance(Vec3::Z * 0.2) < 0.01, "{moved}");
    }

    #[test]
    fn a_teleport_is_one() {
        let mut trace = rolled();
        trace.heard(13, pose(50.0));
        let pull = trace.pull(&heard(13, 13)).unwrap();
        assert!(pull.stop);
        assert!((pull.by.x - 48.4).abs() < 1.0, "{pull:?}");
    }
}
