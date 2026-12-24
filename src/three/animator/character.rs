//! Clips played by name: `CharacterAnimator`, a front over the animators
//! (`Animator` for what loops, an `AnimationLayer` for each clip played once).
use std::sync::{Arc, Mutex, PoisonError};

use ponko_ecs::{Component, Entity, HookWorld};
use serde::{Deserialize, Serialize};

use super::{AnimationGraph, AnimationLayer, AnimationState, Animator, JointMask, MAX_EVENTS, Motion, RootMotion};
use crate::anim::graph::{AnimationEvent, AnimationParameter, ParamId, StateId};
use crate::error::{Error, ErrorKind, OrPanic};
use crate::gfx::Graphics;
use crate::three::pose::Joints;
use crate::three::{AnimationClip, Mesh, Model, Skeleton};

/// Seconds a change of clips takes, unless [`CharacterAnimator::with_fade`]
/// says otherwise.
const FADE: f32 = 0.15;

/// Names a library reports as unknown; after that it is quiet.
const MOST_TOLD: usize = 64;

/// Plays the clips of a glTF character by their names: one that loops, and
/// over it others that play once and give way again. It is what most
/// characters need; [`Animator`] and its graph are for the hero with twelve
/// moves.
///
/// Spawn what [`load_character`](Graphics::load_character) returns: the
/// entity gets the [`Model`] and the [`Skeleton`] of the file too, if it has
/// none of its own.
///
/// ```no_run
/// use ponko::anim::CharacterAnimator;
/// use ponko::prelude::*;
///
/// #[derive(Component)]
/// struct Villager { speed: f32 }
///
/// fn setup(ctx: &mut Ctx) {
///     let villager = ctx.gfx.load_character("models/villager.glb");
///     ctx.world.spawn((d3::Transform::default(), villager, Villager { speed: 0.0 }));
/// }
///
/// fn animate(ctx: &mut Ctx) {
///     let waves = ctx.input.key_pressed(Key::E);
///     ctx.world.query::<(&Villager, &mut CharacterAnimator)>().for_each(|(v, anim)| {
///         // Every tick, without checking what plays already.
///         anim.play(if v.speed > 0.4 { "walk" } else { "idle" });
///         anim.match_speed("walk", v.speed, 1.6); // made for 1.6 m/s: the feet don't slide
///         if waves {
///             anim.play_once("wave").only("spine"); // the legs go on walking
///         }
///     });
/// }
/// # Game::new("t", 1, 1).sim_system(animate);
/// ```
///
/// # Names
///
/// A name is the clip's own or, for one an editor wrote as `Armature|walk`
/// or `walk.001`, the plain `walk`. A name no clip has is told once, with
/// the closest one there is, and the character goes on with what it did.
/// Before the first [`play`](Self::play) it plays the clip called `idle`,
/// or else the file's first.
///
/// # When it moves
///
/// The engine advances it each frame, where it advances every [`Animator`]
/// ([`Phase::Animate`](crate::game::Phase::Animate)), so inverse kinematics
/// and ragdolls work with it as they do there. Without frames
/// (`run_headless`, a server) nothing moves it; call
/// [`update`](Self::update) from a system there. In a lockstep game don't
/// let [`finished`](Self::finished) or an event decide what happens: frames
/// differ between players.
///
/// # Saves
///
/// What plays, how far it is and the speeds are plain data in saves,
/// snapshots and prefabs: `"CharacterAnimator": {"file": "models/guard.glb",
/// "play": "walk"}`. The clips come from the file, once for all characters
/// of it.
#[derive(Debug, Clone, Component, Serialize, Deserialize)]
#[serde(from = "Saved", into = "Saved")]
pub struct CharacterAnimator {
    /// The model's file, then those that only add clips.
    files: Vec<Arc<str>>,
    /// What loops, as the game named it; empty before the first `play`.
    clip: Arc<str>,
    /// Seconds into it, while `live` doesn't know better.
    time: f64,
    /// What plays over it, the latest last.
    over: Vec<Once>,
    rates: Vec<Rate>,
    events: Vec<ClipEvent>,
    fade: f32,
    root_motion: bool,
    root_delta: RootMotion,
    /// Clips that came to their end since the last tick.
    finished: Vec<Arc<str>>,
    heard: Vec<Arc<str>>,
    live: Option<Live>,
    /// The files couldn't be loaded, and the game was told.
    failed: bool,
}

/// A clip that plays once over what loops.
#[derive(Debug, Clone)]
struct Once {
    clip: Arc<str>,
    /// The joint it is limited to, with everything below.
    only: Option<Arc<str>>,
    hold: bool,
    /// Seconds into it, while it has no `playing`.
    time: f64,
    weight: f32,
    /// Gives way: stopped, or another took over.
    cut: bool,
    /// Came to its end.
    done: bool,
    playing: Option<(usize, AnimationLayer)>,
}

