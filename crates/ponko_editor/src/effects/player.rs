//! Plays the particles in a view like a clip: from the start, from any
//! moment, slower, again and again. The engine's own emitters are what
//! plays; for a moment that isn't the next one they are made anew and run
//! up to it.

use std::collections::HashMap;

use ponko::prelude::*;
use ponko::{d2, d3};

use super::{emitter_of, is_effect};
use crate::document::{Document, Id};
use crate::stage::Stage;

/// How the effect moves while it plays: what a trail looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Motion {
    #[default]
    Still,
    /// With the pointer.
    Pointer,
    /// Round and round.
    Circle,
}

impl Motion {
    pub const ALL: [(Self, &str); 3] = [
        (Self::Still, "It stays"),
        (Self::Pointer, "With the Mouse"),
        (Self::Circle, "In a Circle"),
    ];
}

/// Why nothing can be seen.
#[derive(Debug, Clone, PartialEq)]
pub struct Why {
    pub text: String,
    /// It is only somewhere else.
    pub away: bool,
}

/// An emitter as the player left it, to notice one that is new.
struct Left {
    elapsed: f64,
    at: Vec3,
    live: bool,
}

pub struct Player {
    pub playing: bool,
    /// Seconds since it began, or began again.
    pub at: f32,
    /// How long it takes until it begins again.
    pub length: f32,
    /// Seconds before that, of one that goes on and on.
    before: f32,
    pub speed: f32,
    /// Begins again after so many seconds; without, when it is over.
    pub every: Option<f32>,
    /// Other dice than the file's, only to look at.
    pub dice: u64,
    pub motion: Motion,
    /// The emitters that play.
    pub live: Vec<Id>,
    pub count: usize,
    pub limit: usize,
    /// Whether particles were left out because of the limit.
    pub full: bool,
    pub why: Option<Why>,
    left: HashMap<Id, Left>,
    /// The emitters are to be run up to `at`.
    jump: bool,
    /// Where it was moved to last, from where it stands.
    moved: Vec3,
    /// Since when the key is held that begins it again, and whether
    /// something else was done with it.
    pub held: Option<(f64, bool)>,
    /// Whether a new file was asked what it is to begin as.
    pub offered: bool,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            playing: true,
            at: 0.0,
            length: 1.0,
            before: 0.0,
            speed: 1.0,
            every: None,
            dice: 0,
            motion: Motion::Still,
            live: Vec::new(),
            count: 0,
            limit: 0,
            full: false,
            why: None,
            left: HashMap::new(),
            jump: false,
            moved: Vec3::ZERO,
            held: None,
            offered: false,
        }
    }
}

/// What the player has to know of an emitter.
#[derive(Clone, Copy)]
struct Facts {
    rate: f32,
    burst: usize,
    burst_every: f32,
    delay: f32,
    duration: f32,
    looping: bool,
    lifetime: f32,
    most: usize,
    /// The largest a particle gets, and the most of it that can be seen.
    size: f32,
    alpha: f32,
}

impl Facts {
    /// Whether it goes on without an end.
    fn goes_on(&self) -> bool {
        self.looping && (self.rate > 0.0 || (self.burst > 0 && self.burst_every > 0.0))
    }

    /// Seconds until its last particle is gone, or until as many are there
    /// as there will be.
    fn length(&self) -> f32 {
        let flows = self.rate > 0.0 || self.burst_every > 0.0;
        let runs = if flows && !self.looping { self.duration } else { 0.0 };
        self.delay + runs + self.lifetime
    }

    /// A moment at which it shows what it is.
    fn typical(&self) -> f32 {
        if self.goes_on() && self.rate > 0.0 {
            self.length()
        } else {
            self.delay + self.lifetime * 0.3
        }
    }
}

/// The two kinds of emitters.
trait Emits: Component + Sized {
    type At: Component + Copy;
    fn facts(&self) -> Facts;
    /// The same with nothing given off yet.
    fn fresh(&self, dice: u64) -> Self;
    fn step(&mut self, seconds: f32, at: &Self::At);
    fn ran(&self) -> f64;
    fn count(&self) -> usize;
    fn place(at: &Self::At) -> Vec3;
    fn moved(at: &Self::At, by: Vec3) -> Self::At;
    /// Where in the world its particles are.
    fn spread(&self, at: &Self::At, each: &mut dyn FnMut(Vec3));
}

