//! [`Skeleton`]: one entity's playback and pose of a shared
//! [`SkeletonData`].

use std::sync::{Arc, Mutex, PoisonError};

use glam::{Affine2, Mat2, Vec2};
use ponko_ecs::{Component, Entity};

use super::clip::{sample, sample_deform, step};
use super::data::{
    Attachment, BonePose, ClipId, ClipRef, Constraint, Named, SkeletonData, TransformConstraint, angle_delta,
};
use super::graph::{SkeletonGraph, SkeletonMotion};
use super::path::{PATH_VALUES, PathScratch};
use super::physics::{PHYSICS_VALUES, Spring};
use crate::graph::{AnimationGraphError, AnimationParameter, ParamId, StateId};
use crate::graph::{
    MAX_EVENTS, Played, check_command, consume_triggers, select_transition, set_bool, set_float, set_trigger,
};
use ponko_base::color::Color;
use ponko_base::rect::Rect;
use ponko_base::transform::Transform2D as Transform;

/// What plays: a clip by index, or a state of the graph.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Playing {
    Clip(usize),
    State(usize),
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Play {
    what: Playing,
    /// Normalized time, not wrapped: 2.5 is half way through the third loop.
    /// f64: an f32 counting loops would step coarsely after hours in one
    /// looping clip, and the animation would run slow and judder.
    time: f64,
    looping: bool,
}

#[derive(Debug, Clone, Copy)]
struct Fade {
    /// What played before, and plays on; `None` for a fade that interrupted
    /// another one, which starts from the [`Frozen`] mix.
    from: Option<Play>,
    elapsed: f32,
    duration: f32,
}

impl Fade {
    /// How much of what it fades from still shows, 1 to 0.
    fn weight(&self) -> f32 {
        1.0 - (self.elapsed / self.duration).clamp(0.0, 1.0)
    }
}

/// What clips say about a slot, before the game's `set_attachment`.
#[derive(Debug, Clone)]
struct SlotPose {
    attachment: Option<Arc<str>>,
    visible: bool,
    color: Color,
}

/// Offsets per slot: the attachment they move (its data index), if one is
/// moved now, and one offset per vertex and influence.
type Deforms = Vec<(Option<usize>, Vec<Vec2>)>;

/// The mix that was on screen as a fade was interrupted, before the
/// constraints and what the game changed after them: those apply again.
#[derive(Debug, Clone, Default)]
struct Frozen {
    pose: Vec<BonePose>,
    values: Vec<f32>,
    slots: Vec<SlotPose>,
    draw_order: Vec<u16>,
    bend: Vec<bool>,
    deform: Deforms,
}

/// A 2D skeleton on an entity: which clip or state plays, its clock, and
/// the resulting pose, which the built-in sprite drawing draws at the
/// entity's [`Transform2D`](ponko_base::transform::Transform2D), in the same batches and
/// `z` order as sprites.
///
/// The engine advances it every frame at the end of
/// `Phase::Animate`
/// (`Systems::UPDATE_SKELETONS2D`):
/// frame systems see the previous frame's pose; late systems (IK of your
/// own, attaching things to bones) and drawing see this frame's.
/// `run_headless` has no frames: there, set [`manual`](Self::manual) and
/// call [`update`](Self::update) yourself. Steady-state updates don't
/// allocate.
///
/// ```
/// # use ponko_anim::ponko;
/// use ponko::prelude::*;
/// use ponko::skeleton2d::{BonePose, BoneTrack, Clip, Keyframe, Skeleton, SkeletonData};
/// let mut data = SkeletonData::new();
/// let root = data.add_bone("root", None, BonePose::IDENTITY, 0.0);
/// let arm = data.add_bone("arm", Some(root), BonePose::at(vec2(10.0, 0.0)), 20.0);
/// let mut swing = BoneTrack::new(arm);
/// swing.rotate = vec![Keyframe::new(0.0, 0.0), Keyframe::new(1.0, 1.0)];
/// data.add_clip(Clip::new("swing", 1.0).with_bone_track(swing));
///
/// let mut skeleton = Skeleton::new(std::sync::Arc::new(data));
/// assert!(skeleton.play("swing"));
/// skeleton.update(0.5);
/// assert!((skeleton.bone_rotation(arm) - 0.5).abs() < 1e-5);
/// ```
#[derive(Debug, Clone, Component)]
pub struct Skeleton {
    data: Arc<SkeletonData>,
    graph: Option<Arc<SkeletonGraph>>,
    parameters: Vec<AnimationParameter>,
    play: Option<Play>,
    /// No time has passed yet since it entered what plays (or was moved to
    /// another point of it).
    entered: bool,
    fade: Option<Fade>,
    pending: Option<(Playing, f32, f32, bool)>,
    events: Vec<Arc<str>>,
    pose: Vec<BonePose>,
    world: Vec<Affine2>,
    scratch: Vec<BonePose>,
    blend: Vec<BonePose>,
    /// The mix of a running fade as sampled, before the constraints.
    base: Vec<BonePose>,
    frozen: Frozen,
    skin: usize,
    /// Per slot: the attachment's name and its index in the data.
    shown: Vec<(Option<Arc<str>>, Option<usize>)>,
    /// Per slot: what the game set with `set_attachment` (wins over clips).
    overrides: Vec<Option<Option<Arc<str>>>>,
    /// Per slot: what the clips give it (before `overrides`).
    slots: Vec<SlotPose>,
    draw_order: Vec<u16>,
    ik_targets: Vec<Option<Vec2>>,
    ik_mix: Vec<f32>,
    /// Per slot: how deform tracks move what it shows now. Kept between
    /// frames.
    deform: Deforms,
    /// Space for the deforms of a crossfade's or blend's other sides.
    deform_scratch: [Vec<Vec2>; 3],
    /// Every constraint's values now (IK mixes, transform mixes, path
    /// positions, spacings and mixes, physics settings), as the data's
    /// `constraint_layout` lays them out; then the same with no clip, and
    /// space for a crossfade's and a blend's other sides.
    values: [Vec<f32>; 4],
    /// Per IK constraint: whether two bones bend the positive way now.
    bend: Vec<bool>,
    /// Per physics constraint: its springs.
    springs: Vec<Spring>,
    /// Seconds the physics constraints step at the next solve.
    physics_delta: f32,
    /// Turns a direction of the world into the skeleton's space: the other
    /// way round than the entity is turned and flipped.
    to_skeleton: Mat2,
    /// Where the engine's last update found it, and on which entity (a
    /// clone on another one didn't move from there).
    placed: Option<(Entity, Transform)>,
    path_scratch: PathScratch,
    /// Multiplies every clip's and state's speed. Default 1.
    pub speed: f32,
    /// Draw order among sprites: higher is on top. Default 0.
    pub z: f32,
    /// Tint for the whole skeleton. Default white.
    pub color: Color,
    /// How much of its entity's movement and turning its physics constraints
    /// feel: 1 (the default) all of it, 0 none, so that only movement in the
    /// clips swings them.
    pub physics_movement: f32,
    /// Skip the engine's automatic updates; [`update`](Self::update) still works.
    /// Its physics then only feels the movement [`moved`](Self::moved) tells it.
    pub manual: bool,
}

impl Skeleton {
    /// A skeleton at rest, in its data's graph's initial state if it has
    /// a graph, otherwise playing nothing until [`play`](Self::play).
    #[must_use]
    pub fn new(data: Arc<SkeletonData>) -> Self {
        let mut s = Self {
            graph: None,
            parameters: Vec::new(),
            play: None,
            entered: true,
            fade: None,
            pending: None,
            events: Vec::with_capacity(MAX_EVENTS),
            pose: Vec::new(),
            world: Vec::new(),
            scratch: Vec::new(),
            blend: Vec::new(),
            base: Vec::new(),
            frozen: Frozen::default(),
            skin: 0,
            shown: Vec::new(),
            overrides: Vec::new(),
            slots: Vec::new(),
            draw_order: Vec::new(),
            ik_targets: Vec::new(),
            ik_mix: Vec::new(),
            deform: Vec::new(),
            deform_scratch: Default::default(),
            values: Default::default(),
            bend: Vec::new(),
            springs: Vec::new(),
            physics_delta: 0.0,
            to_skeleton: Mat2::IDENTITY,
            placed: None,
            path_scratch: PathScratch::default(),
            speed: 1.0,
            z: 0.0,
            color: Color::WHITE,
            physics_movement: 1.0,
            manual: false,
            data,
        };
        s.bind();
        s
    }

    /// Sizes everything to the data and goes back to rest.
    fn bind(&mut self) {
        let d = &self.data;
        self.pose = d.bones.iter().map(|b| b.rest).collect();
        self.world = vec![Affine2::IDENTITY; d.bones.len()];
        self.scratch = self.pose.clone();
        self.blend = self.pose.clone();
        self.shown = vec![(None, None); d.slots.len()];
        self.overrides = vec![None; d.slots.len()];
        self.slots = (d.slots.iter())
            .map(|s| SlotPose {
                attachment: s.attachment.clone(),
                visible: true,
                color: s.color,
            })
            .collect();
        self.deform = vec![(None, Vec::new()); d.slots.len()];
        self.draw_order = (0..d.slots.len() as u16).collect();
        self.ik_targets = vec![None; d.ik.len()];
        self.ik_mix = d.ik.iter().map(|c| c.mix).collect();
        self.bend = d.ik.iter().map(|c| c.bend_positive).collect();
        self.springs = vec![Spring::default(); d.physics.len()];
        self.physics_delta = 0.0;
        let len = d.constraint_layout().len;
        for v in &mut self.values {
            *v = vec![0.0; len];
        }
        self.graph = d.graph.clone();
        self.parameters = self.graph.as_ref().map_or_else(Vec::new, |g| g.parameters.clone());
        self.play = self.graph.as_ref().map(|g| Play {
            what: Playing::State(g.initial),
            time: 0.0,
            looping: g.states[g.initial].looping,
        });
        self.entered = true;
        self.fade = None;
        self.pending = None;
        self.pose_constraints();
        self.pose_slots();
        self.solve();
    }

