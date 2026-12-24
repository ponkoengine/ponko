//! What `import.json` says of a model, done to it as it is read: its size
//! and which way is up, and its clips.
//!
//! The size and the turn are put into the nodes at the top of the file and
//! into the clips that move them, so that everything made of the file (its
//! mesh, its skeleton, its nodes, what is solid of it) has them, and the
//! nodes keep their names and places in the tree.

use std::collections::BTreeSet;

use glam::{Mat4, Quat, Vec3, Vec4};
use serde_json::{Value, json};

use super::{AnimationClip, AnimationTrack, Interpolation, JointAnimation, MaterialProperty, MorphAnimation};
use super::{PropertyAnimation, Skeleton};
use crate::anim::AnimationEvent;
use crate::import::{ModelClip, ModelSettings, Up};

/// The materials a clip animates, by their place in the file.
type ClipMaterials = Vec<(usize, MaterialProperty, AnimationTrack)>;

impl Up {
    /// The turn that brings it up.
    fn turn(self) -> Quat {
        let from = match self {
            Self::X => Vec3::X,
            Self::Y => return Quat::IDENTITY,
            Self::Z => Vec3::Z,
            Self::DownX => Vec3::NEG_X,
            Self::DownY => return Quat::from_rotation_x(std::f32::consts::PI),
            Self::DownZ => Vec3::NEG_Z,
        };
        Quat::from_rotation_arc(from, Vec3::Y)
    }
}

/// Keeps only the object that `name` names, if it names one, with what is
/// under it: turned and as large as it is in the file, at the middle.
pub(super) fn pick(name: &str, document: &mut Value) -> Result<(), String> {
    let Some((file, object)) = crate::assets::parts::split(name) else {
        return Ok(());
    };
    let nodes = document["nodes"].as_array().map_or(&[][..], Vec::as_slice);
    let Some(at) = nodes.iter().position(|node| node["name"] == object) else {
        let names: Vec<&str> = objects(document).collect();
        let more = if names.len() > 20 { ", ..." } else { "" };
        let names = names[..names.len().min(20)].join(", ");
        return Err(format!("{file} has no object \"{object}\"; it has: {names}{more}"));
    };
    let above = |of: usize| nodes.iter().position(|n| children(n).any(|child| child == of));
    let mut matrix = Mat4::IDENTITY;
    let mut next = Some(at);
    // A file whose nodes go in circles is refused later.
    for _ in 0..nodes.len() {
        let Some(node) = next else { break };
        matrix = matrix_of(&nodes[node]) * matrix;
        next = above(node);
    }
    matrix.w_axis = Vec4::W;
    // Clips would move it back to where it is in the file.
    if let Some(document) = document.as_object_mut() {
        document.remove("animations");
        document.remove("skins");
    }
    for node in document["nodes"].as_array_mut().into_iter().flatten() {
        if let Some(node) = node.as_object_mut() {
            node.remove("skin");
        }
    }
    if let Some(node) = document["nodes"][at].as_object_mut() {
        for key in ["translation", "rotation", "scale"] {
            node.remove(key);
        }
        node.insert("matrix".into(), json!(matrix.to_cols_array()));
    }
    document["scenes"] = json!([{ "nodes": [at] }]);
    document["scene"] = json!(0);
    Ok(())
}

fn children(node: &Value) -> impl Iterator<Item = usize> {
    let list = node["children"].as_array().into_iter().flatten();
    list.filter_map(|i| i.as_u64()).map(|i| i as usize)
}

/// The names of the nodes that show something.
fn objects(document: &Value) -> impl Iterator<Item = &str> {
    let nodes = document["nodes"].as_array().into_iter().flatten();
    nodes
        .filter(|n| !n["mesh"].is_null())
        .filter_map(|n| n["name"].as_str())
}

fn numbers<const N: usize>(value: &Value, otherwise: [f32; N]) -> [f32; N] {
    let read = value.as_array().filter(|a| a.len() == N);
    read.map_or(otherwise, |a| {
        std::array::from_fn(|i| a[i].as_f64().unwrap_or(0.0) as f32)
    })
}