fn flat(at: Vec3) -> Vec2 {
    at.truncate()
}

fn solid(at: Vec2) -> Vec3 {
    at.extend(0.0)
}

macro_rules! emits {
    ($emitter:ty, $at:ty, $up:expr, $down:expr) => {
        impl Emits for $emitter {
            type At = $at;

            fn facts(&self) -> Facts {
                let s = self.settings();
                let highest = |keys: &[(f32, f32)]| keys.iter().map(|k| k.1).reduce(f32::max).unwrap_or(1.0);
                let colors = s.color_over_life.keys();
                let alpha = colors.iter().map(|k| k.1.a).reduce(f32::max).unwrap_or(1.0);
                let dyed = s.colors.iter().map(|c| c.a).reduce(f32::max).unwrap_or(1.0);
                Facts {
                    rate: s.rate,
                    burst: s.burst,
                    burst_every: s.burst_every,
                    delay: s.delay,
                    duration: s.duration,
                    looping: s.looping,
                    lifetime: s.lifetime.1,
                    most: s.max_particles,
                    size: s.size.1 * highest(s.size_over_life.keys()),
                    alpha: alpha * dyed,
                }
            }

            fn fresh(&self, dice: u64) -> Self {
                let settings = self.settings().clone();
                let seed = settings.seed ^ dice;
                Self::new(settings.with_seed(seed))
            }

            fn step(&mut self, seconds: f32, at: &$at) {
                self.update(seconds, at);
            }

            fn ran(&self) -> f64 {
                self.elapsed()
            }

            fn count(&self) -> usize {
                self.live_count()
            }

            fn place(at: &$at) -> Vec3 {
                $up(at.position)
            }

            fn moved(at: &$at, by: Vec3) -> $at {
                let mut at = *at;
                at.position += $down(by);
                at
            }

            fn spread(&self, at: &$at, each: &mut dyn FnMut(Vec3)) {
                let local = self.settings().space == ponko::particles::ParticleSpace::Local;
                for point in self.positions() {
                    let point = if local {
                        at.to_world(&<$at>::at(point)).position
                    } else {
                        point
                    };
                    each($up(point));
                }
            }
        }
    };
}

emits!(d2::ParticleEmitter, d2::Transform, solid, flat);
emits!(d3::ParticleEmitter, d3::Transform, Vec3::from, Vec3::from);

/// The longest step an emitter is run with, in seconds.
const STEP: f32 = 1.0 / 60.0;
/// The most steps to get to a moment: what comes later is left out.
const STEPS: f32 = 1500.0;
/// The pause before something that is over begins again.
const PAUSE: f32 = 0.4;

/// `emitter` as it is after `seconds`, on its way along `at`.
fn run<E: Emits>(emitter: &E, seconds: f32, dice: u64, at: impl Fn(f32) -> E::At) -> E {
    let mut emitter = emitter.fresh(dice);
    let steps = (seconds / STEP).ceil().clamp(1.0, STEPS);
    let step = seconds / steps;
    emitter.step(0.0, &at(0.0));
    if seconds > 0.0 {
        for i in 1..=steps as u32 {
            emitter.step(step, &at(i as f32 * step));
        }
    }
    emitter
}

/// What the emitters of a world are to do now.
struct Job<'a> {
    live: &'a [Id],
    left: &'a mut HashMap<Id, Left>,
    jump: bool,
    /// How long those that play have run.
    to: f32,
    seconds: f32,
    dice: u64,
    /// Where the effect is, from where it stands, after so many seconds.
    way: &'a dyn Fn(f32) -> Vec3,
    /// Whether those that don't play stand still at a moment that shows
    /// what they are; else they are left alone.
    stills: bool,
    /// Whether a new picture is needed.
    changed: bool,
    count: usize,
    limit: usize,
    full: bool,
    facts: Vec<(Id, Facts)>,
}

