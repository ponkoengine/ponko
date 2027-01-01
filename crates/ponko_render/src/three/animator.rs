//! Shared animation graphs and per-entity playback.

use super::pose::{Joints, Op, Outgoing, Playing, Reference, Sampled, Want};
use super::{AnimationClip, Skeleton, SkeletonJoint, Transform3D};
use crate::anim::graph::field::Field;
use crate::anim::graph::{
    AnimationEvent, AnimationGraphError, AnimationParameter, AnimationTransition, MAX_EVENTS, ParamId, Played, StateId,
};
use crate::anim::graph::{
    check_command, check_parameters, check_transitions, consume_triggers, expect_kind, float_parameter,
    select_transition, set_bool, set_float, set_trigger,
};
use glam::{Quat, Vec2, Vec3};
use ponko_ecs::Component;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

#[doc(hidden)]
pub mod character;
#[doc(hidden)]
pub mod graph_file;

/// An overlay of an [`Animator`], as [`Animator::add_layer`] returns it:
/// overlays are numbered from 0 in the order they were added (the base
/// layer has none).
/// ```
/// let first = ponko::anim::LayerId(0);
/// assert_eq!(first.0, 0);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LayerId(pub usize);

/// A recursive motion. Trees use seconds, with each child scaling its clock.
/// Tree duration is the longest child duration divided by its time scale.
/// 2D blends the three points around the value, and outside of all points the
/// nearest spot on the edge around them. Quaternion blends use ordered
/// incremental slerp, so child order matters for more than two rotations.
/// ```
/// use ponko::prelude::*;
/// let clip = ponko::anim::AnimationClip::new("idle", &ponko::anim::Skeleton::new(vec![]), vec![]);
/// let motion = ponko::anim::Motion::Clip(clip);
/// ```
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum Motion {
    /// A single clip.
    Clip(AnimationClip),
    /// Sorted, distinct thresholds on a float parameter. Ends clamp.
    /// Build one with [`Motion::blend_1d`]; fields may be added in any
    /// release.
    #[non_exhaustive]
    Blend1D {
        /// Float parameter.
        parameter: ParamId,
        /// Threshold and child pairs, in increasing order.
        children: Vec<(f32, MotionChild)>,
    },
    /// Points anywhere on two float parameters, split into triangles: the
    /// corners of the one that holds the value are blended. Build one with
    /// [`Motion::blend_2d`]; fields may be added in any release.
    #[non_exhaustive]
    Blend2D {
        /// X float parameter.
        x: ParamId,
        /// Y float parameter.
        y: ParamId,
        /// Point and child pairs.
        children: Vec<(Vec2, MotionChild)>,
        /// The triangles between them, once a graph has the motion.
        #[doc(hidden)]
        field: Field,
    },
}

impl Motion {
    /// A 1D blend tree on float parameter `parameter`: `children` are
    /// threshold and child pairs in strictly increasing threshold order.
    /// [`AnimationGraph::new`] checks the order and the parameter's kind.
    /// ```
    /// use ponko::anim::{AnimationClip, Motion, MotionChild, ParamId, Skeleton};
    /// let s = Skeleton::new(vec![]);
    /// let walk = MotionChild::new(Motion::Clip(AnimationClip::new("walk", &s, vec![])));
    /// let run = MotionChild::new(Motion::Clip(AnimationClip::new("run", &s, vec![])));
    /// let locomotion = Motion::blend_1d(ParamId(0), vec![(1.0, walk), (3.0, run)]);
    /// assert!(matches!(locomotion, Motion::Blend1D { .. }));
    /// ```
    #[must_use]
    pub fn blend_1d(parameter: ParamId, children: Vec<(f32, MotionChild)>) -> Self {
        Self::Blend1D { parameter, children }
    }

    /// A 2D blend tree on float parameters `x` and `y`: `children` are point
    /// and child pairs. With idle in the middle and a walk in each direction,
    /// half forward is half idle and half the walk forward. Of several points
    /// in one place the first counts.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::anim::{AnimationClip, Motion, MotionChild, ParamId, Skeleton};
    /// let s = Skeleton::new(vec![]);
    /// let child = |name: &str| MotionChild::new(Motion::Clip(AnimationClip::new(name, &s, vec![])));
    /// let strafe = Motion::blend_2d(ParamId(0), ParamId(1), vec![(Vec2::ZERO, child("idle")), (Vec2::X, child("right"))]);
    /// assert!(matches!(strafe, Motion::Blend2D { .. }));
    /// ```
    #[must_use]
    pub fn blend_2d(x: ParamId, y: ParamId, children: Vec<(Vec2, MotionChild)>) -> Self {
        Self::Blend2D {
            x,
            y,
            children,
            field: Field::default(),
        }
    }
}

/// A motion inside a tree; positive time scale multiplies seconds.
///
/// New fields may be added in any release: build one with
/// [`new`](Self::new) and the `with_*` methods.
/// ```
/// use ponko::prelude::*;
/// use ponko::anim::{AnimationClip, Motion, MotionChild, Skeleton};
/// let idle = AnimationClip::new("idle", &Skeleton::new(vec![]), vec![]);
/// let child = MotionChild::new(Motion::Clip(idle)).with_time_scale(1.5);
/// assert_eq!(child.time_scale, 1.5);
/// ```
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct MotionChild {
    /// Nested clip or tree.
    pub motion: Motion,
    /// Positive, finite clock multiplier.
    pub time_scale: f32,
}

impl MotionChild {
    /// `motion` at its recorded speed (time scale 1).
    /// ```
    /// use ponko::anim::{AnimationClip, Motion, MotionChild, Skeleton};
    /// let idle = AnimationClip::new("idle", &Skeleton::new(vec![]), vec![]);
    /// assert_eq!(MotionChild::new(Motion::Clip(idle)).time_scale, 1.0);
    /// ```
    #[must_use]
    pub fn new(motion: Motion) -> Self {
        Self { motion, time_scale: 1. }
    }

    with_fields! {
        /// Sets [`time_scale`](Self::time_scale), the positive clock
        /// multiplier (2 plays the child twice as fast).
        time_scale: f32 => with_time_scale;
    }
}

/// State playback settings. Use [`AnimationState::new`] for looping defaults.
///
/// New fields may be added in any release: build one with
/// [`new`](Self::new) and the `with_*` methods.
/// ```
/// use ponko::prelude::*;
/// use ponko::anim::{AnimationClip, AnimationEvent, AnimationState, Motion, Skeleton};
/// let hit = AnimationClip::new("hit", &Skeleton::new(vec![]), vec![]);
/// let s = AnimationState::new(Motion::Clip(hit))
///     .with_looping(false)
///     .with_speed(1.25)
///     .with_event(AnimationEvent::new(0.4, "impact"));
/// assert!(!s.looping);
/// assert_eq!(s.events.len(), 1);
/// ```
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct AnimationState {
    /// Motion to sample.
    pub motion: Motion,
    /// Nonnegative playback multiplier.
    pub speed: f32,
    /// Optional float parameter multiplying speed; negative values stop time.
    pub speed_parameter: Option<ParamId>,
    /// Wrap time when true, otherwise clamp at the motion's end.
    pub looping: bool,
    /// Events, reported in time order (ties retain definition order).
    pub events: Vec<AnimationEvent>,
    /// The clips of a blend go in step: each is as far through as the others,
    /// however long it is, so a walk and a run put the same foot down at the
    /// same time. [`Animator::normalized_time`] then counts those steps. Off,
    /// every clip runs at its own speed.
    pub in_step: bool,
    /// It has no clip: the character stays as it was, and a layer shows what
    /// is below it.
    #[doc(hidden)]
    pub empty: bool,
}
impl AnimationState {
    /// A motion at normal speed. A clip loops unless [it
    /// doesn't](crate::anim::AnimationClip::is_looping), and brings its
    /// events.
    /// ```
    /// use ponko::prelude::*;
    /// let s = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &ponko::anim::Skeleton::new(vec![]), vec![])));
    /// assert_eq!(s.speed, 1.0);
    /// ```
    #[must_use]
    pub fn new(motion: Motion) -> Self {
        let (looping, events) = match &motion {
            Motion::Clip(clip) => (clip.is_looping(), clip.events().to_vec()),
            _ => (true, Vec::new()),
        };
        Self {
            motion,
            speed: 1.,
            speed_parameter: None,
            looping,
            events,
            in_step: false,
            empty: false,
        }
    }

    /// Adds an event (see [`events`](Self::events)); call once per event.
    /// ```
    /// use ponko::anim::{AnimationClip, AnimationEvent, AnimationState, Motion, Skeleton};
    /// let walk = AnimationClip::new("walk", &Skeleton::new(vec![]), vec![]);
    /// let s = AnimationState::new(Motion::Clip(walk))
    ///     .with_event(AnimationEvent::new(0.0, "left_foot"))
    ///     .with_event(AnimationEvent::new(0.5, "right_foot"));
    /// assert_eq!(s.events.len(), 2);
    /// ```
    #[must_use]
    pub fn with_event(mut self, event: AnimationEvent) -> Self {
        self.events.push(event);
        self
    }

    with_fields! {
        /// Sets [`speed`](Self::speed), the nonnegative playback multiplier.
        speed: f32 => with_speed;
        /// Sets [`speed_parameter`](Self::speed_parameter), the float
        /// parameter multiplying speed (`None`: none).
        speed_parameter: Option<ParamId> => with_speed_parameter;
        /// Sets [`looping`](Self::looping): wrap time when true, otherwise
        /// hold the motion's last pose.
        looping: bool => with_looping;
        /// Replaces [`events`](Self::events).
        events: Vec<AnimationEvent> => with_events;
        /// Sets [`in_step`](Self::in_step), whether the clips of a blend are
        /// all as far through as each other.
        in_step: bool => with_in_step;
    }
}

