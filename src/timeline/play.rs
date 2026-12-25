//! Playing timelines: what is on an entity, and what a tick or a frame moves
//! on.

use std::collections::HashMap;
use std::sync::Arc;

use ponko_ecs::{Commands, Component, Entity, With, Without, World};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::camera::ShotNow;
use super::{KeyValue, Property, Timeline, Track, TrackKind, values};
use crate::captions::Caption;
use crate::ctx::Ctx;
use crate::hierarchy::{EntityName, WorldHierarchy};
use crate::reflect::{Describe, WorldReflect};
use crate::time::RealTime;
use crate::tween::{self, Change, TweenValue};

/// Times that differ by less are the same, as in [`timers`](crate::timers).
const SAME: f64 = 1e-4;

/// The timelines of an entity, by name, and when they play by themselves.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::timeline::{PlayWhen, Timelines};
///
/// # fn f(ctx: &mut Ctx) {
/// let door = ctx.world.spawn((
///     d2::Transform::default(),
///     Timelines::new("open", "doors/open.json").with("sway", "doors/sway.json", PlayWhen::Start),
/// ));
/// ctx.world.play_timeline(door, "open");
/// # }
/// ```
///
/// In a level or a prefab:
///
/// ```json
/// { "EntityName": "Door", "Timelines": [{ "name": "open", "file": "doors/open.json", "when": "while_touched" }] }
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Component, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Timelines(pub Vec<TimelineEntry>);

/// One of the [`Timelines`] of an entity.
#[derive(Debug, Clone, Default, PartialEq, Eq, Describe, Serialize, Deserialize)]
#[serde(default)]
pub struct TimelineEntry {
    /// What [`play_timeline`](WorldTimelines::play_timeline) calls it.
    pub name: String,
    /// The file.
    #[field(asset = "timeline")]
    pub file: String,
    /// When it plays without a line of code.
    pub when: PlayWhen,
}

/// When a timeline plays by itself.
///
/// What touches is anything that walks, is pushed about or has the camera on
/// it: a character, a dynamic body, the
/// [`CameraTarget`](crate::camera::CameraTarget). The entity needs a
/// collider for it, usually a [sensor](crate::collision::CollisionStarted).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Describe, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayWhen {
    /// Only when the game says so.
    #[default]
    Asked,
    /// When the entity comes into the world.
    Start,
    /// Each time something touches it.
    Touched,
    /// Forward as something touches it, and back when nothing does any more:
    /// a sliding door.
    WhileTouched,
    /// Each time somebody [uses](crate::interact::Usable) it.
    Used,
    /// Forward when it is used, back when it is used again: a lever.
    UsedInTurn,
}

impl Timelines {
    /// One of the name `name`, for the game to play.
    #[must_use]
    pub fn new(name: impl Into<String>, file: impl Into<String>) -> Self {
        Self::default().with(name, file, PlayWhen::Asked)
    }

    /// These and one more.
    #[must_use]
    pub fn with(mut self, name: impl Into<String>, file: impl Into<String>, when: PlayWhen) -> Self {
        self.0.push(TimelineEntry {
            name: name.into(),
            file: file.into(),
            when,
        });
        self
    }

    fn file_of(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|entry| entry.name == name)
            .map(|entry| entry.file.as_str())
    }
}

/// What plays on an entity now: kept in saves, so a loaded game goes on half
/// way.
#[derive(Debug, Clone, Default, Component, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct PlayingTimelines {
    /// Those that play from the start have begun.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    started: bool,
    /// What plays, the latest last.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    playing: Vec<Playing>,
    /// How the entity stands without its timelines.
    #[serde(skip_serializing_if = "Option::is_none")]
    home: Option<Stand>,
    /// Where they last put it: once somebody else has moved it, it stands
    /// there.
    #[serde(skip_serializing_if = "Option::is_none")]
    put: Option<Stand>,
    /// The names of those that ended at their end and not at their start.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    open: Vec<String>,
    /// Who touches it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    touching: Vec<Entity>,
}

/// One timeline on its way.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Playing {
    /// As it was asked for: a name of the entity's [`Timelines`], or a file.
    name: String,
    /// Seconds since its start; not wrapped where it repeats.
    time: f64,
    /// Less than 0 goes backwards.
    speed: f32,
    /// Its first tick is behind it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    begun: bool,
    /// It starts at its end.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    from_end: bool,
    /// Which tracks a later one has taken over.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    lost: Vec<usize>,
    #[serde(skip)]
    skipping: bool,
    #[serde(skip)]
    held: bool,
    #[serde(skip)]
    bound: Option<Bound>,
}

/// A timeline with its parts found in the world.
#[derive(Debug, Clone)]
struct Bound {
    timeline: Arc<Timeline>,
    /// For each track. `None`: it isn't there.
    parts: Vec<Option<Entity>>,
    /// Who the camera stands at, for each shot of the first such track.
    cameras: Arc<[Option<Entity>]>,
    /// What each track last wrote: a value that stays the same is written
    /// once, so the game may change it meanwhile.
    shown: Vec<Option<KeyValue>>,
    sounds: Vec<Heard>,
}

/// A sound it began.
#[derive(Debug, Clone, Copy)]
enum Heard {
    Everywhere(crate::audio::Playing),
    /// From an entity of its own at the part.
    Near(Entity),
}

/// How an entity stands: in its parent's space, if it has one.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Stand {
    position: TweenValue,
    rotation: TweenValue,
    scale: TweenValue,
}