impl Job<'_> {
    fn go<E: Emits>(&mut self, world: &mut World) {
        let all: Vec<Entity> = world.query::<(Entity, &E)>().iter().map(|(e, _)| e).collect();
        for e in all {
            let id = e.to_bits();
            let Some(at) = world.get::<E::At>(e).copied() else {
                continue;
            };
            let Some(emitter) = world.get_mut::<E>(e) else { continue };
            let live = self.live.contains(&id);
            let place = E::place(&at);
            let left = self.left.get(&id).filter(|left| left.live == live);
            let same = left.is_some_and(|left| left.elapsed == emitter.ran());
            let stays = left.is_some_and(|left| left.at == place);
            let facts = emitter.facts();
            if !live {
                if !self.stills || (same && stays) {
                    continue;
                }
                // It stands still, at a moment that shows what it is.
                *emitter = run(emitter, facts.typical(), 0, |_| at);
                self.changed = true;
            } else {
                if self.jump || !same || (self.seconds == 0.0 && !stays) {
                    let way = self.way;
                    *emitter = run(emitter, self.to, self.dice, |t| E::moved(&at, way(t)));
                    self.changed = true;
                } else if self.seconds > 0.0 {
                    // In small steps, or a fast one would leave gaps.
                    let steps = (self.seconds / STEP).ceil().clamp(4.0, 12.0);
                    let step = self.seconds / steps;
                    for i in 1..=steps as u32 {
                        let t = self.to - self.seconds + i as f32 * step;
                        emitter.step(step, &E::moved(&at, (self.way)(t)));
                    }
                    self.changed = true;
                }
                self.count += emitter.count();
                self.limit += facts.most;
                self.full |= emitter.count() >= facts.most;
                self.facts.push((id, facts));
            }
            let elapsed = emitter.ran();
            self.left.insert(
                id,
                Left {
                    elapsed,
                    at: place,
                    live,
                },
            );
        }
    }
}

/// The corners of the space all particles in `world` that count are in now.
pub fn bounds(world: &mut World, counts: impl Fn(Id) -> bool) -> Option<[Vec3; 2]> {
    fn go<E: Emits>(world: &mut World, counts: &dyn Fn(Id) -> bool, out: &mut Option<[Vec3; 2]>) {
        world.query::<(Entity, &E, &E::At)>().for_each(|(e, emitter, at)| {
            if !counts(e.to_bits()) {
                return;
            }
            let most = Vec3::splat(emitter.facts().size / 2.0);
            emitter.spread(at, &mut |point| {
                let [min, max] = out.unwrap_or([point - most, point + most]);
                *out = Some([min.min(point - most), max.max(point + most)]);
            });
        });
    }
    let mut out = None;
    go::<d2::ParticleEmitter>(world, &counts, &mut out);
    go::<d3::ParticleEmitter>(world, &counts, &mut out);
    out
}

/// The space that the particles of the emitters `ids` get to, with those of
/// the prefabs among them.
pub fn reach(stage: &mut Stage, ids: &[Id]) -> Option<[Vec3; 2]> {
    fn go<E: Emits>(world: &World, e: Entity, out: &mut Option<[Vec3; 2]>) {
        let (Some(emitter), Some(at)) = (world.get::<E>(e), world.get::<E::At>(e)) else {
            return;
        };
        let facts = emitter.facts();
        // What few of them get to would make all the others small.
        let most = Vec3::splat(facts.size * 0.3);
        for seconds in [facts.typical(), facts.length() * 0.6] {
            let mut along: [Vec<f32>; 3] = Default::default();
            run(emitter, seconds, 0, |_| *at).spread(at, &mut |point| {
                along
                    .iter_mut()
                    .zip(point.to_array())
                    .for_each(|(all, at)| all.push(at));
            });
            if along[0].is_empty() {
                continue;
            }
            let few = along[0].len() / 12;
            let ends = along.map(|mut all| {
                all.sort_by(f32::total_cmp);
                (all[few], all[all.len() - 1 - few])
            });
            let low = Vec3::from(ends.map(|e| e.0)) - most;
            let high = Vec3::from(ends.map(|e| e.1)) + most;
            let [min, max] = out.unwrap_or([low, high]);
            *out = Some([min.min(low), max.max(high)]);
        }
    }
    let mut out = None;
    let parts = |id: &Id| std::iter::once(*id).chain(stage.parts(*id).iter().copied());
    let all: Vec<Id> = ids.iter().flat_map(parts).collect();
    for e in all.into_iter().map(Entity::from_bits) {
        go::<d2::ParticleEmitter>(stage.world(), e, &mut out);
        go::<d3::ParticleEmitter>(stage.world(), e, &mut out);
    }
    out
}