/// How fast a clip plays.
#[derive(Debug, Clone)]
struct Rate {
    clip: Arc<str>,
    rate: f32,
    /// Its place in the library.
    index: Option<usize>,
}

/// Something that happens at a point of a clip.
#[derive(ponko_macros::Describe, Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ClipEvent {
    /// The clip it happens in.
    clip: String,
    /// Where in the clip: 0 is its start, 1 its end.
    #[field(range = 0.0..=1.0)]
    at: f32,
    /// The name the game hears, such as `step`.
    event: String,
}

/// What plays the clips: made from the plain data and the files.
#[derive(Debug, Clone)]
struct Live {
    library: Arc<Library>,
    looping: Animator,
    /// The state the looping animator goes to.
    index: usize,
    /// Layers that were used and can be again, with their buffers.
    spare: Vec<AnimationLayer>,
}

/// The clips of a character's files, shared by all characters of them.
#[derive(Debug)]
pub(crate) struct Library {
    files: Vec<Arc<str>>,
    events: Vec<ClipEvent>,
    mesh: Mesh,
    skeleton: Skeleton,
    names: Vec<String>,
    durations: Vec<f32>,
    /// Both have a state for each clip, and a parameter for its speed.
    looping: Arc<AnimationGraph>,
    once: Arc<AnimationGraph>,
    /// The joint that carries the character through its clips.
    root: usize,
    /// Unknown names the game was told about.
    told: Mutex<Vec<String>>,
}

/// `name` without what editors put around it: `Armature|walk` is `walk`,
/// `mixamorig:Hips` is `Hips`.
fn plain(name: &str) -> &str {
    name.rsplit(['|', ':']).next().unwrap_or(name)
}

/// `name` without the number Blender gives a second one: `walk.001`.
fn unnumbered(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, n)) if n.len() == 3 && n.bytes().all(|b| b.is_ascii_digit()) => stem,
        _ => name,
    }
}

/// The place of `name` in `names`: the exact one first.
fn find<'a>(names: impl Iterator<Item = &'a str> + Clone, name: &str) -> Option<usize> {
    let place = |of: fn(&str) -> &str| names.clone().position(|n| of(n) == name);
    place(|n| n)
        .or_else(|| place(plain))
        .or_else(|| place(|n| unnumbered(plain(n))))
}

impl Library {
    fn new(
        files: &[Arc<str>],
        events: &[ClipEvent],
        mesh: Mesh,
        skeleton: Skeleton,
        clips: Vec<AnimationClip>,
    ) -> Result<Self, String> {
        let names: Vec<String> = clips.iter().map(|c| c.name().to_string()).collect();
        let mut on_clip: Vec<_> = clips.iter().map(|c| c.events().to_vec()).collect();
        for e in events {
            if !(0.0..1.0).contains(&e.at) {
                return Err(format!(
                    "the event {:?} of the clip {:?} is at {}: it must be from 0 to below 1",
                    e.event, e.clip, e.at
                ));
            }
            match find(names.iter().map(String::as_str), &e.clip) {
                Some(i) => on_clip[i].push(AnimationEvent::new(e.at, e.event.as_str())),
                None => {
                    return Err(format!(
                        "the event {:?} is on {}",
                        e.event,
                        unknown("clip", &e.clip, &names)
                    ));
                }
            }
        }
        let graph = |looping: bool| {
            let states = clips.iter().zip(&on_clip).enumerate().map(|(i, (clip, events))| {
                AnimationState::new(Motion::Clip(clip.clone()))
                    .with_looping(looping && clip.is_looping())
                    .with_speed_parameter(Some(ParamId(i)))
                    .with_events(events.clone())
            });
            let speeds = vec![AnimationParameter::Float(1.0); clips.len()];
            AnimationGraph::new(speeds, states.collect(), Vec::new(), StateId(0)).map_err(|e| e.to_string())
        };
        Ok(Self {
            looping: graph(true)?,
            once: graph(false)?,
            root: root_joint(&clips, &skeleton),
            durations: clips.iter().map(AnimationClip::duration).collect(),
            files: files.to_vec(),
            events: events.to_vec(),
            mesh,
            skeleton,
            names,
            told: Mutex::default(),
        })
    }

    fn find(&self, name: &str) -> Option<usize> {
        find(self.names.iter().map(String::as_str), name)
    }

    /// Tells the game once that nothing is called `name`.
    fn tell(&self, what: &str, name: &str, known: &[String]) {
        let mut told = self.told.lock().unwrap_or_else(PoisonError::into_inner);
        if told.len() < MOST_TOLD && !told.iter().any(|t| t == name) {
            told.push(name.to_string());
            ponko_base::say!(Warn in &self.files[0], "{}: {}", self.files[0], unknown(what, name, known));
        }
    }

