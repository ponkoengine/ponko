//! An animation graph as a file: states, transitions, values and layers by
//! name, the same for 3D characters and 2D skeletons. For the engine and its
//! editor: a game loads one by its name.

#![allow(missing_docs)]

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::{AnimationCondition, AnimationEvent, AnimationParameter, AnimationTransition, ParamId, StateId};

/// What a graph file has as its `"format"`.
pub const FORMAT: &str = "ponko-graph";

/// The file as it is written.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GraphFile {
    /// [`FORMAT`]; a graph inside a skeleton file has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// Who shows it in the editor. The game reads past it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<ParameterJson>,
    #[serde(default)]
    pub states: Vec<StateJson>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transitions: Vec<TransitionJson>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<LayerJson>,
    /// Where an editor draws each state (and "Any state"), by name. The game
    /// reads past it.
    #[serde(default, skip_serializing)]
    pub layout: Option<serde_json::Value>,
}

/// More that plays over the rest, on some of the joints.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LayerJson {
    pub name: String,
    /// Each with everything below it; none: the whole body.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub joints: Vec<String>,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub weight: f32,
    /// Added to what is below instead of taking its place.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub additive: bool,
    #[serde(default)]
    pub states: Vec<StateJson>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transitions: Vec<TransitionJson>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial: Option<String>,
    #[serde(default, skip_serializing)]
    pub layout: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ParameterJson {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub float: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bool: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<bool>,
    /// From where to where its slider goes in the editor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<[f32; 2]>,
    /// What about the character it follows by itself, instead of waiting for
    /// the game's code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<From>,
}

/// What a value can follow: how the character moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum From {
    /// How fast it goes over the ground, in meters per second.
    Speed,
    /// How fast it goes to where it looks; below 0: back.
    Forward,
    /// How fast it goes to its right; below 0: to its left.
    Sideways,
    /// How fast it goes up; below 0: down.
    Rising,
    /// Whether it stands on something.
    OnFloor,
}