fn matrix_of(node: &Value) -> Mat4 {
    if !node["matrix"].is_null() {
        return Mat4::from_cols_array(&numbers(&node["matrix"], Mat4::IDENTITY.to_cols_array()));
    }
    let scale = Vec3::from(numbers(&node["scale"], [1.0; 3]));
    let turn = Quat::from_array(numbers(&node["rotation"], [0.0, 0.0, 0.0, 1.0]));
    Mat4::from_scale_rotation_translation(scale, turn, numbers(&node["translation"], [0.0; 3]).into())
}

impl ModelSettings {
    /// The size and the turn it is given.
    pub(super) fn placed(&self) -> Mat4 {
        let turn = self.up.unwrap_or(Up::Y).turn();
        Mat4::from_scale_rotation_translation(Vec3::splat(self.scale.unwrap_or(1.0)), turn, Vec3::ZERO)
    }
}

/// Scales and turns the document as `settings` says.
pub(super) fn place(
    name: &str,
    document: &mut Value,
    buffers: &mut Vec<Vec<u8>>,
    settings: &ModelSettings,
) -> Vec<String> {
    let scale = settings.scale.unwrap_or(1.0);
    let turn = settings.up.unwrap_or(Up::Y).turn();
    if scale == 1.0 && turn == Quat::IDENTITY {
        return Vec::new();
    }
    let index = |value: &Value| value.as_u64().and_then(|i| usize::try_from(i).ok());
    let scenes = document["scenes"].as_array().into_iter().flatten();
    let roots: BTreeSet<usize> = scenes
        .flat_map(|scene| scene["nodes"].as_array().into_iter().flatten())
        .filter_map(index)
        .collect();
    let numbers = |value: &Value, otherwise: &[f32]| -> Vec<f32> {
        let read = value
            .as_array()
            .map(|a| a.iter().map(|v| v.as_f64().unwrap_or(0.0) as f32).collect());
        read.filter(|v: &Vec<f32>| v.len() == otherwise.len())
            .unwrap_or_else(|| otherwise.to_vec())
    };
    for &root in &roots {
        let Some(node) = document["nodes"].get_mut(root).and_then(Value::as_object_mut) else {
            continue;
        };
        if let Some(matrix) = node.get("matrix") {
            let was = Mat4::from_cols_slice(&numbers(matrix, &Mat4::IDENTITY.to_cols_array()));
            let now = Mat4::from_scale_rotation_translation(Vec3::splat(scale), turn, Vec3::ZERO) * was;
            node.insert("matrix".into(), json!(now.to_cols_array()));
            continue;
        }
        let null = Value::Null;
        let at = numbers(node.get("translation").unwrap_or(&null), &[0.0; 3]);
        let turned = numbers(node.get("rotation").unwrap_or(&null), &[0.0, 0.0, 0.0, 1.0]);
        let size = numbers(node.get("scale").unwrap_or(&null), &[1.0; 3]);
        for (key, values) in [("translation", at), ("rotation", turned), ("scale", size)] {
            node.insert(key.into(), json!(placed(key, &values, scale, turn)));
        }
    }
    place_clips(name, document, buffers, &roots, (scale, turn))
}

/// The value `property` of a node at the top has once it is scaled and turned.
fn placed(property: &str, value: &[f32], scale: f32, turn: Quat) -> Vec<f32> {
    match property {
        "translation" => (turn * (Vec3::from_slice(value) * scale)).to_array().to_vec(),
        "rotation" => (turn * Quat::from_slice(value)).to_array().to_vec(),
        "scale" => (Vec3::from_slice(value) * scale).to_array().to_vec(),
        _ => value.to_vec(),
    }
}