    fn clip(&self, name: &str) -> Option<usize> {
        let found = self.find(name);
        if found.is_none() {
            self.tell("clip", name, &self.names);
        }
        found
    }

    /// The clip a character starts with.
    fn first(&self) -> usize {
        self.find("idle")
            .or_else(|| {
                let same = |n: &String| unnumbered(plain(n)).eq_ignore_ascii_case("idle");
                self.names.iter().position(same)
            })
            .unwrap_or(0)
    }

    /// `joint` and everything below; every joint if there is no such one.
    fn mask(&self, joints: &Joints, joint: &str) -> Option<JointMask> {
        match find(joints.iter().map(|j| j.name.as_str()), joint) {
            Some(i) => Some(JointMask::below(joints, i)),
            None => {
                let names: Vec<String> = joints.iter().map(|j| j.name.clone()).collect();
                self.tell("joint", joint, &names);
                None
            }
        }
    }
}

/// "no clip "wlak" (did you mean "walk"?); it has: idle, walk".
fn unknown(what: &str, name: &str, known: &[String]) -> String {
    let known: Vec<&str> = known.iter().map(|n| plain(n)).collect();
    let near = match crate::suggest::suggestions(name, &known).first() {
        Some(near) => format!(" (did you mean \"{near}\"?)"),
        None => String::new(),
    };
    let most = known.len().min(40);
    let more = if most < known.len() { ", ..." } else { "" };
    format!(
        "no {what} \"{name}\"{near}; there are: {}{more}",
        known[..most].join(", ")
    )
}

/// The topmost joint the clips carry along the ground.
fn root_joint(clips: &[AnimationClip], skeleton: &Skeleton) -> usize {
    let moves = |track: &crate::three::AnimationTrack| {
        let first = track.values().first().map_or((0.0, 0.0), |v| (v.x, v.z));
        let far = |v: &glam::Vec4| (v.x - first.0).abs() > 0.01 || (v.z - first.1).abs() > 0.01;
        track.values().iter().any(far)
    };
    clips
        .iter()
        .flat_map(|c| c.tracks())
        .filter(|t| t.translation.as_ref().is_some_and(moves))
        .filter_map(|t| skeleton.find(&t.name))
        .min()
        .unwrap_or(0)
}

/// Uses `layer` for clip `index` from the start.
fn rewind(layer: &mut AnimationLayer, index: usize) {
    let animator = &mut *layer.animator;
    animator.state = index;
    animator.time = 0.0;
    animator.entered = Some(0.0);
    animator.fade = None;
    animator.pending = None;
    animator.events.clear();
}

impl CharacterAnimator {
    /// A character whose files are loaded before the next frame: for a
    /// model whose clips are in other files
    /// ([`with_clips`](Self::with_clips)).
    /// [`load_character`](Graphics::load_character) loads at once and says
    /// where something is missing.
    ///
    /// ```
    /// use ponko::anim::CharacterAnimator;
    /// let guard = CharacterAnimator::new("models/guard.glb").with_clips("models/common_moves.glb");
    /// ```
    #[must_use]
    pub fn new(file: impl Into<Arc<str>>) -> Self {
        Self {
            files: vec![file.into()],
            clip: "".into(),
            time: 0.0,
            over: Vec::new(),
            rates: Vec::new(),
            events: Vec::new(),
            fade: FADE,
            root_motion: false,
            root_delta: RootMotion::default(),
            finished: Vec::new(),
            heard: Vec::new(),
            live: None,
            failed: false,
        }
    }

    /// [`add_clips`](Self::add_clips) while building it.
    #[must_use]
    pub fn with_clips(mut self, file: impl Into<Arc<str>>) -> Self {
        self.add_clips(file);
        self
    }

    /// Also plays the clips of another file, made for joints of the same
    /// names. Where two files have a clip of one name, the first file's
    /// plays.
    pub fn add_clips(&mut self, file: impl Into<Arc<str>>) {
        let file = file.into();
        if !self.files.contains(&file) {
            self.files.push(file);
            self.reload();
        }
    }

    /// Seconds a change of clips takes; 0.15 without it, 0 is at once.
    #[must_use]
    pub fn with_fade(mut self, seconds: f32) -> Self {
        self.set_fade(seconds);
        self
    }

    /// Changes how long the next changes of clips take.
    pub fn set_fade(&mut self, seconds: f32) {
        self.fade = if seconds.is_finite() { seconds.max(0.0) } else { FADE };
    }