/// A timeline has come to its end: an event. One that repeats doesn't, nor
/// one that was [stopped](WorldTimelines::stop_timeline).
///
/// ```
/// use ponko::prelude::*;
///
/// fn after_scenes(ctx: &mut Ctx) {
///     for done in ctx.events.read::<TimelineDone>() {
///         println!("{} of {:?} is over, skipped: {}", done.name, done.entity, done.skipped);
///     }
/// }
/// # Game::new("t", 1, 1).sim_system(after_scenes).run_headless(1);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineDone {
    /// Whose timeline.
    pub entity: Entity,
    /// As it was asked for.
    pub name: String,
    /// It went backwards, so it ended at its start.
    pub backwards: bool,
    /// It was [skipped](WorldTimelines::skip_timeline).
    pub skipped: bool,
}

/// A timeline came by an event of its own: what the game does then is up to
/// it.
///
/// ```
/// use ponko::prelude::*;
///
/// fn doors(ctx: &mut Ctx) {
///     let opened = ctx.events.read::<TimelineEvent>().iter().filter(|e| e.name == "opened").count();
///     if opened > 0 {
///         println!("{opened} doors are open");
///     }
/// }
/// # Game::new("t", 1, 1).sim_system(doors).run_headless(1);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineEvent {
    /// Whom the track is about: the part.
    pub entity: Entity,
    /// The timeline, as it was asked for.
    pub timeline: String,
    /// The event's name.
    pub name: String,
}

/// Playing [timelines](crate::timeline) on entities.
///
/// `name` is one of the entity's [`Timelines`], or a file.
///
/// Comes in with `use ponko::prelude::*;`.
pub trait WorldTimelines {
    /// Plays `name` on `e` from its start. One that is on its way back turns
    /// round where it is.
    ///
    /// What it changes it takes over from others that play there, which go on
    /// with the rest of theirs. Does nothing if `e` is gone; the log says if
    /// there is no such timeline.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, door: Entity) {
    /// ctx.world.play_timeline(door, "open");
    /// # }
    /// ```
    fn play_timeline(&mut self, e: Entity, name: &str);

    /// Plays `name` on `e` from its end to its start: a door closes as it
    /// opened. One that is on its way turns round where it is.
    fn play_timeline_backwards(&mut self, e: Entity, name: &str);

    /// Stops `name` on `e`, where it is.
    fn stop_timeline(&mut self, e: Entity, name: &str);

    /// Brings `name` on `e` to its end in the next tick, as if everything had
    /// played: values are at their last keys and events are sent, except those
    /// that are [only for who sees them](super::EventCue::only_when_seen).
    /// Sounds and captions are left out.
    fn skip_timeline(&mut self, e: Entity, name: &str);

    /// Whether `name` plays on `e`.
    fn is_timeline_playing(&self, e: Entity, name: &str) -> bool;

    /// How many seconds from its start `name` is on `e`, while it plays.
    fn timeline_time(&self, e: Entity, name: &str) -> Option<f32>;

    /// Has `name`, which plays on `e`, go on from `seconds`. What lies between
    /// isn't played.
    fn seek_timeline(&mut self, e: Entity, name: &str, seconds: f32);

    /// How fast `name` goes on, which plays on `e`: 1 is as it was made, 0
    /// holds it, less than 0 goes backwards.
    fn set_timeline_speed(&mut self, e: Entity, name: &str, speed: f32);
}

/// [`WorldTimelines`] for systems that can't change the world directly.
///
/// Comes in with `use ponko::prelude::*;`.
pub trait CommandsTimelines {
    /// [`WorldTimelines::play_timeline`] when the commands are applied.
    fn play_timeline(&mut self, e: Entity, name: &str);
    /// [`WorldTimelines::play_timeline_backwards`] when the commands are
    /// applied.
    fn play_timeline_backwards(&mut self, e: Entity, name: &str);
}

impl CommandsTimelines for Commands {
    fn play_timeline(&mut self, e: Entity, name: &str) {
        let name = name.to_string();
        self.add(move |world: &mut World| WorldTimelines::play_timeline(world, e, &name));
    }

    fn play_timeline_backwards(&mut self, e: Entity, name: &str) {
        let name = name.to_string();
        self.add(move |world: &mut World| WorldTimelines::play_timeline_backwards(world, e, &name));
    }
}

fn find<'w>(world: &'w mut World, e: Entity, name: &str) -> Option<&'w mut Playing> {
    let on_it = world.get_mut::<PlayingTimelines>(e)?;
    on_it.playing.iter_mut().find(|p| p.name == name)
}

/// Plays `name` on `e`, forward or back.
fn play(world: &mut World, e: Entity, name: &str, back: bool) {
    if !world.is_alive(e) {
        return;
    }
    if !world.has::<PlayingTimelines>(e) {
        world.insert(e, PlayingTimelines::default());
    }
    let Some(on_it) = world.get_mut::<PlayingTimelines>(e) else {
        return;
    };
    if let Some(now) = on_it.playing.iter_mut().find(|p| p.name == name) {
        if (now.speed < 0.0) == back {
            now.time = 0.0;
            now.from_end = back;
            now.begun = false;
        }
        now.speed = if back { -now.speed.abs() } else { now.speed.abs() };
        return;
    }
    on_it.playing.push(Playing {
        name: name.to_string(),
        speed: if back { -1.0 } else { 1.0 },
        from_end: back,
        ..Playing::default()
    });
}

impl WorldTimelines for World {
    fn play_timeline(&mut self, e: Entity, name: &str) {
        play(self, e, name, false);
    }

    fn play_timeline_backwards(&mut self, e: Entity, name: &str) {
        play(self, e, name, true);
    }