    /// Plays new `data` (a hot reload of the file): the same clip or state
    /// by name keeps playing from the same point if it is still there;
    /// parameters, the attachments the game set and its IK mixes and targets
    /// stay by name; the rest starts over.
    #[doc(hidden)]
    pub fn rebind(&mut self, data: Arc<SkeletonData>) {
        let old = std::mem::replace(&mut self.data, data);
        let (play, entered) = (self.play, self.entered);
        let old_graph = self.graph.clone();
        let old_parameters = std::mem::take(&mut self.parameters);
        let skin = old.skins.get(self.skin).cloned();
        let overrides = std::mem::take(&mut self.overrides);
        let ik_mix = std::mem::take(&mut self.ik_mix);
        let ik_targets = std::mem::take(&mut self.ik_targets);
        self.bind();
        for (slot, set) in old.slots.iter().zip(overrides) {
            if let (Some(i), Some(_)) = (self.data.slot(&slot.name), &set) {
                self.overrides[i] = set;
            }
        }
        for ((ik, mix), target) in old.ik.iter().zip(ik_mix).zip(ik_targets) {
            if let Some(i) = self.data.ik_constraint(&ik.name) {
                if mix != ik.mix {
                    self.ik_mix[i] = mix;
                }
                self.ik_targets[i] = target;
            }
        }
        self.skin = skin.and_then(|s| self.data.skin(&s)).unwrap_or(0);
        // Found again, now in that skin.
        self.shown.fill((None, None));
        if let (Some(g), Some(old_g)) = (self.graph.clone(), old_graph) {
            for (name, value) in old_g.names.iter().zip(old_parameters) {
                if let Some(p) = g.parameter(name)
                    && std::mem::discriminant(&self.parameters[p.0]) == std::mem::discriminant(&value)
                {
                    self.parameters[p.0] = value;
                }
            }
        }
        if let Some(play) = play {
            let what = match play.what {
                Playing::Clip(c) => self.data.clip(&old.clips[c].name).map(Playing::Clip),
                Playing::State(s) => old
                    .graph
                    .as_ref()
                    .and_then(|g| self.graph.as_ref()?.state(&g.states[s].name))
                    .map(|s| Playing::State(s.0)),
            };
            if let Some(what) = what {
                self.play = Some(Play { what, ..play });
                self.entered = entered;
            }
        }
        self.update(0.0);
    }

    /// What plays, for saves: the clip's or state's name (and whether it
    /// is a state), its normalized time and whether it loops.
    #[doc(hidden)]
    pub fn playing(&self) -> Option<(bool, &str, f32, bool)> {
        let play = self.play?;
        Some(match play.what {
            Playing::Clip(c) => (false, &self.data.clips[c].name, play.time as f32, play.looping),
            Playing::State(s) => (
                true,
                &self.graph.as_ref()?.states[s].name,
                play.time as f32,
                play.looping,
            ),
        })
    }

    /// The clip the game asked for last and whether it loops, from the call
    /// on (it starts to play with the next [`update`](Self::update)). `None`
    /// with nothing or a state of the graph: which one plays also depends on
    /// the frames so far.
    #[doc(hidden)]
    pub fn asked_clip(&self) -> Option<(&str, bool)> {
        let (what, looping) = match self.pending {
            Some((what, _, _, looping)) => (what, looping),
            None => self.play.map(|p| (p.what, p.looping))?,
        };
        match what {
            Playing::Clip(c) => Some((&self.data.clips[c].name, looping)),
            Playing::State(_) => None,
        }
    }

    /// What the game set with [`set_attachment`](Self::set_attachment), for
    /// saves: the slot's name and the attachment (`None`: nothing).
    #[doc(hidden)]
    pub fn set_attachments(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        (self.data.slots.iter().zip(&self.overrides))
            .filter_map(|(slot, set)| Some((&*slot.name, set.as_ref()?.as_deref())))
    }

    /// The IK mixes that differ from the data's, for saves: the constraint's
    /// name and the mix the game set.
    #[doc(hidden)]
    pub fn set_ik_mixes(&self) -> impl Iterator<Item = (&str, f32)> {
        (self.data.ik.iter().zip(&self.ik_mix))
            .filter(|(ik, mix)| ik.mix != **mix)
            .map(|(ik, mix)| (&*ik.name, *mix))
    }

    /// Restores what [`playing`](Self::playing) saved, without a fade.
    /// Returns `false` if the clip or state isn't there.
    #[doc(hidden)]
    pub fn restore(&mut self, state: bool, name: &str, time: f32, looping: bool) -> bool {
        let what = if state {
            self.graph
                .as_ref()
                .and_then(|g| g.state(name))
                .map(|s| Playing::State(s.0))
        } else {
            self.data.clip(name).map(Playing::Clip)
        };
        let Some(what) = what else {
            return false;
        };
        let looping = match what {
            Playing::State(s) => self.graph.as_ref().expect("a graph").states[s].looping,
            Playing::Clip(_) => looping,
        };
        let time = if time.is_finite() { time.max(0.0) } else { 0.0 };
        self.play = Some(Play {
            what,
            time: f64::from(time),
            looping,
        });
        // Further in, whatever is keyed there fired before it was saved.
        self.entered = time == 0.0;
        self.fade = None;
        self.pending = None;
        true
    }

    /// The data it plays.
    #[must_use]
    pub fn data(&self) -> &Arc<SkeletonData> {
        &self.data
    }

    /// The clip named `name` as a [`ClipId`] (see
    /// [`SkeletonData::clip_id`]): resolve it once and pass the id to
    /// [`play`](Self::play), [`play_once`](Self::play_once) and
    /// [`crossfade`](Self::crossfade) every time after.
    ///
    /// # Errors
    /// [`ErrorKind::NotFound`](ponko_base::error::ErrorKind::NotFound) for a name
    /// no clip has; its message lists the clips.
    pub fn clip_id(&self, name: &str) -> Result<ClipId, ponko_base::error::Error> {
        self.data.clip_id(name)
    }

    /// Plays a clip from its start, looping, cutting off what played.
    /// Returns `false` (and changes nothing) if there is no such clip, which
    /// a debug build warns of once; [`SkeletonData::clip`] asks without that.
    /// Takes effect at the next [`update`](Self::update).
    ///
    /// `clip` is a [`ClipId`] from [`clip_id`](Self::clip_id) (no lookup:
    /// the form for code that runs every frame) or the clip's name.
    /// ```
    /// # use ponko_anim::ponko;
    /// use std::sync::Arc;
    /// use ponko::skeleton2d::{Clip, Skeleton, SkeletonData};
    /// let mut data = SkeletonData::new();
    /// data.add_clip(Clip::new("walk", 1.0));
    /// let mut s = Skeleton::new(Arc::new(data));
    /// let walk = s.clip_id("walk").unwrap();
    /// assert!(s.play(walk));
    /// assert!(s.play("walk"));
    /// assert!(!s.play("run"));
    /// ```
    pub fn play(&mut self, clip: impl ClipRef) -> bool {
        self.crossfade(clip, 0.0)
    }

    /// Plays a clip ([`ClipId`] or name) once from its start, then holds
    /// its last pose ([`finished`](Self::finished) turns true).
    pub fn play_once(&mut self, clip: impl ClipRef) -> bool {
        self.command(clip, 0.0, false)
    }

    /// Fades from what plays now to a clip ([`ClipId`] or name, looping)
    /// over `duration` seconds. Returns `false` if there is no such clip.
    /// During another fade it starts from the mix on screen, which holds
    /// still while it fades out.
    ///
    /// # Panics
    /// If `duration` is negative or not a number.
    pub fn crossfade(&mut self, clip: impl ClipRef, duration: f32) -> bool {
        self.command(clip, duration, true)
    }

    fn command(&mut self, clip: impl ClipRef, duration: f32, looping: bool) -> bool {
        assert!(
            duration.is_finite() && duration >= 0.0,
            "ponko: a crossfade's duration must be 0 or more"
        );
        match clip.clip_index(&self.data) {
            Some(c) => {
                self.pending = Some((Playing::Clip(c), duration, 0.0, looping));
                true
            }
            None => {
                if let Some(name) = clip.name() {
                    self.missing_clip(name);
                }
                false
            }
        }
    }

    /// Warns of a clip that isn't there, once for each name of a skeleton.
    #[cold]
    fn missing_clip(&self, name: &str) {
        static SAID: Mutex<Vec<(usize, Box<str>)>> = Mutex::new(Vec::new());
        if !cfg!(debug_assertions) {
            return;
        }
        let of = Arc::as_ptr(&self.data) as usize;
        let mut said = SAID.lock().unwrap_or_else(PoisonError::into_inner);
        // A game that makes up names doesn't fill the memory.
        if said.len() >= 64 || said.iter().any(|(data, n)| *data == of && **n == *name) {
            return;
        }
        said.push((of, name.into()));
        let known: Vec<&str> = self.data.clips.iter().map(|c| &*c.name).collect();
        let near = ponko_base::suggest::did_you_mean(name, &known);
        ponko_base::say!(
            Warn,
            "a 2D skeleton is told to play {name:?}, but none of its clips is called that{near}"
        );
    }