    /// Reports `event` each time `clip` passes `at`, from 0 (its start) to
    /// below 1: a foot that lands, a sword that hits. Read it with
    /// [`drain_events`](Self::drain_events). A clip that
    /// [`stop_once`](Self::stop_once) or another
    /// [`play_once`](Self::play_once) broke off reports none from then on.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let hero = ctx.gfx.load_character("models/hero.glb")
    ///     .with_event("walk", 0.25, "step")
    ///     .with_event("walk", 0.75, "step")
    ///     .with_event("attack", 0.4, "hit");
    /// # }
    /// ```
    #[must_use]
    pub fn with_event(mut self, clip: &str, at: f32, event: &str) -> Self {
        self.add_event(clip, at, event);
        self
    }

    /// [`with_event`](Self::with_event) on a character that is there.
    pub fn add_event(&mut self, clip: &str, at: f32, event: &str) {
        self.events.push(ClipEvent {
            clip: clip.into(),
            at,
            event: event.into(),
        });
        self.reload();
    }

    /// Moves the entity as its clips move the character, instead of playing
    /// them on the spot: the way along the ground and the turns go to its
    /// [`Transform`](crate::d3::Transform), as with
    /// [`Animator::apply_root_motion`]. The joint is the topmost one that
    /// the clips carry along.
    #[must_use]
    pub fn with_root_motion(mut self, on: bool) -> Self {
        self.set_root_motion(on);
        self
    }

    /// Turns [root motion](Self::with_root_motion) on or off.
    pub fn set_root_motion(&mut self, on: bool) {
        self.root_motion = on;
    }

    pub(crate) fn moves(&self) -> bool {
        self.root_motion
    }

    /// How the last frame's [root motion](Self::with_root_motion) moved it.
    #[must_use]
    pub fn root_motion(&self) -> RootMotion {
        self.root_delta
    }

    /// Loops `clip` from now on. If it already does nothing happens, so call
    /// it every tick with what should be seen; another clip fades in.
    pub fn play(&mut self, clip: &str) {
        if *self.clip == *clip {
            return;
        }
        if let Some(live) = &mut self.live {
            let Some(index) = live.library.clip(clip) else { return };
            live.index = index;
        }
        self.clip = clip.into();
        self.time = 0.0;
    }