    fn stop_timeline(&mut self, e: Entity, name: &str) {
        // Its sounds end with it, which only a tick can do.
        if let Some(playing) = find(self, e, name) {
            playing.name.clear();
        }
    }

    fn skip_timeline(&mut self, e: Entity, name: &str) {
        if let Some(playing) = find(self, e, name) {
            playing.skipping = true;
        }
    }

    fn is_timeline_playing(&self, e: Entity, name: &str) -> bool {
        self.timeline_time(e, name).is_some()
    }

    fn timeline_time(&self, e: Entity, name: &str) -> Option<f32> {
        let on_it = self.get::<PlayingTimelines>(e)?;
        let playing = on_it.playing.iter().find(|p| p.name == name)?;
        Some(match &playing.bound {
            Some(bound) => bound.timeline.place(playing.time),
            None => playing.time as f32,
        })
    }

    fn seek_timeline(&mut self, e: Entity, name: &str, seconds: f32) {
        if let Some(playing) = find(self, e, name) {
            playing.time = f64::from(seconds.max(0.0));
            playing.from_end = false;
        }
    }

    fn set_timeline_speed(&mut self, e: Entity, name: &str, speed: f32) {
        if let Some(playing) = find(self, e, name) {
            playing.speed = if speed.is_finite() { speed } else { 0.0 };
        }
    }
}

/// Brings `name` on `e` to its end at once.
pub(crate) fn finish(ctx: &mut Ctx, e: Entity, name: &str) {
    if let Some(playing) = find(&mut ctx.world, e, name) {
        playing.skipping = true;
        advance(ctx, vec![e], 0.0, Some(name));
    }
}

/// Holds `name` on `e` where it is, or lets it go on.
pub(crate) fn hold(world: &mut World, e: Entity, name: &str, held: bool) {
    if let Some(playing) = find(world, e, name) {
        playing.held = held;
    }
}

/// Whether `name` plays on `e` and comes to an end by itself.
pub(crate) fn plays_to_its_end(ctx: &mut Ctx, e: Entity, name: &str) -> bool {
    let file = file(&ctx.world, e, name);
    file.and_then(|file| load(ctx, &file))
        .is_some_and(|timeline| !timeline.looping)
}

/// Moves what it knows of places when the origin of the world does.
#[cfg(feature = "3d")]
pub(crate) fn shift_origin(world: &mut World, delta: glam::Vec3) {
    let on = world.query::<&mut PlayingTimelines>().include_disabled();
    on.filter::<(With<crate::d3::Transform>, Without<crate::attach::Attached3D>)>()
        .for_each(|on_it| {
            for stand in [&mut on_it.home, &mut on_it.put].into_iter().flatten() {
                stand.position = (glam::Vec3::from_value(stand.position) - delta).into();
            }
        });
}

/// The timelines that were read, by their files.
#[derive(Default)]
struct Files(HashMap<String, Option<Arc<Timeline>>>);

/// The timeline in `file`, read once and again whenever the file changes.
/// `None` if there is something wrong with it, which is said once.
pub(crate) fn load(ctx: &mut Ctx, file: &str) -> Option<Arc<Timeline>> {
    if let Some(files) = ctx.world.get_resource::<Files>()
        && let Some(known) = files.0.get(file)
    {
        return known.clone();
    }
    if ctx.world.get_resource::<Files>().is_none() {
        ctx.world.insert_resource(Files::default());
    }
    let name = file.to_string();
    let read = crate::assets::text_loader(move |world: &mut World, text: &str| {
        let timeline = Arc::new(Timeline::from_json(text)?);
        world.resource_mut::<Files>().0.insert(name.clone(), Some(timeline));
        Ok(())
    });
    if let Err(why) = ctx.assets.load_data(&mut ctx.world, file, read) {
        ponko_base::say!(Warn, "a timeline can't play: {why}");
        ctx.world.resource_mut::<Files>().0.insert(file.to_string(), None);
    }
    ctx.world.resource::<Files>().0.get(file).cloned().flatten()
}

/// Who `part` is for a timeline that plays on `root`.
pub(super) fn find_part(world: &mut World, root: Entity, part: &str) -> Option<Entity> {
    if part.is_empty() {
        return Some(root);
    }
    if let Some(anywhere) = part.strip_prefix('/') {
        let (first, below) = anywhere.split_once('/').map_or((anywhere, None), |(a, b)| (a, Some(b)));
        // The oldest one, so that it is the same in every run.
        let found = world
            .query::<(Entity, &EntityName)>()
            .iter()
            .filter(|(_, name)| name.as_str() == first)
            .map(|(e, _)| e)
            .min()?;
        return below.map_or(Some(found), |below| find_part(world, found, below));
    }
    let mut at = root;
    for name in part.split('/') {
        let named = |e: &Entity| world.get::<EntityName>(*e).is_some_and(|n| n.as_str() == name);
        // The next one below, or else any further down: a part may have been
        // put into a group since.
        at = world
            .children(at)
            .find(named)
            .or_else(|| world.descendants(at).find(named))?;
    }
    Some(at)
}