    /// Switches the graph to `state` (its normalized time `offset`),
    /// fading over `duration` seconds.
    ///
    /// # Panics
    /// Without a graph, for a state that isn't in it, or a negative or
    /// non-number duration or offset;
    /// [`try_crossfade_state`](Self::try_crossfade_state) says why instead.
    pub fn crossfade_state(&mut self, state: StateId, duration: f32, offset: f32) {
        self.try_crossfade_state(state, duration, offset)
            .unwrap_or_else(|e| panic!("ponko: invalid state change: {e}"));
    }

    /// [`crossfade_state`](Self::crossfade_state), or why not:
    /// [`UnknownState`](AnimationGraphError::UnknownState) for a state not in
    /// the graph (or without one),
    /// [`InvalidPlayback`](AnimationGraphError::InvalidPlayback) for a
    /// negative or non-finite duration or offset. Nothing changes on an error.
    /// ```
    /// # use ponko_anim::ponko;
    /// use ponko::anim::{AnimationGraphError, StateId};
    /// use ponko::skeleton2d::{Skeleton, SkeletonData};
    /// let mut s = Skeleton::new(std::sync::Arc::new(SkeletonData::new()));
    /// assert_eq!(
    ///     s.try_crossfade_state(StateId(0), 0.2, 0.0),
    ///     Err(AnimationGraphError::UnknownState(StateId(0))),
    ///     "no graph, no states"
    /// );
    /// ```
    ///
    /// # Errors
    /// As above.
    pub fn try_crossfade_state(
        &mut self,
        state: StateId,
        duration: f32,
        offset: f32,
    ) -> Result<(), AnimationGraphError> {
        let states = self.graph.as_ref().map_or(0, |g| g.states.len());
        check_command(states, state, duration, offset)?;
        let looping = self.graph.as_ref().is_some_and(|g| g.states[state.0].looping);
        self.pending = Some((Playing::State(state.0), duration, offset, looping));
        Ok(())
    }

    /// Jumps the graph to `state` at normalized time `time`, cutting off
    /// what played, or says why not (as
    /// [`try_crossfade_state`](Self::try_crossfade_state)).
    ///
    /// # Errors
    /// [`UnknownState`](AnimationGraphError::UnknownState) or
    /// [`InvalidPlayback`](AnimationGraphError::InvalidPlayback).
    pub fn try_play_state(&mut self, state: StateId, time: f32) -> Result<(), AnimationGraphError> {
        self.try_crossfade_state(state, 0.0, time)
    }

    /// The state the graph is in (`None` without a graph, or while a clip
    /// played with [`play`](Self::play) is on).
    #[must_use]
    pub fn state(&self) -> Option<StateId> {
        match self.play?.what {
            Playing::State(s) => Some(StateId(s)),
            Playing::Clip(_) => None,
        }
    }

    /// The clip playing with [`play`](Self::play) or as a state's only
    /// clip, by name.
    #[must_use]
    pub fn clip(&self) -> Option<&str> {
        let c = match self.play?.what {
            Playing::Clip(c) => c,
            Playing::State(s) => match self.graph.as_ref()?.states[s].motion {
                SkeletonMotion::Clip(c) => c,
                SkeletonMotion::Blend1D { .. } => return None,
            },
        };
        Some(&self.data.clips[c].name)
    }

    /// How far it is: 0 at the start, 1 at the end of the first loop,
    /// 2.5 half way through the third.
    #[must_use]
    ///
    /// An `f32`: after hours in one looping clip its fraction steps
    /// coarsely; the skeleton keeps the clock in `f64`, so poses, events
    /// and exit times stay exact, and
    /// [`normalized_time_f64`](Self::normalized_time_f64) reads it in full.
    pub fn normalized_time(&self) -> f32 {
        self.normalized_time_f64() as f32
    }

    /// [`normalized_time`](Self::normalized_time) in full precision: whole
    /// loops plus the fraction of the current one.
    #[must_use]
    pub fn normalized_time_f64(&self) -> f64 {
        self.play.map_or(0.0, |p| p.time)
    }

    /// Sets how far it is (see [`normalized_time`](Self::normalized_time)).
    /// An event at that point fires with the next update, as when a clip is
    /// entered there. Right after [`play`](Self::play) or a crossfade, which
    /// start with the next update, it is where that starts.
    ///
    /// ```
    /// # use ponko_anim::ponko;
    /// # use ponko::skeleton2d::{Clip, Skeleton, SkeletonData};
    /// # let mut data = SkeletonData::new();
    /// # data.add_clip(Clip::new("idle", 1.0));
    /// # let mut hero = Skeleton::new(std::sync::Arc::new(data));
    /// hero.play("idle");
    /// hero.set_normalized_time(0.4); // not in step with the others
    /// hero.update(0.0);
    /// assert_eq!(hero.normalized_time(), 0.4);
    /// ```
    pub fn set_normalized_time(&mut self, time: f32) {
        if let Some((_, _, offset, _)) = &mut self.pending {
            if time.is_finite() {
                *offset = time.max(0.0);
            }
            return;
        }
        let at = f64::from(time.max(0.0));
        if let Some(p) = &mut self.play
            && time.is_finite()
            && at != p.time
        {
            p.time = at;
            self.entered = true;
        }
    }

    /// Whether it loops (a clip played with [`play`](Self::play) or a
    /// looping state).
    #[must_use]
    pub fn looping(&self) -> bool {
        self.play.is_some_and(|p| p.looping)
    }

    /// `true` once something played once reached its end.
    #[must_use]
    pub fn finished(&self) -> bool {
        self.play.is_some_and(|p| !p.looping && p.time >= 1.0)
    }

    /// Whether a crossfade is going on.
    #[must_use]
    pub fn fading(&self) -> bool {
        self.fade.is_some()
    }

    /// Its graph's parameter named `name`.
    #[must_use]
    pub fn parameter_id(&self, name: &str) -> Option<ParamId> {
        self.graph.as_ref()?.parameter(name)
    }

    /// [`parameter_id`](Self::parameter_id) for a name that must be there:
    /// resolve it once (at setup) and keep the id for
    /// [`set_float`](Self::set_float) and its kin.
    ///
    /// # Errors
    /// [`ErrorKind::NotFound`](ponko_base::error::ErrorKind::NotFound) for a name
    /// no parameter has (its message lists the parameters), or for a
    /// skeleton without a state machine.
    /// ```
    /// # use ponko_anim::ponko;
    /// use std::sync::Arc;
    /// use ponko::skeleton2d::{Skeleton, SkeletonData};
    /// let s = Skeleton::new(Arc::new(SkeletonData::new()));
    /// let err = s.try_parameter_id("speed").unwrap_err();
    /// assert_eq!(err.to_string(), r#"ponko: unknown animation parameter "speed" (there are no animation parameters)"#);
    /// ```
    pub fn try_parameter_id(&self, name: &str) -> Result<ParamId, ponko_base::error::Error> {
        match &self.graph {
            Some(graph) => graph.try_parameter(name),
            None => Err(ponko_base::error::Error::unknown_name("animation parameter", name, [])),
        }
    }

    /// A parameter's value, `None` for one that isn't there.
    #[must_use]
    pub fn parameter(&self, p: ParamId) -> Option<AnimationParameter> {
        self.parameters.get(p.0).copied()
    }

    /// Sets a float parameter.
    ///
    /// # Panics
    /// If `p` isn't a float parameter or `value` isn't a number;
    /// [`try_set_float`](Self::try_set_float) says why instead.
    pub fn set_float(&mut self, p: ParamId, value: f32) {
        self.try_set_float(p, value).unwrap_or_else(|e| panic!("ponko: {e}"));
    }

    /// Sets a float parameter, or says why not:
    /// [`WrongParameterKind`](AnimationGraphError::WrongParameterKind) for one
    /// that isn't a float parameter (or isn't there),
    /// [`NonFiniteValue`](AnimationGraphError::NonFiniteValue) for NaN or
    /// infinity. Nothing changes on an error.
    ///
    /// # Errors
    /// As above.
    pub fn try_set_float(&mut self, p: ParamId, value: f32) -> Result<(), AnimationGraphError> {
        set_float(&mut self.parameters, p, value)
    }

    /// Sets a bool parameter.
    ///
    /// # Panics
    /// If `p` isn't a bool parameter; [`try_set_bool`](Self::try_set_bool)
    /// says why instead.
    pub fn set_bool(&mut self, p: ParamId, value: bool) {
        self.try_set_bool(p, value).unwrap_or_else(|e| panic!("ponko: {e}"));
    }

    /// Sets a bool parameter, or
    /// [`WrongParameterKind`](AnimationGraphError::WrongParameterKind) for one
    /// that isn't a bool parameter (or isn't there).
    ///
    /// # Errors
    /// As above.
    pub fn try_set_bool(&mut self, p: ParamId, value: bool) -> Result<(), AnimationGraphError> {
        set_bool(&mut self.parameters, p, value)
    }

    /// Sets or clears a trigger (a transition that uses it clears it).
    ///
    /// # Panics
    /// If `p` isn't a trigger; [`try_set_trigger`](Self::try_set_trigger)
    /// says why instead.
    pub fn set_trigger(&mut self, p: ParamId, value: bool) {
        self.try_set_trigger(p, value).unwrap_or_else(|e| panic!("ponko: {e}"));
    }