/// Has every emitter on the stage show what it is, without moving.
pub fn stand_still(stage: &mut Stage) {
    let mut left = HashMap::new();
    let mut job = Job {
        live: &[],
        left: &mut left,
        jump: false,
        to: 0.0,
        seconds: 0.0,
        dice: 0,
        way: &|_| Vec3::ZERO,
        stills: true,
        changed: false,
        count: 0,
        limit: 0,
        full: false,
        facts: Vec::new(),
    };
    let world = stage.world();
    job.go::<d2::ParticleEmitter>(world);
    job.go::<d3::ParticleEmitter>(world);
    if job.changed {
        stage.go_on(0.0);
    }
}

/// Several effects beside each other, each begun again when it is over.
#[derive(Default)]
pub struct Several {
    each: Vec<One>,
}

#[derive(Default)]
struct One {
    live: Vec<Id>,
    left: HashMap<Id, Left>,
    at: f32,
}

impl Several {
    /// Lets `seconds` pass for the effects whose first entities are `roots`.
    pub fn work(&mut self, stage: &mut Stage, doc: &Document, roots: &[Id], seconds: f32) {
        self.each.resize_with(roots.len(), One::default);
        for (one, &root) in self.each.iter_mut().zip(roots) {
            if one.live.is_empty() {
                one.live = doc.tree().with_descendants(root);
            }
            one.at += seconds;
            let mut job = Job {
                live: &one.live,
                left: &mut one.left,
                jump: false,
                to: one.at,
                seconds,
                dice: 0,
                way: &|_| Vec3::ZERO,
                stills: false,
                changed: false,
                count: 0,
                limit: 0,
                full: false,
                facts: Vec::new(),
            };
            job.go::<d2::ParticleEmitter>(stage.world());
            job.go::<d3::ParticleEmitter>(stage.world());
            let ends = job.facts.iter().any(|(_, f)| !f.goes_on());
            let length = job.facts.iter().map(|(_, f)| f.length()).fold(0.0, f32::max);
            if ends && one.at > length + PAUSE {
                one.at = 0.0;
                one.left.clear();
            }
        }
        stage.go_on(0.0);
    }
}

/// The emitters that play: all of an effect, or those that are selected
/// with what hangs off them.
fn playing(doc: &Document, selected: &[Id], stage: &Stage) -> Vec<Id> {
    let ids: Vec<Id> = if is_effect(doc) {
        doc.ids().to_vec()
    } else {
        let tree = doc.tree();
        selected.iter().flat_map(|&id| tree.with_descendants(id)).collect()
    };
    let parts = |id: Id| std::iter::once(id).chain(stage.parts(id).iter().copied());
    let mut ids: Vec<Id> = ids.into_iter().flat_map(parts).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// The entity that is moved when `id` is to go somewhere for a while.
fn outermost(doc: &Document, id: Id) -> Id {
    let mut top = id;
    for _ in 0..64 {
        match doc.entity(top).and_then(|entity| entity.parent()) {
            Some(parent) => top = parent,
            None => break,
        }
    }
    top
}

/// Where what plays is drawn while it moves, to be put back.
#[derive(Default)]
pub struct Away {
    flat: Vec<(Entity, d2::Transform)>,
    solid: Vec<(Entity, d3::Transform)>,
}

impl Away {
    /// Puts everything back where the level has it.
    pub fn back(self, stage: &mut Stage) {
        if self.flat.is_empty() && self.solid.is_empty() {
            return;
        }
        let world = stage.world();
        for (e, at) in self.flat {
            world.insert(e, at);
        }
        for (e, at) in self.solid {
            world.insert(e, at);
        }
        world.update_hierarchy();
    }
}

/// What the view knows that the player asks about.
pub struct Around<'a> {
    pub doc: &'a Document,
    pub selected: &'a [Id],
    /// Seconds since the last picture.
    pub seconds: f32,
    /// Where the pointer is in the world, given where the effect stands.
    pub pointer: &'a dyn Fn(Vec3) -> Option<Vec3>,
    /// Whether some of the space between two corners can be seen.
    pub sees: &'a dyn Fn(Vec3, Vec3) -> bool,
}

