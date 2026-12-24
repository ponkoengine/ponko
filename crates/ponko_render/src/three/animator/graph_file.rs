//! A graph file as one model plays it: its clips found by name, those that
//! aren't there told, and the values that follow how it moves.

use std::sync::Arc;

use glam::{Quat, Vec3};
use ponko_anim::graph::file::{self, From, GraphFile, Plays};

use super::character::{GraphValue, find};
use super::{AnimationClip, AnimationGraph, AnimationLayer, AnimationState, Animator, JointMask, LayerBlend};
use super::{Motion, MotionChild};
use crate::anim::graph::{AnimationCondition, AnimationParameter, ParamId, StateId};
use crate::anim::{AnimationEvent, Skeleton};
use crate::three::pose::Joints;

/// The states of a graph file, over the clips of one model.
#[derive(Debug)]
#[doc(hidden)]
pub struct Machine {
    pub values: Vec<Arc<str>>,
    follows: Vec<Option<From>>,
    base: Arc<AnimationGraph>,
    pub states: Vec<Arc<str>>,
    layers: Vec<Over>,
    /// What isn't as the file says, for this model.
    pub missing: Vec<String>,
}

#[derive(Debug)]
struct Over {
    name: Arc<str>,
    graph: Arc<AnimationGraph>,
    states: Vec<Arc<str>>,
    mask: Option<JointMask>,
    weight: f32,
    mode: LayerBlend,
}

/// A clip of the model: what it plays and what happens in it.
#[doc(hidden)]
pub struct Clips<'a> {
    pub names: &'a [String],
    pub clips: &'a [AnimationClip],
    pub events: &'a [Vec<AnimationEvent>],
}

impl Clips<'_> {
    fn find(&self, name: &str) -> Option<usize> {
        let same = |n: &String| n.eq_ignore_ascii_case(name) || last(n).eq_ignore_ascii_case(last(name));
        find(self.names.iter().map(String::as_str), name).or_else(|| self.names.iter().position(same))
    }

    /// " (did you mean "walk"?)", if one is close.
    fn meant(&self, name: &str) -> String {
        let known: Vec<&str> = self.names.iter().map(|n| last(n)).collect();
        match crate::suggest::suggestions(name, &known).first() {
            Some(near) => format!(" (did you mean \"{near}\"?)"),
            None => String::new(),
        }
    }

    fn motion(&self, i: usize) -> MotionChild {
        MotionChild::new(Motion::Clip(self.clips[i].clone()))
    }
}

/// The states of `machine` with the clips there are. In the ones that are
/// left without any, the character stays as it was before.
fn graph(
    machine: &file::Machine,
    values: &[AnimationParameter],
    clips: &Clips,
    rest: &AnimationClip,
    missing: &mut Vec<String>,
) -> Result<Arc<AnimationGraph>, String> {
    let states = machine.states.iter().map(|s| {
        let mut there = |name: &str| {
            let found = clips.find(name);
            if found.is_none() {
                missing.push(format!(
                    "the state \"{}\" plays \"{name}\"{}",
                    s.name,
                    clips.meant(name)
                ));
            }
            found
        };
        let mut from = None;
        let motion = match &s.plays {
            Plays::Nothing => None,
            Plays::Clip(name) => there(name).map(|i| {
                from = Some(i);
                Motion::Clip(clips.clips[i].clone())
            }),
            Plays::Blend1D { parameter, clips: line } => {
                let found: Vec<_> = line.iter().filter_map(|(at, c)| Some((*at, there(c)?))).collect();
                from = found.iter().map(|(_, i)| *i).find(|i| !clips.events[*i].is_empty());
                let children = found
                    .into_iter()
                    .map(|(at, i)| (at, clips.motion(i)))
                    .collect::<Vec<_>>();
                (!children.is_empty()).then(|| Motion::blend_1d(*parameter, children))
            }
            Plays::Blend2D { x, y, clips: field } => {
                let found: Vec<_> = field.iter().filter_map(|(a, b, c)| Some((*a, *b, there(c)?))).collect();
                from = found.iter().map(|(.., i)| *i).find(|i| !clips.events[*i].is_empty());
                let children = found.into_iter().map(|(a, b, i)| (glam::vec2(a, b), clips.motion(i)));
                let children = children.collect::<Vec<_>>();
                (!children.is_empty()).then(|| Motion::blend_2d(*x, *y, children))
            }
        };
        let blends = !matches!(motion, None | Some(Motion::Clip(_)));
        let mut events = from.map(|i| clips.events[i].clone()).unwrap_or_default();
        events.extend(s.events.iter().cloned());
        let looping = match (&motion, s.looping) {
            (_, Some(says)) => says,
            (Some(Motion::Clip(clip)), None) => clip.is_looping(),
            _ => true,
        };
        let empty = motion.is_none();
        let mut state = AnimationState::new(motion.unwrap_or_else(|| Motion::Clip(rest.clone())))
            .with_speed(s.speed)
            .with_speed_parameter(s.speed_by)
            .with_looping(looping)
            .with_events(events)
            .with_in_step(blends);
        state.empty = empty;
        state
    });
    let states = states.collect();
    AnimationGraph::new(values.to_vec(), states, machine.transitions.clone(), machine.initial)
        .map_err(|e| e.to_string())
}