/// Does the same to what clips move those nodes to.
fn place_clips(
    name: &str,
    document: &mut Value,
    buffers: &mut Vec<Vec<u8>>,
    roots: &BTreeSet<usize>,
    (scale, turn): (f32, Quat),
) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut keys: Vec<u8> = Vec::new();
    let mut accessors = Vec::new();
    let mut moved = Vec::new();
    let first = document["accessors"].as_array().map_or(0, Vec::len);
    for (a, animation) in document["animations"].as_array().into_iter().flatten().enumerate() {
        for (c, channel) in animation["channels"].as_array().into_iter().flatten().enumerate() {
            let Some((node, property)) = moves(&channel["target"]) else {
                continue;
            };
            let components = match property {
                "rotation" => 4,
                "translation" | "scale" => 3,
                _ => continue,
            };
            if !roots.contains(&node) {
                continue;
            }
            let sampler = &animation["samplers"][channel["sampler"].as_u64().unwrap_or(u64::MAX) as usize];
            let output = sampler["output"].as_u64().map(|i| i as usize);
            let values = output.and_then(|i| super::gltf_ext::accessor_values(document, buffers, i, components));
            let Some(values) = values else {
                warnings.push(format!(
                    "{name}: its scale and up axis aren't in clip {a}, whose keys for node {node} can't be read"
                ));
                continue;
            };
            // Tangents too: what is done to the values is linear.
            let start = keys.len();
            for value in values.chunks_exact(components) {
                for v in placed(property, value, scale, turn) {
                    keys.extend(v.to_le_bytes());
                }
            }
            let mut sampler = sampler.clone();
            sampler["output"] = json!(first + accessors.len());
            accessors.push(json!({
                "bufferView": 0,
                "byteOffset": start,
                "componentType": 5126,
                "count": values.len() / components,
                "type": if components == 4 { "VEC4" } else { "VEC3" },
            }));
            moved.push((a, c, sampler));
        }
    }
    if accessors.is_empty() {
        return warnings;
    }
    let mut list = |key: &str, items: Vec<Value>| {
        let list = &mut document[key];
        if !list.is_array() {
            *list = json!([]);
        }
        let list = list.as_array_mut().expect("an array");
        let at = list.len();
        list.extend(items);
        at
    };
    let length = keys.len();
    list("buffers", vec![json!({ "byteLength": length })]);
    let view = list(
        "bufferViews",
        vec![json!({ "buffer": buffers.len(), "byteLength": length })],
    );
    for accessor in &mut accessors {
        accessor["bufferView"] = json!(view);
    }
    list("accessors", accessors);
    buffers.push(keys);
    for (a, c, sampler) in moved {
        let animation = &mut document["animations"][a];
        let samplers = animation["samplers"].as_array_mut().expect("it had one");
        samplers.push(sampler);
        let last = samplers.len() - 1;
        animation["channels"][c]["sampler"] = json!(last);
    }
    warnings
}

/// The node and the property a channel's target is.
fn moves(target: &Value) -> Option<(usize, &str)> {
    if let Some(node) = target["node"].as_u64() {
        return Some((node as usize, target["path"].as_str()?));
    }
    let pointer = target["extensions"]["KHR_animation_pointer"]["pointer"].as_str()?;
    let (node, property) = pointer.strip_prefix("/nodes/")?.split_once('/')?;
    Some((node.parse().ok()?, property))
}

/// Cuts and marks the clips of a file as `settings` says: `clips` with the
/// `materials` each animates, for `source`, the file's joints.
pub(super) fn cut_clips(
    name: &str,
    source: &Skeleton,
    clips: &mut Vec<AnimationClip>,
    materials: &mut Vec<ClipMaterials>,
    settings: &ModelSettings,
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    let whole = clips.clone();
    let whole_materials = materials.clone();
    let place = |clips: &[AnimationClip], name: &str| clips.iter().position(|c| c.name() == name);
    for (clip, said) in &settings.clips {
        let of = said.from.as_deref().unwrap_or(clip);
        let Some(i) = place(&whole, of) else {
            let names: Vec<&str> = whole.iter().map(AnimationClip::name).collect();
            warnings.push(format!(
                "{name}: {} says something of the clip \"{of}\", which isn't in the file any more (it has {})",
                crate::import::FILE,
                if names.is_empty() {
                    "none".into()
                } else {
                    names.join(", ")
                }
            ));
            continue;
        };
        let (made, animated) = match said.from {
            Some(_) => cut((&whole[i], &whole_materials[i]), clip, source, said)?,
            None => (whole[i].clone(), whole_materials[i].clone()),
        };
        let made = mark(made, said);
        match place(clips, clip) {
            Some(at) => {
                clips[at] = made;
                materials[at] = animated;
            }
            None => {
                clips.push(made);
                materials.push(animated);
            }
        }
    }
    Ok(())
}

