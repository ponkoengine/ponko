//! Playing tweens: what is on an entity, and what a tick or a frame moves on.

use ponko_ecs::{Component, Entity, With, Without, World};
use serde::{Deserialize, Serialize};

use super::property::{between, read, write};
use super::{Callback, Change, Setter, Step, Tween, TweenValue, WorldTweens};
use crate::ctx::Ctx;
use crate::gfx::Graphics;
use crate::time::RealTime;

/// The tweens that play on an entity, there while there are any. Put them
/// there with [`WorldTweens::tween`].
///
/// Reflected as `Tweens`, so saves hold them half way, and a scene or a
/// prefab can say what moves by itself:
///
/// ```
/// use ponko::prelude::*;
/// use ponko::tween::Tweens;
///
/// let sway = json!({ "playing": [{ "tween": {
///     "steps": [{ "change": "rotation", "from": -0.2, "to": 0.2, "seconds": 1.5, "ease": "in_out" }],
///     "there_and_back": true,
///     "times": 0
/// } }] });
/// let mut world = Game::new("t", 1, 1).run_headless_with(90, |ctx| {
///     let lamp = ctx.world.spawn((d2::Transform::default(),));
///     ctx.world.set_json(lamp, "Tweens", sway).unwrap();
/// });
/// let turned = world.query::<&d2::Transform>().iter().next().unwrap().rotation;
/// assert!((turned - 0.2).abs() < 1e-3, "{turned}");
/// ```
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Component)]
pub struct Tweens {
    /// The tweens on their way, each with how far it is.
    playing: Vec<Playing>,
}

/// One tween on its way.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Playing {
    tween: Tween,
    /// Seconds since it started.
    #[serde(default)]
    time: f64,
    /// Where each step started, once it did.
    #[serde(default)]
    starts: Vec<Option<TweenValue>>,
    /// Where in the tween it was last shown: a value that stays the same is
    /// written once, so the game may change it meanwhile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shown: Option<f32>,
    /// The number a [sequence](crate::sequence) knows it by; 0 for others.
    #[serde(skip)]
    number: u64,
    /// Its sequence is paused.
    #[serde(skip)]
    held: bool,
}

/// A [`Tween`] came to its end: an event.
///
/// One that was [stopped](WorldTweens::stop_tween), whose entity is gone, or
/// that lost all it was moving to another tween, doesn't send it.
///
/// ```
/// use ponko::prelude::*;
///
/// fn after_tweens(ctx: &mut Ctx) {
///     let ended: Vec<TweenDone> = ctx.events.read::<TweenDone>().to_vec();
///     for done in ended {
///         if done.name == "open" {
///             println!("{:?} is open", done.entity);
///         }
///     }
/// }
/// # Game::new("t", 1, 1).sim_system(after_tweens).run_headless(1);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TweenDone {
    /// Where it played. Gone already if the tween despawned it.
    pub entity: Entity,
    /// The tween's [`name`](Tween::named); empty without one.
    pub name: String,
}

/// What to do once an entity's tweens are back in their place.
enum After {
    Set(Setter, TweenValue),
    End {
        name: String,
        then: Option<Callback>,
        despawn: bool,
    },
}

impl Tween {
    fn round(&self) -> f64 {
        f64::from(self.length()) * if self.there_and_back { 2.0 } else { 1.0 }
    }

    /// Where in its steps it is `time` seconds after its start, and whether
    /// that is the end.
    fn place(&self, time: f64) -> (f32, bool) {
        let (length, round) = (self.length(), self.round());
        let times = if round <= 0.0 { 1 } else { self.times.0 };
        // A tick that ends a hair before the end is the end.
        if time == f64::INFINITY || (times > 0 && time + 1e-4 >= round * f64::from(times)) {
            return (if self.there_and_back { 0.0 } else { length }, true);
        }
        let at = (time - (time / round).floor() * round) as f32;
        (if at > length { 2.0 * length - at } else { at.max(0.0) }, false)
    }