impl Machine {
    pub fn new(text: &str, clips: &Clips, skeleton: &Skeleton) -> Result<Self, String> {
        let read = GraphFile::from_json(text)?.read()?;
        let rest = AnimationClip::new("", skeleton, Vec::new());
        let mut missing = Vec::new();
        let mut base = read.base;
        // It begins with something to see: not in the pose it was made in.
        let first = &mut base.states[base.initial.0].plays;
        if !first.clips().any(|c| clips.find(c).is_some()) && !clips.names.is_empty() {
            let instead = clips.find("idle").unwrap_or(0);
            missing.extend(first.clips().map(|c| {
                let shown = last(&clips.names[instead]);
                format!("the first state plays \"{c}\" (\"{shown}\" is shown instead)")
            }));
            *first = Plays::Clip(clips.names[instead].clone());
        }
        let graph_of = |m: &file::Machine, missing: &mut Vec<String>| graph(m, &read.parameters, clips, &rest, missing);
        let names = |m: &file::Machine| m.states.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
        let mut layers = Vec::new();
        for layer in &read.layers {
            let mut of = |e: String| format!("layer \"{}\": {e}", layer.name);
            layers.push(Over {
                name: layer.name.clone(),
                graph: graph_of(&layer.machine, &mut missing).map_err(&mut of)?,
                states: names(&layer.machine),
                mask: mask(skeleton.shared_joints(), &layer.joints, &layer.name, &mut missing),
                weight: layer.weight,
                mode: if layer.additive {
                    LayerBlend::Additive
                } else {
                    LayerBlend::Override
                },
            });
        }
        missing.dedup();
        Ok(Self {
            base: graph_of(&base, &mut missing)?,
            states: names(&base),
            values: read.names,
            follows: read.follows,
            layers,
            missing,
        })
    }

    /// Somebody new at its beginning.
    pub fn animator(&self) -> Animator {
        let mut animator = Animator::new(self.base.clone());
        for over in &self.layers {
            let mut layer = AnimationLayer::new(over.graph.clone());
            layer.animator.over = true;
            layer.weight = over.weight;
            layer.mode = over.mode;
            layer.mask.clone_from(&over.mask);
            animator.add_layer(layer);
        }
        animator
    }

    pub fn state(&self, name: &str) -> Option<StateId> {
        self.states.iter().position(|s| **s == *name).map(StateId)
    }

    pub fn value(&self, name: &str) -> Option<ParamId> {
        self.values.iter().position(|s| **s == *name).map(ParamId)
    }

    pub fn layer(&self, name: &str) -> Option<usize> {
        self.layers.iter().position(|l| *l.name == *name)
    }

    /// Whether a value follows how the character moves.
    pub fn follows(&self) -> bool {
        self.follows.iter().any(Option::is_some)
    }

    /// Whether the value `name` does.
    pub fn does_follow(&self, name: &str) -> bool {
        self.value(name).is_some_and(|i| self.follows[i.0].is_some())
    }