    /// Plays `clip` once over what loops and gives way again: a hit, a
    /// wave. Another one takes over, and [`play`](Self::play) meanwhile
    /// changes what is underneath. Asked again for the clip that has just
    /// begun, it leaves it alone.
    ///
    /// ```no_run
    /// # fn f(anim: &mut ponko::anim::CharacterAnimator) {
    /// anim.play_once("hurt");
    /// anim.play_once("wave").only("spine"); // the legs go on
    /// anim.play_once("die").hold(); // and stays down
    /// # }
    /// ```
    pub fn play_once(&mut self, clip: &str) -> PlayOnce<'_> {
        if self.live.as_ref().is_some_and(|l| l.library.clip(clip).is_none()) {
            return PlayOnce(None);
        }
        let begins = |o: &Once| *o.clip == *clip && !o.cut && !o.done && o.weight < 1.0;
        if self.over.last().is_none_or(|o| !begins(o)) {
            for o in &mut self.over {
                o.cut = true;
            }
            // Nobody can see more than the last few.
            if self.over.len() >= 4 {
                self.remove(0);
            }
            self.over.push(Once {
                clip: clip.into(),
                only: None,
                hold: false,
                time: 0.0,
                weight: 0.0,
                cut: false,
                done: false,
                playing: None,
            });
        }
        PlayOnce(self.over.last_mut())
    }

    /// Ends what [`play_once`](Self::play_once) plays or holds: it fades
    /// back to what loops.
    pub fn stop_once(&mut self) {
        for o in &mut self.over {
            o.cut = true;
        }
    }

    /// Plays `clip` at the speed that fits a character moving at `speed`,
    /// if it was made for one moving at `made_for`: the feet stay where they
    /// touch the ground. Call it every tick, or once with `made_for` 1 to
    /// play the clip `speed` times as fast.
    pub fn match_speed(&mut self, clip: &str, speed: f32, made_for: f32) {
        let rate = speed / made_for;
        let rate = if rate.is_finite() { rate.max(0.0) } else { 1.0 };
        if let Some(r) = self.rates.iter_mut().find(|r| *r.clip == *clip) {
            r.rate = rate;
            return;
        }
        let index = match &self.live {
            None => None,
            Some(live) => match live.library.clip(clip) {
                None => return,
                found => found,
            },
        };
        self.rates.push(Rate {
            clip: clip.into(),
            rate,
            index,
        });
    }

    /// Whether `clip` loops, or plays over what loops and hasn't come to
    /// its end.
    #[must_use]
    pub fn is_playing(&self, clip: &str) -> bool {
        self.same(&self.clip, clip)
            || self
                .over
                .iter()
                .any(|o| !o.cut && (!o.done || o.hold) && self.same(&o.clip, clip))
    }

    /// Whether `clip`, played once, came to its end since the last tick:
    /// true in one tick. Ask in a simulation system. One that was stopped or
    /// taken over from doesn't finish.
    #[must_use]
    pub fn finished(&self, clip: &str) -> bool {
        self.finished.iter().any(|f| self.same(f, clip))
    }

    /// Whether two names are one clip.
    fn same(&self, a: &str, b: &str) -> bool {
        a == b
            || self.live.as_ref().is_some_and(|l| {
                let a = l.library.find(a);
                a.is_some() && a == l.library.find(b)
            })
    }

    /// Whether it has a clip of that name, without a word about it if not;
    /// before its files are loaded it has none.
    #[must_use]
    pub fn has_clip(&self, clip: &str) -> bool {
        self.live.as_ref().is_some_and(|l| l.library.find(clip).is_some())
    }

    /// The names of its clips, for a menu or a tool; empty until its files
    /// are loaded.
    pub fn clips(&self) -> impl Iterator<Item = &str> {
        self.live.iter().flat_map(|l| l.library.names.iter().map(|n| plain(n)))
    }

    /// Takes the oldest event nobody read yet.
    pub fn next_event(&mut self) -> Option<Arc<str>> {
        (!self.heard.is_empty()).then(|| self.heard.remove(0))
    }

    /// The events since the last call, in order (see
    /// [`with_event`](Self::with_event)). Those of what loops are left out
    /// while a clip played once hides it: nobody hears steps in a somersault.
    /// Unread, the oldest 64 stay.
    ///
    /// ```no_run
    /// # fn f(anim: &mut ponko::anim::CharacterAnimator) {
    /// for event in anim.drain_events() {
    ///     if &*event == "step" { /* a sound */ }
    /// }
    /// # }
    /// ```
    pub fn drain_events(&mut self) -> impl Iterator<Item = Arc<str>> + '_ {
        self.heard.drain(..)
    }

    /// Advances it by `dt` seconds and poses `skeleton`. The engine does
    /// this each frame; call it where there are no frames. Nothing happens
    /// before its files are loaded.
    ///
    /// # Panics
    ///
    /// If `dt` is negative or not finite.
    pub fn update(&mut self, dt: f32, skeleton: &mut Skeleton) {
        let Some(live) = &mut self.live else { return };
        let Live {
            library,
            looping,
            index,
            spare,
        } = live;
        if looping.state != *index {
            looping.crossfade(StateId(*index), self.fade, 0.0);
        }
        looping.extract_root_motion = self.root_motion;
        looping.root_joint = library.root;
        for r in &self.rates {
            if let Some(AnimationParameter::Float(rate)) = r.index.and_then(|i| looping.parameters.get_mut(i)) {
                *rate = r.rate;
            }
        }
        let (joints, ops) = skeleton.start_pose();
        looping.advance_all(dt, joints, ops);
        let mut root = looping.root_delta;
        // How much of the body the clips played once hide.
        let mut hidden = 0.0_f32;

        for i in 0..self.over.len() {
            // One taken over by a newer of the same joints stays under it
            // until that is all there is to see: no dip to what loops.
            let after = &self.over[i + 1..];
            let newer = after.iter().find(|n| !n.cut && n.only == self.over[i].only);
            let covered = newer.map(|n| n.weight);
            let o = &mut self.over[i];
            let (clip, layer) = o.playing.get_or_insert_with(|| {
                let index = library.clip(&o.clip).unwrap_or(0);
                let mut layer = spare.pop().unwrap_or_else(|| AnimationLayer::new(library.once.clone()));
                rewind(&mut layer, index);
                layer.animator.time = o.time.min(f64::from(library.durations[index]));
                if layer.animator.time > 0.0 {
                    layer.animator.entered = None; // its start was reported
                }
                layer.mask = o.only.as_deref().and_then(|joint| library.mask(joints, joint));
                (index, layer)
            });
            let animator = &mut *layer.animator;
            animator.extract_root_motion = self.root_motion;
            animator.root_joint = library.root;
            for r in &self.rates {
                if let Some(AnimationParameter::Float(rate)) = r.index.and_then(|i| animator.parameters.get_mut(i)) {
                    *rate = r.rate;
                }
            }
            let length = f64::from(library.durations[*clip]);
            let rate = f64::from(
                self.rates
                    .iter()
                    .find(|r| r.index == Some(*clip))
                    .map_or(1.0, |r| r.rate),
            );
            let left = length - animator.time - f64::from(dt) * rate;
            // A clip shorter than two fades spends half of it on each.
            let fade = if rate > 0.0 {
                f64::from(self.fade).min(length / rate * 0.5) as f32
            } else {
                self.fade
            };
            let gives_way = o.cut || (!o.hold && rate > 0.0 && left / rate <= f64::from(fade));
            let step = if fade > 0.0 { dt / fade } else { 1.0 };
            match covered {
                Some(w) if o.cut && w < 1.0 => {}
                Some(_) if o.cut => o.weight = 0.0,
                _ if gives_way => o.weight -= step,
                _ => o.weight += step,
            }
            o.weight = o.weight.clamp(0.0, 1.0);
            layer.weight = o.weight;
            layer.apply(dt, joints, ops);
            if o.only.is_none() {
                let turned = layer.animator.root_delta;
                root.position = root.position.lerp(turned.position, o.weight);
                root.rotation = root.rotation.slerp(turned.rotation, o.weight);
                hidden = hidden.max(o.weight);
            }
            if left <= 0.0 && !o.done {
                o.done = true;
                if !o.cut {
                    self.finished.push(o.clip.clone());
                }
            }
        }

        // What happened, first in what loops and then over it.
        let room = |heard: &Vec<Arc<str>>| MAX_EVENTS.saturating_sub(heard.len());
        if hidden <= 0.5 {
            let n = room(&self.heard);
            self.heard.extend(looping.events.drain(..).take(n));
        }
        looping.events.clear();
        for o in &mut self.over {
            let Some((_, layer)) = &mut o.playing else { continue };
            // One that was stopped or taken over from is only seen fading:
            // the blow it was about to land doesn't.
            if !o.cut {
                let n = room(&self.heard);
                self.heard.extend(layer.animator.events.drain(..).take(n));
            }
            layer.animator.events.clear();
        }
        self.root_delta = root;

        let mut i = 0;
        while i < self.over.len() {
            let o = &self.over[i];
            if o.weight <= 0.0 && (o.cut || (o.done && !o.hold)) {
                self.remove(i);
            } else {
                i += 1;
            }
        }
    }

    /// Forgets the clip played once at `i` and keeps its buffers.
    fn remove(&mut self, i: usize) {
        let gone = self.over.remove(i);
        if let (Some((_, layer)), Some(live)) = (gone.playing, &mut self.live) {
            live.spare.push(layer);
        }
    }

    /// Its files changed, or what it wants of them: it takes up where it is
    /// once they are loaded again.
    pub(crate) fn reload(&mut self) {
        if let Some(live) = self.live.take() {
            self.time = if live.looping.state == live.index {
                live.looping.time
            } else {
                0.0
            };
        }
        for o in &mut self.over {
            if let Some((_, layer)) = o.playing.take() {
                o.time = layer.animator.time;
            }
        }
        self.failed = false;
    }

    /// What the game asked for that frames don't change: not how far the clips
    /// are, nor what plays once, which gives way by itself.
    pub(crate) fn asked(&self) -> impl Serialize {
        let files: Vec<String> = self.files.iter().map(|f| f.to_string()).collect();
        let speeds: Vec<(String, f32)> = self.rates.iter().map(|r| (r.clip.to_string(), r.rate)).collect();
        (
            files,
            self.clip.to_string(),
            speeds,
            self.events.clone(),
            self.fade,
            self.root_motion,
        )
    }

    /// Whether its files are to be loaded.
    fn waits(&self) -> bool {
        self.live.is_none() && !self.failed
    }

    /// Plays on from `library`.
    fn attach(&mut self, library: Arc<Library>) {
        let asked = if self.clip.is_empty() {
            None
        } else {
            library.clip(&self.clip)
        };
        if asked.is_none() {
            self.clip = "".into();
            self.time = 0.0;
        }
        let index = asked.unwrap_or_else(|| library.first());
        let mut looping = Animator::new(library.looping.clone());
        looping.state = index;
        looping.time = if self.time.is_finite() { self.time.max(0.0) } else { 0.0 };
        if looping.time > 0.0 {
            looping.entered = None;
        }
        self.over.retain(|o| library.clip(&o.clip).is_some());
        self.rates.retain_mut(|r| {
            r.index = library.clip(&r.clip);
            r.index.is_some()
        });
        self.live = Some(Live {
            library,
            looping,
            index,
            spare: Vec::new(),
        });
    }

    /// The end of a tick: what finished before it was seen in it.
    pub(crate) fn tick_ran(&mut self) {
        self.finished.clear();
    }
}