    /// Sets or clears a trigger, or
    /// [`WrongParameterKind`](AnimationGraphError::WrongParameterKind) for one
    /// that isn't a trigger (or isn't there).
    ///
    /// # Errors
    /// As above.
    pub fn try_set_trigger(&mut self, p: ParamId, value: bool) -> Result<(), AnimationGraphError> {
        set_trigger(&mut self.parameters, p, value)
    }

    /// Takes every event that fired since the last call, oldest first. An
    /// event at the very point where a clip or state is entered fires with
    /// the first update that moves its clock on; the events a state crosses
    /// up to a transition's exit time come before those of the next state.
    pub fn drain_events(&mut self) -> impl Iterator<Item = Arc<str>> + '_ {
        self.events.drain(..)
    }

    /// Takes the oldest event that fired and wasn't taken yet, if any (for
    /// reading them one at a time, as the C API does).
    pub fn next_event(&mut self) -> Option<Arc<str>> {
        (!self.events.is_empty()).then(|| self.events.remove(0))
    }

    /// The bone named `name`.
    #[must_use]
    pub fn bone(&self, name: &str) -> Option<usize> {
        self.data.bone(name)
    }

    /// Bone `bone`'s pose relative to its parent, as last posed.
    ///
    /// # Panics
    /// If `bone` isn't a bone.
    #[must_use]
    pub fn bone_pose(&self, bone: usize) -> BonePose {
        self.pose[bone]
    }

    /// Where bone `bone`'s origin is, in the skeleton's space (before the
    /// entity's transform).
    ///
    /// # Panics
    /// If `bone` isn't a bone.
    #[must_use]
    pub fn bone_position(&self, bone: usize) -> Vec2 {
        self.world[bone].translation
    }

    /// Which way bone `bone` points (its +x axis), in radians in the
    /// skeleton's space.
    ///
    /// # Panics
    /// If `bone` isn't a bone.
    #[must_use]
    pub fn bone_rotation(&self, bone: usize) -> f32 {
        let x = self.world[bone].matrix2.x_axis;
        x.y.atan2(x.x)
    }

    /// Point `local` of bone `bone`'s space in the skeleton's space: the
    /// tip of a bone of length 20 is `bone_point(b, vec2(20.0, 0.0))`.
    ///
    /// # Panics
    /// If `bone` isn't a bone.
    #[must_use]
    pub fn bone_point(&self, bone: usize, local: Vec2) -> Vec2 {
        self.world[bone].transform_point2(local)
    }

    /// Bone `bone`'s matrix in the skeleton's space.
    #[doc(hidden)]
    pub fn bone_matrix(&self, bone: usize) -> Affine2 {
        self.world[bone]
    }

    /// Sets bone `bone`'s pose relative to its parent and updates the
    /// bones below it (for procedural poses after the update; the next
    /// update samples clips over it).
    ///
    /// # Panics
    /// If `bone` isn't a bone.
    pub fn set_bone_pose(&mut self, bone: usize, pose: BonePose) {
        self.pose[bone] = pose;
        self.update_world(bone);
    }

    /// Shows skin `name`. Returns `false` (and changes nothing) if there
    /// is no such skin.
    pub fn set_skin(&mut self, name: &str) -> bool {
        match self.data.skin(name) {
            Some(s) => {
                self.skin = s;
                for shown in &mut self.shown {
                    shown.0 = None;
                    shown.1 = None;
                }
                self.pose_slots();
                true
            }
            None => false,
        }
    }

    /// The skin it shows.
    #[must_use]
    pub fn skin(&self) -> &str {
        &self.data.skins[self.skin]
    }

    /// Makes slot `slot` show attachment `name` (`Some(None)`: nothing)
    /// whatever clips key, or with `None` lets clips and the rest pose
    /// decide again.
    ///
    /// # Panics
    /// If `slot` isn't a slot.
    pub fn set_attachment(&mut self, slot: usize, name: Option<Option<&str>>) {
        self.overrides[slot] = name.map(|n| n.map(Into::into));
        self.pose_slots();
    }

    /// The attachment slot `slot` shows, by name.
    ///
    /// # Panics
    /// If `slot` isn't a slot.
    #[must_use]
    pub fn attachment(&self, slot: usize) -> Option<&str> {
        if !self.slots[slot].visible {
            return None;
        }
        self.shown[slot].0.as_deref()
    }

    /// The slots in the order they are drawn, bottom to top.
    #[must_use]
    pub fn draw_order(&self) -> &[u16] {
        &self.draw_order
    }

    /// Slot `slot`'s tint as last posed.
    #[doc(hidden)]
    pub fn slot_color(&self, slot: usize) -> Color {
        self.slots[slot].color
    }

    /// The data index of what slot `slot` draws, if anything.
    #[doc(hidden)]
    pub fn shown(&self, slot: usize) -> Option<usize> {
        if self.slots[slot].visible {
            self.shown[slot].1
        } else {
            None
        }
    }

    /// The box around everything it shows as last posed, in the skeleton's
    /// space; `None` if it shows nothing. A deform that a clip keys doesn't
    /// count.
    #[must_use]
    pub fn bounds(&self) -> Option<Rect> {
        let mut around: Option<Rect> = None;
        let mut take = |p: Vec2| {
            let all = around.get_or_insert(Rect { min: p, max: p });
            *all = Rect {
                min: all.min.min(p),
                max: all.max.max(p),
            };
        };
        for slot in 0..self.slots.len() {
            let Some(named) = self.shown(slot).map(|a| &self.data.attachments[a]) else {
                continue;
            };
            match &named.attachment {
                Attachment::Sprite(part) => {
                    let to = self.world[self.data.slots[slot].bone] * part.offset.matrix();
                    for corner in [Vec2::ZERO, Vec2::X, Vec2::Y, Vec2::ONE] {
                        take(to.transform_point2((corner - part.pivot) * part.size));
                    }
                }
                Attachment::Mesh(_) => {
                    for binds in named.binds.chunks(4) {
                        let at = |&(bone, local, weight): &(u16, Vec2, f32)| {
                            self.world[usize::from(bone)].transform_point2(local) * weight
                        };
                        take(binds.iter().map(at).sum());
                    }
                }
                Attachment::Clipping(_) | Attachment::Path(_) => {}
            }
        }
        around
    }

    /// The deform offsets of the mesh slot `slot` shows (data index
    /// `attachment`), if a clip deforms it now.
    #[doc(hidden)]
    pub fn deform(&self, slot: usize, attachment: usize) -> Option<&[Vec2]> {
        let (on, offsets) = &self.deform[slot];
        (*on == Some(attachment)).then_some(offsets.as_slice())
    }

    /// Makes IK constraint `ik` reach for `target` (in the skeleton's
    /// space) instead of its target bone; `None` goes back to the bone.
    ///
    /// # Panics
    /// If `ik` isn't a constraint of the data.
    pub fn set_ik_target(&mut self, ik: usize, target: Option<Vec2>) {
        self.ik_targets[ik] = target.filter(|t| t.is_finite());
    }

    /// Sets how much IK constraint `ik` applies, 0 to 1, while no clip
    /// keys its mix (an [`IkTrack`](super::IkTrack) replaces it).
    ///
    /// # Panics
    /// If `ik` isn't a constraint of the data.
    pub fn set_ik_mix(&mut self, ik: usize, mix: f32) {
        self.ik_mix[ik] = if mix.is_finite() { mix.clamp(0.0, 1.0) } else { 0.0 };
    }

    /// Turns bone `bone` so its +x axis points at `target` (skeleton
    /// space), `mix` of the way (0 to 1), and updates the bones below it.
    /// Exact with uniform scales; a mirrored parent turns it the mirrored way.
    ///
    /// ```
    /// # use ponko_anim::ponko;
    /// use ponko::prelude::*;
    /// use ponko::skeleton2d::{BonePose, Skeleton, SkeletonData};
    /// let mut data = SkeletonData::new();
    /// let head = data.add_bone("head", None, BonePose::IDENTITY, 10.0);
    /// let mut s = Skeleton::new(std::sync::Arc::new(data));
    /// s.look_at(head, vec2(0.0, 50.0), 1.0);
    /// assert!((s.bone_rotation(head) - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
    /// ```
    ///
    /// # Panics
    /// If `bone` isn't a bone.
    pub fn look_at(&mut self, bone: usize, target: Vec2, mix: f32) {
        let mix = clamp_mix(mix);
        let from = self.world[bone].translation;
        if mix == 0.0 || !target.is_finite() || (target - from).length_squared() < 1e-12 {
            return;
        }
        let want = (target - from).y.atan2((target - from).x);
        self.turn(bone, angle_delta(self.bone_rotation(bone), want) * mix);
    }

    /// Bends `upper` and its child `lower` so the tip of `lower` (its
    /// length along +x) reaches `target` (skeleton space), or comes as
    /// close as the bones' lengths allow, `mix` of the way. `bend_positive`:
    /// the joint between them turns clockwise on screen; else the other
    /// way. Only rotations change. Exact with uniform scales.
    ///
    /// ```
    /// # use ponko_anim::ponko;
    /// use ponko::prelude::*;
    /// use ponko::skeleton2d::{BonePose, Skeleton, SkeletonData};
    /// let mut data = SkeletonData::new();
    /// let thigh = data.add_bone("thigh", None, BonePose::IDENTITY, 10.0);
    /// let shin = data.add_bone("shin", Some(thigh), BonePose::at(vec2(10.0, 0.0)), 10.0);
    /// let mut s = Skeleton::new(std::sync::Arc::new(data));
    /// s.two_bone_ik(thigh, shin, vec2(12.0, 5.0), true, 1.0);
    /// assert!(s.bone_point(shin, vec2(10.0, 0.0)).distance(vec2(12.0, 5.0)) < 1e-3);
    /// ```
    ///
    /// # Panics
    /// If a bone isn't there or `lower`'s parent isn't `upper`.
    pub fn two_bone_ik(&mut self, upper: usize, lower: usize, target: Vec2, bend_positive: bool, mix: f32) {
        assert!(
            self.data.bones[lower].parent == Some(upper),
            "ponko: two-bone IK needs the second bone to be a child of the first"
        );
        let mix = clamp_mix(mix);
        if mix == 0.0 || !target.is_finite() {
            return;
        }
        let a = self.world[upper].translation;
        let b = self.world[lower].translation;
        let tip = |s: &Self| s.world[lower].transform_point2(Vec2::new(s.data.bones[lower].length, 0.0));
        let l1 = a.distance(b);
        let l2 = b.distance(tip(self));
        let to = target - a;
        let d = to.length();
        if l1 < 1e-6 || d < 1e-6 {
            return;
        }
        let reach = d.clamp((l1 - l2).abs(), l1 + l2);
        let cos = ((l1 * l1 + reach * reach - l2 * l2) / (2.0 * l1 * reach)).clamp(-1.0, 1.0);
        let base = to.y.atan2(to.x);
        let upper_angle = if bend_positive {
            base - cos.acos()
        } else {
            base + cos.acos()
        };
        let now = (b - a).y.atan2((b - a).x);
        self.turn(upper, angle_delta(now, upper_angle) * mix);
        if l2 > 1e-6 {
            let b = self.world[lower].translation;
            let want = (target - b).y.atan2((target - b).x);
            let t = tip(self) - b;
            self.turn(lower, angle_delta(t.y.atan2(t.x), want) * mix);
        }
    }

    /// Turns `bone` by `angle` radians in the skeleton's space.
    fn turn(&mut self, bone: usize, angle: f32) {
        let of = &self.data.bones[bone];
        let mirrored = of.inherit.mirrors() && of.parent.is_some_and(|p| self.world[p].matrix2.determinant() < 0.0);
        self.pose[bone].rotation += if mirrored { -angle } else { angle };
        self.update_world(bone);
    }

    /// Recomputes the skeleton-space matrices of `from` and the bones
    /// after it (children always come after their parents).
    /// Where bone `i` is by its pose.
    fn posed(&self, i: usize) -> Affine2 {
        let bone = &self.data.bones[i];
        bone.inherit.world(bone.parent.map(|p| &self.world[p]), &self.pose[i])
    }

    /// The pose that puts bone `i` at `world`. Below a parent without a size
    /// it keeps the one it has.
    fn pose_at(&self, i: usize, world: Affine2) -> BonePose {
        let bone = &self.data.bones[i];
        let pose = bone.inherit.pose(bone.parent.map(|p| &self.world[p]), world);
        pose.unwrap_or(self.pose[i])
    }

    fn update_world(&mut self, from: usize) {
        for i in from..self.world.len() {
            self.world[i] = self.posed(i);
        }
    }

    /// Advances `dt` seconds (0 or more): applies a queued
    /// [`play`](Self::play) or crossfade, or takes the graph's first
    /// matching transition, moves the clock, collects events, samples the
    /// clips (blending fades and 1D blends), sets slots and draw order,
    /// and applies the IK constraints.
    ///
    /// # Panics
    /// If `dt` is negative or not a number.
    pub fn update(&mut self, dt: f32) {
        assert!(dt.is_finite() && dt >= 0.0, "ponko: dt must be 0 or more");
        let mut command = self.pending.take();
        if command.is_none()
            && let (
                Some(graph),
                Some(Play {
                    what: Playing::State(state),
                    time,
                    looping,
                }),
            ) = (&self.graph, self.play)
        {
            let play = Play {
                what: Playing::State(state),
                time,
                looping,
            };
            let next = self.advance(play, dt).time;
            let selected = select_transition(&graph.transitions, &self.parameters, state, |exit| {
                next >= f64::from(exit)
            });
            if let Some(i) = selected {
                let graph = graph.clone();
                let t = &graph.transitions[i];
                // It leaves at its exit time, which this update reaches.
                if let (Some(_), Some(exit)) = (t.from, t.exit_time) {
                    self.collect_events(play, dt, next, Some(f64::from(exit)));
                }
                consume_triggers(&mut self.parameters, t);
                command = Some((
                    Playing::State(t.to.0),
                    t.duration,
                    t.offset,
                    graph.states[t.to.0].looping,
                ));
            }
        }
        if let Some((what, duration, offset, looping)) = command {
            let new = Play {
                what,
                time: f64::from(if looping { offset } else { offset.min(1.0) }),
                looping,
            };
            self.fade = match (self.play, duration > 0.0) {
                (Some(play), true) => {
                    let interrupts = self.fade.is_some();
                    if interrupts {
                        self.freeze();
                    }
                    Some(Fade {
                        from: (!interrupts).then_some(play),
                        elapsed: 0.0,
                        duration,
                    })
                }
                _ => None,
            };
            self.play = Some(new);
            self.entered = true;
        }
        if let Some(play) = self.play {
            let next = self.advance(play, dt);
            self.collect_events(play, dt, next.time, None);
            self.play = Some(next);
            if dt > 0.0 {
                self.entered = false;
            }
        }
        if let Some(mut fade) = self.fade.take() {
            fade.elapsed += dt;
            fade.from = fade.from.map(|from| self.advance(from, dt));
            if fade.elapsed < fade.duration {
                self.fade = Some(fade);
            }
        }
        self.pose_bones();
        self.pose_constraints();
        self.pose_slots();
        self.physics_delta = dt;
        self.solve();
    }

    /// The engine's update of the skeleton on `entity`, which is at `at`.
    #[doc(hidden)]
    pub fn follow(&mut self, entity: Entity, at: Option<&Transform>, dt: f32) {
        if self.manual {
            self.placed = None;
            return;
        }
        if dt > 0.0 {
            if let (Some((on, from)), Some(to)) = (self.placed, at)
                && on == entity
            {
                self.moved(from, *to);
            }
            if let Some(at) = at {
                self.stand(at);
            }
            self.placed = at.map(|t| (entity, *t));
        }
        self.update(dt);
    }

    /// Tells the physics constraints that the skeleton moved and turned from
    /// `from` to `to`, so their bones lag at the next
    /// [`update`](Self::update), as much as
    /// [`physics_movement`](Self::physics_movement) says. The engine does this
    /// with the entity's transform before its own updates, and wind and
    /// gravity push the same way in the world however it is turned or
    /// flipped; a
    /// [`manual`](Self::manual) skeleton calls it before each update. A flip or
    /// another change of scale isn't movement and swings nothing. For a
    /// teleport, leave it out or call [`reset_physics`](Self::reset_physics).
    ///
    /// ```
    /// # use ponko_anim::ponko;
    /// use ponko::{d2::Transform, prelude::*};
    /// use ponko::skeleton2d::{BonePose, PhysicsConstraint, Skeleton, SkeletonData};
    /// let mut data = SkeletonData::new();
    /// let cape = data.add_bone("cape", None, BonePose::IDENTITY, 10.0);
    /// let mut lag = PhysicsConstraint::new("lag", cape);
    /// lag.x = 1.0;
    /// data.add_physics_constraint(lag);
    /// let mut hero = Skeleton::new(std::sync::Arc::new(data));
    /// hero.manual = true;
    /// hero.update(1.0 / 60.0);
    /// hero.moved(Transform::at(vec2(0.0, 0.0)), Transform::at(vec2(5.0, 0.0)));
    /// hero.update(1.0 / 60.0);
    /// assert!(hero.bone_position(cape).x < -4.0, "the cape stayed behind");
    /// ```
    pub fn moved(&mut self, from: Transform, to: Transform) {
        self.stand(&to);
        let share = self.physics_movement;
        if self.springs.is_empty() || !(share.is_finite() && share > 0.0) {
            return;
        }
        // Both in the new scale, measured from the new place: only the way
        // between them counts, exactly so far from the origin too.
        let back = (from.position - to.position) * share;
        let turned = angle_delta(from.rotation, to.rotation) * share;
        let was = Affine2::from_scale_angle_translation(to.scale, to.rotation - turned, back);
        let is = Affine2::from_scale_angle_translation(to.scale, to.rotation, Vec2::ZERO);
        let by = is.inverse() * was;
        if by.is_finite() {
            for s in &mut self.springs {
                s.moved(by);
            }
        }
    }

    /// The skeleton is turned and flipped as `at` is: its physics
    /// constraints' wind and gravity keep their direction in the world.
    fn stand(&mut self, at: &Transform) {
        let flip = Vec2::ONE.copysign(at.scale);
        let turned = Mat2::from_diagonal(flip) * Mat2::from_angle(-at.rotation);
        if turned.is_finite() {
            self.to_skeleton = turned;
        }
    }

    /// Starts every physics constraint's springs over from where its bone
    /// is now, as if the skeleton had always stood there. Call it as the
    /// entity teleports, so that nothing swings from the jump.
    pub fn reset_physics(&mut self) {
        for s in &mut self.springs {
            s.reset();
        }
    }

    /// `play` advanced by `dt` seconds.
    fn advance(&self, play: Play, dt: f32) -> Play {
        let (duration, speed) = self.duration_and_speed(play.what);
        let mut time = if duration > 0.0 {
            play.time + f64::from(dt * speed / duration)
        } else {
            1.0
        };
        if !time.is_finite() {
            time = play.time;
        }
        if !play.looping {
            time = time.clamp(0.0, 1.0);
        }
        Play { time, ..play }
    }

    /// How long one loop of `what` is, in seconds, and its speed.
    fn duration_and_speed(&self, what: Playing) -> (f32, f32) {
        match what {
            Playing::Clip(c) => (self.data.clips[c].duration, self.speed),
            Playing::State(s) => {
                let state = &self.graph.as_ref().expect("a graph").states[s];
                let duration = match &state.motion {
                    SkeletonMotion::Clip(c) => self.data.clips[*c].duration,
                    SkeletonMotion::Blend1D { parameter, children } => {
                        let (a, b, f) = blend_children(children, float(&self.parameters, *parameter));
                        let da = self.data.clips[a].duration;
                        da + (self.data.clips[b].duration - da) * f
                    }
                };
                (duration, state.speed * self.speed)
            }
        }
    }

    /// The clip that decides slots, draw order and events for `what`
    /// (a blend's stronger side), and where in it `time` is, in seconds.
    fn dominant(&self, what: Playing, time: f64, looping: bool) -> (usize, f32) {
        let clip = match what {
            Playing::Clip(c) => c,
            Playing::State(s) => match &self.graph.as_ref().expect("a graph").states[s].motion {
                SkeletonMotion::Clip(c) => *c,
                SkeletonMotion::Blend1D { parameter, children } => {
                    let (a, b, f) = blend_children(children, float(&self.parameters, *parameter));
                    if f > 0.5 { b } else { a }
                }
            },
        };
        (clip, phase(time, looping) * self.data.clips[clip].duration)
    }

    /// Collects the events `play` crosses from its time to `to` in `dt`, or
    /// only up to normalized time `exit`, where it is left; and starts over
    /// the springs whose physics keys reset on the way.
    fn collect_events(&mut self, play: Play, dt: f32, to: f64, exit: Option<f64>) {
        if dt <= 0.0 {
            return;
        }
        let (clip, _) = self.dominant(play.what, play.time, play.looping);
        let data = self.data.clone();
        let clip = &data.clips[clip];
        let played = Played {
            from: play.time,
            to: exit.map_or(to, |exit| to.min(exit)).max(play.time),
            // A clip without a length has no loops.
            looping: play.looping && clip.duration > 0.0,
            entered: self.entered,
            left: exit.is_some(),
        };
        played.collect(&clip.events, &mut self.events);
        if clip.duration <= 0.0 {
            return;
        }
        for track in &clip.physics {
            let reset = |&seconds: &f32| played.crosses((seconds / clip.duration).clamp(0.0, 1.0));
            if track.reset.iter().any(reset) {
                match track.constraint {
                    Some(c) => self.springs[c].reset(),
                    None => self.reset_physics(),
                }
            }
        }
    }

    /// Keeps the mix of the running fade as what the next one starts from.
    fn freeze(&mut self) {
        let f = &mut self.frozen;
        f.pose.clone_from(&self.base);
        f.values.clone_from(&self.values[0]);
        f.slots.clone_from(&self.slots);
        f.draw_order.clone_from(&self.draw_order);
        f.bend.clone_from(&self.bend);
        f.deform.resize_with(self.deform.len(), Default::default);
        for (to, (on, offsets)) in f.deform.iter_mut().zip(&self.deform) {
            to.0 = *on;
            to.1.clone_from(offsets);
        }
    }

    /// Samples what plays (and what it fades from) into `pose`.
    fn pose_bones(&mut self) {
        let data = self.data.clone();
        let rest_pose = |out: &mut Vec<BonePose>| {
            for (o, b) in out.iter_mut().zip(&data.bones) {
                *o = b.rest;
            }
        };
        let mut pose = std::mem::take(&mut self.pose);
        let mut scratch = std::mem::take(&mut self.scratch);
        let mut blend = std::mem::take(&mut self.blend);
        rest_pose(&mut pose);
        if let Some(play) = self.play {
            self.sample(play, &mut pose, &mut scratch);
        }
        if let Some(fade) = self.fade {
            let from = match fade.from {
                Some(from) => {
                    rest_pose(&mut blend);
                    self.sample(from, &mut blend, &mut scratch);
                    &blend
                }
                None => &self.frozen.pose,
            };
            let w = fade.weight();
            for (p, b) in pose.iter_mut().zip(from) {
                *p = p.lerp(*b, w);
            }
            self.base.clone_from(&pose);
        }
        self.pose = pose;
        self.scratch = scratch;
        self.blend = blend;
    }

    /// Every constraint's values: its own (the game's IK mix), replaced by
    /// what plays where it keys them, mixed across a crossfade.
    fn pose_constraints(&mut self) {
        let data = self.data.clone();
        if data.constraints.is_empty() {
            return;
        }
        let layout = data.constraint_layout();
        let [mut values, mut setup, mut from, mut scratch] = std::mem::take(&mut self.values);
        data.constraint_values(&mut setup);
        setup[..self.ik_mix.len()].copy_from_slice(&self.ik_mix);
        values.clone_from(&setup);
        let sample = |s: &Self, play: Play, out: &mut [f32], scratch: &mut [f32]| {
            let at = |clip: usize| phase(play.time, play.looping) * data.clips[clip].duration;
            let (a, b, f) = s.clips_of(play.what);
            data.clips[a].sample_constraints(at(a), &layout, out);
            if f > 0.0 && b != a {
                scratch.copy_from_slice(&setup);
                data.clips[b].sample_constraints(at(b), &layout, scratch);
                for (o, v) in out.iter_mut().zip(scratch.iter()) {
                    *o += (v - *o) * f;
                }
            }
        };
        if let Some(play) = self.play {
            sample(self, play, &mut values, &mut scratch);
        }
        if let Some(fade) = self.fade {
            match fade.from {
                Some(play) => {
                    from.clone_from(&setup);
                    sample(self, play, &mut from, &mut scratch);
                }
                None => from.clone_from(&self.frozen.values),
            }
            let w = fade.weight();
            for (o, v) in values.iter_mut().zip(&from) {
                *o += (v - *o) * w;
            }
        }
        self.values = [values, setup, from, scratch];
    }

    /// The clips `what` plays: one clip (twice, weight 0), or a 1D blend's
    /// two around its parameter and how far toward the second.
    fn clips_of(&self, what: Playing) -> (usize, usize, f32) {
        match what {
            Playing::Clip(c) => (c, c, 0.0),
            Playing::State(s) => match &self.graph.as_ref().expect("a graph").states[s].motion {
                SkeletonMotion::Clip(c) => (*c, *c, 0.0),
                SkeletonMotion::Blend1D { parameter, children } => {
                    blend_children(children, float(&self.parameters, *parameter))
                }
            },
        }
    }

    /// The deform offsets `play` gives attachment `a` (data index) into
    /// `out`, a blend's two clips mixed; `false` if no clip of it deforms
    /// `a`.
    fn deform_of(&self, play: Play, a: usize, out: &mut Vec<Vec2>, scratch: &mut Vec<Vec2>) -> bool {
        let data = &self.data;
        let named = &data.attachments[a];
        let at = |clip: usize| phase(play.time, play.looping) * data.clips[clip].duration;
        let (ca, cb, f) = self.clips_of(play.what);
        let sample_into = |clip: usize, out: &mut Vec<Vec2>| match data.clips[clip]
            .deform
            .iter()
            .find(|t| t.slot == named.slot && t.skin == named.skin && t.attachment == named.name)
        {
            Some(t) => sample_deform(&t.keys, at(clip), out),
            None => {
                out.clear();
                out.resize(named.binds.len(), Vec2::ZERO);
                false
            }
        };
        let mut any = sample_into(ca, out);
        if f > 0.0 && cb != ca {
            any |= sample_into(cb, scratch);
            if any {
                for (o, s) in out.iter_mut().zip(scratch.iter()) {
                    *o += (*s - *o) * f;
                }
            }
        }
        any
    }

    /// Samples `play` into `out` (already at rest); `scratch` is space for
    /// a blend's second clip.
    fn sample(&self, play: Play, out: &mut [BonePose], scratch: &mut [BonePose]) {
        let data = &self.data;
        let at = |clip: usize| phase(play.time, play.looping) * data.clips[clip].duration;
        let clip = match play.what {
            Playing::Clip(c) => c,
            Playing::State(s) => match &self.graph.as_ref().expect("a graph").states[s].motion {
                SkeletonMotion::Clip(c) => *c,
                SkeletonMotion::Blend1D { parameter, children } => {
                    let (a, b, f) = blend_children(children, float(&self.parameters, *parameter));
                    data.clips[a].sample_bones(at(a), &data.bones, out);
                    if f > 0.0 && b != a {
                        for (o, bone) in scratch.iter_mut().zip(&data.bones) {
                            *o = bone.rest;
                        }
                        data.clips[b].sample_bones(at(b), &data.bones, scratch);
                        for (o, s) in out.iter_mut().zip(scratch.iter()) {
                            *o = o.lerp(*s, f);
                        }
                    }
                    return;
                }
            },
        };
        data.clips[clip].sample_bones(at(clip), &data.bones, out);
    }

    /// Sets each slot's attachment, visibility and color, the draw order and
    /// which way IK chains bend, from the rest pose, the keys of the clip
    /// that shows the most now and the game's overrides.
    fn pose_slots(&mut self) {
        let data = self.data.clone();
        // A fade's old side decides until the new one is as strong.
        let side = match self.fade {
            Some(fade) if fade.weight() > 0.5 => fade.from,
            _ => self.play,
        };
        let frozen = self.fade.is_some_and(|f| f.from.is_none() && f.weight() > 0.5);
        let clip = side.map(|p| self.dominant(p.what, p.time, p.looping));
        for (i, slot) in data.slots.iter().enumerate() {
            let mut name = slot.attachment.clone();
            let mut visible = true;
            let mut color = slot.color;
            if frozen {
                let slot = &self.frozen.slots[i];
                name.clone_from(&slot.attachment);
                (visible, color) = (slot.visible, slot.color);
            } else if let Some((c, seconds)) = clip
                && let Some(track) = data.clips[c].slots.iter().find(|t| t.slot == i)
            {
                if let Some(n) = step(&track.attachment, seconds) {
                    name.clone_from(n);
                }
                if let Some(v) = step(&track.visible, seconds) {
                    visible = *v;
                }
                if let Some(c) = sample(&track.color, seconds) {
                    color = c;
                }
                if let Some(a) = sample(&track.alpha, seconds) {
                    color.a = a;
                }
            }
            self.slots[i] = SlotPose {
                attachment: name.clone(),
                visible,
                color,
            };
            if let Some(o) = &self.overrides[i] {
                name.clone_from(o);
            }
            let shown = &mut self.shown[i];
            let same = match (&shown.0, &name) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
                (None, None) => true,
                _ => false,
            };
            if !same || (name.is_some() && shown.1.is_none()) {
                shown.1 = name.as_deref().and_then(|n| data.find(self.skin, i, n));
                shown.0 = name;
            }
        }
        for d in &mut self.deform {
            d.0 = None;
        }
        let deforms = |p: Option<Play>, s: &Self| {
            p.is_some_and(|p| {
                let (a, b, _) = s.clips_of(p.what);
                !data.clips[a].deform.is_empty() || !data.clips[b].deform.is_empty()
            })
        };
        let frozen_deforms =
            self.fade.is_some_and(|f| f.from.is_none()) && self.frozen.deform.iter().any(|d| d.0.is_some());
        if deforms(self.play, self) || deforms(self.fade.and_then(|f| f.from), self) || frozen_deforms {
            let [mut a_side, mut b_side, mut scratch] = std::mem::take(&mut self.deform_scratch);
            for slot in 0..data.slots.len() {
                let Some(a) = self.shown[slot].1 else {
                    continue;
                };
                if data.attachments[a].attachment.weighted().is_none() {
                    continue;
                }
                let mut out = std::mem::take(&mut self.deform[slot].1);
                let mut any = match self.play {
                    Some(p) => self.deform_of(p, a, &mut out, &mut scratch),
                    None => false,
                };
                if let Some(fade) = self.fade {
                    let from = match fade.from {
                        Some(from) => self.deform_of(from, a, &mut a_side, &mut scratch),
                        None => {
                            let (on, offsets) = &self.frozen.deform[slot];
                            a_side.clear();
                            if *on == Some(a) {
                                a_side.extend_from_slice(offsets);
                            } else {
                                a_side.resize(data.attachments[a].binds.len(), Vec2::ZERO);
                            }
                            *on == Some(a)
                        }
                    };
                    if from || any {
                        if !any {
                            out.clear();
                            out.resize(a_side.len(), Vec2::ZERO);
                        }
                        let w = fade.weight();
                        for (o, v) in out.iter_mut().zip(&a_side) {
                            *o += (*v - *o) * w;
                        }
                        any = true;
                    }
                }
                b_side.clear();
                self.deform[slot] = (any.then_some(a), out);
            }
            self.deform_scratch = [a_side, b_side, scratch];
        }
        if frozen {
            self.bend.clone_from(&self.frozen.bend);
            self.draw_order.clone_from(&self.frozen.draw_order);
            return;
        }
        for (i, ik) in data.ik.iter().enumerate() {
            self.bend[i] = clip
                .and_then(|(c, seconds)| {
                    let track = data.clips[c].ik.iter().find(|t| t.constraint == i)?;
                    step(&track.bend_positive, seconds).copied()
                })
                .unwrap_or(ik.bend_positive);
        }
        let order = clip.and_then(|(c, seconds)| step(&data.clips[c].draw_order, seconds).cloned().flatten());
        match order {
            Some(order) => self.draw_order.copy_from_slice(&order),
            None => {
                for (i, o) in self.draw_order.iter_mut().enumerate() {
                    *o = i as u16;
                }
            }
        }
    }

    /// Skeleton-space matrices from the pose, then the IK and transform
    /// constraints in their order.
    fn solve(&mut self) {
        self.update_world(0);
        let data = self.data.clone();
        let layout = data.constraint_layout();
        for &c in &data.constraints {
            match c {
                Constraint::Ik(i) => {
                    let ik = &data.ik[i];
                    let mix = self.values[0][i];
                    let target = self.ik_targets[i].unwrap_or(self.world[ik.target].translation);
                    match ik.bones[..] {
                        [bone] => self.look_at(bone, target, mix),
                        [upper, lower] => {
                            self.two_bone_ik(upper, lower, target, self.bend[i], mix);
                        }
                        _ => {}
                    }
                }
                Constraint::Transform(i) => {
                    let o = layout.transforms + 6 * i;
                    let mut mix = [0.0; 6];
                    mix.copy_from_slice(&self.values[0][o..o + 6]);
                    self.apply_transform(&data.transforms[i], mix);
                }
                Constraint::Path(i) => self.apply_path(&data, i, layout.paths + PATH_VALUES * i),
                Constraint::Physics(i) => {
                    let c = &data.physics[i];
                    let o = layout.physics + PHYSICS_VALUES * i;
                    let mut v = [0.0; PHYSICS_VALUES];
                    v.copy_from_slice(&self.values[0][o..o + PHYSICS_VALUES]);
                    let mut m = self.world[c.bone];
                    let length = data.bones[c.bone].length;
                    super::physics::apply(
                        c,
                        v,
                        length,
                        self.physics_delta,
                        self.to_skeleton,
                        &mut self.springs[i],
                        &mut m,
                    );
                    self.world[c.bone] = m;
                    self.settle(std::slice::from_ref(&c.bone));
                }
            }
        }
        self.physics_delta = 0.0;
    }

    /// Places path constraint `i`'s bones along the path its slot shows
    /// (its values at `o`).
    fn apply_path(&mut self, data: &SkeletonData, i: usize, o: usize) {
        let c = &data.paths[i];
        let Some(a) = self.shown[c.target].1 else {
            return;
        };
        let named = &data.attachments[a];
        let Attachment::Path(path) = &named.attachment else {
            return;
        };
        let mut v = [0.0; PATH_VALUES];
        v.copy_from_slice(&self.values[0][o..o + PATH_VALUES]);
        let mut scratch = std::mem::take(&mut self.path_scratch);
        let deform = self.deform(c.target, a);
        let posed = scratch.posed();
        posed.extend((0..path.vertices.len()).map(|k| skinned(&self.world, named, deform, k)));
        let mirrored = self.world[data.slots[c.target].bone].matrix2.determinant() < 0.0;
        let lengths = |b: usize| data.bones[b].length;
        if super::path::apply(c, v, lengths, path, mirrored, &mut self.world, &mut scratch) {
            self.settle(&c.bones);
        }
        self.path_scratch = scratch;
    }

    /// After a constraint set the skeleton-space matrices of `bones`: their
    /// poses relative to their parents follow, and the bones below them
    /// move with them.
    fn settle(&mut self, bones: &[usize]) {
        let Some(&first) = bones.iter().min() else {
            return;
        };
        for i in first..self.world.len() {
            if bones.contains(&i) {
                self.pose[i] = self.pose_at(i, self.world[i]);
            } else if self.data.bones[i].parent.is_some() {
                self.world[i] = self.posed(i);
            }
        }
    }

    /// Moves `c`'s bones toward (or by) its target's transform, as Spine's
    /// transform constraints do, and updates the bones below each.
    fn apply_transform(&mut self, c: &TransformConstraint, mix: [f32; 6]) {
        let target = self.world[c.target];
        let target_pose = self.pose[c.target];
        for &bone in &c.bones {
            let pose = if c.local {
                local_transform(c, mix, self.pose[bone], target_pose)
            } else {
                let world = world_transform(c, mix, self.world[bone], target);
                self.pose_at(bone, world)
            };
            self.pose[bone] = pose;
            self.update_world(bone);
        }
    }
}