    /// Gives those values what `moves` says, but for the ones that the game
    /// `told`.
    pub fn follow(&self, animator: &mut Animator, moves: &Moves, told: &[(Arc<str>, GraphValue)]) {
        for (i, from) in self.follows.iter().enumerate() {
            let Some(from) = from else { continue };
            if told.iter().any(|(name, _)| *name == self.values[i]) {
                continue;
            }
            let value = match from {
                From::Speed => AnimationParameter::Float(moves.speed),
                From::Forward => AnimationParameter::Float(moves.forward),
                From::Sideways => AnimationParameter::Float(moves.sideways),
                From::Rising => AnimationParameter::Float(moves.rising),
                From::OnFloor => AnimationParameter::Bool(moves.air < SLIP),
            };
            each(animator, |a| a.parameters[i] = value);
        }
    }

    /// Whether what was fired still waits for one who wants it.
    pub fn waits(&self, animator: &Animator, name: &str) -> bool {
        let Some(i) = self.value(name) else { return false };
        // The layers without a transition for it keep it: only one that has
        // taken it says that it is over.
        let wants = |graph: &AnimationGraph| {
            let trigger = |c: &AnimationCondition| matches!(c, AnimationCondition::Trigger(p) if *p == i);
            graph.transitions.iter().any(|t| t.conditions.iter().any(trigger))
        };
        let set = |a: &Animator| matches!(a.parameters[i.0], AnimationParameter::Trigger(true));
        let mut all = std::iter::once(animator).chain(animator.layers.iter().map(|l| &*l.animator));
        all.any(|a| wants(&a.graph) && set(a))
    }

    /// Sets or clears the trigger `name`; whether it is one.
    pub fn fire(&self, animator: &mut Animator, name: &str, on: bool) -> bool {
        let Some(i) = self.value(name) else { return false };
        let is = matches!(animator.parameters[i.0], AnimationParameter::Trigger(_));
        if is {
            each(animator, |a| a.parameters[i.0] = AnimationParameter::Trigger(on));
        }
        is
    }

    /// The states of layer `i`.
    pub fn layer_states(&self, i: usize) -> &[Arc<str>] {
        self.layers.get(i).map_or(&[], |l| &l.states)
    }
}

/// `with` the animator and those of its layers: each has the values.
fn each(animator: &mut Animator, mut with: impl FnMut(&mut Animator)) {
    with(animator);
    for layer in &mut animator.layers {
        with(&mut layer.animator);
    }
}

/// Seconds without ground that still count as standing: a step down.
const SLIP: f32 = 0.1;

/// Seconds in which a speed mostly gets to what it is now: a character that
/// sets off leans into its walk.
const LEAN: f32 = 0.08;

/// How a character moves, as its game or its physics says.
#[derive(Debug, Clone, Copy)]
#[doc(hidden)]
pub struct Walk {
    /// Where to and how fast, in the world.
    pub velocity: Vec3,
    pub facing: Quat,
    pub on_floor: bool,
}

/// The same for the values that follow it.
#[derive(Debug, Clone, Default)]
#[doc(hidden)]
pub struct Moves {
    speed: f32,
    forward: f32,
    sideways: f32,
    rising: f32,
    /// How long it hasn't stood on something.
    air: f32,
    pub at: Option<Vec3>,
}

impl Moves {
    pub fn take(&mut self, walk: Walk, dt: f32) {
        let there = 1.0 - (-dt / LEAN).exp();
        let v = walk.velocity;
        // A glTF model looks along +Z, with its right hand at -X.
        let along = |axis: Vec3| v.dot((walk.facing * axis).with_y(0.0).normalize_or_zero());
        let to = |now: &mut f32, to: f32| *now += (to - *now) * there;
        to(&mut self.speed, v.with_y(0.0).length());
        to(&mut self.forward, along(Vec3::Z));
        to(&mut self.sideways, along(Vec3::NEG_X));
        self.rising = v.y;
        self.air = if walk.on_floor { 0.0 } else { self.air + dt };
    }
}

/// Everything below `joints`; nobody for a layer whose joints are missing.
fn mask(joints: &Joints, roots: &[String], layer: &str, missing: &mut Vec<String>) -> Option<JointMask> {
    if roots.is_empty() {
        return None;
    }
    let mut all = Vec::new();
    for root in roots {
        match find(joints.iter().map(|j| j.name.as_str()), root) {
            Some(i) => all.extend_from_slice(&JointMask::below(joints, i).0),
            None => missing.push(format!("the layer \"{layer}\" is for the joint \"{root}\"")),
        }
    }
    Some(JointMask::new(all))
}

fn last(name: &str) -> &str {
    super::character::unnumbered(super::character::plain(name))
}