/// How a clip that [`CharacterAnimator::play_once`] started plays.
pub struct PlayOnce<'a>(Option<&'a mut Once>);

impl PlayOnce<'_> {
    /// Moves only `joint` and everything below it: from the spine up while
    /// the legs go on walking.
    pub fn only(mut self, joint: &str) -> Self {
        if let Some(o) = &mut self.0
            && o.only.as_deref() != Some(joint)
        {
            o.only = Some(joint.into());
            if let Some((_, layer)) = o.playing.take() {
                o.time = layer.animator.time;
            }
        }
        self
    }

    /// Stays in the clip's last pose until
    /// [`stop_once`](CharacterAnimator::stop_once) or another clip played
    /// once: a fall, a sleeper.
    pub fn hold(mut self) -> Self {
        if let Some(o) = &mut self.0 {
            o.hold = true;
        }
        self
    }
}

/// A [`CharacterAnimator`] in a file.
#[derive(ponko_macros::Describe, Serialize, Deserialize)]
struct Saved {
    /// The character's model, with its skeleton.
    #[field(asset = "model")]
    file: String,
    /// More models of the same skeleton, for the clips in them.
    #[field(asset = "model")]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    clips: Vec<String>,
    /// The clip that loops. Empty plays `idle`, or the file's first.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    play: String,
    /// How far into the clip it is.
    #[serde(default)]
    #[field(unit = "s")]
    time: f64,
    /// Clips that play once over the one that loops, the latest last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    once: Vec<SavedOnce>,
    /// How fast clips play, by their names: 1 is as they were made.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    speeds: Vec<(String, f32)>,
    /// What the game hears at points of the clips, such as footsteps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    events: Vec<ClipEvent>,
    /// How long a change of clips takes.
    #[serde(default = "default_fade")]
    #[field(range = 0.0..=1.0, unit = "s")]
    fade: f32,
    /// Whether the clips move the character, instead of the game.
    #[serde(default)]
    root_motion: bool,
}