/// An angle wrapped into `-pi..pi`.
fn wrap(angle: f32) -> f32 {
    angle_delta(0.0, angle)
}

/// The direction of `v`, radians.
fn direction(v: Vec2) -> f32 {
    v.y.atan2(v.x)
}

/// Bone matrix `m` moved by transform constraint `c` in skeleton space,
/// toward (absolute) or by (relative) the target's matrix `t`.
fn world_transform(c: &TransformConstraint, mix: [f32; 6], mut m: Affine2, t: Affine2) -> Affine2 {
    let [mix_rotate, mix_x, mix_y, mix_scale_x, mix_scale_y, mix_shear_y] = mix;
    let mix_translate = Vec2::new(mix_x, mix_y);
    let (tx, ty) = (t.matrix2.x_axis, t.matrix2.y_axis);
    // A mirrored target turns the offsets the mirrored way.
    let reflect = if t.matrix2.determinant() > 0.0 { 1.0 } else { -1.0 };
    let offset_rotation = c.offset_rotation * reflect;
    let offset_shear = c.offset_shear_y * reflect;
    if mix_rotate != 0.0 {
        let mut r = direction(tx) + offset_rotation;
        if !c.relative {
            r -= direction(m.matrix2.x_axis);
        }
        m.matrix2 = glam::Mat2::from_angle(wrap(r) * mix_rotate) * m.matrix2;
    }
    if mix_translate != Vec2::ZERO {
        let to = t.transform_point2(c.offset_translation);
        m.translation += if c.relative { to } else { to - m.translation } * mix_translate;
    }
    let mut axes = [m.matrix2.x_axis, m.matrix2.y_axis];
    for (axis, (target_axis, offset, mix)) in axes
        .iter_mut()
        .zip([(tx, c.offset_scale.x, mix_scale_x), (ty, c.offset_scale.y, mix_scale_y)])
    {
        if mix == 0.0 {
            continue;
        }
        let s = axis.length();
        let k = if c.relative {
            (target_axis.length() - 1.0 + offset) * mix + 1.0
        } else if s != 0.0 {
            (s + (target_axis.length() - s + offset) * mix) / s
        } else {
            1.0
        };
        *axis *= k;
    }
    m.matrix2 = glam::Mat2::from_cols(axes[0], axes[1]);
    if mix_shear_y != 0.0 {
        let (bx, by) = (m.matrix2.x_axis, m.matrix2.y_axis);
        // The target's y axis's angle from its x axis, a quarter turn
        // without shear; the bone's y axis turns toward the same.
        let target_shear = wrap(direction(ty) - direction(tx));
        let r = if c.relative {
            direction(by) + (target_shear - std::f32::consts::FRAC_PI_2 + offset_shear) * mix_shear_y
        } else {
            let own = wrap(direction(by) - direction(bx));
            direction(by) + (wrap(target_shear - own) + offset_shear) * mix_shear_y
        };
        m.matrix2.y_axis = Vec2::from_angle(r) * by.length();
    }
    m
}