impl From {
    /// The kind of value it can be.
    #[must_use]
    pub const fn kind(self) -> &'static str {
        match self {
            Self::OnFloor => "bool",
            _ => "float",
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StateJson {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend1d: Option<Blend1DJson>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend2d: Option<Blend2DJson>,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub speed: f32,
    /// A float value its speed is multiplied by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_by: Option<String>,
    /// Starts over at the end. Without it as the clip says.
    #[serde(default, rename = "loop", skip_serializing_if = "Option::is_none")]
    pub looping: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<StateEventJson>,
}

/// Something that happens in a state, `at` a part of its way (0 to 1).
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StateEventJson {
    pub at: f32,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Blend1DJson {
    pub parameter: String,
    pub clips: Vec<(f32, String)>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Blend2DJson {
    pub x: String,
    pub y: String,
    pub clips: Vec<(f32, f32, String)>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TransitionJson {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub to: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub when: Vec<ConditionJson>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_time: Option<f32>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub duration: f32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset: f32,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum ConditionJson {
    Greater(String, f32),
    Less(String, f32),
    Bool(String, bool),
    Trigger(String),
}

fn one() -> f32 {
    1.0
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_one(v: &f32) -> bool {
    *v == 1.0
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

/// A file whose names have been looked up. Clips are still names: whose they
/// are is for who plays it.
#[derive(Debug, Clone)]
pub struct Read {
    pub names: Vec<Arc<str>>,
    pub parameters: Vec<AnimationParameter>,
    /// What each value follows.
    pub follows: Vec<Option<From>>,
    pub base: Machine,
    pub layers: Vec<Layer>,
}

/// States and what leads from one to another.
#[derive(Debug, Clone)]
pub struct Machine {
    pub states: Vec<State>,
    pub transitions: Vec<AnimationTransition>,
    pub initial: StateId,
}

#[derive(Debug, Clone)]
pub struct Layer {
    pub name: Arc<str>,
    pub joints: Vec<String>,
    pub weight: f32,
    pub additive: bool,
    pub machine: Machine,
}

#[derive(Debug, Clone)]
pub struct State {
    pub name: Arc<str>,
    pub plays: Plays,
    pub speed: f32,
    pub speed_by: Option<ParamId>,
    pub looping: Option<bool>,
    pub events: Vec<AnimationEvent>,
}

/// What a state plays, clips by name.
#[derive(Debug, Clone)]
pub enum Plays {
    /// Goes on with the pose before; in a layer: shows what is below.
    Nothing,
    Clip(String),
    Blend1D {
        parameter: ParamId,
        clips: Vec<(f32, String)>,
    },
    Blend2D {
        x: ParamId,
        y: ParamId,
        clips: Vec<(f32, f32, String)>,
    },
}

impl Plays {
    /// The clips in it.
    pub fn clips(&self) -> impl Iterator<Item = &str> {
        let (one, line, field) = match self {
            Self::Nothing => (None, &[][..], &[][..]),
            Self::Clip(c) => (Some(c.as_str()), &[][..], &[][..]),
            Self::Blend1D { clips, .. } => (None, &clips[..], &[][..]),
            Self::Blend2D { clips, .. } => (None, &[][..], &clips[..]),
        };
        one.into_iter()
            .chain(line.iter().map(|(_, c)| c.as_str()))
            .chain(field.iter().map(|(_, _, c)| c.as_str()))
    }
}

fn quoted<'a>(names: impl Iterator<Item = &'a str>) -> String {
    names.map(|n| format!("\"{n}\"")).collect::<Vec<_>>().join(", ")
}

struct Values<'a>(&'a [ParameterJson]);

impl Values<'_> {
    fn find(&self, name: &str, kind: &str, of: &str) -> Result<ParamId, String> {
        let Some(i) = self.0.iter().position(|p| p.name == name) else {
            let known = quoted(self.0.iter().map(|p| p.name.as_str()));
            return Err(if known.is_empty() {
                format!("{of} asks for the value \"{name}\", and the graph has no values")
            } else {
                format!("{of} asks for the value \"{name}\"; there are: {known}")
            });
        };
        let is = self.0[i].kind();
        if is == kind {
            Ok(ParamId(i))
        } else {
            Err(format!("{of} needs \"{name}\" to be a {kind}, and it is a {is}"))
        }
    }
}

impl ParameterJson {
    /// `"float"`, `"bool"` or `"trigger"`.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        if self.bool.is_some() {
            "bool"
        } else if self.trigger.is_some() {
            "trigger"
        } else {
            "float"
        }
    }

    fn value(&self) -> Result<AnimationParameter, String> {
        match (self.float, self.bool, self.trigger) {
            (Some(v), None, None) if v.is_finite() => Ok(AnimationParameter::Float(v)),
            (None, Some(v), None) => Ok(AnimationParameter::Bool(v)),
            (None, None, Some(v)) => Ok(AnimationParameter::Trigger(v)),
            _ => Err(format!(
                "parameter \"{}\" needs exactly one of \"float\", \"bool\" or \"trigger\"",
                self.name
            )),
        }
    }
}

impl GraphFile {
    /// Reads a graph file's text.
    ///
    /// # Errors
    /// Says what in it is wrong.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let file: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if file.format.as_deref() != Some(FORMAT) {
            return Err(format!("not an animation graph: it needs \"format\": \"{FORMAT}\""));
        }
        Ok(file)
    }

    /// Looks its names up.
    ///
    /// # Errors
    /// Names the state, transition or value that is wrong.
    pub fn read(&self) -> Result<Read, String> {
        for (i, p) in self.parameters.iter().enumerate() {
            if self.parameters[..i].iter().any(|q| q.name == p.name) {
                return Err(format!("two values are named \"{}\"", p.name));
            }
            if let Some(from) = p.from.filter(|f| f.kind() != p.kind()) {
                let (name, kind) = (&p.name, from.kind());
                return Err(format!(
                    "the value \"{name}\" follows something that needs it to be a {kind}"
                ));
            }
        }
        let values = Values(&self.parameters);
        let layers = self.layers.iter().map(|l| {
            let machine = machine(&values, &l.states, &l.transitions, l.initial.as_deref());
            Ok(Layer {
                name: l.name.as_str().into(),
                joints: l.joints.clone(),
                weight: l.weight,
                additive: l.additive,
                machine: machine.map_err(|e| format!("layer \"{}\": {e}", l.name))?,
            })
        });
        Ok(Read {
            names: self.parameters.iter().map(|p| p.name.as_str().into()).collect(),
            follows: self.parameters.iter().map(|p| p.from).collect(),
            parameters: self
                .parameters
                .iter()
                .map(ParameterJson::value)
                .collect::<Result<_, _>>()?,
            base: machine(&values, &self.states, &self.transitions, self.initial.as_deref())?,
            layers: layers.collect::<Result<_, String>>()?,
        })
    }
}

fn state(values: &Values, s: &StateJson) -> Result<State, String> {
    let of = format!("state \"{}\"", s.name);
    let plays = match (&s.clip, &s.blend1d, &s.blend2d) {
        (None, None, None) => Plays::Nothing,
        (Some(c), None, None) => Plays::Clip(c.clone()),
        (None, Some(b), None) => {
            let mut clips = b.clips.clone();
            clips.sort_by(|a, b| a.0.total_cmp(&b.0));
            if !clips.iter().all(|c| c.0.is_finite()) || clips.windows(2).any(|c| c[0].0 == c[1].0) {
                return Err(format!("{of} has two clips at the same place"));
            }
            if clips.is_empty() {
                Plays::Nothing
            } else {
                Plays::Blend1D {
                    parameter: values.find(&b.parameter, "float", &of)?,
                    clips,
                }
            }
        }
        (None, None, Some(b)) => {
            if !b.clips.iter().all(|c| c.0.is_finite() && c.1.is_finite()) {
                return Err(format!("{of} has a clip at a place that is no number"));
            }
            if b.clips.is_empty() {
                Plays::Nothing
            } else {
                Plays::Blend2D {
                    x: values.find(&b.x, "float", &of)?,
                    y: values.find(&b.y, "float", &of)?,
                    clips: b.clips.clone(),
                }
            }
        }
        _ => {
            return Err(format!(
                "{of} needs one of \"clip\", \"blend1d\" and \"blend2d\", not several"
            ));
        }
    };
    if !(s.speed.is_finite() && s.speed >= 0.0) {
        return Err(format!("{of} has the speed {}: it must be 0 or more", s.speed));
    }
    let events = s.events.iter().map(|e| {
        if (0.0..1.0).contains(&e.at) {
            Ok(AnimationEvent::new(e.at, e.name.as_str()))
        } else {
            Err(format!(
                "{of} has the event \"{}\" at {}: it must be from 0 to below 1",
                e.name, e.at
            ))
        }
    });
    Ok(State {
        name: s.name.as_str().into(),
        plays,
        speed: s.speed,
        speed_by: match &s.speed_by {
            Some(p) => Some(values.find(p, "float", &of)?),
            None => None,
        },
        looping: s.looping,
        events: events.collect::<Result<_, _>>()?,
    })
}

fn machine(
    values: &Values,
    states: &[StateJson],
    transitions: &[TransitionJson],
    initial: Option<&str>,
) -> Result<Machine, String> {
    if states.is_empty() {
        return Err("it has no states".into());
    }
    for (i, s) in states.iter().enumerate() {
        if states[..i].iter().any(|t| t.name == s.name) {
            return Err(format!("two states are named \"{}\"", s.name));
        }
    }
    let find = |name: &str, of: &str| {
        states.iter().position(|s| s.name == name).map(StateId).ok_or_else(|| {
            let known = quoted(states.iter().map(|s| s.name.as_str()));
            format!("{of} the state \"{name}\"; there are: {known}")
        })
    };
    let transitions = transitions.iter().map(|t| {
        let of = format!(
            "the transition from {} to \"{}\"",
            t.from.as_ref().map_or("any state".into(), |f| format!("\"{f}\"")),
            t.to
        );
        let to = find(&t.to, "a transition leads to")?;
        let mut made = match &t.from {
            Some(from) => AnimationTransition::new(find(from, "a transition comes from")?, to),
            None => AnimationTransition::from_any(to),
        }
        .with_exit_time(t.exit_time)
        .with_duration(t.duration)
        .with_offset(t.offset);
        let ok = |v: f32| v.is_finite() && v >= 0.0;
        if !ok(t.duration) || !ok(t.offset) || !t.exit_time.is_none_or(ok) {
            return Err(format!("{of} has a time below 0"));
        }
        for c in &t.when {
            made = made.with_condition(match c {
                ConditionJson::Greater(p, v) => AnimationCondition::Greater(values.find(p, "float", &of)?, *v),
                ConditionJson::Less(p, v) => AnimationCondition::Less(values.find(p, "float", &of)?, *v),
                ConditionJson::Bool(p, v) => AnimationCondition::Bool(values.find(p, "bool", &of)?, *v),
                ConditionJson::Trigger(p) => AnimationCondition::Trigger(values.find(p, "trigger", &of)?),
            });
        }
        Ok(made)
    });
    Ok(Machine {
        transitions: transitions.collect::<Result<_, String>>()?,
        initial: match initial {
            Some(name) => find(name, "it starts in")?,
            None => StateId(0),
        },
        states: states.iter().map(|s| state(values, s)).collect::<Result<_, _>>()?,
    })
}