fn default_fade() -> f32 {
    FADE
}

#[derive(ponko_macros::Describe, Serialize, Deserialize)]
struct SavedOnce {
    /// The clip.
    play: String,
    /// The joint it is limited to, with everything below; none moves the
    /// whole body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    only: Option<String>,
    /// Whether it stays on its last frame instead of giving way.
    #[serde(default)]
    hold: bool,
    /// Whether it came to its end: what waits for that has heard of it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    done: bool,
    /// How far into the clip it is.
    #[serde(default)]
    #[field(unit = "s")]
    time: f64,
    /// How much of it shows over the clip below.
    #[serde(default)]
    #[field(range = 0.0..=1.0)]
    weight: f32,
}

impl From<CharacterAnimator> for Saved {
    fn from(mut a: CharacterAnimator) -> Self {
        a.reload();
        let mut files = a.files.into_iter();
        Self {
            file: files.next().unwrap_or_default().to_string(),
            clips: files.map(|f| f.to_string()).collect(),
            play: a.clip.to_string(),
            time: a.time,
            once: a
                .over
                .into_iter()
                .filter(|o| !o.cut)
                .map(|o| SavedOnce {
                    play: o.clip.to_string(),
                    only: o.only.map(|n| n.to_string()),
                    hold: o.hold,
                    done: o.done,
                    time: o.time,
                    weight: o.weight,
                })
                .collect(),
            speeds: a.rates.into_iter().map(|r| (r.clip.to_string(), r.rate)).collect(),
            events: a.events,
            fade: a.fade,
            root_motion: a.root_motion,
        }
    }
}

impl From<Saved> for CharacterAnimator {
    fn from(s: Saved) -> Self {
        let mut a = Self::new(s.file).with_fade(s.fade).with_root_motion(s.root_motion);
        a.files.extend(s.clips.into_iter().map(Arc::from));
        a.clip = s.play.into();
        a.time = s.time;
        a.events = s.events;
        for (clip, rate) in s.speeds {
            a.match_speed(&clip, rate, 1.0);
        }
        a.over.extend(s.once.into_iter().map(|o| Once {
            clip: o.play.into(),
            only: o.only.map(Arc::from),
            hold: o.hold,
            time: if o.time.is_finite() { o.time.max(0.0) } else { 0.0 },
            weight: if o.weight.is_finite() {
                o.weight.clamp(0.0, 1.0)
            } else {
                0.0
            },
            cut: false,
            done: o.done,
            playing: None,
        }));
        a
    }
}

impl Graphics {
    /// A character from one glTF file, ready to spawn: its mesh, its
    /// skeleton and every clip of the file, played by name. The entity
    /// needs a [`Transform`](crate::d3::Transform) beside it; the
    /// [`Model`] and the [`Skeleton`] come with the
    /// [`CharacterAnimator`]. Load it once per character; the file is read
    /// the first time.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let guard = ctx.gfx.load_character("models/guard.glb");
    /// ctx.world.spawn((d3::Transform::at(vec3(2.0, 0.0, 0.0)), guard));
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// If the file can't be loaded, or has no skeleton or no clips; the
    /// message says which and what to do in the 3D editor. See
    /// [`try_load_character`](Self::try_load_character).
    #[track_caller]
    pub fn load_character(&mut self, path: &str) -> CharacterAnimator {
        self.try_load_character(path).or_panic()
    }