fn cut(
    (clip, materials): (&AnimationClip, &ClipMaterials),
    name: &str,
    source: &Skeleton,
    said: &ModelClip,
) -> Result<(AnimationClip, ClipMaterials), String> {
    let last = materials.iter().filter_map(|(.., t)| t.times().last().copied());
    let length = last.fold(clip.duration(), f32::max);
    let start = said.start.unwrap_or(0.0).min(length);
    let end = said.end.unwrap_or(length).clamp(start, length);
    let part = |track: &AnimationTrack| track.part(start, end, false);
    let tracks = clip.tracks().iter().map(|t| JointAnimation {
        translation: t.translation.as_ref().map(part),
        rotation: t.rotation.as_ref().map(|t| t.part(start, end, true)),
        scale: t.scale.as_ref().map(part),
        ..t.clone()
    });
    let morphs = clip
        .morph_tracks()
        .iter()
        .map(|m| MorphAnimation::new(m.name.clone(), part(&m.track)));
    let properties = clip
        .property_tracks()
        .iter()
        .map(|p| PropertyAnimation::new(p.target, part(&p.track)));
    let made = AnimationClip::try_new(name, source, tracks.collect())?
        .try_with_morph_tracks(morphs.collect())?
        .try_with_property_tracks(properties.collect())?;
    let materials = materials
        .iter()
        .map(|(m, property, track)| (*m, *property, part(track)));
    Ok((made, materials.collect()))
}

/// Gives `clip` whether it starts over, and its events.
fn mark(clip: AnimationClip, said: &ModelClip) -> AnimationClip {
    let length = clip.duration();
    let events = said.events.iter().filter_map(|(at, event)| {
        // Checked when they were read.
        let at: f32 = at.parse().ok()?;
        let share = if length > 0.0 { at / length } else { 0.0 };
        // The end of a clip is just before it.
        Some(AnimationEvent::new(share.clamp(0.0, 1.0 - 1e-4), event.as_str()))
    });
    let mut events: Vec<_> = events.collect();
    events.sort_by(|a, b| a.time.total_cmp(&b.time));
    clip.with_looping(!said.once).with_events(events)
}

impl AnimationTrack {
    /// What it does from `start` to `end`, from 0 on. `turns`: it is a
    /// rotation.
    fn part(&self, start: f32, end: f32, turns: bool) -> Self {
        let cubic = self.interpolation() == Interpolation::CubicSpline;
        let mut times = vec![0.0];
        let mut values = Vec::new();
        let key = |values: &mut Vec<Vec4>, [before, value, after]: [Vec4; 3]| {
            if cubic {
                values.extend([before, value, after]);
            } else {
                values.push(value);
            }
        };
        key(&mut values, self.key_at(start, turns));
        for (i, &time) in self.times().iter().enumerate() {
            if time > start && time < end {
                times.push(time - start);
                let of = |k: usize| self.values()[k];
                key(
                    &mut values,
                    if cubic {
                        [of(i * 3), of(i * 3 + 1), of(i * 3 + 2)]
                    } else {
                        [of(i); 3]
                    },
                );
            }
        }
        if end > start && end - start > *times.last().expect("the first") {
            times.push(end - start);
            key(&mut values, self.key_at(end, turns));
        }
        Self::try_new(times, values, self.interpolation()).unwrap_or_else(|_| self.clone())
    }

    /// The key that is at `time` without changing what the track does: the
    /// value, with the slopes to and from it.
    fn key_at(&self, time: f32, turns: bool) -> [Vec4; 3] {
        if self.interpolation() != Interpolation::CubicSpline {
            return [self.sample(time, turns); 3];
        }
        let next = self.times().partition_point(|t| *t <= time);
        let of = |i: usize| self.values()[i * 3 + 1];
        if next == 0 || next == self.times().len() {
            return [Vec4::ZERO, of(next.saturating_sub(1)), Vec4::ZERO];
        }
        let i = next - 1;
        let dt = self.times()[next] - self.times()[i];
        let t = (time - self.times()[i]) / dt;
        let (a, b) = (of(i), of(next));
        let (out, into) = (self.values()[i * 3 + 2] * dt, self.values()[next * 3] * dt);
        let (t2, t3) = (t * t, t * t * t);
        let value =
            a * (2.0 * t3 - 3.0 * t2 + 1.0) + out * (t3 - 2.0 * t2 + t) + b * (3.0 * t2 - 2.0 * t3) + into * (t3 - t2);
        let slope = (a * (6.0 * t2 - 6.0 * t)
            + out * (3.0 * t2 - 4.0 * t + 1.0)
            + b * (6.0 * t - 6.0 * t2)
            + into * (3.0 * t2 - 2.0 * t))
            / dt;
        [slope, value, slope]
    }
}