impl Bound {
    fn new(world: &mut World, root: Entity, name: &str, timeline: Arc<Timeline>) -> Self {
        let mut parts = Vec::with_capacity(timeline.tracks.len());
        let mut cameras: Option<Arc<_>> = None;
        for track in timeline.tracks.iter() {
            let found = find_part(world, root, &track.part);
            if found.is_none() && !track.muted {
                ponko_base::say!(
                    Warn,
                    "the timeline {name} goes on without its part \"{}\": nothing is called that",
                    track.part
                );
            }
            if let (Some(part), TrackKind::Value { value, .. }) = (found, &track.kind)
                && value.places()
            {
                tween::draw_smoothly(world, part);
            }
            parts.push(found.filter(|_| !track.muted));
            if let TrackKind::Shots(shots) = &track.kind
                && cameras.is_none()
                && !track.muted
            {
                let all = shots.iter().map(|shot| {
                    let from = shot.from.as_deref()?;
                    let found = find_part(world, root, from);
                    if found.is_none() {
                        ponko_base::say!(Warn, "the timeline {name} finds no camera \"{from}\"");
                    }
                    found
                });
                cameras = Some(all.collect());
            }
        }
        Self {
            shown: vec![None; timeline.tracks.len()],
            timeline,
            parts,
            cameras: cameras.unwrap_or_default(),
            sounds: Vec::new(),
        }
    }

    /// Whether every part it found is still there.
    fn holds(&self, world: &World, latest: &Arc<Timeline>) -> bool {
        Arc::ptr_eq(&self.timeline, latest) && self.parts.iter().flatten().all(|&e| world.is_alive(e))
    }
}

/// One tick of the timelines that follow the game's clock.
pub(crate) fn advance_tick(ctx: &mut Ctx) {
    if ctx.timers_held() {
        return;
    }
    listen(ctx);
    if ctx.shot.as_ref().is_some_and(|shot| !shot.real) {
        ctx.shot = None;
    }
    let mut on = std::mem::take(&mut ctx.spare_tweening);
    let all = ctx.world.query_ref::<(Entity, &PlayingTimelines)>();
    let all = all.filter::<Without<RealTime>>();
    on.extend(
        all.iter()
            .filter(|(_, on_it)| !on_it.playing.is_empty())
            .map(|(e, _)| e),
    );
    let dt = ctx.time.fixed_step();
    advance(ctx, on, dt, None);
}

/// One frame of those that go on in real time.
pub(crate) fn advance_frame(ctx: &mut Ctx) {
    if ctx.shot.as_ref().is_some_and(|shot| shot.real) {
        ctx.shot = None;
    }
    let mut on = std::mem::take(&mut ctx.spare_tweening);
    let all = ctx.world.query_ref::<(Entity, &PlayingTimelines)>();
    let all = all.filter::<With<RealTime>>();
    on.extend(
        all.iter()
            .filter(|(_, on_it)| !on_it.playing.is_empty())
            .map(|(e, _)| e),
    );
    let dt = f64::from(ctx.time.frame_dt());
    advance(ctx, on, dt, None);
}

/// Starts those that play by themselves.
pub(crate) fn listen(ctx: &mut Ctx) {
    let all = ctx.world.query_ref::<(Entity, &Timelines, Option<&PlayingTimelines>)>();
    let new = all
        .iter()
        .filter(|(.., on_it)| on_it.is_none_or(|on_it| !on_it.started));
    let mut new: Vec<(Entity, Vec<String>)> = new
        .map(|(e, all, _)| {
            let start = all.0.iter().filter(|entry| entry.when == PlayWhen::Start);
            (e, start.map(|entry| entry.name.clone()).collect())
        })
        .collect();
    new.sort_unstable_by_key(|(e, _)| *e);
    for (e, names) in new {
        if let Some(on_it) = ctx.world.get_mut::<PlayingTimelines>(e) {
            on_it.started = true;
        } else {
            let started = true;
            ctx.world.insert(
                e,
                PlayingTimelines {
                    started,
                    ..PlayingTimelines::default()
                },
            );
        }
        for name in names {
            play(&mut ctx.world, e, &name, false);
        }
    }
    #[cfg(any(feature = "physics", feature = "physics3d"))]
    touches(ctx);
    let used: Vec<Entity> = (ctx.events.read::<crate::interact::Used>().iter())
        .map(|used| used.thing)
        .collect();
    for thing in used {
        for name in of(&ctx.world, thing, PlayWhen::Used) {
            play(&mut ctx.world, thing, &name, false);
        }
        for name in of(&ctx.world, thing, PlayWhen::UsedInTurn) {
            let world = &mut ctx.world;
            let there = match world.get::<PlayingTimelines>(thing) {
                Some(on_it) => match on_it.playing.iter().find(|p| p.name == name) {
                    Some(now) => now.speed > 0.0,
                    None => on_it.open.contains(&name),
                },
                None => false,
            };
            play(world, thing, &name, there);
        }
    }
}

/// The names of the timelines of `e` that play `when`.
fn of(world: &World, e: Entity, when: PlayWhen) -> Vec<String> {
    let all = world.get::<Timelines>(e).into_iter().flat_map(|all| &all.0);
    all.filter(|entry| entry.when == when)
        .map(|entry| entry.name.clone())
        .collect()
}