    /// The step that says what the thing step `first` changes is at `at`,
    /// and how much of its time is behind it. `None` before it starts.
    fn showing(&self, first: usize, at: f32) -> (usize, Option<f32>) {
        let change = &self.steps[first].change;
        let same = |s: &Step| std::ptr::eq(s, &self.steps[first]) || s.change == *change;
        let started = self.steps.partition_point(|s| s.at <= at);
        match self.steps[..started].iter().rposition(same) {
            Some(i) => {
                let step = &self.steps[i];
                let gone = if step.seconds > 0.0 {
                    (at - step.at) / step.seconds
                } else {
                    1.0
                };
                (i, Some(gone.min(1.0)))
            }
            None => (first, None),
        }
    }
}

impl Playing {
    fn new(tween: Tween) -> Self {
        Self {
            starts: vec![None; tween.steps.len()],
            tween,
            ..Self::default()
        }
    }

    /// What step `i` is after `gone` of its time.
    fn value(&self, i: usize, gone: Option<f32>) -> Option<TweenValue> {
        let step = &self.tween.steps[i];
        let start = self.starts[i].or(step.from)?;
        Some(gone.map_or(start, |t| between(step, start, step.ease.at(t))))
    }

    /// Notes where the steps that have begun `at` seconds in start from.
    fn begin_steps(&mut self, world: &mut World, gfx: &Graphics, e: Entity, at: f32) {
        // A file may say anything.
        if self.starts.len() != self.tween.steps.len() {
            self.starts.resize(self.tween.steps.len(), None);
            self.tween.steps.sort_by(|a, b| a.at.total_cmp(&b.at));
        }
        for i in 0..self.tween.steps.len() {
            let step = &self.tween.steps[i];
            if step.at > at || self.starts[i].is_some() {
                continue;
            }
            // Where the one before it took the same thing, or where it is.
            let before = self.tween.steps[..i].iter().rposition(|s| s.change == step.change);
            let start = match (step.from, before) {
                (Some(from), _) => Ok(from),
                (None, Some(before)) => {
                    let s = &self.tween.steps[before];
                    let gone = if s.seconds > 0.0 {
                        ((step.at - s.at) / s.seconds).min(1.0)
                    } else {
                        1.0
                    };
                    self.value(before, Some(gone)).ok_or_else(String::new)
                }
                (None, None) => read(world, gfx, e, &step.change),
            };
            match start {
                Ok(start) => self.starts[i] = Some(start),
                Err(why) => {
                    if !why.is_empty() {
                        ponko_base::say!(Warn, "a tween can't change {} of {e:?}: {why}", step.change);
                    }
                    self.tween.steps[i].change = Change::Wait;
                    self.starts[i] = Some(0.0.into());
                }
            }
        }
    }

    /// Goes on by `dt`, and says whether it ended.
    fn advance(&mut self, world: &mut World, gfx: &mut Graphics, e: Entity, dt: f64, after: &mut Vec<After>) -> bool {
        self.time += dt;
        let (at, ended) = self.tween.place(self.time);
        let whole = ended || self.time >= f64::from(self.tween.length());
        self.begin_steps(world, gfx, e, if whole { f32::INFINITY } else { at });
        let last = self.shown.replace(at);
        self.show(world, gfx, e, last, after);
        ended
    }

    /// Writes what changed since it was at `last`.
    fn show(&self, world: &mut World, gfx: &mut Graphics, e: Entity, last: Option<f32>, after: &mut Vec<After>) {
        let Some(at) = self.shown else { return };
        let steps = &self.tween.steps;
        for (first, step) in steps.iter().enumerate() {
            if step.change == Change::Wait || steps[..first].iter().any(|s| s.change == step.change) {
                continue;
            }
            let now = self.tween.showing(first, at);
            if last.is_some_and(|last| self.tween.showing(first, last) == now) {
                continue;
            }
            let Some(value) = self.value(now.0, now.1) else {
                continue;
            };
            if let Change::Call(set) = &step.change {
                after.push(After::Set(set.clone(), value));
            } else if let Err(why) = write(world, Some(&mut *gfx), e, &step.change, value) {
                ponko_base::say!(Warn, "a tween can't change {} of {e:?}: {why}", step.change);
            }
        }
    }