    /// [`load_character`](Self::load_character) with errors as values.
    ///
    /// # Errors
    ///
    /// Those of [`try_load_mesh`](Self::try_load_mesh), and
    /// [`ErrorKind::NotFound`] for a file without a skeleton or without
    /// clips.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let err = ctx.gfx.try_load_character("models/missing.glb").unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::NotFound);
    /// });
    /// ```
    pub fn try_load_character(&mut self, path: &str) -> Result<CharacterAnimator, Error> {
        let _loading = crate::slow_frames::loading("load_character", path);
        let mut character = CharacterAnimator::new(path);
        character.attach(self.character_library(&character.files, &character.events)?);
        Ok(character)
    }

    /// Reads the clips and the skeleton of the `CharacterAnimator` that
    /// `json` is, for the level that has it. What is wrong is said when that
    /// is loaded.
    pub(crate) fn load_character_named(&mut self, json: &serde_json::Value) {
        if let Ok(a) = serde_json::from_value::<CharacterAnimator>(json.clone()) {
            let _ = self.character_library(&a.files, &a.events);
        }
    }

    /// The clips of `files` with `events` on them; the same for every
    /// character of them.
    fn character_library(&mut self, files: &[Arc<str>], events: &[ClipEvent]) -> Result<Arc<Library>, Error> {
        let known = |l: &&Arc<Library>| l.files == files && l.events == events;
        if let Some(library) = self.files3d.characters.iter().find(known).cloned() {
            if self.is_live(library.mesh) {
                return Ok(library);
            }
            // The game freed the mesh.
            self.files3d.characters.retain(|l| !Arc::ptr_eq(l, &library));
        }
        let missing = |path: &str, message: String| Error::new(ErrorKind::NotFound, message).with_path(path);
        let model = &*files[0];
        let mesh = self.try_load_mesh(model)?;
        let skeleton = self.try_load_skeleton(model).map_err(|_| {
            missing(
                model,
                format!(
                    "{model} has no skeleton, so its model can't be animated. In Blender: give the mesh an \
                     Armature modifier and export with \"Skinning\" (under Data) on; for a model that stands \
                     still, `load_mesh` is enough"
                ),
            )
        })?;
        let mut clips = Vec::new();
        for file in files {
            clips.extend(self.try_load_clips(file)?);
        }
        if clips.is_empty() {
            return Err(missing(
                model,
                format!(
                    "{model} has a skeleton but no animation clips. In Blender: export with \"Animation\" on, and \
                     give each clip its own action (or a track in the NLA editor). If the clips are in another \
                     file: CharacterAnimator::new(\"{model}\").with_clips(\"that file\")"
                ),
            ));
        }
        let library = Library::new(files, events, mesh, skeleton, clips)
            .map_err(|e| Error::new(ErrorKind::Invalid, format!("{model}: {e}")).with_path(model))?;
        let library = Arc::new(library);
        self.files3d.characters.push(library.clone());
        Ok(library)
    }
}

/// Gives an entity whose [`CharacterAnimator`] is loaded the model and the
/// skeleton it lacks.
pub(crate) fn dress(world: &mut HookWorld, e: Entity) {
    let library = world
        .get::<CharacterAnimator>(e)
        .and_then(|a| a.live.as_ref())
        .map(|l| l.library.clone());
    let Some(library) = library else { return };
    if !world.has::<Model>(e) {
        world.commands().insert(e, Model::new(library.mesh));
    }
    if !world.has::<Skeleton>(e) {
        world.commands().insert(e, library.skeleton.clone());
    }
}

impl crate::ctx::Ctx {
    /// Loads the files of the characters that came from a prefab or a save,
    /// or whose files changed.
    pub(crate) fn load_characters(&mut self) {
        let gfx = &mut self.gfx;
        let mut loaded = Vec::new();
        self.world
            .query::<(Entity, &mut CharacterAnimator)>()
            .for_each(|(e, a)| {
                if !a.waits() {
                    return;
                }
                match gfx.character_library(&a.files, &a.events) {
                    Ok(library) => {
                        a.attach(library);
                        loaded.push(e);
                    }
                    Err(e) => {
                        a.failed = true;
                        ponko_base::say!(Warn, "{e}");
                    }
                }
            });
        for e in loaded {
            let Some(live) = self.world.get::<CharacterAnimator>(e).and_then(|a| a.live.as_ref()) else {
                continue;
            };
            let library = live.library.clone();
            if !self.world.has::<Model>(e) {
                self.world.insert(e, Model::new(library.mesh));
            }
            if !self.world.has::<Skeleton>(e) {
                self.world.insert(e, library.skeleton.clone());
            }
        }
    }
}