/// Plays what plays when something is touched.
#[cfg(any(feature = "physics", feature = "physics3d"))]
fn touches(ctx: &mut Ctx) {
    use crate::collision::{CollisionStarted, CollisionStopped};
    if ctx
        .world
        .query::<Entity>()
        .filter::<With<Timelines>>()
        .iter()
        .next()
        .is_none()
    {
        return;
    }
    let mut met: Vec<(Entity, Entity, bool)> = Vec::new();
    let mut note = |a, b, on| met.extend([(a, b, on), (b, a, on)]);
    ctx.events
        .read::<CollisionStarted>()
        .iter()
        .for_each(|hit| note(hit.a, hit.b, true));
    ctx.events
        .read::<CollisionStopped>()
        .iter()
        .for_each(|hit| note(hit.a, hit.b, false));
    for (thing, by, on) in met {
        let waits = |entry: &TimelineEntry| matches!(entry.when, PlayWhen::Touched | PlayWhen::WhileTouched);
        if !ctx
            .world
            .get::<Timelines>(thing)
            .is_some_and(|all| all.0.iter().any(waits))
            || (on && !moves(&ctx.world, by))
        {
            continue;
        }
        let Some(on_it) = ctx.world.get_mut::<PlayingTimelines>(thing) else {
            continue;
        };
        let was = !on_it.touching.is_empty();
        on_it.touching.retain(|&e| e != by);
        if on {
            on_it.touching.push(by);
        }
        let is = !on_it.touching.is_empty();
        if on {
            for name in of(&ctx.world, thing, PlayWhen::Touched) {
                if !ctx.world.is_timeline_playing(thing, &name) {
                    play(&mut ctx.world, thing, &name, false);
                }
            }
        }
        if was != is {
            for name in of(&ctx.world, thing, PlayWhen::WhileTouched) {
                turn(&mut ctx.world, thing, &name, !is);
            }
        }
    }
    // Who is gone doesn't say that it stopped.
    let watched = ctx.world.query_ref::<(Entity, &PlayingTimelines)>();
    let left: Vec<Entity> = (watched.iter())
        .filter(|(_, on_it)| !on_it.touching.is_empty() && on_it.touching.iter().all(|&e| !ctx.world.is_alive(e)))
        .map(|(e, _)| e)
        .collect();
    for e in left {
        if let Some(on_it) = ctx.world.get_mut::<PlayingTimelines>(e) {
            on_it.touching.clear();
        }
        for name in of(&ctx.world, e, PlayWhen::WhileTouched) {
            turn(&mut ctx.world, e, &name, true);
        }
    }
}

/// Has `name` on `e` go forward or back from where it is.
#[cfg(any(feature = "physics", feature = "physics3d"))]
fn turn(world: &mut World, e: Entity, name: &str, back: bool) {
    let Some(on_it) = world.get::<PlayingTimelines>(e) else {
        return;
    };
    let there = if let Some(now) = on_it.playing.iter().find(|p| p.name == name) {
        (now.speed < 0.0) == back
    } else {
        on_it.open.iter().any(|open| open == name) != back
    };
    if !there {
        play(world, e, name, back);
    }
}

/// Whether `e` is one that touches things: it walks, is pushed or is
/// followed by the camera.
#[cfg(any(feature = "physics", feature = "physics3d"))]
fn moves(world: &World, e: Entity) -> bool {
    #[cfg(feature = "physics")]
    {
        let dynamic = |b: &crate::d2::RigidBody| b.kind == crate::collision::BodyKind::Dynamic;
        if world.has::<crate::d2::Character>(e) || world.get::<crate::d2::RigidBody>(e).is_some_and(dynamic) {
            return true;
        }
    }
    #[cfg(feature = "physics3d")]
    {
        let dynamic = |b: &crate::d3::RigidBody| b.kind == crate::collision::BodyKind::Dynamic;
        if world.has::<crate::d3::Character>(e) || world.get::<crate::d3::RigidBody>(e).is_some_and(dynamic) {
            return true;
        }
    }
    world.has::<crate::camera::CameraTarget>(e)
}

/// Moves on what plays on `on`, all of it or only `name`.
fn advance(ctx: &mut Ctx, mut on: Vec<Entity>, dt: f64, only: Option<&str>) {
    // By entity: which event comes first must not depend on how the world
    // happens to store them.
    on.sort_unstable();
    for &e in &on {
        let Some(on_it) = ctx.world.get_mut::<PlayingTimelines>(e) else {
            continue;
        };
        if on_it.playing.is_empty() {
            continue;
        }
        let mut on_it = std::mem::take(on_it);
        bind(ctx, e, &mut on_it.playing);
        let mut stands = Stands {
            home: on_it.home,
            put: on_it.put,
            now: None,
        };
        let mut playing = std::mem::take(&mut on_it.playing);
        playing.retain_mut(|p| {
            if p.held || only.is_some_and(|only| only != p.name) {
                return true;
            }
            let ended = go_on(ctx, e, p, dt, &mut stands);
            if ended {
                on_it.open.retain(|name| *name != p.name);
                if p.speed >= 0.0 {
                    on_it.open.push(p.name.clone());
                }
                ctx.events.send(TimelineDone {
                    entity: e,
                    backwards: p.speed < 0.0,
                    skipped: p.skipping,
                    name: std::mem::take(&mut p.name),
                });
            }
            !ended
        });
        (on_it.home, on_it.put) = (stands.home, stands.put);
        // A track may have begun one on this very entity.
        if let Some(begun) = ctx.world.get_mut::<PlayingTimelines>(e) {
            playing.append(&mut begun.playing);
            on_it.playing = playing;
            *begun = on_it;
        }
    }
    on.clear();
    ctx.spare_tweening = on;
}