/// Bone pose `pose` moved by transform constraint `c` relative to its
/// parent, toward (absolute) or by (relative) the target's pose `t`.
fn local_transform(c: &TransformConstraint, mix: [f32; 6], mut pose: BonePose, t: BonePose) -> BonePose {
    let [mix_rotate, mix_x, mix_y, mix_scale_x, mix_scale_y, mix_shear_y] = mix;
    let (mix_translate, mix_scale) = (Vec2::new(mix_x, mix_y), Vec2::new(mix_scale_x, mix_scale_y));
    if c.relative {
        pose.rotation += (t.rotation + c.offset_rotation) * mix_rotate;
        pose.translation += (t.translation + c.offset_translation) * mix_translate;
        pose.scale *= (t.scale - Vec2::ONE + c.offset_scale) * mix_scale + Vec2::ONE;
        pose.shear.y += (t.shear.y + c.offset_shear_y) * mix_shear_y;
    } else {
        pose.rotation += wrap(t.rotation - pose.rotation + c.offset_rotation) * mix_rotate;
        pose.translation += (t.translation - pose.translation + c.offset_translation) * mix_translate;
        pose.scale += (t.scale - pose.scale + c.offset_scale) * mix_scale;
        pose.shear.y += wrap(t.shear.y - pose.shear.y + c.offset_shear_y) * mix_shear_y;
    }
    pose
}