    /// Leaves what `next` changes to it. Whether anything is left of this
    /// one.
    fn give_way(&mut self, next: &Tween) -> bool {
        let mut lost = false;
        for step in &mut self.tween.steps {
            if step.change != Change::Wait && next.steps.iter().any(|s| s.change == step.change) {
                step.change = Change::Wait; // the rest keeps its time
                lost = true;
            }
        }
        !lost || self.tween.steps.iter().any(|s| s.change != Change::Wait)
    }
}

impl std::fmt::Display for Change {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Wait | Self::Call(_) => write!(f, "a value"),
            Self::Position => write!(f, "the position"),
            Self::Rotation => write!(f, "the rotation"),
            Self::Scale => write!(f, "the scale"),
            Self::Color => write!(f, "the color"),
            Self::Alpha => write!(f, "the alpha"),
            Self::Field(path) => write!(f, "{path}"),
            #[cfg(feature = "3d")]
            Self::Material(field) => write!(f, "the material's {field}"),
        }
    }
}

impl WorldTweens for World {
    fn tween(&mut self, e: Entity, tween: Tween) {
        play_numbered(self, e, tween, 0);
    }

    fn stop_tween(&mut self, e: Entity, name: &str) {
        if let Some(on_it) = self.get_mut::<Tweens>(e) {
            on_it.playing.retain(|p| p.tween.name != name);
            if on_it.playing.is_empty() {
                self.remove::<Tweens>(e);
            }
        }
    }

    fn stop_tweens(&mut self, e: Entity) {
        self.remove::<Tweens>(e);
    }

    fn is_tweening(&self, e: Entity) -> bool {
        self.has::<Tweens>(e)
    }
}

/// Plays `tween` on `e` under a number.
pub(crate) fn play_numbered(world: &mut World, e: Entity, tween: Tween, number: u64) {
    if !world.is_alive(e) {
        return;
    }
    let moves = |s: &Step| matches!(s.change, Change::Position | Change::Rotation | Change::Scale);
    if tween.steps.iter().any(moves) {
        draw_smoothly(world, e);
    }
    let mut on_it = world.remove::<Tweens>(e).unwrap_or_default();
    on_it.playing.retain_mut(|p| p.give_way(&tween));
    // What says where it starts is there at once, not a tick later.
    for (i, step) in tween.steps.iter().enumerate() {
        if let Some(from) = step.from
            && !tween.steps[..i].iter().any(|s| s.change == step.change)
        {
            let _ = write(world, None, e, &step.change, from); // the first tick says why not
        }
    }
    on_it.playing.push(Playing {
        number,
        ..Playing::new(tween)
    });
    world.insert(e, on_it);
}

/// Whether the tween with that number still plays on `e`.
pub(crate) fn plays_numbered(world: &World, e: Entity, number: u64) -> bool {
    world
        .get::<Tweens>(e)
        .is_some_and(|t| t.playing.iter().any(|p| p.number == number))
}

/// Stops the one with that number, where it is.
pub(crate) fn stop_numbered(world: &mut World, e: Entity, number: u64) {
    if let Some(on_it) = world.get_mut::<Tweens>(e) {
        on_it.playing.retain(|p| p.number != number);
        if on_it.playing.is_empty() {
            world.remove::<Tweens>(e);
        }
    }
}

/// Holds the one with that number, or lets it go on.
pub(crate) fn hold_numbered(world: &mut World, e: Entity, number: u64, held: bool) {
    let on_it = world.get_mut::<Tweens>(e).into_iter().flat_map(|t| &mut t.playing);
    for playing in on_it.filter(|p| p.number == number) {
        playing.held = held;
    }
}