/// Finds the files and the parts of what plays on `e`, and drops what can't
/// play or was stopped.
fn bind(ctx: &mut Ctx, e: Entity, playing: &mut Vec<Playing>) {
    let mut i = 0;
    while i < playing.len() {
        let now = &mut playing[i];
        if now.name.is_empty() {
            let gone = playing.remove(i);
            end_sounds(ctx, gone.bound.map(|b| b.sounds).unwrap_or_default());
            ctx.hush(e);
            continue;
        }
        let Some(timeline) = file(&ctx.world, e, &now.name).and_then(|file| load(ctx, &file)) else {
            playing.remove(i);
            continue;
        };
        if !now.bound.as_ref().is_some_and(|b| b.holds(&ctx.world, &timeline)) {
            let fresh = now.bound.is_none();
            if now.from_end {
                now.time = f64::from(timeline.seconds);
                now.from_end = false;
            }
            let sounds = now.bound.take().map(|b| b.sounds).unwrap_or_default();
            let mut bound = Bound::new(&mut ctx.world, e, &now.name, timeline);
            bound.sounds = sounds;
            now.bound = Some(bound);
            if fresh {
                let (before, now) = playing.split_at_mut(i);
                before.iter_mut().for_each(|p| p.give_way(&now[0]));
            }
        } else if now.from_end {
            now.time = f64::from(timeline.seconds);
            now.from_end = false;
        }
        i += 1;
    }
    // One that has nothing left to do ends without a word.
    playing.retain(|p| !p.is_idle());
}

/// Which file `name` means on `e`; says if there is none.
fn file(world: &World, e: Entity, name: &str) -> Option<String> {
    let all = world.get::<Timelines>(e);
    if let Some(file) = all.and_then(|all| all.file_of(name)) {
        if file.is_empty() {
            ponko_base::say!(Warn, "the timeline \"{name}\" of {e:?} has no file");
            return None;
        }
        return Some(file.to_string());
    }
    if name.contains('.') {
        return Some(name.to_string());
    }
    let names: Vec<&str> = all
        .into_iter()
        .flat_map(|all| &all.0)
        .map(|entry| entry.name.as_str())
        .collect();
    let near = ponko_base::suggest::suggestions(name, &names);
    let hint = match near.first() {
        Some(near) => format!("; did you mean \"{near}\"?"),
        None if names.is_empty() => ": it has no `Timelines`".to_string(),
        None => format!(", only \"{}\"", names.join("\", \"")),
    };
    ponko_base::say!(Warn, "{e:?} has no timeline \"{name}\"{hint}");
    None
}

impl Playing {
    /// Leaves what `next` changes to it.
    fn give_way(&mut self, next: &Self) {
        let (Some(mine), Some(new)) = (&self.bound, &next.bound) else {
            return;
        };
        for (i, track) in mine.timeline.tracks.iter().enumerate() {
            let TrackKind::Value { value, .. } = &track.kind else {
                continue;
            };
            let same = |(other, part): (&Track, &Option<Entity>)| {
                part.is_some()
                    && *part == mine.parts[i]
                    && matches!(&other.kind, TrackKind::Value { value: theirs, .. } if theirs == value)
            };
            if new.timeline.tracks.iter().zip(&new.parts).any(same) && !self.lost.contains(&i) {
                self.lost.push(i);
            }
        }
    }

    /// Whether others have taken over all it did.
    fn is_idle(&self) -> bool {
        let Some(bound) = &self.bound else { return true };
        !self.lost.is_empty() && self.lost.len() == bound.timeline.tracks.len()
    }
}

/// Where the entity stands while its timelines are asked.
struct Stands {
    home: Option<Stand>,
    put: Option<Stand>,
    /// Whether that was looked at in this tick.
    now: Option<Stand>,
}

/// Something that begins at a moment.
struct Cue {
    /// In the order of the tick.
    after: f64,
    track: usize,
    index: usize,
}

/// Moves one timeline on by `dt` of the game, and says whether it ended.
fn go_on(ctx: &mut Ctx, e: Entity, p: &mut Playing, dt: f64, stands: &mut Stands) -> bool {
    let Some(mut bound) = p.bound.take() else { return true };
    let timeline = Arc::clone(&bound.timeline);
    let length = f64::from(timeline.seconds);
    let back = p.speed < 0.0;
    let from = p.time;
    let goal = if back { 0.0 } else { length };
    let looping = timeline.looping && length > 0.0;
    let mut to = from + dt * f64::from(p.speed);
    // A tick that ends a hair before the end is the end.
    let over = p.skipping
        || (!looping
            && if back {
                to <= SAME
            } else {
                p.speed > 0.0 && to + SAME >= length
            });
    if over {
        to = goal;
    }
    p.time = to;
    let first = !std::mem::replace(&mut p.begun, true);
    show(ctx, e, &mut bound, &p.lost, timeline.place(to), stands);

    let mut cues = Vec::new();
    for (track, on) in timeline.tracks.iter().enumerate() {
        if matches!(on.kind, TrackKind::Value { .. } | TrackKind::Shots(_)) || bound.parts[track].is_none() {
            continue;
        }
        for (index, at) in on.times().into_iter().enumerate() {
            let at = f64::from(at);
            let at = if looping {
                // The first time it comes round after `from`.
                let round = if first {
                    let rounds = (from - at) / length;
                    if back { rounds.floor() } else { rounds.ceil() }
                } else if back {
                    ((from - SAME - at) / length).ceil() - 1.0
                } else {
                    ((from + SAME - at) / length).floor() + 1.0
                };
                at + round * length
            } else {
                at.min(length)
            };
            let after = if back { from - at } else { at - from };
            // What a tick ends a hair before belongs to it.
            let whole = (to - from).abs() + SAME;
            if (after > SAME || (first && after >= 0.0)) && after <= whole {
                cues.push(Cue { after, track, index });
            }
        }
    }
    cues.sort_by(|a, b| a.after.total_cmp(&b.after));
    for cue in cues {
        if let Some(part) = bound.parts[cue.track] {
            begin(ctx, e, p, &mut bound, &timeline.tracks[cue.track].kind, cue.index, part);
        }
    }
    if p.skipping {
        end_sounds(ctx, std::mem::take(&mut bound.sounds));
        ctx.hush(e);
    }
    let shots = timeline
        .tracks
        .iter()
        .position(|t| matches!(t.kind, TrackKind::Shots(_)) && !t.muted);
    if let (false, Some(track)) = (over, shots) {
        ctx.shot = Some(ShotNow {
            timeline,
            track,
            cameras: Arc::clone(&bound.cameras),
            time: to,
            step: dt * f64::from(p.speed),
            real: ctx.world.has::<RealTime>(e),
        });
    }
    if !over {
        p.bound = Some(bound);
    }
    over
}