fn clamp_mix(mix: f32) -> f32 {
    if mix.is_finite() { mix.clamp(0.0, 1.0) } else { 0.0 }
}

/// Where in one loop normalized `time` is, 0..1.
fn phase(time: f64, looping: bool) -> f32 {
    if looping {
        time.rem_euclid(1.0) as f32
    } else {
        time.clamp(0.0, 1.0) as f32
    }
}

fn float(parameters: &[AnimationParameter], p: ParamId) -> f32 {
    crate::graph::float_parameter(parameters, p)
}

/// The two clips of a 1D blend around `value` and how far toward the second.
pub(crate) fn blend_children(children: &[(f32, usize)], value: f32) -> (usize, usize, f32) {
    let hi = children.partition_point(|(t, _)| *t <= value);
    if hi == 0 {
        (children[0].1, children[0].1, 0.0)
    } else if hi == children.len() {
        (children[hi - 1].1, children[hi - 1].1, 0.0)
    } else {
        let (t0, a) = children[hi - 1];
        let (t1, b) = children[hi];
        (a, b, (value - t0) / (t1 - t0))
    }
}

/// Where vertex `v` of the mesh, mask or path `named` is with bone
/// matrices `world`: its influences' bones as posed, plus a deform's
/// offsets in those bones' spaces.
pub(crate) fn skinned(world: &[Affine2], named: &Named, deform: Option<&[Vec2]>, v: usize) -> Vec2 {
    let mut at = Vec2::ZERO;
    for k in 0..4 {
        let (b, local, w) = named.binds[4 * v + k];
        if w > 0.0 {
            let local = deform.map_or(local, |d| local + d[4 * v + k]);
            at += world[usize::from(b)].transform_point2(local) * w;
        }
    }
    at
}

