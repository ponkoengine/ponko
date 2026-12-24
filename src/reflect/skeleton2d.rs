//! Reflects the 2D [`Skeleton`] as `"Skeleton2D"`: the skeleton file it
//! plays (by name, like a sprite's image), what plays and how far, its
//! parameters, skin and look, the attachments and IK mixes the game set, so
//! prefabs, scenes, saves and the inspector keep an animated skeleton. A fade
//! in progress isn't kept (a loaded skeleton plays the fade's target), nor are
//! IK targets, which games set as they go.

use ponko_ecs::World;
use ponko_macros::Describe;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

use super::hash::{self, Words};
use super::{ByFile, Registry, add_by_file};
use crate::anim::AnimationParameter;
use crate::color::Color;
use crate::skeleton2d::{Skeleton, SkeletonLibrary};
use ponko_base::floats::{from_json, read_json, to_json};

/// The reflected name.
pub(crate) const NAME: &str = "Skeleton2D";

fn one() -> f32 {
    1.0
}
fn is_one(v: &f32) -> bool {
    *v == 1.0
}
fn yes() -> bool {
    true
}

/// A [`Skeleton`] as JSON. A file needs only `skeleton`; the rest has
/// defaults (rest pose, or the graph's initial state). Saves write every
/// field.
#[derive(Describe, Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
struct SkeletonJson {
    /// The skeleton file.
    #[field(asset = "skeleton")]
    skeleton: String,
    /// The animation that plays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    clip: Option<String>,
    /// The state of its animation graph, instead of a clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    state: Option<String>,
    /// How far it has played.
    #[field(unit = "s")]
    #[serde(default)]
    time: f32,
    /// Start over at the end.
    #[serde(default = "yes")]
    looping: bool,
    /// How fast it plays; 1 is as it was made.
    #[field(range = 0.0..=3.0)]
    #[serde(default = "one")]
    speed: f32,
    /// Draw order: higher is on top.
    #[serde(default)]
    z: f32,
    /// Tint of the whole skeleton.
    #[serde(default)]
    color: Option<Color>,
    /// Which of its skins it wears.
    #[serde(default)]
    skin: Option<String>,
    /// The values its animation graph decides by, by name.
    #[serde(default)]
    parameters: BTreeMap<String, Value>,
    /// What the game put in slots, by the slot's name; null is nothing.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    attachments: BTreeMap<String, Option<String>>,
    /// How much each IK constraint pulls, by its name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    ik_mix: BTreeMap<String, f32>,
    /// How much its hair, capes and tails feel the entity move.
    #[field(range = 0.0..=1.0)]
    #[serde(default = "one", skip_serializing_if = "is_one")]
    physics_movement: f32,
    /// Only the game moves it on, not the engine.
    #[serde(default)]
    manual: bool,
}

impl SkeletonJson {
    fn check(&self) -> Result<(), String> {
        if self.clip.is_some() && self.state.is_some() {
            return Err("a skeleton plays a clip or a state, not both".into());
        }
        let numbers = [self.time, self.speed, self.z, self.physics_movement];
        if !numbers.iter().all(|v| v.is_finite()) {
            return Err("time, speed, z and physics_movement must be numbers".into());
        }
        if !self.ik_mix.values().all(|v| v.is_finite()) {
            return Err("an ik_mix must be a number".into());
        }
        for (name, v) in &self.parameters {
            if !(v.is_boolean() || v.as_f64().is_some_and(f64::is_finite)) {
                return Err(format!("parameter \"{name}\" must be a number or true/false"));
            }
        }
        Ok(())
    }
}

/// `None` for a skeleton built in code: it has no file to name, so it
/// isn't saved (the rest of the entity is).
fn skeleton_json(s: &Skeleton) -> Option<Result<Value, String>> {
    let name = s.data().name()?.to_string();
    let playing = s.playing();
    let mut parameters = BTreeMap::new();
    if let Some(graph) = s.data().graph() {
        for (i, n) in graph.parameter_names().iter().enumerate() {
            let value = match s.parameter(crate::anim::ParamId(i)) {
                Some(AnimationParameter::Float(v)) => Value::from(v),
                Some(AnimationParameter::Bool(v) | AnimationParameter::Trigger(v)) => Value::from(v),
                _ => continue,
            };
            parameters.insert(n.to_string(), value);
        }
    }
    let json = SkeletonJson {
        skeleton: name,
        clip: playing.filter(|p| !p.0).map(|p| p.1.to_string()),
        state: playing.filter(|p| p.0).map(|p| p.1.to_string()),
        time: playing.map_or(0.0, |p| p.2),
        looping: playing.is_none_or(|p| p.3),
        speed: s.speed,
        z: s.z,
        color: Some(s.color),
        skin: Some(s.skin().to_string()),
        parameters,
        attachments: s
            .set_attachments()
            .map(|(slot, name)| (slot.to_string(), name.map(str::to_string)))
            .collect(),
        ik_mix: s.set_ik_mixes().map(|(ik, mix)| (ik.to_string(), mix)).collect(),
        physics_movement: s.physics_movement,
        manual: s.manual,
    };
    Some(to_json(&json))
}