/// Puts everything where it is at `time`.
fn show(ctx: &mut Ctx, e: Entity, bound: &mut Bound, lost: &[usize], time: f32, stands: &mut Stands) {
    // Fields of one component are written together: each time costs as much
    // as the whole component.
    let mut fields: Vec<(Entity, &str, String, KeyValue)> = Vec::new();
    let timeline = Arc::clone(&bound.timeline);
    for (i, track) in timeline.tracks.iter().enumerate() {
        let (TrackKind::Value { value, keys }, Some(part)) = (&track.kind, bound.parts[i]) else {
            continue;
        };
        if lost.contains(&i) {
            continue;
        }
        let Some(now) = values::at(keys, time, *value == Property::Rotation) else {
            continue;
        };
        if bound.shown[i].as_ref() == Some(&now) {
            continue;
        }
        bound.shown[i] = Some(now.clone());
        let wrong = match (value, &now) {
            (Property::Shown, KeyValue::Other(Value::Bool(shown))) => {
                ctx.world.set_hidden(part, !shown);
                Ok(())
            }
            (Property::On, KeyValue::Other(Value::Bool(on))) => {
                ctx.world.set_disabled(part, !on);
                Ok(())
            }
            (Property::Shown | Property::On, _) => Err("it needs `true` or `false`".to_string()),
            (Property::Field(path), _) => match tween::split(path) {
                Ok((component, field)) => {
                    fields.push((part, component, field, now));
                    Ok(())
                }
                Err(why) => Err(why),
            },
            (_, KeyValue::Other(_)) => Err("it needs numbers".to_string()),
            (value, KeyValue::Numbers(now)) => {
                if part == e && value.places() {
                    stands.write(ctx, e, value, *now);
                    Ok(())
                } else {
                    write(ctx, part, value, *now)
                }
            }
        };
        if let Err(why) = wrong {
            ponko_base::say!(Warn, "a timeline can't change {value} of {part:?}: {why}");
        }
    }
    let mut at = 0;
    fields.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    while let Some((part, component, ..)) = fields.get(at) {
        let many = fields[at..]
            .iter()
            .take_while(|f| f.0 == *part && f.1 == *component)
            .count();
        if let Err(why) = write_fields(&mut ctx.world, *part, component, &fields[at..at + many]) {
            ponko_base::say!(Warn, "a timeline can't change {component} of {part:?}: {why}");
        }
        at += many;
    }
}

fn write(ctx: &mut Ctx, part: Entity, value: &Property, now: TweenValue) -> Result<(), String> {
    match value.change() {
        Some(change) => tween::write(&mut ctx.world, Some(&mut ctx.gfx), part, &change, now),
        None => Err("this game is built without the `3d` feature".into()),
    }
}

/// Writes `fields`, all of `component`.
fn write_fields(
    world: &mut World,
    part: Entity,
    component: &str,
    fields: &[(Entity, &str, String, KeyValue)],
) -> Result<(), String> {
    let (name, mut json) = tween::component_json(world, part, component)?;
    for (_, _, field, now) in fields {
        let place = json
            .pointer_mut(field)
            .ok_or_else(|| format!("it has no `{}`", field[1..].replace('/', ".")))?;
        match now {
            KeyValue::Numbers(numbers) => tween::put_numbers(place, *numbers),
            KeyValue::Other(other) => place.clone_from(other),
        }
    }
    world.set_json(part, &name, json).map_err(|e| e.to_string())
}

impl Stand {
    fn of(world: &World, e: Entity) -> Option<Self> {
        Some(Self {
            position: tween::read_transform(world, e, &Change::Position)?,
            rotation: tween::read_transform(world, e, &Change::Rotation)?,
            scale: tween::read_transform(world, e, &Change::Scale)?,
        })
    }

    /// `now` of `value`, as something that hangs off this would stand.
    fn seen_from(&self, value: &Property, now: TweenValue) -> TweenValue {
        use glam::{Vec2, Vec3};
        match value {
            Property::Position if self.position.numbers().len() == 3 => {
                let (at, scale) = (Vec3::from_value(self.position), Vec3::from_value(self.scale));
                (at + self.rotation.quat() * (scale * Vec3::from_value(now))).into()
            }
            Property::Position => {
                let (at, scale) = (Vec2::from_value(self.position), Vec2::from_value(self.scale));
                let turn = Vec2::from_angle(self.rotation.numbers()[0]);
                (at + turn.rotate(scale * Vec2::from_value(now))).into()
            }
            Property::Rotation if self.rotation.numbers().len() == 4 => {
                (self.rotation.quat() * now.quat()).normalize().into()
            }
            Property::Rotation => (self.rotation.numbers()[0] + now.numbers()[0]).into(),
            _ => {
                let part = |i: usize| now.numbers().get(i).or(now.numbers().first()).copied().unwrap_or(1.0);
                let all = self.scale.numbers().iter().enumerate().map(|(i, s)| s * part(i));
                TweenValue::of(&all.collect::<smallvec::SmallVec<[f32; 4]>>())
            }
        }
    }
}