#[cfg(test)]
mod tests {
    //! Deforms across crossfades and 1D blends, read where the drawing
    //! reads them.
    use std::sync::Arc;

    use glam::Vec2;

    use super::Skeleton;
    use crate::graph::{AnimationParameter, ParamId, StateId};
    use crate::skeleton2d::{
        BonePose, Clip, DeformTrack, Keyframe, MeshVertex, SkeletonData, SkeletonGraph, SkeletonMotion, SkeletonState,
        SkinnedMesh,
    };
    use ponko_base::texture::Texture;

    /// One mesh vertex, moved 10 right by clip "pushed" and not by "still".
    fn rig() -> Arc<SkeletonData> {
        let mut data = SkeletonData::new();
        let root = data.add_bone("root", None, BonePose::IDENTITY, 0.0);
        let slot = data.add_slot("skin", root);
        let vertex = MeshVertex::new(Vec2::ZERO, Vec2::ZERO, &[(root, 1.0)]);
        data.add_attachment(
            slot,
            "skin",
            SkinnedMesh::new(Texture::new(0, 1, 1), vec![vertex], vec![]),
        );
        let mut push = DeformTrack::new(slot, 0, "skin");
        let mut moved = vec![Vec2::ZERO; 4];
        moved[0] = Vec2::new(10.0, 0.0);
        push.keys = vec![Keyframe::new(0.0, Arc::from(moved))];
        data.add_clip(Clip::new("pushed", 1.0).with_deform_track(push));
        data.add_clip(Clip::new("still", 1.0));
        let graph = SkeletonGraph::new(
            vec![("t", AnimationParameter::Float(0.0))],
            vec![SkeletonState::new(
                "blend",
                SkeletonMotion::Blend1D {
                    parameter: ParamId(0),
                    children: vec![(0.0, 1), (1.0, 0)],
                },
            )],
            vec![],
            StateId(0),
        )
        .unwrap();
        data.set_graph(graph).unwrap();
        Arc::new(data)
    }

    fn offset(s: &Skeleton) -> f32 {
        let a = s.shown(0).unwrap();
        s.deform(0, a).map_or(0.0, |d| d[0].x)
    }

    #[test]
    fn deforms_blend_across_a_crossfade_both_ways() {
        let mut s = Skeleton::new(rig());
        assert!(s.play("pushed"));
        s.update(0.0);
        assert_eq!(offset(&s), 10.0);
        s.crossfade("still", 1.0);
        s.update(0.25);
        assert!((offset(&s) - 7.5).abs() < 1e-5, "{}", offset(&s));
        s.update(0.5);
        assert!((offset(&s) - 2.5).abs() < 1e-5, "{}", offset(&s));
        s.update(0.5);
        assert_eq!(offset(&s), 0.0, "the fade is over");
        // And into a deform: it grows in rather than snapping at half way.
        s.crossfade("pushed", 1.0);
        s.update(0.25);
        assert!((offset(&s) - 2.5).abs() < 1e-5, "{}", offset(&s));
    }

    #[test]
    fn a_hot_reload_keeps_what_the_game_set_by_name() {
        let data = |slots: &[&str]| {
            let mut data = SkeletonData::new();
            let root = data.add_bone("root", None, BonePose::IDENTITY, 0.0);
            let hand = data.add_bone("hand", Some(root), BonePose::IDENTITY, 5.0);
            for slot in slots {
                data.add_slot(slot, root);
            }
            data.add_ik(crate::skeleton2d::IkConstraint::new("reach", &[hand], root));
            Arc::new(data)
        };
        let mut s = Skeleton::new(data(&["hat", "hand", "belt"]));
        s.set_attachment(1, Some(Some("sword")));
        s.set_attachment(2, Some(Some("rope")));
        s.set_ik_mix(0, 0.25);
        s.rebind(data(&["cape", "hat", "hand"]));
        assert_eq!(
            [0, 1, 2].map(|slot| s.attachment(slot).map(str::to_string)),
            [None, None, Some("sword".to_string())]
        );
        assert_eq!(s.ik_mix, [0.25]);
    }

    #[test]
    fn deforms_blend_by_a_1d_blends_weight() {
        let mut s = Skeleton::new(rig());
        s.set_float(ParamId(0), 0.3);
        s.update(0.0);
        assert!((offset(&s) - 3.0).abs() < 1e-5, "{}", offset(&s));
        s.set_float(ParamId(0), 1.0);
        s.update(0.0);
        assert_eq!(offset(&s), 10.0);
    }
}