/// Immutable graph shared by animators with independent parameters and clocks.
/// ```
/// use ponko::prelude::*;
/// let state = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &ponko::anim::Skeleton::new(vec![]), vec![])));
/// let graph = ponko::anim::AnimationGraph::new(vec![], vec![state], vec![], ponko::anim::StateId(0)).expect("a valid graph");
/// let animator = ponko::anim::Animator::new(graph.clone());
/// ```
#[derive(Debug)]
pub struct AnimationGraph {
    #[doc(hidden)]
    pub parameters: Vec<AnimationParameter>,
    #[doc(hidden)]
    pub states: Vec<AnimationState>,
    #[doc(hidden)]
    pub transitions: Vec<AnimationTransition>,
    #[doc(hidden)]
    pub initial: usize,
    /// No other graph of this program has it.
    #[doc(hidden)]
    pub id: u64,
    #[doc(hidden)]
    pub clips: Vec<AnimationClip>,
    /// What the clips do, looked up once (and again after a reload).
    facts: Mutex<Facts>,
    /// Whether a clip keys more than joints: 0 not known, else the reloads
    /// it was found after times two, plus 2 or 3 (yes).
    more: AtomicU64,
}
#[derive(Debug, Default)]
struct Facts {
    reloads: u64,
    /// By list of joints.
    reach: Vec<(Weak<[SkeletonJoint]>, JointReach)>,
}
/// Per joint: how far it is moved from its parent, and how much it is scaled.
type JointReach = Arc<[(f32, f32)]>;
impl AnimationGraph {
    /// Whether a clip of it keys morph weights or properties.
    pub(super) fn keys_more_than_joints(&self) -> bool {
        let now = (super::clip::reloads() + 1) * 2;
        match self.more.load(Ordering::Relaxed) {
            known if known & !1 == now => known & 1 == 1,
            _ => {
                let more = self.clips.iter().any(AnimationClip::keys_more_than_joints);
                self.more.store(now | u64::from(more), Ordering::Relaxed);
                more
            }
        }
    }
    /// Per joint of `joints`: the furthest any clip moves it from its parent,
    /// and the most it scales it, its rest pose included.
    #[doc(hidden)]
    pub fn reach(&self, joints: &Joints) -> JointReach {
        let mut facts = self.facts.lock().unwrap_or_else(PoisonError::into_inner);
        let now = super::clip::reloads();
        if facts.reloads != now {
            facts.reloads = now;
            facts.reach.clear();
        }
        let known = |(of, _): &&(Weak<[SkeletonJoint]>, _)| std::ptr::addr_eq(of.as_ptr(), Arc::as_ptr(joints));
        if let Some((_, reach)) = facts.reach.iter().find(known) {
            return reach.clone();
        }
        facts.reach.retain(|(of, _)| of.strong_count() > 0);
        let rest = |j: &SkeletonJoint| (j.rest.position.length(), j.rest.scale.abs().max_element());
        let mut reach: Vec<(f32, f32)> = joints.iter().map(rest).collect();
        for clip in &self.clips {
            clip.raise_reach(joints, &mut reach);
        }
        let reach: JointReach = reach.into();
        facts.reach.push((Arc::downgrade(joints), reach.clone()));
        reach
    }
    /// Checks ids, parameter kinds, finite clocks and nonempty trees, and
    /// returns the shared graph.
    ///
    /// # Errors
    ///
    /// An [`AnimationGraphError`] naming what is wrong with the graph: an
    /// initial state that isn't in it, a parameter, state or transition that
    /// refers to an id or a parameter of the wrong kind, a speed that isn't a
    /// finite, nonnegative number, an event time outside `0..1`, or an empty
    /// blend tree.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::anim::StateId;
    /// let s = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &ponko::anim::Skeleton::new(vec![]), vec![])));
    /// let graph = ponko::anim::AnimationGraph::new(vec![], vec![s], vec![], StateId(0)).expect("a valid graph");
    /// ```
    pub fn new(
        parameters: Vec<AnimationParameter>,
        mut states: Vec<AnimationState>,
        transitions: Vec<AnimationTransition>,
        initial: StateId,
    ) -> Result<Arc<Self>, AnimationGraphError> {
        if initial.0 >= states.len() {
            return Err(AnimationGraphError::InvalidInitialState(initial));
        }
        check_parameters(&parameters)?;
        for (i, s) in states.iter_mut().enumerate() {
            let id = StateId(i);
            s.motion.prepare(&parameters, id)?;
            if !(s.speed.is_finite() && s.speed >= 0.) {
                return Err(AnimationGraphError::InvalidSpeed(id));
            }
            if let Some(p) = s.speed_parameter {
                expect_kind(&parameters, p, "float")?;
            }
            if !s
                .events
                .iter()
                .all(|e| e.time.is_finite() && (0. ..1.).contains(&e.time))
            {
                return Err(AnimationGraphError::InvalidEventTime(id));
            }
            s.events.sort_by(|a, b| a.time.total_cmp(&b.time));
        }
        check_transitions(&parameters, &transitions, states.len())?;
        static GRAPHS: AtomicU64 = AtomicU64::new(1);
        let mut clips = Vec::new();
        for s in &states {
            s.motion.clips(&mut clips);
        }
        Ok(Arc::new(Self {
            parameters,
            states,
            transitions,
            initial: initial.0,
            id: GRAPHS.fetch_add(1, Ordering::Relaxed),
            clips,
            facts: Mutex::default(),
            more: AtomicU64::new(0),
        }))
    }
}
impl AnimationState {
    /// What of its clock is one time through: seconds, or 1 for a blend whose
    /// clips go in step.
    #[doc(hidden)]
    pub fn length(&self) -> f32 {
        let seconds = self.motion.duration();
        if self.in_step && seconds > 0. { 1. } else { seconds }
    }

    /// What its clock makes of a second.
    fn pace(&self, p: &[AnimationParameter]) -> f64 {
        if !self.in_step {
            return 1.;
        }
        let seconds = self.motion.length_of_blend(p);
        if seconds > 0. { 1. / f64::from(seconds) } else { 1. }
    }

    #[doc(hidden)]
    pub fn clock(&self, time: f64) -> Clock {
        Clock {
            time,
            looping: self.looping,
            in_step: self.in_step,
        }
    }
}

/// The clock of `state` when `dt` seconds have passed since `time`.
pub(super) fn later(
    graph: &AnimationGraph,
    parameters: &[AnimationParameter],
    state: usize,
    time: f64,
    dt: f32,
) -> f64 {
    let s = &graph.states[state];
    let speed = s.speed * s.speed_parameter.map_or(1., |p| float_parameter(parameters, p).max(0.));
    let next = (time + f64::from(dt * speed) * s.pace(parameters)).min(f64::from(f32::MAX));
    if s.looping {
        next
    } else {
        next.min(f64::from(s.length()))
    }
}

/// How far a motion is.
#[derive(Debug, Clone, Copy)]
#[doc(hidden)]
pub struct Clock {
    pub time: f64,
    pub looping: bool,
    /// `time` counts times through instead of seconds.
    pub in_step: bool,
}

impl Clock {
    /// The same for a child that runs `scale` times as fast.
    fn scaled(self, scale: f32) -> Self {
        let scale = if self.in_step { 1. } else { f64::from(scale) };
        Self {
            time: self.time * scale,
            ..self
        }
    }

    /// In seconds of a clip that takes `duration`, whole loops counted.
    fn seconds(self, duration: f32) -> f64 {
        if self.in_step {
            self.time * f64::from(duration)
        } else {
            self.time
        }
    }
}

impl Motion {
    /// Checks it, and splits its fields into triangles.
    fn prepare(&mut self, p: &[AnimationParameter], state: StateId) -> Result<(), AnimationGraphError> {
        match self {
            Self::Clip(_) => (),
            Self::Blend1D { parameter, children } => {
                expect_kind(p, *parameter, "float")?;
                if children.is_empty()
                    || !children.iter().all(|(v, _)| v.is_finite())
                    || !children.windows(2).all(|c| c[0].0 < c[1].0)
                {
                    return Err(AnimationGraphError::InvalidThresholds(state));
                }
                for (_, c) in children {
                    c.prepare(p, state)?;
                }
            }
            Self::Blend2D { x, y, children, field } => {
                expect_kind(p, *x, "float")?;
                expect_kind(p, *y, "float")?;
                if children.is_empty() || !children.iter().all(|(v, _)| v.is_finite()) {
                    return Err(AnimationGraphError::InvalidPoints(state));
                }
                let points: Vec<Vec2> = children.iter().map(|(at, _)| *at).collect();
                *field = Field::new(&points);
                for (_, c) in children {
                    c.prepare(p, state)?;
                }
            }
        }
        Ok(())
    }
    fn duration(&self) -> f32 {
        match self {
            Self::Clip(c) => c.duration(),
            Self::Blend1D { children, .. } => children
                .iter()
                .map(|(_, c)| c.motion.duration() / c.time_scale)
                .fold(0., f32::max),
            Self::Blend2D { children, .. } => children
                .iter()
                .map(|(_, c)| c.motion.duration() / c.time_scale)
                .fold(0., f32::max),
        }
    }
    /// How long the blend takes now: the clips that show count, each as
    /// much as it shows.
    fn length_of_blend(&self, p: &[AnimationParameter]) -> f32 {
        if let Self::Clip(c) = self {
            return c.duration();
        }
        let (mut sum, mut total) = (0., 0.);
        self.each(p, &mut |c, w| {
            sum += c.motion.length_of_blend(p) / c.time_scale * w;
            total += w;
        });
        if total > 0. { sum / total } else { 0. }
    }