fn skeleton_from_json(world: &World, value: Value) -> Result<Skeleton, String> {
    let json: SkeletonJson = from_json(value)?;
    json.check()?;
    let data = world
        .get_resource::<SkeletonLibrary>()
        .and_then(|l| l.get(&json.skeleton))
        .cloned()
        .ok_or_else(|| {
            let name = &json.skeleton;
            format!("skeleton \"{name}\" isn't loaded: ctx.load_skeleton2d(\"{name}\") first")
        })?;
    let mut s = Skeleton::new(data);
    if let Some(skin) = &json.skin
        && !s.set_skin(skin)
    {
        return Err(format!("skeleton \"{}\" has no skin \"{skin}\"", json.skeleton));
    }
    for (name, value) in &json.parameters {
        let p = s
            .parameter_id(name)
            .ok_or_else(|| format!("skeleton \"{}\" has no parameter \"{name}\"", json.skeleton))?;
        match (s.parameter(p), value) {
            (Some(AnimationParameter::Float(_)), Value::Number(n)) => s.set_float(p, n.as_f64().unwrap_or(0.0) as f32),
            (Some(AnimationParameter::Bool(_)), Value::Bool(b)) => s.set_bool(p, *b),
            (Some(AnimationParameter::Trigger(_)), Value::Bool(b)) => s.set_trigger(p, *b),
            _ => return Err(format!("parameter \"{name}\" has the wrong kind of value")),
        }
    }
    for (slot, name) in &json.attachments {
        let i = s
            .data()
            .slot(slot)
            .ok_or_else(|| format!("skeleton \"{}\" has no slot \"{slot}\"", json.skeleton))?;
        s.set_attachment(i, Some(name.as_deref()));
    }
    for (ik, mix) in &json.ik_mix {
        let i = s
            .data()
            .ik_constraint(ik)
            .ok_or_else(|| format!("skeleton \"{}\" has no IK constraint \"{ik}\"", json.skeleton))?;
        s.set_ik_mix(i, *mix);
    }
    let restored = match (&json.clip, &json.state) {
        (Some(clip), None) => Some((false, clip)),
        (None, Some(state)) => Some((true, state)),
        _ => None,
    };
    if let Some((state, name)) = restored
        && !s.restore(state, name, json.time, json.looping)
    {
        let what = if state { "state" } else { "clip" };
        return Err(format!("skeleton \"{}\" has no {what} \"{name}\"", json.skeleton));
    }
    s.speed = json.speed;
    s.z = json.z;
    s.color = json.color.unwrap_or(Color::WHITE);
    s.physics_movement = json.physics_movement;
    s.manual = json.manual;
    s.update(0.0);
    Ok(s)
}

fn check(value: &Value) -> Result<(), String> {
    read_json::<SkeletonJson>(value)?.check()
}

/// What the game set on a skeleton, without what frames change: the time, the
/// graph's state and its triggers, which a transition takes back. A manual
/// one is the game's own to advance, so all of it counts.
fn hash_words(s: &Skeleton, h: &mut Words) {
    if s.manual {
        match skeleton_json(s) {
            Some(Ok(json)) => h.value(&json),
            _ => h.word(u64::MAX - 1),
        }
        return;
    }
    h.value(&(s.data().name(), s.asked_clip(), s.skin()));
    h.value(&(s.speed, s.z, s.color, s.physics_movement));
    let parameters = s.data().graph().map_or(0, |g| g.parameter_names().len());
    for i in 0..parameters {
        match s.parameter(crate::anim::ParamId(i)) {
            Some(AnimationParameter::Float(v)) => h.value(&v),
            Some(AnimationParameter::Bool(v)) => h.value(&v),
            _ => {}
        }
    }
    for set in s.set_attachments() {
        h.value(&set);
    }
    for set in s.set_ik_mixes() {
        h.value(&set);
    }
}

/// Reflects [`Skeleton`] as `"Skeleton2D"`.
pub(crate) fn reflect_skeleton2d(world: &mut World) {
    crate::skeleton2d::library(world);
    let mut how = ByFile::<_, SkeletonJson>::new(|_, s| skeleton_json(s), skeleton_from_json);
    how.check = check;
    add_by_file(world, NAME, &how);
    world
        .resource_mut::<Registry>()
        .hashers
        .insert(NAME.into(), hash::of_played::<Skeleton>(hash_words));
}