use crate::tween::Tweened as _;

impl Stands {
    /// Puts `e` itself where `value` says, from where it stands.
    fn write(&mut self, ctx: &mut Ctx, e: Entity, value: &Property, now: TweenValue) {
        if self.now.is_none() {
            self.now = Stand::of(&ctx.world, e);
            if self.home.is_none() || self.put != self.now {
                self.home = self.now;
            }
        }
        let Some(home) = self.home else {
            ponko_base::say!(Warn, "a timeline can't change {value} of {e:?}: it has no Transform");
            return;
        };
        if let Err(why) = write(ctx, e, value, home.seen_from(value, now)) {
            ponko_base::say!(Warn, "a timeline can't change {value} of {e:?}: {why}");
        }
        self.put = Stand::of(&ctx.world, e);
    }
}

/// Begins what a track has at `index`.
fn begin(ctx: &mut Ctx, e: Entity, p: &Playing, bound: &mut Bound, kind: &TrackKind, index: usize, part: Entity) {
    match kind {
        TrackKind::Value { .. } | TrackKind::Shots(_) => {}
        TrackKind::Sounds(sounds) => {
            if !p.skipping {
                let cue = &sounds[index];
                bound.sounds.retain(|heard| match heard {
                    Heard::Everywhere(playing) => ctx.audio.is_playing(*playing),
                    Heard::Near(source) => ctx.world.is_alive(*source),
                });
                match ctx.audio.try_load_sound(&cue.file) {
                    Ok(sound) => bound.sounds.push(play_sound(ctx, part, cue, sound)),
                    Err(why) => ponko_base::say!(Warn, "the timeline {} goes on without {}: {why}", p.name, cue.file),
                }
            }
        }
        TrackKind::Clips(clips) => {
            let cue = &clips[index];
            if !play_clip(&mut ctx.world, part, &cue.clip, cue.once) {
                ponko_base::say!(
                    Warn,
                    "the timeline {} can't play \"{}\" on {part:?}: it has no clips of that name",
                    p.name,
                    cue.clip
                );
            }
        }
        TrackKind::Events(events) => {
            let cue = &events[index];
            if !(p.skipping && cue.only_when_seen) {
                ctx.events.send(TimelineEvent {
                    entity: part,
                    timeline: p.name.clone(),
                    name: cue.name.clone(),
                });
            }
        }
        TrackKind::Captions(captions) => {
            if !p.skipping {
                let cue = &captions[index];
                let mut line = Caption::new(&cue.text).timed(cue.seconds, cue.always, e);
                if !cue.speaker.is_empty() {
                    line = line.speaker(&cue.speaker);
                }
                ctx.caption_line(None, line);
            }
        }
        TrackKind::Timelines(timelines) => {
            let name = &timelines[index].play;
            play(&mut ctx.world, part, name, false);
            if p.skipping {
                // In the next tick: one that begins itself again never ends.
                ctx.world.skip_timeline(part, name);
            }
        }
    }
}

fn play_sound(ctx: &mut Ctx, part: Entity, cue: &super::SoundCue, sound: crate::audio::Sound) -> Heard {
    let Some(within) = cue.within else {
        let params = crate::audio::SoundParams::default().with_volume(cue.volume);
        return Heard::Everywhere(ctx.audio.play_ex(sound, params));
    };
    let life = crate::timers::Lifetime::seconds(sound.seconds() + 0.2);
    #[cfg(feature = "3d")]
    if let Some(at) = ctx.world.get::<crate::d3::Transform>(part).copied() {
        let mut settings = crate::d3::AudioSettings::default();
        settings.sound.volume = cue.volume;
        settings.max_distance = within;
        let source = crate::d3::AudioSource::new(sound, settings);
        let on = crate::attach::Attached3D::to(part);
        return Heard::Near(ctx.world.spawn((at, source, on, life)));
    }
    let at = ctx.world.get::<crate::d2::Transform>(part).copied().unwrap_or_default();
    let source = crate::d2::AudioSource::new(sound)
        .volume(cue.volume)
        .range(within * 0.1, within);
    let on = crate::attach::Attached::to(part);
    Heard::Near(ctx.world.spawn((at, source, on, life)))
}

fn end_sounds(ctx: &mut Ctx, sounds: Vec<Heard>) {
    for heard in sounds {
        match heard {
            Heard::Everywhere(playing) => ctx.audio.stop(playing),
            Heard::Near(source) => {
                if ctx.world.is_alive(source) {
                    ctx.world.despawn(source);
                }
            }
        }
    }
}

/// Plays clip `name` of whatever animates `part`. Whether there is one.
fn play_clip(world: &mut World, part: Entity, name: &str, once: bool) -> bool {
    #[cfg(feature = "3d")]
    if let Some(animator) = world.get_mut::<crate::anim::CharacterAnimator>(part) {
        // It says itself if it has no such clip, once its file is there.
        if once {
            let _ = animator.play_once(name);
        } else {
            animator.play(name);
        }
        return true;
    }
    if let Some(animator) = world.get_mut::<crate::sheet::SpriteAnimator>(part) {
        animator.play(name);
        return true;
    }
    if let Some(skeleton) = world.get_mut::<crate::skeleton2d::Skeleton>(part) {
        return if once {
            skeleton.play_once(name)
        } else {
            skeleton.play(name)
        };
    }
    false
}