    /// The children of a blend that show for the parameters `p`, and how
    /// much each.
    fn each(&self, p: &[AnimationParameter], with: &mut dyn FnMut(&MotionChild, f32)) {
        match self {
            Self::Clip(_) => {}
            Self::Blend1D { parameter, children } => {
                let v = float_parameter(p, *parameter);
                let hi = children.partition_point(|(t, _)| *t <= v);
                if hi == 0 {
                    with(&children[0].1, 1.);
                } else if hi == children.len() {
                    with(&children[hi - 1].1, 1.);
                } else {
                    let f = (v - children[hi - 1].0) / (children[hi].0 - children[hi - 1].0);
                    with(&children[hi - 1].1, 1. - f);
                    with(&children[hi].1, f);
                }
            }
            Self::Blend2D { x, y, children, field } => {
                let v = Vec2::new(float_parameter(p, *x), float_parameter(p, *y));
                field.shares(v, |i, share| with(&children[i].1, share));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    #[doc(hidden)]
    pub fn sample(
        &self,
        clock: Clock,
        weight: f32,
        p: &[AnimationParameter],
        of: (&Joints, Want),
        output: &mut Sampled,
        scratch: &mut Sampled,
        total: &mut f32,
    ) {
        if weight <= 0. {
            return;
        }
        let Self::Clip(c) = self else {
            self.each(p, &mut |child, w| {
                let clock = clock.scaled(child.time_scale);
                child.motion.sample(clock, weight * w, p, of, output, scratch, total);
            });
            return;
        };
        scratch.reset(of.0, of.1);
        // Within one loop before narrowing: the clock counts whole loops in
        // f64, so the pose stays exact however long it runs.
        let seconds = clock.seconds(c.duration());
        let t = if clock.looping && c.duration() > 0. {
            seconds.rem_euclid(f64::from(c.duration()))
        } else {
            seconds
        };
        c.sample_into(t as f32, of.0, of.1, scratch);
        *total += weight;
        output.mix(scratch, weight / *total, of.1);
    }
}
impl Motion {
    /// Horizontal root translation and yaw between two unwrapped clock times,
    /// counting whole loops, blended with the same weights as the pose. The
    /// translation is relative to the way the root faced at `from`.
    pub(super) fn root_delta(
        &self,
        clock: Clock,
        to: f64,
        p: &[AnimationParameter],
        joints: &Joints,
        root: usize,
    ) -> (Vec3, f32) {
        let mut sum = (Vec3::ZERO, 0.);
        let to = Clock { time: to, ..clock };
        self.add_root_delta([clock, to], 1., p, joints, root, &mut sum);
        sum
    }
    fn add_root_delta(
        &self,
        clocks: [Clock; 2],
        weight: f32,
        p: &[AnimationParameter],
        joints: &Joints,
        root: usize,
        sum: &mut (Vec3, f32),
    ) {
        if weight <= 0. {
            return;
        }
        let looping = clocks[0].looping;
        match self {
            Self::Clip(c) => {
                let Some(rest) = joints.get(root).map(|j| j.rest.rotation) else {
                    return;
                };
                let at = |t: f32| {
                    let pose = c.sample_joint(t, joints, root);
                    (pose.position * Vec3::new(1., 0., 1.), turn(pose.rotation, rest))
                };
                let between = |a: f32, b: f32| {
                    let (pa, ya) = at(a);
                    let (pb, yb) = at(b);
                    // As the model stood at `a`: the pose has this turn
                    // taken out, and the entity has it instead.
                    Step {
                        position: Quat::from_rotation_y(-ya) * (pb - pa),
                        angle: angle_delta(ya, yb),
                    }
                };
                let d = c.duration();
                let [from, to] = clocks.map(|c| c.seconds(d));
                let step = if looping && d > 0. {
                    let d64 = f64::from(d);
                    let loops = ((to / d64).floor() - (from / d64).floor()).max(0.) as u64;
                    let (a, b) = (from.rem_euclid(d64) as f32, to.rem_euclid(d64) as f32);
                    if loops == 0 {
                        between(a, b)
                    } else {
                        // Each loop goes on from where the last one faced.
                        between(a, d)
                            .then(between(0., d).repeated(loops - 1))
                            .then(between(0., b))
                    }
                } else {
                    between(from as f32, to as f32)
                };
                sum.0 += step.position * weight;
                sum.1 += step.angle * weight;
            }
            Self::Blend1D { .. } | Self::Blend2D { .. } => self.each(p, &mut |c, w| {
                let clocks = clocks.map(|clock| clock.scaled(c.time_scale));
                c.motion.add_root_delta(clocks, weight * w, p, joints, root, sum);
            }),
        }
    }
}
impl Motion {
    /// Adds every clip in it to `out`.
    #[doc(hidden)]
    pub fn clips(&self, out: &mut Vec<AnimationClip>) {
        match self {
            Self::Clip(c) => out.push(c.clone()),
            Self::Blend1D { children, .. } => children.iter().for_each(|(_, c)| c.motion.clips(out)),
            Self::Blend2D { children, .. } => children.iter().for_each(|(_, c)| c.motion.clips(out)),
        }
    }
}
impl MotionChild {
    fn prepare(&mut self, p: &[AnimationParameter], state: StateId) -> Result<(), AnimationGraphError> {
        if !(self.time_scale.is_finite() && self.time_scale > 0.) {
            return Err(AnimationGraphError::InvalidTimeScale(state));
        }
        self.motion.prepare(p, state)
    }
}
/// Seconds of a fade that has no length but a pose to keep.
const STILL: f32 = 1e-4;

#[derive(Debug, Clone)]
struct Fade {
    source: Outgoing,
    elapsed: f32,
    duration: f32,
}

/// How a layer combines with the lower pose.
/// ```
/// use ponko::anim::LayerBlend;
/// let mode = ponko::anim::LayerBlend::Additive;
/// assert_ne!(mode, ponko::anim::LayerBlend::Override);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LayerBlend {
    /// Interpolate toward the layer pose.
    Override,
    /// Add translation/scale differences and postmultiply the reference-relative rotation.
    Additive,
}

/// Joint indices selected for one skeleton layout. Build once, reuse each frame.
/// ```
/// use ponko::prelude::*;
/// let mask = ponko::anim::JointMask::new(vec![0, 2]);
/// assert!(mask.contains(2));
/// ```
#[derive(Debug, Clone)]
pub struct JointMask(Arc<[usize]>);
impl JointMask {
    /// Select explicit joint indices (duplicates are removed).
    /// ```
    /// use ponko::anim::JointMask;
    /// assert!(ponko::anim::JointMask::new(vec![3, 3]).contains(3));
    /// ```
    pub fn new(mut joints: Vec<usize>) -> Self {
        joints.sort_unstable();
        joints.dedup();
        Self(joints.into())
    }
    /// Select the named joint and every descendant; None if the name is absent.
    /// ```
    /// use ponko::prelude::*;
    /// assert!(ponko::anim::JointMask::descendants(&ponko::anim::Skeleton::new(vec![]), "arm").is_none());
    /// ```
    pub fn descendants(skeleton: &Skeleton, name: &str) -> Option<Self> {
        Some(Self::below(skeleton.joints(), skeleton.find(name)?))
    }
    fn below(all: &[SkeletonJoint], root: usize) -> Self {
        let mut joints = vec![root];
        for (i, joint) in all.iter().enumerate().skip(root + 1) {
            if joint.parent.is_some_and(|p| joints.binary_search(&p).is_ok()) {
                joints.push(i);
            }
        }
        Self(joints.into())
    }
    /// Whether the joint index is selected.
    /// ```
    /// use ponko::anim::JointMask;
    /// assert!(!ponko::anim::JointMask::new(vec![1]).contains(0));
    /// ```
    pub fn contains(&self, joint: usize) -> bool {
        self.0.binary_search(&joint).is_ok()
    }
}

/// An overlay with its own graph, parameters, events and clock. Layers run even
/// at weight zero. Configure parameters/commands through `animator`; base-layer
/// commands remain on the parent Animator. Nested layers are supported.
/// ```
/// use ponko::prelude::*;
/// let s = ponko::anim::Skeleton::new(vec![]);
/// let state = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &s, vec![])));
/// let mut layer = ponko::anim::AnimationLayer::new(ponko::anim::AnimationGraph::new(vec![], vec![state], vec![], ponko::anim::StateId(0)).expect("a valid graph"));
/// layer.weight = 0.5;
/// layer.mode = ponko::anim::LayerBlend::Additive;
/// ```
#[derive(Debug, Clone)]
pub struct AnimationLayer {
    /// Independent playback; its root-motion settings do not move the parent entity.
    pub animator: Box<Animator>,
    /// Runtime weight, clamped to [0, 1]; NaN means zero.
    pub weight: f32,
    /// Override or reference-relative additive blending.
    pub mode: LayerBlend,
    /// None selects every joint. Rebuild index masks when changing skeleton layouts.
    pub mask: Option<JointMask>,
    /// Chosen additive reference; None samples the destination motion at time zero
    /// with current parameters. Missing reference joints use the skeleton rest pose.
    pub reference_pose: Option<Arc<[Transform3D]>>,
}
impl AnimationLayer {
    /// Make a full-weight override layer, without a mask or explicit reference.
    /// ```
    /// use ponko::prelude::*;
    /// let s = ponko::anim::Skeleton::new(vec![]);
    /// let state = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &s, vec![])));
    /// let layer = ponko::anim::AnimationLayer::new(ponko::anim::AnimationGraph::new(vec![], vec![state], vec![], ponko::anim::StateId(0)).expect("a valid graph"));
    /// assert_eq!(layer.weight, 1.0);
    /// ```
    pub fn new(graph: Arc<AnimationGraph>) -> Self {
        Self {
            animator: Box::new(Animator::new(graph)),
            weight: 1.,
            mode: LayerBlend::Override,
            mask: None,
            reference_pose: None,
        }
    }
    /// Advances it, and lays its pose over what `ops` made so far.
    fn apply(&mut self, dt: f32, joints: &Joints, ops: &mut Vec<Op>) {
        let first = ops.len();
        self.animator.advance_all(dt, joints, ops);
        let weight = if self.weight.is_nan() {
            0.
        } else {
            self.weight.clamp(0., 1.) * self.animator.covers()
        };
        if weight == 0. {
            ops.truncate(first);
            return;
        }
        let reference = match (&self.reference_pose, &self.animator.playing) {
            (Some(pose), _) => Reference::Given(pose.clone()),
            (None, Some(playing)) if self.mode == LayerBlend::Additive => Reference::Start(playing.clone()),
            _ => Reference::Rest,
        };
        ops.push(Op::Layer {
            weight,
            mode: self.mode,
            mask: self.mask.clone(),
            reference,
        });
    }
}

/// Horizontal translation and yaw for the latest update, relative to the way the
/// model faced at its start: a clip that walks a curve gives steps straight
/// ahead and turns. Vertical motion and pitch/roll stay in the pose. Apply
/// translation using the entity's pre-update orientation, then postmultiply its
/// rotation.
/// ```
/// use ponko::prelude::*;
/// let delta = ponko::anim::RootMotion::default();
/// assert_eq!(delta.position, Vec3::ZERO);
/// assert_eq!(delta.rotation, Quat::IDENTITY);
/// ```
#[derive(Debug, Clone, Copy)]
pub struct RootMotion {
    /// Local horizontal displacement, before entity scale.
    pub position: Vec3,
    /// Yaw quaternion delta.
    pub rotation: Quat,
}
impl Default for RootMotion {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
        }
    }
}
impl RootMotion {
    /// Moves an entity by it.
    #[doc(hidden)]
    pub fn apply(self, t: &mut Transform3D) {
        t.position += t.rotation * (self.position * t.scale);
        t.rotation = (t.rotation * self.rotation).normalize();
    }
}
/// Horizontal root movement and the turn made during it, seen from the way
/// the root faced at its start.
#[derive(Clone, Copy)]
struct Step {
    #[doc(hidden)]
    pub position: Vec3,
    angle: f32,
}
impl Step {
    /// This step, then `next` from where it ended.
    fn then(self, next: Self) -> Self {
        Self {
            position: self.position + Quat::from_rotation_y(self.angle) * next.position,
            angle: self.angle + next.angle,
        }
    }
    /// The step made `times` times in a row.
    fn repeated(self, mut times: u64) -> Self {
        let mut square = self;
        let mut all = Self {
            position: Vec3::ZERO,
            angle: 0.,
        };
        while times > 0 {
            if times & 1 == 1 {
                all = all.then(square);
            }
            square = square.then(square);
            times >>= 1;
        }
        all
    }
}
/// How far `q` is turned about the vertical axis from `rest`: the yaw left
/// when the tilt is taken out. It doesn't depend on which way the joint's own
/// axes point, and holds through a forward roll.
#[doc(hidden)]
pub fn turn(q: Quat, rest: Quat) -> f32 {
    let from_rest = q * rest.inverse();
    2. * from_rest.y.atan2(from_rest.w)
}
fn angle_delta(a: f32, b: f32) -> f32 {
    (b - a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

/// Animation component. The engine updates it every frame after the frame
/// systems and before the draw systems: frame systems see the previous
/// frame's pose, draw systems and the renderer this frame's. `run_headless`
/// has no frames, so there (or to pose it at another point) set `manual` and
/// call [`update`](Self::update) yourself, e.g. from a sim system.
/// Buffers allocate on first use or skeleton changes, never in steady state.
/// Interruptions freeze the last mixed pose as the new fade source, before the
/// layers and whatever the game changed after them, which stay at their own
/// strength through the fade;
/// ordinary fades continue advancing the outgoing state. Only the destination
/// emits events and tests transitions. An event at the very point a state is
/// entered fires with the first time that passes in it; the events a state
/// crosses up to a transition's exit time come before those of the next state.
/// Events accumulate until drained, up to 64 entries; excess events are
/// dropped, retaining the earliest events.
/// ```
/// use ponko::prelude::*;
/// let mut s = ponko::anim::Skeleton::new(vec![]);
/// let state = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &s, vec![])));
/// let mut a = ponko::anim::Animator::new(ponko::anim::AnimationGraph::new(vec![], vec![state], vec![], ponko::anim::StateId(0)).expect("a valid graph"));
/// a.manual = true;
/// a.update(0.016, &mut s);
/// ```
#[derive(Debug, Clone, Component)]
pub struct Animator {
    #[doc(hidden)]
    pub graph: Arc<AnimationGraph>,
    #[doc(hidden)]
    pub parameters: Vec<AnimationParameter>,
    state: usize,
    /// Seconds into the state, unwrapped (whole loops included). f64: an
    /// f32 counting up would step in milliseconds after hours in one
    /// looping state, and the animation would run slow and judder.
    #[doc(hidden)]
    pub time: f64,
    /// Where the state was entered (normalized), until time first passes in it.
    entered: Option<f64>,
    fade: Option<Fade>,
    pending: Option<(usize, f32, f32)>,
    /// What the last update left playing, for whoever wants the pose.
    playing: Option<Arc<Playing>>,
    #[doc(hidden)]
    pub events: Vec<Arc<str>>,
    layers: Vec<AnimationLayer>,
    /// The state it came from last.
    before: usize,
    /// It is a layer of a graph file: a state without a clip shows what is
    /// below it.
    #[doc(hidden)]
    pub over: bool,
    /// How much of what is below it hid as its fade began.
    cover: f32,
    root_delta: RootMotion,
    /// Extract base-layer horizontal translation and yaw instead of posing them.
    pub extract_root_motion: bool,
    /// Root joint index, default zero; invalid indices produce an identity delta.
    /// Extraction uses this joint's local axes, so normally choose a hierarchy root.
    pub root_joint: usize,
    /// Apply extracted motion to the entity Transform3D during automatic updates.
    /// A `d3::Character` walks it in the next physics steps instead, and a
    /// `d3::NavAgent` with a destination only turns.
    /// Implies extraction, even when extract_root_motion is false.
    pub apply_root_motion: bool,
    /// Skip automatic engine updates; manual calls still work.
    pub manual: bool,
}
impl Animator {
    /// Start at the graph's initial state with its default parameters.
    /// ```
    /// # use ponko::prelude::*;
    /// # let s = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &ponko::anim::Skeleton::new(vec![]), vec![])));
    /// let a = ponko::anim::Animator::new(ponko::anim::AnimationGraph::new(vec![], vec![s], vec![], ponko::anim::StateId(0)).expect("a valid graph"));
    /// assert_eq!(a.state(), ponko::anim::StateId(0));
    /// ```
    pub fn new(graph: Arc<AnimationGraph>) -> Self {
        Self {
            parameters: graph.parameters.clone(),
            state: graph.initial,
            before: graph.initial,
            over: false,
            cover: 1.,
            graph,
            time: 0.,
            entered: Some(0.),
            fade: None,
            pending: None,
            playing: None,
            events: Vec::with_capacity(MAX_EVENTS),
            layers: Vec::new(),
            root_delta: RootMotion::default(),
            extract_root_motion: false,
            root_joint: 0,
            apply_root_motion: false,
            manual: false,
        }
    }
    /// Append an overlay, returning its zero-based overlay index (base excluded).
    /// ```
    /// use ponko::prelude::*;
    /// let s = ponko::anim::Skeleton::new(vec![]);
    /// let state = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &s, vec![])));
    /// let g = ponko::anim::AnimationGraph::new(vec![], vec![state], vec![], ponko::anim::StateId(0)).expect("a valid graph");
    /// let mut a = ponko::anim::Animator::new(g.clone());
    /// assert_eq!(a.add_layer(ponko::anim::AnimationLayer::new(g)), ponko::anim::LayerId(0));
    /// ```
    pub fn add_layer(&mut self, layer: AnimationLayer) -> LayerId {
        let index = self.layers.len();
        self.layers.push(layer);
        LayerId(index)
    }
    /// Edit an overlay by index. For an index from outside (a save file, a
    /// script, a C caller) use [`get_layer_mut`](Self::get_layer_mut).
    ///
    /// # Panics
    ///
    /// For an index this animator didn't return from
    /// [`add_layer`](Self::add_layer).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// # let s = ponko::anim::Skeleton::new(vec![]);
    /// # let state = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &s, vec![])));
    /// # let g = ponko::anim::AnimationGraph::new(vec![], vec![state], vec![], ponko::anim::StateId(0)).expect("a valid graph");
    /// # let mut a = ponko::anim::Animator::new(g.clone());
    /// let index = a.add_layer(ponko::anim::AnimationLayer::new(g));
    /// a.layer_mut(index).weight = 0.25;
    /// ```
    pub fn layer_mut(&mut self, layer: LayerId) -> &mut AnimationLayer {
        self.get_layer_mut(layer).unwrap_or_else(|| {
            panic!(
                "Animator::layer_mut: no layer {}; add a layer first or use get_layer_mut",
                layer.0
            )
        })
    }
    /// Edit an overlay by index, or `None` when there is no such overlay.
    /// ```
    /// use ponko::prelude::*;
    /// # let s = ponko::anim::Skeleton::new(vec![]);
    /// # let state = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &s, vec![])));
    /// # let g = ponko::anim::AnimationGraph::new(vec![], vec![state], vec![], ponko::anim::StateId(0)).expect("a valid graph");
    /// # let mut a = ponko::anim::Animator::new(g.clone());
    /// let index = a.add_layer(ponko::anim::AnimationLayer::new(g));
    /// a.get_layer_mut(index).expect("just added").weight = 0.25;
    /// assert!(a.get_layer_mut(ponko::anim::LayerId(7)).is_none());
    /// ```
    pub fn get_layer_mut(&mut self, layer: LayerId) -> Option<&mut AnimationLayer> {
        self.layers.get_mut(layer.0)
    }
    /// Number of overlays added with [`add_layer`](Self::add_layer).
    /// ```
    /// use ponko::prelude::*;
    /// # let s = ponko::anim::Skeleton::new(vec![]);
    /// # let state = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &s, vec![])));
    /// let a = ponko::anim::Animator::new(ponko::anim::AnimationGraph::new(vec![], vec![state], vec![], ponko::anim::StateId(0)).expect("a valid graph"));
    /// assert_eq!(a.layer_count(), 0);
    /// ```
    pub fn layer_count(&self) -> usize {
        self.layers.len()
    }
    /// Latest update's base-layer motion; identity when extraction is disabled.
    /// Reading does not consume it. play/offset changes never add displacement.
    /// Ordinary crossfades blend deltas using the end-of-update fade weight;
    /// interrupted fades blend from zero velocity (their pose source is frozen).
    /// ```
    /// use ponko::prelude::*;
    /// # let s = ponko::anim::Skeleton::new(vec![]);
    /// # let state = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &s, vec![])));
    /// # let mut a = ponko::anim::Animator::new(ponko::anim::AnimationGraph::new(vec![], vec![state], vec![], ponko::anim::StateId(0)).expect("a valid graph"));
    /// a.extract_root_motion = true;
    /// assert_eq!(a.root_motion().position, Vec3::ZERO);
    /// ```
    pub fn root_motion(&self) -> RootMotion {
        self.root_delta
    }
    /// The current value of a parameter by index, or `None` for an invalid
    /// index. Lets callers check an index and kind before a setter that panics.
    /// ```
    /// # use ponko::prelude::*;
    /// # let s = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &ponko::anim::Skeleton::new(vec![]), vec![])));
    /// let a = ponko::anim::Animator::new(ponko::anim::AnimationGraph::new(vec![ponko::anim::AnimationParameter::Bool(true)], vec![s], vec![], ponko::anim::StateId(0)).expect("a valid graph"));
    /// assert!(matches!(a.parameter(ponko::anim::ParamId(0)), Some(ponko::anim::AnimationParameter::Bool(true))));
    /// assert!(a.parameter(ponko::anim::ParamId(1)).is_none());
    /// ```
    pub fn parameter(&self, parameter: ParamId) -> Option<AnimationParameter> {
        self.parameters.get(parameter.0).copied()
    }
    /// Number of states in the graph, so a state index can be checked before
    /// [`crossfade`](Self::crossfade) or [`play`](Self::play) panic on it.
    /// ```
    /// # use ponko::prelude::*;
    /// # let s = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &ponko::anim::Skeleton::new(vec![]), vec![])));
    /// let a = ponko::anim::Animator::new(ponko::anim::AnimationGraph::new(vec![], vec![s], vec![], ponko::anim::StateId(0)).expect("a valid graph"));
    /// assert_eq!(a.state_count(), 1);
    /// ```
    pub fn state_count(&self) -> usize {
        self.graph.states.len()
    }
    /// Set a float by index. Use it with ids from your own graph, and
    /// [`try_set_float`](Self::try_set_float) for ids or values from outside.
    ///
    /// # Panics
    ///
    /// On an index that isn't a float parameter of the graph, or a value that
    /// is not finite.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # let s = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &ponko::anim::Skeleton::new(vec![]), vec![])));
    /// # let mut a = ponko::anim::Animator::new(ponko::anim::AnimationGraph::new(vec![ponko::anim::AnimationParameter::Float(0.)],vec![s],vec![],ponko::anim::StateId(0)).expect("a valid graph"));
    /// a.set_float(ponko::anim::ParamId(0), 1.5);
    /// ```
    pub fn set_float(&mut self, parameter: ParamId, value: f32) {
        self.try_set_float(parameter, value)
            .unwrap_or_else(|e| panic!("Animator::set_float: {e}"));
    }
    /// Set a float by index, or say why not. Nothing changes on an error.
    ///
    /// # Errors
    ///
    /// [`WrongParameterKind`](AnimationGraphError::WrongParameterKind) for an
    /// index that isn't a float parameter (or isn't in the graph),
    /// [`NonFiniteValue`](AnimationGraphError::NonFiniteValue) for NaN or
    /// infinity.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # let s = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &ponko::anim::Skeleton::new(vec![]), vec![])));
    /// # let mut a = ponko::anim::Animator::new(ponko::anim::AnimationGraph::new(vec![ponko::anim::AnimationParameter::Float(0.)],vec![s],vec![],ponko::anim::StateId(0)).expect("a valid graph"));
    /// use ponko::anim::{AnimationGraphError, ParamId};
    /// assert_eq!(a.try_set_float(ParamId(0), 1.5), Ok(()));
    /// assert_eq!(a.try_set_float(ParamId(0), f32::NAN), Err(AnimationGraphError::NonFiniteValue(ParamId(0))));
    /// assert!(a.try_set_float(ParamId(9), 1.0).is_err());
    /// ```
    pub fn try_set_float(&mut self, parameter: ParamId, value: f32) -> Result<(), AnimationGraphError> {
        set_float(&mut self.parameters, parameter, value)
    }
    /// Set a persistent bool by index (use
    /// [`try_set_bool`](Self::try_set_bool) for ids from outside).
    ///
    /// # Panics
    ///
    /// On an index that isn't a bool parameter of the graph.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # let s = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &ponko::anim::Skeleton::new(vec![]), vec![])));
    /// # let mut a = ponko::anim::Animator::new(ponko::anim::AnimationGraph::new(vec![ponko::anim::AnimationParameter::Bool(false)],vec![s],vec![],ponko::anim::StateId(0)).expect("a valid graph"));
    /// a.set_bool(ponko::anim::ParamId(0), true);
    /// ```
    pub fn set_bool(&mut self, parameter: ParamId, value: bool) {
        self.try_set_bool(parameter, value)
            .unwrap_or_else(|e| panic!("Animator::set_bool: {e}"));
    }
    /// Set a persistent bool by index, or say why not.
    ///
    /// # Errors
    ///
    /// [`WrongParameterKind`](AnimationGraphError::WrongParameterKind) for an
    /// index that isn't a bool parameter (or isn't in the graph).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # let s = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &ponko::anim::Skeleton::new(vec![]), vec![])));
    /// # let mut a = ponko::anim::Animator::new(ponko::anim::AnimationGraph::new(vec![ponko::anim::AnimationParameter::Bool(false)],vec![s],vec![],ponko::anim::StateId(0)).expect("a valid graph"));
    /// assert_eq!(a.try_set_bool(ponko::anim::ParamId(0), true), Ok(()));
    /// assert!(a.try_set_bool(ponko::anim::ParamId(1), true).is_err());
    /// ```
    pub fn try_set_bool(&mut self, parameter: ParamId, value: bool) -> Result<(), AnimationGraphError> {
        set_bool(&mut self.parameters, parameter, value)
    }
    /// Set or reset a trigger by index (use
    /// [`try_set_trigger`](Self::try_set_trigger) for ids from outside).
    ///
    /// # Panics
    ///
    /// On an index that isn't a trigger parameter of the graph.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # let s = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &ponko::anim::Skeleton::new(vec![]), vec![])));
    /// # let mut a = ponko::anim::Animator::new(ponko::anim::AnimationGraph::new(vec![ponko::anim::AnimationParameter::Trigger(false)],vec![s],vec![],ponko::anim::StateId(0)).expect("a valid graph"));
    /// a.set_trigger(ponko::anim::ParamId(0), true);
    /// ```
    pub fn set_trigger(&mut self, parameter: ParamId, value: bool) {
        self.try_set_trigger(parameter, value)
            .unwrap_or_else(|e| panic!("Animator::set_trigger: {e}"));
    }
    /// Set or reset a trigger by index, or say why not.
    ///
    /// # Errors
    ///
    /// [`WrongParameterKind`](AnimationGraphError::WrongParameterKind) for an
    /// index that isn't a trigger parameter (or isn't in the graph).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # let s = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &ponko::anim::Skeleton::new(vec![]), vec![])));
    /// # let mut a = ponko::anim::Animator::new(ponko::anim::AnimationGraph::new(vec![ponko::anim::AnimationParameter::Trigger(false)],vec![s],vec![],ponko::anim::StateId(0)).expect("a valid graph"));
    /// assert_eq!(a.try_set_trigger(ponko::anim::ParamId(0), true), Ok(()));
    /// assert!(a.try_set_trigger(ponko::anim::ParamId(1), true).is_err());
    /// ```
    pub fn try_set_trigger(&mut self, parameter: ParamId, value: bool) -> Result<(), AnimationGraphError> {
        set_trigger(&mut self.parameters, parameter, value)
    }
    /// Destination state index, including while crossfading.
    /// ```
    /// # use ponko::prelude::*;
    /// # let s = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &ponko::anim::Skeleton::new(vec![]), vec![])));
    /// # let a = ponko::anim::Animator::new(ponko::anim::AnimationGraph::new(vec![],vec![s],vec![],ponko::anim::StateId(0)).expect("a valid graph"));
    /// assert_eq!(a.state(), ponko::anim::StateId(0));
    /// ```
    pub fn state(&self) -> StateId {
        StateId(self.state)
    }
    /// Unwrapped normalized destination clock (clamped for non-looping states).
    /// ```
    /// # use ponko::prelude::*;
    /// # let s = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &ponko::anim::Skeleton::new(vec![]), vec![])));
    /// # let a = ponko::anim::Animator::new(ponko::anim::AnimationGraph::new(vec![],vec![s],vec![],ponko::anim::StateId(0)).expect("a valid graph"));
    /// assert_eq!(a.normalized_time(), 0.0);
    /// ```
    ///
    /// An `f32`: after hours in one looping state its fraction steps
    /// coarsely (a 1 s loop reads in steps of 1/256 after ten hours).
    /// The animator itself keeps time in `f64`, so poses, events, exit
    /// times and root motion stay exact; [`normalized_time_f64`](Self::normalized_time_f64)
    /// reads the same clock in full.
    pub fn normalized_time(&self) -> f32 {
        self.normalized_time_f64() as f32
    }
    /// [`normalized_time`](Self::normalized_time) in full precision: whole
    /// loops plus the fraction of the current one, exact after any length
    /// of play.
    /// ```
    /// # use ponko::prelude::*;
    /// # let s = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &ponko::anim::Skeleton::new(vec![]), vec![])));
    /// # let a = ponko::anim::Animator::new(ponko::anim::AnimationGraph::new(vec![],vec![s],vec![],ponko::anim::StateId(0)).expect("a valid graph"));
    /// let loops = a.normalized_time_f64().floor();
    /// assert_eq!(loops, 0.0);
    /// ```
    pub fn normalized_time_f64(&self) -> f64 {
        let d = self.graph.states[self.state].length();
        if d > 0. { self.time / f64::from(d) } else { 0. }
    }
    /// Destination weight; one when no crossfade is active.
    /// ```
    /// # use ponko::prelude::*;
    /// # let s = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &ponko::anim::Skeleton::new(vec![]), vec![])));
    /// # let a = ponko::anim::Animator::new(ponko::anim::AnimationGraph::new(vec![],vec![s],vec![],ponko::anim::StateId(0)).expect("a valid graph"));
    /// assert_eq!(a.fade_weight(), 1.0);
    /// ```
    pub fn fade_weight(&self) -> f32 {
        self.fade.as_ref().map_or(1., |f| (f.elapsed / f.duration).min(1.))
    }
    /// Queue a fixed-time fade; applied on the next update, before advancing.
    /// Multiple commands before an update use the last command. Use
    /// [`try_crossfade`](Self::try_crossfade) for states from outside.
    ///
    /// # Panics
    ///
    /// For a state that isn't in the graph, or a negative or non-finite
    /// duration or normalized offset.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # let s = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &ponko::anim::Skeleton::new(vec![]), vec![])));
    /// # let mut a = ponko::anim::Animator::new(ponko::anim::AnimationGraph::new(vec![],vec![s],vec![],ponko::anim::StateId(0)).expect("a valid graph"));
    /// a.crossfade(ponko::anim::StateId(0), 0.12, 0.0);
    /// ```
    pub fn crossfade(&mut self, state: StateId, duration: f32, normalized_offset: f32) {
        self.try_crossfade(state, duration, normalized_offset)
            .unwrap_or_else(|e| panic!("Animator: invalid playback command: {e}"));
    }
    /// Queue a fade like [`crossfade`](Self::crossfade), or say why not.
    /// Nothing is queued on an error.
    ///
    /// # Errors
    ///
    /// [`UnknownState`](AnimationGraphError::UnknownState) for a state not in
    /// the graph, [`InvalidPlayback`](AnimationGraphError::InvalidPlayback)
    /// for a negative or non-finite duration or offset.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # let s = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &ponko::anim::Skeleton::new(vec![]), vec![])));
    /// # let mut a = ponko::anim::Animator::new(ponko::anim::AnimationGraph::new(vec![],vec![s],vec![],ponko::anim::StateId(0)).expect("a valid graph"));
    /// use ponko::anim::{AnimationGraphError, StateId};
    /// assert_eq!(a.try_crossfade(StateId(0), 0.2, 0.0), Ok(()));
    /// assert_eq!(a.try_crossfade(StateId(4), 0.2, 0.0), Err(AnimationGraphError::UnknownState(StateId(4))));
    /// ```
    pub fn try_crossfade(
        &mut self,
        state: StateId,
        duration: f32,
        normalized_offset: f32,
    ) -> Result<(), AnimationGraphError> {
        check_command(self.graph.states.len(), state, duration, normalized_offset)?;
        self.pending = Some((state.0, duration, normalized_offset));
        Ok(())
    }
    /// Queue an immediate state change at a normalized time; applied on update.
    /// Use [`try_play`](Self::try_play) for states from outside.
    /// The pose snaps: with TAA or temporal AO on, call
    /// `Graphics::reset_motion` for the
    /// posed model on that frame, so its jump is not read as motion.
    ///
    /// # Panics
    ///
    /// For a state that isn't in the graph, or a negative or non-finite time.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # let s = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &ponko::anim::Skeleton::new(vec![]), vec![])));
    /// # let mut a = ponko::anim::Animator::new(ponko::anim::AnimationGraph::new(vec![],vec![s],vec![],ponko::anim::StateId(0)).expect("a valid graph"));
    /// a.play(ponko::anim::StateId(0), 0.5);
    /// ```
    pub fn play(&mut self, state: StateId, normalized_time: f32) {
        self.crossfade(state, 0., normalized_time);
    }
    /// Queue an immediate state change like [`play`](Self::play), or say why
    /// not. Nothing is queued on an error.
    ///
    /// # Errors
    ///
    /// [`UnknownState`](AnimationGraphError::UnknownState) for a state
    /// not in the graph,
    /// [`InvalidPlayback`](AnimationGraphError::InvalidPlayback) for a
    /// negative or non-finite time.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # let s = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &ponko::anim::Skeleton::new(vec![]), vec![])));
    /// # let mut a = ponko::anim::Animator::new(ponko::anim::AnimationGraph::new(vec![],vec![s],vec![],ponko::anim::StateId(0)).expect("a valid graph"));
    /// use ponko::anim::{AnimationGraphError, StateId};
    /// assert_eq!(a.try_play(StateId(0), 0.5), Ok(()));
    /// assert_eq!(a.try_play(StateId(0), -1.0), Err(AnimationGraphError::InvalidPlayback(StateId(0))));
    /// ```
    pub fn try_play(&mut self, state: StateId, normalized_time: f32) -> Result<(), AnimationGraphError> {
        self.try_crossfade(state, 0., normalized_time)
    }
    /// Takes the oldest unread event, if any (for reading events one at a
    /// time, as the C API does; [`drain_events`](Self::drain_events) takes all).
    /// ```
    /// # use ponko::prelude::*;
    /// # let s = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &ponko::anim::Skeleton::new(vec![]), vec![])));
    /// # let mut a = ponko::anim::Animator::new(ponko::anim::AnimationGraph::new(vec![],vec![s],vec![],ponko::anim::StateId(0)).expect("a valid graph"));
    /// while let Some(name) = a.next_event() { println!("{name}"); }
    /// ```
    pub fn next_event(&mut self) -> Option<Arc<str>> {
        (!self.events.is_empty()).then(|| self.events.remove(0))
    }
    /// Drain retained event names, preserving the buffer's allocation.
    /// ```
    /// # use ponko::prelude::*;
    /// # let s = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &ponko::anim::Skeleton::new(vec![]), vec![])));
    /// # let mut a = ponko::anim::Animator::new(ponko::anim::AnimationGraph::new(vec![],vec![s],vec![],ponko::anim::StateId(0)).expect("a valid graph"));
    /// for name in a.drain_events() { println!("{name}"); }
    /// ```
    pub fn drain_events(&mut self) -> impl Iterator<Item = Arc<str>> + '_ {
        self.events.drain(..)
    }
    fn advance(&self, state: usize, time: f64, dt: f32) -> f64 {
        later(&self.graph, &self.parameters, state, time, dt)
    }
    /// Advance by nonnegative finite seconds and sample into the skeleton.
    /// Calls with zero dt apply queued commands and
    /// transitions but emit no events. Warm up once with each skeleton layout
    /// before allocation-sensitive gameplay (clip name binding also warms up).
    ///
    /// # Panics
    ///
    /// If `dt` is negative or not finite.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let mut skeleton = ponko::anim::Skeleton::new(vec![]);
    /// let s = ponko::anim::AnimationState::new(ponko::anim::Motion::Clip(ponko::anim::AnimationClip::new("idle", &skeleton, vec![])));
    /// let mut a = ponko::anim::Animator::new(ponko::anim::AnimationGraph::new(vec![],vec![s],vec![],ponko::anim::StateId(0)).expect("a valid graph"));
    /// a.update(0.016, &mut skeleton);
    /// ```
    pub fn update(&mut self, dt: f32, skeleton: &mut Skeleton) {
        let (joints, ops) = skeleton.start_pose();
        self.advance_all(dt, joints, ops);
    }
    /// Advances it and its layers, and adds to `ops` how to pose `joints`.
    fn advance_all(&mut self, dt: f32, joints: &Joints, ops: &mut Vec<Op>) {
        self.advance_base(dt, joints);
        ops.extend(self.playing.iter().cloned().map(Op::Play));
        for layer in &mut self.layers {
            layer.apply(dt, joints, ops);
        }
        if self.extract_root_motion || self.apply_root_motion {
            ops.push(Op::Root(self.root_joint));
        }
    }
    fn advance_base(&mut self, dt: f32, joints: &Joints) {
        assert!(
            dt.is_finite() && dt >= 0.,
            "Animator: dt must be finite and nonnegative"
        );
        let command = self.pending.take();
        let selected = if command.is_none() {
            select_transition(&self.graph.transitions, &self.parameters, self.state, |exit| {
                let state = &self.graph.states[self.state];
                let d = state.length();
                state.empty || d > 0. && self.advance(self.state, self.time, dt) / f64::from(d) >= f64::from(exit)
            })
        } else {
            None
        };
        let command = command.or_else(|| {
            selected.map(|i| {
                let graph = self.graph.clone();
                let t = &graph.transitions[i];
                // It leaves at its exit time, which this update reaches.
                if let (Some(_), Some(exit)) = (t.from, t.exit_time) {
                    let to = self.advance(self.state, self.time, dt);
                    self.collect_events(dt, to, Some(f64::from(exit)));
                }
                consume_triggers(&mut self.parameters, t);
                (t.to.0, t.duration, t.offset)
            })
        });
        if let Some((state, duration, offset)) = command {
            // A state without a clip goes on with the pose before.
            let stays = self.graph.states[state].empty && !self.over;
            let duration = if stays { duration.max(STILL) } else { duration };
            self.cover = self.covers();
            let source = match (&self.fade, &self.playing) {
                // The last base pose, not the finished one: layers, and what
                // the game does to the pose after them, are put on top of
                // the fade again.
                (Some(_), Some(last)) => Outgoing::Frozen(last.frozen(joints)),
                _ => Outgoing::State(self.state, self.time),
            };
            self.fade = if duration > 0. {
                Some(Fade {
                    source,
                    elapsed: 0.,
                    duration,
                })
            } else {
                None
            };
            self.before = std::mem::replace(&mut self.state, state);
            let s = &self.graph.states[state];
            self.time = f64::from(offset * s.length());
            if !s.looping {
                self.time = self.time.min(f64::from(s.length()));
            }
            let offset = f64::from(offset);
            self.entered = Some(if s.looping { offset } else { offset.min(1.) });
        }
        let old = self.time;
        let new = self.advance(self.state, self.time, dt);
        self.collect_events(dt, new, None);
        self.time = new;
        if dt > 0. {
            self.entered = None;
        }
        self.root_delta = RootMotion::default();
        if (self.extract_root_motion || self.apply_root_motion) && self.root_joint < joints.len() {
            let state = &self.graph.states[self.state];
            let mut delta =
                state
                    .motion
                    .root_delta(state.clock(old), self.time, &self.parameters, joints, self.root_joint);
            if let Some(fade) = &self.fade {
                let w = ((fade.elapsed + dt) / fade.duration).min(1.);
                let source = match fade.source {
                    Outgoing::Frozen(_) => (Vec3::ZERO, 0.),
                    Outgoing::State(i, time) => {
                        let s = &self.graph.states[i];
                        s.motion.root_delta(
                            s.clock(time),
                            self.advance(i, time, dt),
                            &self.parameters,
                            joints,
                            self.root_joint,
                        )
                    }
                };
                delta = (source.0.lerp(delta.0, w), source.1 + (delta.1 - source.1) * w);
            }
            self.root_delta = RootMotion {
                position: delta.0,
                rotation: Quat::from_rotation_y(delta.1),
            };
        }
        let stays = self.graph.states[self.state].empty && !self.over;
        if let Some(mut fade) = self.fade.take_if(|_| !stays) {
            fade.elapsed = (fade.elapsed + dt).min(fade.duration);
            if let Outgoing::State(state, time) = fade.source {
                fade.source = Outgoing::State(state, self.advance(state, time, dt));
            }
            if fade.elapsed < fade.duration {
                self.fade = Some(fade);
            }
        }
        self.note_playing();
    }
    /// How much of what is below it a layer hides: nothing in a state without
    /// a clip.
    fn covers(&self) -> f32 {
        let to = if self.over && self.graph.states[self.state].empty {
            0.
        } else {
            1.
        };
        match &self.fade {
            Some(f) if self.over => self.cover + (to - self.cover) * (f.elapsed / f.duration).min(1.),
            _ => to,
        }
    }

    /// In `state` from the start, `time` along its clock.
    pub(super) fn start_at(&mut self, state: StateId, time: f64) {
        self.state = state.0;
        self.time = if time.is_finite() { time.max(0.) } else { 0. };
        if self.time > 0. {
            self.entered = None; // its start was reported
        }
    }

    /// Goes to `state`, unless it is there or on its way.
    #[doc(hidden)]
    pub fn go(&mut self, state: StateId, fade: f32) {
        if self.pending.map_or(self.state, |(to, ..)| to) != state.0 {
            self.pending = Some((state.0, fade, 0.));
        }
    }

    /// The state it fades out of and how much of the new one shows.
    pub(super) fn fades_from(&self) -> Option<(usize, f32)> {
        let shown = |f: &Fade| (self.before, (f.elapsed / f.duration).min(1.));
        let stays = self.graph.states[self.state].empty && !self.over;
        self.fade.as_ref().filter(|_| !stays).map(shown)
    }

    /// Writes down what plays now, into the last note unless a skeleton
    /// still holds it.
    fn note_playing(&mut self) {
        let left = |f: &Fade| match (self.over, self.graph.states[self.state].empty) {
            // How much of a layer shows says its weight, not its pose.
            (true, true) => Some(1.),
            (true, false) if self.cover <= 0. => None,
            _ => Some(1. - f.elapsed / f.duration),
        };
        let fade = self.fade.as_ref().and_then(|f| Some((f.source.clone(), left(f)?)));
        if let Some(p) = self.playing.as_mut().and_then(Arc::get_mut) {
            if !Arc::ptr_eq(&p.graph, &self.graph) {
                p.graph = self.graph.clone();
            }
            p.state = self.state;
            p.time = self.time;
            p.parameters.clone_from(&self.parameters);
            p.fade = fade;
            return;
        }
        self.playing = Some(Arc::new(Playing {
            graph: self.graph.clone(),
            state: self.state,
            time: self.time,
            parameters: self.parameters.clone(),
            fade,
        }));
    }
    /// Collects the events the state crosses from its clock now to `new`
    /// seconds in `dt`, or only up to normalized time `exit`, where it is left.
    fn collect_events(&mut self, dt: f32, new: f64, exit: Option<f64>) {
        let state = &self.graph.states[self.state];
        if dt <= 0. || state.events.is_empty() {
            return;
        }
        let d = f64::from(state.length());
        let normalized = |time: f64| if d > 0. { time / d } else { 0. };
        let from = self.entered.unwrap_or_else(|| normalized(self.time));
        let to = exit.map_or(normalized(new), |exit| normalized(new).min(exit));
        Played {
            from,
            to: to.max(from),
            looping: state.looping,
            entered: self.entered.is_some(),
            left: exit.is_some(),
        }
        .collect(&state.events, &mut self.events);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::AnimationCondition;
    use crate::anim::AnimationTrack;
    use crate::anim::Interpolation;
    use crate::anim::JointAnimation;
    use crate::anim::SkeletonJoint;
    use glam::Vec4;
    /// A graph that must be valid, with plain indices for brevity.
    fn graph(
        parameters: Vec<AnimationParameter>,
        states: Vec<AnimationState>,
        transitions: Vec<AnimationTransition>,
        initial: usize,
    ) -> Arc<AnimationGraph> {
        AnimationGraph::new(parameters, states, transitions, StateId(initial)).expect("a valid graph")
    }
    fn skeleton() -> Skeleton {
        Skeleton::new(vec![SkeletonJoint::new("root", None)])
    }
    fn clip(s: &Skeleton, x: f32) -> AnimationClip {
        AnimationClip::new(
            "pose",
            s,
            vec![JointAnimation::new(0, "root").with_translation(AnimationTrack::new(
                vec![0., 1.],
                vec![Vec4::new(x, 0., 0., 0.); 2],
                Interpolation::Linear,
            ))],
        )
    }
    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-5, "{a} != {b}");
    }
    #[test]
    fn layers_weight_mask_and_additive_rotation() {
        let mut s = Skeleton::new(vec![SkeletonJoint::new("root", None), SkeletonJoint::new("arm", 0)]);
        let mut a = animator(&s, Motion::Clip(clip(&s, 2.)), vec![]);
        let overlay = animator(&s, Motion::Clip(clip(&s, 10.)), vec![]);
        let mut layer = AnimationLayer::new(overlay.graph.clone());
        layer.mask = Some(JointMask::descendants(&s, "arm").unwrap());
        let i = a.add_layer(layer);
        a.update(0., &mut s);
        near(s.pose[0].position.x, 2.);
        a.layer_mut(i).mask = None;
        a.layer_mut(i).weight = 0.;
        a.update(0., &mut s);
        near(s.pose[0].position.x, 2.);
        a.layer_mut(i).weight = 1.;
        a.update(0., &mut s);
        near(s.pose[0].position.x, 10.);
        let rotation = AnimationClip::new(
            "add",
            &s,
            vec![JointAnimation::new(0, "root").with_rotation(AnimationTrack::new(
                vec![0., 1.],
                vec![Vec4::W, Vec4::from_array(glam::Quat::from_rotation_z(0.2).to_array())],
                Interpolation::Linear,
            ))],
        );
        let mut layer = AnimationLayer::new(animator(&s, Motion::Clip(rotation), vec![]).graph);
        layer.mode = LayerBlend::Additive;
        layer.animator.graph = graph(
            vec![],
            vec![{
                let mut state = layer.animator.graph.states[0].clone();
                state.looping = false;
                state
            }],
            vec![],
            0,
        );
        a.add_layer(layer);
        a.update(1., &mut s);
        assert!(s.pose[0].rotation.abs_diff_eq(glam::Quat::from_rotation_z(0.2), 1e-5));
    }
    fn walk(s: &Skeleton, distance: f32) -> AnimationClip {
        AnimationClip::new(
            "walk",
            s,
            vec![JointAnimation::new(0, "root").with_translation(AnimationTrack::new(
                vec![0., 1.],
                vec![Vec4::ZERO, Vec4::new(distance, 0., 0., 0.)],
                Interpolation::Linear,
            ))],
        )
    }
    #[test]
    fn root_motion_wrap_speed_and_crossfade() {
        let mut s = skeleton();
        let mut fast = AnimationState::new(Motion::Clip(walk(&s, 2.)));
        fast.speed = 2.;
        let mut a = Animator::new(graph(
            vec![],
            vec![AnimationState::new(Motion::Clip(walk(&s, 1.))), fast],
            vec![],
            0,
        ));
        a.extract_root_motion = true;
        let mut total = 0.;
        for _ in 0..10 {
            a.update(0.3, &mut s);
            total += a.root_motion().position.x;
            near(s.pose[0].position.x, 0.);
        }
        near(total, 3.);
        a.crossfade(StateId(1), 1., 0.);
        a.update(0.5, &mut s);
        near(a.root_motion().position.x, 1.25);
        a.update(2., &mut s);
        near(a.root_motion().position.x, 8.);
    }
    /// Walks a circle of radius 1 for `turn` radians, facing along it, the
    /// root turned by `start` from its rest pose at the first key.
    fn curve(s: &Skeleton, turn: f32, start: f32) -> AnimationClip {
        let angles: Vec<f32> = (0..=32).map(|i| turn * i as f32 / 32.).collect();
        let times: Vec<f32> = (0..=32).map(|i| i as f32 / 32.).collect();
        AnimationClip::new(
            "curve",
            s,
            vec![
                JointAnimation::new(0, "root")
                    .with_translation(AnimationTrack::new(
                        times.clone(),
                        angles
                            .iter()
                            .map(|a| (Quat::from_rotation_y(start) * Vec3::new(1. - a.cos(), 0., a.sin())).extend(0.))
                            .collect(),
                        Interpolation::Linear,
                    ))
                    .with_rotation(AnimationTrack::new(
                        times,
                        angles
                            .iter()
                            .map(|a| Vec4::from_array(Quat::from_rotation_y(start + a).to_array()))
                            .collect(),
                        Interpolation::Linear,
                    )),
            ],
        )
    }
    #[test]
    fn root_motion_follows_a_clip_that_turns_while_it_walks() {
        use std::f32::consts::FRAC_PI_2;
        // Whatever yaw the clip starts at, the model faces +z at first.
        for start in [0., 1.] {
            for dt in [0.05, 0.3, 2.3] {
                let mut s = skeleton();
                let mut a = animator(&s, Motion::Clip(curve(&s, FRAC_PI_2, start)), vec![]);
                a.extract_root_motion = true;
                let (mut position, mut rotation, mut time) = (Vec3::ZERO, Quat::IDENTITY, 0.);
                while time < 5. {
                    a.update(dt, &mut s);
                    time += dt;
                    position += rotation * a.root_motion().position;
                    rotation *= a.root_motion().rotation;
                    // A quarter circle per loop, a whole one in four.
                    let angle = time * FRAC_PI_2;
                    let want = Vec3::new(1. - angle.cos(), 0., angle.sin());
                    assert!(position.distance(want) < 5e-3, "{start} {dt} {time}: {position} {want}");
                    assert!((rotation * Vec3::Z).distance(Vec3::new(angle.sin(), 0., angle.cos())) < 1e-3);
                    assert!(s.pose[0].rotation.abs_diff_eq(Quat::IDENTITY, 1e-3));
                }
            }
        }
    }
    #[test]
    fn idle_walk_run_use_ordered_transitions_and_fixed_time_weights() {
        let mut s = skeleton();
        let states = [0., 1., 2.]
            .map(|x| AnimationState::new(Motion::Clip(clip(&s, x))))
            .to_vec();
        let transition = |from, to, condition| {
            AnimationTransition::new(StateId(from), StateId(to))
                .with_condition(condition)
                .with_duration(0.12)
        };
        let g = graph(
            vec![AnimationParameter::Float(0.)],
            states,
            vec![
                transition(0, 1, AnimationCondition::Greater(ParamId(0), 0.05)),
                transition(1, 2, AnimationCondition::Greater(ParamId(0), 1.4)),
            ],
            0,
        );
        let mut a = Animator::new(g);
        a.update(0., &mut s);
        a.set_float(ParamId(0), 1.);
        a.update(0.03, &mut s);
        assert_eq!(a.state(), StateId(1));
        near(a.fade_weight(), 0.25);
        near(s.pose[0].position.x, 0.25);
        a.update(0.09, &mut s);
        near(a.fade_weight(), 1.);
        a.set_float(ParamId(0), 2.);
        a.update(0.06, &mut s);
        assert_eq!(a.state(), StateId(2));
        near(s.pose[0].position.x, 1.5);
    }
    fn animator(_s: &Skeleton, motion: Motion, parameters: Vec<AnimationParameter>) -> Animator {
        Animator::new(graph(parameters, vec![AnimationState::new(motion)], vec![], 0))
    }
    /// Ten hours of 60 Hz updates in one looping state: the pose still
    /// moves by one step's worth each update, its events fire once a loop,
    /// and the clock reads ten hours' worth of loops.
    #[test]
    fn a_looping_state_keeps_its_speed_and_events_after_ten_hours() {
        let mut s = skeleton();
        let state = AnimationState::new(Motion::Clip(walk(&s, 1.))).with_event(AnimationEvent::new(0.5, "step"));
        let mut a = Animator::new(graph(vec![], vec![state], vec![], 0));
        let dt = 1. / 60.;
        let steps = 10 * 3600 * 60;
        for _ in 0..steps {
            a.update(dt, &mut s);
        }
        a.drain_events().for_each(drop);
        let loops = a.normalized_time_f64();
        let expected = steps as f64 * f64::from(dt);
        assert!((loops - expected).abs() < 1e-6, "{loops} loops, expected {expected}");
        // The next two seconds: every step moves the root by 1/60 (or
        // wraps), and the event fires twice.
        let mut x = s.pose[0].position.x;
        for _ in 0..120 {
            a.update(dt, &mut s);
            let now = s.pose[0].position.x;
            let moved = (now - x).rem_euclid(1.);
            assert!((moved - dt).abs() < 1e-4, "moved {moved} in one step");
            x = now;
        }
        assert_eq!(a.drain_events().count(), 2);
        // The negative control: a clock in f32 at ten hours steps in 1/256
        // s, so a 1/60 s step would land on 1/64 s.
        let clock = 36_000.0_f32;
        assert_eq!((clock + dt) - clock, 1. / 64.);
    }
    fn child(s: &Skeleton, x: f32) -> MotionChild {
        MotionChild::new(Motion::Clip(clip(s, x)))
    }
    #[test]
    fn one_dimensional_blends_match_thresholds_and_interpolate_neighbours() {
        let mut s = skeleton();
        let tree = Motion::blend_1d(
            ParamId(0),
            vec![(0., child(&s, 0.)), (1., child(&s, 10.)), (2., child(&s, 30.))],
        );
        let mut a = animator(&s, tree, vec![AnimationParameter::Float(0.)]);
        for (v, want) in [
            (-1., 0.),
            (0., 0.),
            (0.5, 5.),
            (1., 10.),
            (1.5, 20.),
            (2., 30.),
            (3., 30.),
        ] {
            a.set_float(ParamId(0), v);
            a.update(0., &mut s);
            near(s.pose[0].position.x, want);
        }
    }
    #[test]
    fn two_dimensional_blends_select_cardinals_exactly_and_support_nested_trees() {
        let mut s = skeleton();
        let points = [Vec2::X, Vec2::Y, Vec2::NEG_X, Vec2::NEG_Y];
        let children = points
            .into_iter()
            .enumerate()
            .map(|(i, p)| (p, child(&s, i as f32)))
            .collect();
        let tree = Motion::blend_2d(ParamId(0), ParamId(1), children);
        let nested = Motion::blend_1d(ParamId(0), vec![(0., MotionChild::new(tree))]);
        let mut a = animator(&s, nested, vec![AnimationParameter::Float(0.); 2]);
        for (i, p) in points.into_iter().enumerate() {
            a.set_float(ParamId(0), p.x);
            a.set_float(ParamId(1), p.y);
            a.update(0., &mut s);
            near(s.pose[0].position.x, i as f32);
        }
        // Between two of them, and as far out again: nothing of the others.
        for at in [0.5, 4.] {
            a.set_float(ParamId(0), at);
            a.set_float(ParamId(1), at);
            a.update(0., &mut s);
            near(s.pose[0].position.x, 0.5);
        }
    }
    fn transition(from: Option<usize>, to: usize, conditions: Vec<AnimationCondition>) -> AnimationTransition {
        let mut t = AnimationTransition::from_any(StateId(to));
        t.from = from.map(StateId);
        t.conditions = conditions;
        t
    }
    #[test]
    fn selected_transition_consumes_triggers_but_failed_conditions_do_not() {
        let mut s = skeleton();
        let states = vec![AnimationState::new(Motion::Clip(clip(&s, 0.))); 2];
        let transitions = vec![
            transition(
                Some(0),
                1,
                vec![
                    AnimationCondition::Trigger(ParamId(0)),
                    AnimationCondition::Bool(ParamId(1), true),
                ],
            ),
            transition(Some(1), 0, vec![AnimationCondition::Trigger(ParamId(0))]),
        ];
        let mut a = Animator::new(graph(
            vec![AnimationParameter::Trigger(false), AnimationParameter::Bool(false)],
            states,
            transitions,
            0,
        ));
        a.set_trigger(ParamId(0), true);
        a.update(0., &mut s);
        assert_eq!(a.state(), StateId(0));
        a.set_bool(ParamId(1), true);
        a.update(0., &mut s);
        assert_eq!(a.state(), StateId(1));
        a.update(0., &mut s);
        assert_eq!(a.state(), StateId(1));
        a.set_trigger(ParamId(0), true);
        a.update(0., &mut s);
        assert_eq!(a.state(), StateId(0));
    }
    #[test]
    fn exit_time_waits_until_normalized_threshold_and_any_state_ignores_it() {
        let mut s = skeleton();
        let states = vec![AnimationState::new(Motion::Clip(clip(&s, 0.))); 2];
        let mut t = transition(Some(0), 1, vec![]);
        t.exit_time = Some(0.75);
        let mut a = Animator::new(graph(vec![], states.clone(), vec![t.clone()], 0));
        a.update(0.5, &mut s);
        assert_eq!(a.state(), StateId(0));
        a.update(0.25, &mut s);
        assert_eq!(a.state(), StateId(1));
        t.from = None;
        t.exit_time = Some(100.);
        let mut a = Animator::new(graph(vec![], states, vec![t], 0));
        a.update(0., &mut s);
        assert_eq!(a.state(), StateId(1));
    }
    #[test]
    fn interrupted_crossfade_starts_at_the_last_mixed_pose() {
        let mut s = skeleton();
        let states = [0., 10., 20.]
            .map(|x| AnimationState::new(Motion::Clip(clip(&s, x))))
            .to_vec();
        let mut a = Animator::new(graph(vec![], states, vec![], 0));
        a.update(0., &mut s);
        a.crossfade(StateId(1), 1., 0.);
        a.update(0.5, &mut s);
        near(s.pose[0].position.x, 5.);
        a.crossfade(StateId(2), 1., 0.);
        a.update(0., &mut s);
        near(s.pose[0].position.x, 5.);
        a.update(0.5, &mut s);
        near(s.pose[0].position.x, 12.5);
        a.play(StateId(0), 0.);
        a.update(0., &mut s);
        near(s.pose[0].position.x, 0.);
    }
    #[test]
    fn an_interrupted_crossfade_keeps_additive_layers_at_their_strength() {
        let morphs = |clip: AnimationClip, w: f32| {
            clip.with_morph_tracks(vec![crate::anim::MorphAnimation::new(
                "smile",
                AnimationTrack::new(vec![0.], vec![Vec4::new(w, 0., 0., 0.)], Interpolation::Step),
            )])
        };
        let smile = |s: &Skeleton| {
            let mut weights = crate::anim::MorphWeights::default();
            let base = weights.clone();
            s.pose.morphs().write_base(&["smile".into()], &base, &mut weights);
            weights.get(0)
        };
        let mut s = skeleton();
        let states = [0., 1., 0.]
            .map(|x| AnimationState::new(Motion::Clip(morphs(clip(&s, x), x))))
            .to_vec();
        let mut a = Animator::new(graph(vec![], states, vec![], 0));
        let lean = AnimationState::new(Motion::Clip(morphs(clip(&s, 10.), 0.5)));
        let mut layer = AnimationLayer::new(graph(vec![], vec![lean], vec![], 0));
        layer.mode = LayerBlend::Additive;
        layer.reference_pose = Some([Transform3D::default()].into());
        a.add_layer(layer);
        a.update(0.1, &mut s);
        near(s.pose[0].position.x, 10.);
        a.crossfade(StateId(1), 1., 0.);
        a.update(0.5, &mut s);
        near(s.pose[0].position.x, 10.5);
        near(smile(&s), 1.);
        // What the game adds after the update isn't part of the base either.
        s.pose[0].position.x += 100.;
        a.crossfade(StateId(2), 1., 0.);
        a.update(0., &mut s);
        near(s.pose[0].position.x, 10.5);
        near(smile(&s), 1.);
        a.update(0.5, &mut s);
        near(s.pose[0].position.x, 10.25);
    }
    #[test]
    fn events_cross_loop_wrap_in_time_order_and_reuse_buffer() {
        let mut s = skeleton();
        let state = AnimationState::new(Motion::Clip(clip(&s, 0.)))
            .with_event(AnimationEvent::new(0.9, "end"))
            .with_event(AnimationEvent::new(0.1, "start"));
        let mut a = Animator::new(graph(vec![], vec![state], vec![], 0));
        a.play(StateId(0), 0.8);
        a.update(0.4, &mut s);
        assert_eq!(
            a.drain_events().map(|s| s.to_string()).collect::<Vec<_>>(),
            ["end", "start"]
        );
        a.update(0., &mut s);
        assert_eq!(a.drain_events().count(), 0);
        a.update(100., &mut s);
        assert_eq!(a.drain_events().count(), 64);
    }
    fn fired(a: &mut Animator) -> Vec<String> {
        a.drain_events().map(|e| e.to_string()).collect()
    }
    #[test]
    fn an_event_at_zero_fires_as_a_state_is_entered_and_only_once() {
        let mut s = skeleton();
        let once = AnimationState::new(Motion::Clip(clip(&s, 0.)))
            .with_looping(false)
            .with_event(AnimationEvent::new(0., "swing"));
        let mut a = Animator::new(graph(vec![], vec![once], vec![], 0));
        a.update(0., &mut s);
        assert!(fired(&mut a).is_empty(), "no time, no events");
        for expected in [1, 0, 0] {
            a.update(0.4, &mut s);
            assert_eq!(fired(&mut a).len(), expected);
        }
        a.play(StateId(0), 0.);
        a.update(0.1, &mut s);
        assert_eq!(fired(&mut a), ["swing"]);
        a.play(StateId(0), 0.5);
        a.update(0.1, &mut s);
        assert!(fired(&mut a).is_empty(), "entered after it");
    }
    #[test]
    fn events_up_to_the_exit_time_come_before_the_next_states() {
        for dt in [1. / 144., 1. / 60., 1. / 30., 0.25, 2.] {
            let mut s = skeleton();
            for looping in [false, true] {
                let attack = AnimationState::new(Motion::Clip(clip(&s, 0.)))
                    .with_looping(looping)
                    .with_event(AnimationEvent::new(0., "swing"))
                    .with_event(AnimationEvent::new(0.98, "over"));
                let idle = AnimationState::new(Motion::Clip(clip(&s, 1.)))
                    .with_looping(false)
                    .with_event(AnimationEvent::new(0., "idle"));
                let exit = AnimationTransition::new(StateId(0), StateId(1)).with_exit_time(1.);
                let mut a = Animator::new(graph(vec![], vec![attack, idle], vec![exit], 0));
                let mut time = 0.;
                while time < 1.5 {
                    a.update(dt, &mut s);
                    time += dt;
                }
                assert_eq!(fired(&mut a), ["swing", "over", "idle"], "{dt} {looping}");
            }
        }
    }
    #[test]
    fn child_time_scale_and_parameter_speed_multiply_and_clamping_holds_end() {
        let mut s = skeleton();
        let c = AnimationClip::new(
            "ramp",
            &s,
            vec![JointAnimation::new(0, "root").with_translation(AnimationTrack::new(
                vec![0., 1.],
                vec![Vec4::ZERO, Vec4::X],
                Interpolation::Linear,
            ))],
        );
        let mut state = AnimationState::new(Motion::blend_1d(
            ParamId(0),
            vec![(0., MotionChild::new(Motion::Clip(c)).with_time_scale(2.))],
        ));
        state.speed = 2.;
        state.speed_parameter = Some(ParamId(0));
        state.looping = false;
        let mut a = Animator::new(graph(vec![AnimationParameter::Float(0.5)], vec![state], vec![], 0));
        a.update(0.125, &mut s);
        near(s.pose[0].position.x, 0.25);
        near(a.normalized_time(), 0.25);
        a.update(2., &mut s);
        near(s.pose[0].position.x, 1.);
        near(a.normalized_time(), 1.);
        a.set_float(ParamId(0), -1.);
        a.play(StateId(0), 0.);
        a.update(1., &mut s);
        near(s.pose[0].position.x, 0.);
    }
    #[test]
    fn duplicate_thresholds_are_rejected() {
        let s = skeleton();
        let state = AnimationState::new(Motion::blend_1d(
            ParamId(0),
            vec![(0., child(&s, 0.)), (0., child(&s, 1.))],
        ));
        let err =
            AnimationGraph::new(vec![AnimationParameter::Float(0.)], vec![state], vec![], StateId(0)).unwrap_err();
        assert_eq!(err, AnimationGraphError::InvalidThresholds(StateId(0)));
        assert_eq!(err.to_string(), "state 0 has invalid 1D blend thresholds");
    }
    #[test]
    fn invalid_graphs_are_errors_naming_the_problem() {
        let s = skeleton();
        let idle = || AnimationState::new(Motion::Clip(clip(&s, 0.)));
        let new = |p, states, t, i| AnimationGraph::new(p, states, t, StateId(i)).unwrap_err();
        assert_eq!(
            new(vec![], vec![idle()], vec![], 1),
            AnimationGraphError::InvalidInitialState(StateId(1))
        );
        assert_eq!(
            new(vec![AnimationParameter::Float(f32::NAN)], vec![idle()], vec![], 0),
            AnimationGraphError::NonFiniteParameter(ParamId(0))
        );
        assert_eq!(
            new(vec![], vec![idle()], vec![transition(Some(0), 3, vec![])], 0),
            AnimationGraphError::InvalidTransitionState(0)
        );
        assert_eq!(
            new(
                vec![AnimationParameter::Bool(false)],
                vec![idle()],
                vec![transition(None, 0, vec![AnimationCondition::Trigger(ParamId(0))])],
                0
            ),
            AnimationGraphError::WrongParameterKind {
                parameter: ParamId(0),
                expected: "trigger"
            }
        );
        let mut fast = idle();
        fast.speed = -1.;
        assert_eq!(
            new(vec![], vec![idle(), fast], vec![], 0),
            AnimationGraphError::InvalidSpeed(StateId(1))
        );
    }
    #[test]
    fn first_matching_transition_wins_and_target_offset_is_applied() {
        let mut s = skeleton();
        let states = vec![AnimationState::new(Motion::Clip(clip(&s, 0.))); 3];
        let mut t = transition(Some(0), 1, vec![AnimationCondition::Less(ParamId(0), 1.)]);
        t.offset = 0.5;
        let mut a = Animator::new(graph(
            vec![AnimationParameter::Float(0.)],
            states,
            vec![t, transition(None, 2, vec![])],
            0,
        ));
        a.update(0.1, &mut s);
        assert_eq!(a.state(), StateId(1));
        near(a.normalized_time(), 0.6);
    }
    #[test]
    fn ordinary_fades_keep_advancing_the_outgoing_clip() {
        let mut s = skeleton();
        let ramp = AnimationClip::new(
            "ramp",
            &s,
            vec![JointAnimation::new(0, "root").with_translation(AnimationTrack::new(
                vec![0., 1.],
                vec![Vec4::ZERO, Vec4::X],
                Interpolation::Linear,
            ))],
        );
        let mut a = Animator::new(graph(
            vec![],
            vec![
                AnimationState::new(Motion::Clip(ramp)),
                AnimationState::new(Motion::Clip(clip(&s, 2.))),
            ],
            vec![],
            0,
        ));
        a.update(0.25, &mut s);
        a.crossfade(StateId(1), 1., 0.);
        a.update(0.25, &mut s);
        near(s.pose[0].position.x, 0.875);
    }
}