impl Player {
    /// Begins again.
    pub fn restart(&mut self) {
        (self.at, self.before, self.jump) = (0.0, 0.0, true);
    }

    pub fn play(&mut self, on: bool) {
        self.playing = on;
    }

    /// Goes to a moment and stays there.
    pub fn seek(&mut self, to: f32) {
        self.playing = false;
        (self.at, self.jump) = (to.clamp(0.0, self.length), true);
    }

    /// Has it look other than usual, by chance.
    pub fn roll(&mut self) {
        self.dice = self
            .dice
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(0x9E37_79B9);
        self.jump = true;
    }

    /// Whether the view is to be drawn again and again.
    pub fn is_running(&self) -> bool {
        self.playing && !self.live.is_empty()
    }

    /// Lets time pass for the emitters on `stage`, before it is drawn. What
    /// comes back is to be put back after that.
    pub fn work(&mut self, stage: &mut Stage, around: &Around) -> Away {
        let doc = around.doc;
        let mut live = playing(doc, around.selected, stage);
        let mut why = None;
        let emitters = |id: &Id| doc.entity(*id).and_then(|entity| emitter_of(entity));
        for id in &live {
            let Some(name) = emitters(id) else { continue };
            if let Some(problem) = stage.problem(*id, name) {
                why.get_or_insert_with(|| (*id, problem.to_string()));
            }
        }
        let world = stage.world();
        live.retain(|&id| {
            let e = Entity::from_bits(id);
            world.has::<d2::ParticleEmitter>(e) || world.has::<d3::ParticleEmitter>(e)
        });
        let named = |id: Id, many: bool| match doc.entity(id) {
            Some(entity) if many => format!("{}: ", entity.label()),
            _ => String::new(),
        };
        if live != self.live {
            let begins = !live.iter().any(|id| self.live.contains(id));
            self.live = live;
            if begins {
                self.restart();
                (self.motion, self.moved, self.dice) = (Motion::Still, Vec3::ZERO, 0);
            }
        }
        if self.live.is_empty() {
            self.count = 0;
            self.why = why.as_ref().map(|(id, problem)| Why {
                text: format!("{}{problem}", named(*id, true)),
                away: false,
            });
        }
        let mut seconds = if self.playing { around.seconds * self.speed } else { 0.0 };
        if self.live.is_empty() {
            seconds = 0.0;
        }
        let again = self.next(world, seconds);
        let to = self.at + self.before;
        // Where it goes.
        let stands = self.live.first().and_then(|&id| place(world, Entity::from_bits(id)));
        let is_flat = self.live.first().is_some_and(|&id| {
            let e = Entity::from_bits(id);
            world.has::<d2::ParticleEmitter>(e)
        });
        let from = self.moved;
        let target = match self.motion {
            Motion::Pointer => stands.and_then(|at| Some((around.pointer)(at)? - at)).unwrap_or(from),
            Motion::Still | Motion::Circle => Vec3::ZERO,
        };
        let motion = self.motion;
        let way = move |t: f32| match motion {
            Motion::Still => Vec3::ZERO,
            Motion::Pointer if seconds > 0.0 => from.lerp(target, 1.0 - ((to - t) / seconds).clamp(0.0, 1.0)),
            Motion::Pointer => target,
            Motion::Circle => {
                let (side, ahead) = (t * std::f32::consts::PI).sin_cos();
                if is_flat {
                    vec3(ahead, side, 0.0) * 120.0
                } else {
                    vec3(ahead, 0.0, side) * 1.2
                }
            }
        };
        let mut job = Job {
            live: &self.live,
            left: &mut self.left,
            jump: std::mem::take(&mut self.jump) || again,
            to,
            seconds,
            dice: self.dice,
            way: &way,
            stills: true,
            changed: false,
            count: 0,
            limit: 0,
            full: false,
            facts: Vec::new(),
        };
        job.go::<d2::ParticleEmitter>(world);
        job.go::<d3::ParticleEmitter>(world);
        let (changed, facts) = (job.changed, std::mem::take(&mut job.facts));
        if !self.live.is_empty() {
            (self.count, self.limit, self.full) = (job.count, job.limit, job.full);
        }
        self.moved = way(to);
        self.left.retain(|&id, _| world.is_alive(Entity::from_bits(id)));
        // Its picture, and that of what stands with it, is where it is now.
        let mut away = Away::default();
        if self.moved != Vec3::ZERO && !self.live.is_empty() {
            let mut tops: Vec<Id> = self.live.iter().map(|&id| outermost(doc, id)).collect();
            tops.sort_unstable();
            tops.dedup();
            for top in tops {
                let e = Entity::from_bits(top);
                if let Some(at) = world.get::<d2::Transform>(e).copied() {
                    away.flat.push((e, at));
                    world.insert(e, <d2::ParticleEmitter as Emits>::moved(&at, self.moved));
                } else if let Some(at) = world.get::<d3::Transform>(e).copied() {
                    away.solid.push((e, at));
                    world.insert(e, <d3::ParticleEmitter as Emits>::moved(&at, self.moved));
                }
            }
            world.update_hierarchy();
        }
        if !self.live.is_empty() {
            let many = facts.len() > 1;
            let broken = why.map(|(id, problem)| format!("{}{problem}", named(id, true)));
            let never = || {
                facts
                    .iter()
                    .find_map(|(id, f)| Some(format!("{}{}", named(*id, many), never(f)?)))
            };
            let text = broken.or_else(never);
            self.why = match text {
                Some(text) => Some(Why { text, away: false }),
                None if self.count == 0 => not_now(&facts, to).map(|text| Why { text, away: false }),
                None => {
                    let live = &self.live;
                    let seen = bounds(world, |id| live.contains(&id)).is_none_or(|[a, b]| (around.sees)(a, b));
                    let text = "It is outside of the view".to_string();
                    (!seen).then_some(Why { text, away: true })
                }
            };
        }
        if changed {
            stage.go_on(0.0);
        }
        away
    }