/// Brings the one with that number to its end at once.
pub(crate) fn finish_numbered(ctx: &mut Ctx, e: Entity, number: u64) {
    if plays_numbered(&ctx.world, e, number) {
        hold_numbered(&mut ctx.world, e, number, false);
        advance(ctx, vec![e], f64::INFINITY, Some(number));
    }
}

/// Frames draw `e` between its two last ticks, unless something else sees to
/// that.
pub(crate) fn draw_smoothly(world: &mut World, e: Entity) {
    if !world.has::<crate::smooth::SmoothMotion>(e) && !world.has::<RealTime>(e) && !is_body(world, e) {
        world.insert(e, crate::smooth::SmoothMotion);
    }
}

/// Whether physics draws `e` smoothly.
fn is_body(world: &World, e: Entity) -> bool {
    let _ = (world, e);
    let mut body = false;
    #[cfg(feature = "physics")]
    {
        body |= world.has::<crate::d2::RigidBody>(e);
    }
    #[cfg(feature = "physics3d")]
    {
        body |= world.has::<crate::d3::RigidBody>(e);
    }
    body
}

/// One tick of the tweens that follow the game's clock.
pub(crate) fn advance_tick(ctx: &mut Ctx) {
    if ctx.timers_held() {
        return;
    }
    let mut on = std::mem::take(&mut ctx.spare_tweening);
    on.extend(
        ctx.world
            .query::<Entity>()
            .filter::<(With<Tweens>, Without<RealTime>)>()
            .iter(),
    );
    let dt = ctx.time.fixed_step();
    advance(ctx, on, dt, None);
}

/// One frame of those that go on in real time.
pub(crate) fn advance_frame(ctx: &mut Ctx) {
    let mut on = std::mem::take(&mut ctx.spare_tweening);
    on.extend(
        ctx.world
            .query::<Entity>()
            .filter::<(With<Tweens>, With<RealTime>)>()
            .iter(),
    );
    let dt = f64::from(ctx.time.frame_dt());
    advance(ctx, on, dt, None);
}

/// Moves on the tweens of `on`, all of them or only the one with a number.
fn advance(ctx: &mut Ctx, mut on: Vec<Entity>, dt: f64, only: Option<u64>) {
    // By entity: what runs at the end must not depend on how the world
    // happens to store them.
    on.sort_unstable();
    let mut after = Vec::new();
    for e in on.drain(..) {
        // What ran at the end of another one's may have taken it away.
        let Some(on_it) = ctx.world.get_mut::<Tweens>(e) else {
            continue;
        };
        let mut playing = std::mem::take(&mut on_it.playing);
        let (world, gfx) = (&mut ctx.world, &mut ctx.gfx);
        playing.retain_mut(|p| {
            if p.held || only.is_some_and(|only| only != p.number) {
                return true;
            }
            let ended = p.advance(world, gfx, e, dt, &mut after);
            if ended {
                after.push(After::End {
                    name: std::mem::take(&mut p.tween.name),
                    then: p.tween.on_end.take(),
                    despawn: p.tween.then_despawn,
                });
            }
            !ended
        });
        if playing.is_empty() {
            ctx.world.remove::<Tweens>(e);
        } else if let Some(on_it) = ctx.world.get_mut::<Tweens>(e) {
            on_it.playing = playing;
        }
        for what in after.drain(..) {
            match what {
                After::Set(set, value) => (set.0)(ctx, e, value),
                After::End { name, then, despawn } => {
                    if let Some(then) = then {
                        (then.0)(ctx, e);
                    }
                    ctx.events.send(TweenDone { entity: e, name });
                    if despawn {
                        crate::timers::despawn_all(&mut ctx.world, e);
                    }
                }
            }
        }
    }
    if only.is_none() {
        ctx.spare_tweening = on;
    }
}