    /// Lets `seconds` pass; whether it is time to begin again.
    fn next(&mut self, world: &mut World, seconds: f32) -> bool {
        let (mut length, mut ends) = (0f32, false);
        for &id in &self.live {
            let e = Entity::from_bits(id);
            let flat = world.get::<d2::ParticleEmitter>(e).map(Emits::facts);
            let Some(facts) = flat.or_else(|| world.get::<d3::ParticleEmitter>(e).map(Emits::facts)) else {
                continue;
            };
            ends |= !facts.goes_on();
            length = length.max(facts.length());
        }
        self.length = match self.every {
            Some(every) => every,
            None if ends => length + PAUSE,
            None => length.max(3.0),
        };
        self.at += seconds;
        if self.at < self.length {
            return false;
        }
        if seconds == 0.0 {
            // It got shorter.
            self.at = self.length;
            return true;
        }
        let over = self.at % self.length.max(0.01);
        if ends || self.every.is_some() {
            (self.at, self.before) = (over, 0.0);
            return true;
        }
        // It just goes on, and is as full as it gets.
        self.at = over;
        self.before = length;
        false
    }
}

/// Where an emitter stands.
fn place(world: &World, e: Entity) -> Option<Vec3> {
    let flat = world.get::<d2::Transform>(e).map(|at| solid(at.position));
    flat.or_else(|| Some(world.get::<d3::Transform>(e)?.position))
}

/// Why an emitter never shows anything.
fn never(f: &Facts) -> Option<&'static str> {
    if f.size <= 0.0 {
        Some("its particles have no size")
    } else if f.alpha <= 0.0 {
        Some("its colors are all transparent")
    } else if f.most == 0 {
        Some("its limit is 0 particles")
    } else {
        None
    }
}

/// Why nothing is there at this moment.
fn not_now(facts: &[(Id, Facts)], at: f32) -> Option<String> {
    if facts.iter().all(|(_, f)| f.rate <= 0.0 && f.burst == 0) {
        return Some("Rate and burst are 0: it starts only from code".into());
    }
    let first = facts.iter().map(|(_, f)| f.delay).fold(f32::MAX, f32::min);
    if at < first {
        return Some(format!("It begins after {first:.1} s"));
    }
    None
}
