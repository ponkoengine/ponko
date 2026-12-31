//! The values that a timeline changes, in the level and in its prefabs' parts:
//! what they are now, and what they look like at a moment.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glam::{Quat, Vec2, Vec3};
use ponko::timeline::{KeyValue, Property, Timeline, TrackKind};
use ponko::{d2, d3};
use serde_json::{Value, json};

use super::parts::{self, Who};
use crate::components;
use crate::document::{Document, Id, Tx};
use crate::posed::Catches;
use crate::schema::Catalog;
use crate::transform;

/// Components with a colour of their own, in the order the engine looks.
const COLORED: [&str; 11] = [
    "Model",
    "PointLight3D",
    "SpotLight3D",
    "Decal3D",
    "Sprite",
    "PointLight2D",
    "SpotLight2D",
    "DirectionalLight2D",
    "Skeleton2D",
    "Text2D",
    "Text3D",
];

/// How far timelines that play timelines are followed.
const DEEPEST: usize = 8;

/// Where something stands.
#[derive(Debug, Clone, Copy)]
pub enum Stand {
    Flat(d2::Transform),
    Solid(d3::Transform),
}

fn floats<const N: usize>(value: &KeyValue) -> [f32; N] {
    let KeyValue::Numbers(numbers) = value else {
        return [0.0; N];
    };
    let numbers = numbers.numbers();
    std::array::from_fn(|i| {
        if numbers.len() == 1 {
            numbers[0]
        } else {
            numbers.get(i).copied().unwrap_or(0.0)
        }
    })
}

/// A rotation in 3D, however it is written.
fn quat(value: &KeyValue) -> Quat {
    let KeyValue::Numbers(numbers) = value else {
        return Quat::IDENTITY;
    };
    match *numbers.numbers() {
        [x, y, z, w] if x * x + y * y + z * z + w * w > 1e-12 => Quat::from_xyzw(x, y, z, w).normalize(),
        [x, y, z] => Quat::from_scaled_axis(Vec3::new(x, y, z)),
        [up] => Quat::from_rotation_y(up),
        _ => Quat::IDENTITY,
    }
}

fn list(numbers: &[f32]) -> KeyValue {
    crate::json::nums(numbers).into()
}

fn over(a: f32, b: f32) -> f32 {
    if b == 0.0 { a } else { a / b }
}

impl Stand {
    pub fn of(doc: &Document, who: &Who) -> Option<Self> {
        match who {
            Who::Own(id) => {
                if parts::component(doc, who, "Transform3D").is_some() {
                    let own = || transform::whole(doc, *id, "Transform3D").map(|own| transform::read_3d(&own));
                    return transform::local_3d(doc, *id).or_else(own).map(Self::Solid);
                }
                let own = || transform::whole(doc, *id, "Transform2D").map(|own| transform::read_2d(&own));
                transform::local_2d(doc, *id).or_else(own).map(Self::Flat)
            }
            Who::Part(..) => {
                if let Some(own) = parts::component(doc, who, "Transform3D") {
                    let link = parts::component(doc, who, "Attached3D");
                    let place = link.map_or(own, |link| link["offset"].clone());
                    return Some(Self::Solid(transform::read_3d(&place)));
                }
                let mut at = transform::read_2d(&parts::component(doc, who, "Transform2D")?);
                if let Some(link) = parts::component(doc, who, "Attached") {
                    at.position = Vec2::from_array(floats(&link["offset"].clone().into()));
                    at.rotation = link["rotation"].as_f64().unwrap_or(0.0) as f32;
                }
                Some(Self::Flat(at))
            }
        }
    }

    fn get(&self, value: &Property) -> KeyValue {
        match (self, value) {
            (Self::Flat(at), Property::Position) => list(&at.position.to_array()),
            (Self::Flat(at), Property::Rotation) => at.rotation.into(),
            (Self::Flat(at), _) => list(&at.scale.to_array()),
            (Self::Solid(at), Property::Position) => list(&at.position.to_array()),
            (Self::Solid(at), Property::Rotation) => list(&at.rotation.to_array()),
            (Self::Solid(at), _) => list(&at.scale.to_array()),
        }
    }

    fn put(&mut self, value: &Property, now: &KeyValue) {
        match (self, value) {
            (Self::Flat(at), Property::Position) => at.position = floats(now).into(),
            (Self::Flat(at), Property::Rotation) => at.rotation = floats::<1>(now)[0],
            (Self::Flat(at), _) => at.scale = floats(now).into(),
            (Self::Solid(at), Property::Position) => at.position = Vec3::from_array(floats(now)),
            (Self::Solid(at), Property::Rotation) => at.rotation = quat(now),
            (Self::Solid(at), _) => at.scale = Vec3::from_array(floats(now)),
        }
    }

    /// `now` of `value`, as something that hangs off this would stand. So
    /// the engine moves the entity that a timeline plays on.
    fn seen_from(&self, value: &Property, now: &KeyValue) -> KeyValue {
        match (self, value) {
            (Self::Flat(home), Property::Position) => {
                let to = home.scale * Vec2::from_array(floats(now));
                list(&(home.position + Vec2::from_angle(home.rotation).rotate(to)).to_array())
            }
            (Self::Flat(home), Property::Rotation) => (home.rotation + floats::<1>(now)[0]).into(),
            (Self::Flat(home), _) => list(&(home.scale * Vec2::from_array(floats(now))).to_array()),
            (Self::Solid(home), Property::Position) => {
                let to = home.scale * Vec3::from_array(floats(now));
                list(&(home.position + home.rotation * to).to_array())
            }
            (Self::Solid(home), Property::Rotation) => list(&(home.rotation * quat(now)).normalize().to_array()),
            (Self::Solid(home), _) => list(&(home.scale * Vec3::from_array(floats(now))).to_array()),
        }
    }

    /// The other way: what a key says for `now`.
    #[allow(clippy::wrong_self_convention)]
    pub fn from_here(&self, value: &Property, now: &KeyValue) -> KeyValue {
        match (self, value) {
            (Self::Flat(home), Property::Position) => {
                let way = Vec2::from_array(floats(now)) - home.position;
                let way = Vec2::from_angle(-home.rotation).rotate(way);
                list(&[over(way.x, home.scale.x), over(way.y, home.scale.y)])
            }
            (Self::Flat(home), Property::Rotation) => (floats::<1>(now)[0] - home.rotation).into(),
            (Self::Flat(home), _) => {
                let [x, y] = floats(now);
                list(&[over(x, home.scale.x), over(y, home.scale.y)])
            }
            (Self::Solid(home), Property::Position) => {
                let way = home.rotation.inverse() * (Vec3::from_array(floats(now)) - home.position);
                list(&[
                    over(way.x, home.scale.x),
                    over(way.y, home.scale.y),
                    over(way.z, home.scale.z),
                ])
            }
            (Self::Solid(home), Property::Rotation) => {
                list(&(home.rotation.inverse() * quat(now)).normalize().to_array())
            }
            (Self::Solid(home), _) => {
                let [x, y, z] = floats(now);
                list(&[over(x, home.scale.x), over(y, home.scale.y), over(z, home.scale.z)])
            }
        }
    }
}

pub fn places(value: &Property) -> bool {
    matches!(value, Property::Position | Property::Rotation | Property::Scale)
}

/// The component of `who` that has `value`, and where in it.
fn spot(doc: &Document, who: &Who, value: &Property) -> Option<(String, String)> {
    match value {
        Property::Color | Property::Alpha => {
            let has = |name: &&str| parts::component(doc, who, name).is_some();
            Some((COLORED.iter().copied().find(has)?.to_string(), "/color".into()))
        }
        Property::Field(path) => {
            let (component, field) = path.split_once('.')?;
            Some((
                parts::full_name(doc, who, component)?,
                format!("/{}", field.replace('.', "/")),
            ))
        }
        _ => None,
    }
}

/// Component `name` of `who` with every field.
fn filled(catalog: &Catalog, doc: &Document, who: &Who, name: &str) -> Option<Value> {
    Some(catalog.filled(name, &parts::component(doc, who, name)?))
}

/// The component and the pointer of `value`, and what is there as its file
/// has it.
pub fn spot_of(catalog: &Catalog, doc: &Document, who: &Who, value: &Property) -> Option<(String, String, Value)> {
    let (name, at) = spot(doc, who, value)?;
    let there = filled(catalog, doc, who, &name)?.pointer(&at)?.clone();
    Some((name, at, there))
}

/// What `value` of `who` is as it is shown now. `None` if it has no such
/// value.
pub fn read(catalog: &Catalog, doc: &Document, who: &Who, value: &Property) -> Option<KeyValue> {
    let off = |name: &str| parts::component(doc, who, name).is_some_and(|off| off["itself"] == true);
    match value {
        Property::Shown => return Some(Value::Bool(!off("Hidden")).into()),
        Property::On => return Some(Value::Bool(!off("Disabled")).into()),
        Property::Material(_) => return None,
        value if places(value) => return Some(Stand::of(doc, who)?.get(value)),
        _ => {}
    }
    let (name, at) = spot(doc, who, value)?;
    let whole = filled(catalog, doc, who, &name)?;
    let there = whole.pointer(&at)?.clone();
    if *value != Property::Alpha {
        return Some(there.into());
    }
    let KeyValue::Numbers(color) = KeyValue::from(there) else {
        return None;
    };
    Some(color.numbers().get(3).copied().unwrap_or(1.0).into())
}

/// Component `name` of a part of an instance, as this one has it.
fn put_part(tx: &mut Tx, link: Id, part: &str, name: &str, to: Option<Value>) {
    let given = tx
        .doc()
        .given_parts(link)
        .and_then(|parts| parts.get(part)?.get(name))
        .is_some();
    tx.update(link, |entity| {
        let parts = entity.extra.entry("parts").or_insert_with(|| json!({}));
        let Some(parts) = parts.as_object_mut() else { return };
        let Some(own) = parts.entry(part).or_insert_with(|| json!({})).as_object_mut() else {
            return;
        };
        let gone = to.is_none();
        let components = own.entry("components").or_insert_with(|| json!({}));
        if let Some(components) = components.as_object_mut() {
            match to {
                Some(to) => drop(components.insert(name.into(), to)),
                None => drop(components.remove(name)),
            }
        }
        if let (true, Some(list)) = (
            gone && given,
            own.entry("remove").or_insert_with(|| json!([])).as_array_mut(),
        ) && !list.iter().any(|gone| gone == name)
        {
            list.push(name.into());
        }
    });
}

fn switch(tx: &mut Tx, who: &Who, name: &str, off: bool) {
    let to = off.then(|| json!({ "itself": true }));
    match (who, to) {
        (Who::Own(id), Some(to)) => tx.set(*id, name, to),
        (Who::Own(id), None) => {
            if tx.doc().component(*id, name).is_some() {
                tx.remove(*id, name);
            }
        }
        (Who::Part(link, part), to) => put_part(tx, *link, part, name, to),
    }
}

fn stand(tx: &mut Tx, who: &Who, to: &Stand) {
    let value = match to {
        Stand::Flat(at) => transform::write_2d(at),
        Stand::Solid(at) => transform::write_3d(at),
    };
    let solid = matches!(to, Stand::Solid(_));
    let (name, link) = if solid {
        ("Transform3D", "Attached3D")
    } else {
        ("Transform2D", "Attached")
    };
    let (id, part) = match who {
        Who::Own(id) => return components::write(tx, *id, name, value, false),
        Who::Part(id, part) => (*id, part),
    };
    match parts::component(tx.doc(), who, link) {
        None => put_part(tx, id, part, name, Some(value)),
        Some(mut hangs) if solid => {
            hangs["offset"] = value;
            put_part(tx, id, part, link, Some(hangs));
        }
        Some(mut hangs) => {
            hangs["offset"] = value["position"].clone();
            hangs["rotation"] = value["rotation"].clone();
            put_part(tx, id, part, link, Some(hangs));
            put_part(tx, id, part, name, Some(json!({ "scale": value["scale"] })));
        }
    }
}

/// Has `value` of `who` be `now`.
///
/// # Errors
/// Says why it can't.
pub fn write(tx: &mut Tx, catalog: &Catalog, who: &Who, value: &Property, now: &KeyValue) -> Result<(), String> {
    let yes = |now: &KeyValue| match now {
        KeyValue::Other(Value::Bool(yes)) => Ok(*yes),
        _ => Err("It needs yes or no".to_string()),
    };
    match value {
        Property::Shown => switch(tx, who, "Hidden", !yes(now)?),
        Property::On => switch(tx, who, "Disabled", !yes(now)?),
        Property::Material(_) => return Err("Only the game shows this one".into()),
        value if places(value) => {
            let KeyValue::Numbers(_) = now else {
                return Err("It needs numbers".into());
            };
            let mut at = Stand::of(tx.doc(), who).ok_or("It has no place")?;
            at.put(value, now);
            stand(tx, who, &at);
        }
        _ => {
            let (name, at) = spot(tx.doc(), who, value).ok_or_else(|| match value {
                Property::Field(path) => format!(
                    "It has no {}",
                    crate::about::title(path.split('.').next().unwrap_or(path))
                ),
                _ => "Nothing of it has a color".to_string(),
            })?;
            let mut whole = filled(catalog, tx.doc(), who, &name).ok_or("It isn't there")?;
            let there = whole.pointer_mut(&at).ok_or("There is no such field")?;
            match (value, now, KeyValue::from(there.clone())) {
                (Property::Alpha, KeyValue::Numbers(_), KeyValue::Numbers(color)) => {
                    let mut color = color.numbers().to_vec();
                    color.resize(4, 1.0);
                    color[3] = floats::<1>(now)[0];
                    list(&color).put_in(there);
                }
                (Property::Color, KeyValue::Numbers(_), KeyValue::Numbers(color)) => {
                    let KeyValue::Numbers(new) = now else { unreachable!() };
                    let mut color = color.numbers().to_vec();
                    color.iter_mut().zip(new.numbers()).for_each(|(old, new)| *old = *new);
                    list(&color).put_in(there);
                }
                _ => now.put_in(there),
            }
            match who {
                Who::Own(id) => components::put(tx, catalog, *id, &name, whole),
                Who::Part(link, part) => {
                    let field = at[1..].split('/').next().unwrap_or("");
                    let mut own = parts::change_of(tx.doc(), *link, part)
                        .and_then(|change| change.get("components")?.get(&name))
                        .cloned()
                        .unwrap_or_else(|| json!({}));
                    own[field] = whole[field].clone();
                    put_part(tx, *link, part, &name, Some(own));
                }
            }
        }
    }
    Ok(())
}

/// What [`Catches`] calls `value` of `who`.
pub fn word(doc: &Document, who: &Who, value: &Property) -> Option<String> {
    match value {
        Property::Color | Property::Alpha | Property::Field(_) => {
            let (name, at) = spot(doc, who, value)?;
            Some(format!("{name}.{}", at[1..].split('/').next().unwrap_or("")))
        }
        Property::Material(_) => None,
        word => Some(word.to_string()),
    }
}

/// Where in a timeline `time` seconds after its start are.
pub fn place(timeline: &Timeline, time: f32) -> f32 {
    if timeline.looping && timeline.seconds > 0.0 {
        time.rem_euclid(timeline.seconds)
    } else {
        time.clamp(0.0, timeline.seconds)
    }
}

/// Who the tracks are about, found once and kept while the level's names
/// stay as they are.
#[derive(Debug, Default)]
pub struct Found {
    names: BTreeMap<(Who, String), Option<Who>>,
    outline: u64,
}

impl Found {
    pub fn part(&mut self, doc: &Document, root: &Who, part: &str) -> Option<Who> {
        if self.outline != doc.outline() {
            self.names.clear();
            self.outline = doc.outline();
        }
        let key = (root.clone(), part.to_string());
        self.names
            .entry(key)
            .or_insert_with(|| parts::find(doc, root, part))
            .clone()
    }
}

/// Lays a moment of a timeline over the level.
pub struct Laying<'l> {
    pub catalog: &'l Catalog,
    /// Reads a timeline.
    pub file: &'l mut dyn FnMut(&str) -> Option<Arc<Timeline>>,
    pub found: &'l mut Found,
    /// Values that stay as somebody just set them.
    pub loose: &'l BTreeSet<(Id, String)>,
    /// What is laid: these values are the timeline's.
    pub catches: Catches,
    /// Where those stood on which timelines play.
    homes: Vec<(Who, Stand)>,
}

impl<'l> Laying<'l> {
    pub fn new(
        catalog: &'l Catalog,
        file: &'l mut dyn FnMut(&str) -> Option<Arc<Timeline>>,
        found: &'l mut Found,
        loose: &'l BTreeSet<(Id, String)>,
    ) -> Self {
        Self {
            catalog,
            file,
            found,
            loose,
            catches: Catches::default(),
            homes: Vec::new(),
        }
    }

    /// Has everything that `timeline` changes be as it is `time` seconds
    /// after it began to play on `root`.
    pub fn lay(&mut self, tx: &mut Tx, root: &Who, timeline: &Timeline, time: f32) {
        self.lay_at(tx, root, timeline, time, 0);
    }

    fn lay_at(&mut self, tx: &mut Tx, root: &Who, timeline: &Timeline, time: f32, depth: usize) {
        let time = place(timeline, time);
        let mut inner: Vec<(Who, String, f32)> = Vec::new();
        for track in timeline.tracks.iter().filter(|track| !track.muted) {
            let Some(who) = self.found.part(tx.doc(), root, &track.part) else {
                continue;
            };
            match &track.kind {
                TrackKind::Value { value, .. } => {
                    if let Some(now) = track.value_at(time) {
                        self.set(tx, root, &who, value, &now);
                    }
                }
                TrackKind::Clips(cues) => {
                    if let Some(cue) = cues.iter().rev().find(|cue| cue.at <= time) {
                        clip(tx, &who, &cue.clip, cue.once, time - cue.at);
                    }
                }
                TrackKind::Timelines(cues) if depth < DEEPEST => {
                    let mut seen = BTreeSet::new();
                    for cue in cues.iter().rev().filter(|cue| cue.at <= time) {
                        if seen.insert(&cue.play) {
                            inner.push((who.clone(), cue.play.clone(), time - cue.at));
                        }
                    }
                }
                _ => {}
            }
        }
        for (who, play, time) in inner {
            let file = file_of(tx.doc(), &who, &play);
            if let Some(timeline) = file.and_then(|file| (self.file)(&file)) {
                self.lay_at(tx, &who, &timeline, time, depth + 1);
            }
        }
    }

    fn set(&mut self, tx: &mut Tx, root: &Who, who: &Who, value: &Property, now: &KeyValue) {
        let own = match (who, word(tx.doc(), who, value)) {
            (Who::Own(id), Some(word)) => Some((*id, word)),
            _ => None,
        };
        if let Some((id, word)) = &own
            && self.loose.contains(&(*id, word.clone()))
        {
            // It stays so when it is changed once more.
            self.catches.values.entry(*id).or_default().insert(word.clone());
            return;
        }
        let from_home = (who == root && places(value))
            .then(|| self.home(tx.doc(), who))
            .flatten();
        let now = from_home.map_or_else(|| now.clone(), |home| home.seen_from(value, now));
        if write(tx, self.catalog, who, value, &now).is_ok()
            && let Some((id, word)) = own
        {
            self.catches.values.entry(id).or_default().insert(word);
        }
    }

    /// Where `who` stood before a timeline moved it.
    fn home(&mut self, doc: &Document, who: &Who) -> Option<Stand> {
        if let Some((_, home)) = self.homes.iter().find(|(of, _)| of == who) {
            return Some(*home);
        }
        let home = Stand::of(doc, who)?;
        self.homes.push((who.clone(), home));
        Some(home)
    }
}

/// The file that `who` has as its timeline `name`; or `name` is one.
pub fn file_of(doc: &Document, who: &Who, name: &str) -> Option<String> {
    let all = parts::component(doc, who, "Timelines");
    let one = all
        .as_ref()
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|one| one["name"] == name);
    match one {
        Some(one) => one["file"].as_str().filter(|file| !file.is_empty()).map(str::to_string),
        None => name.contains('.').then(|| name.to_string()),
    }
}

/// Has `who` play `clip` since `seconds`.
fn clip(tx: &mut Tx, who: &Who, clip: &str, once: bool, seconds: f32) {
    let time = crate::json::num(seconds);
    let changes = [
        (
            "CharacterAnimator",
            vec![("play", json!(clip)), ("time", time.clone()), ("fade", json!(0.0))],
            "graph",
        ),
        (
            "Skeleton2D",
            vec![("clip", json!(clip)), ("time", time), ("looping", json!(!once))],
            "state",
        ),
        (
            "SpriteAnimator",
            vec![
                ("clip", json!(clip)),
                (
                    "at",
                    json!({ "step": 0, "time": f64::from(seconds) * 1000.0, "finished": false }),
                ),
            ],
            "next",
        ),
    ];
    for (name, fields, without) in changes {
        let Some(mut whole) = parts::component(tx.doc(), who, name) else {
            continue;
        };
        let Some(map) = whole.as_object_mut() else { continue };
        map.remove(without);
        map.extend(fields.into_iter().map(|(field, to)| (field.to_string(), to)));
        match who {
            Who::Own(id) => tx.set(*id, name, whole),
            Who::Part(link, part) => put_part(tx, *link, part, name, Some(whole)),
        }
        return;
    }
}

/// Which fields of `now` are other than in `before`, as deep as a track can
/// have them: `color`, `shape.radius`.
pub fn leaves(before: &Value, now: &Value, at: &str) -> Vec<String> {
    let deeper = |key: &str| {
        if at.is_empty() {
            key.to_string()
        } else {
            format!("{at}.{key}")
        }
    };
    match (before, now, KeyValue::from(now.clone())) {
        _ if before == now => Vec::new(),
        (Value::Object(a), Value::Object(b), KeyValue::Other(_)) if a.keys().eq(b.keys()) => {
            let keys = b.iter().flat_map(|(key, now)| leaves(&a[key], now, &deeper(key)));
            keys.collect()
        }
        (Value::Array(a), Value::Array(b), KeyValue::Other(_)) if a.len() == b.len() => {
            let rows = a.iter().zip(b).enumerate();
            rows.flat_map(|(i, (a, b))| leaves(a, b, &deeper(&i.to_string())))
                .collect()
        }
        _ if at.is_empty() => Vec::new(),
        _ => vec![at.to_string()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Entity, Given};

    fn door() -> (Document, Id, Id) {
        let mut doc = Document::new();
        let ids = doc.edit("Add", |tx| {
            let door = tx.spawn(Entity::new(json!({
                "EntityName": "Door", "Transform2D": { "position": [10, 0], "rotation": 0.5 }
            })));
            let lamp = tx.spawn(Entity::new(json!({
                "EntityName": "Lamp", "Transform2D": {}, "Attached": { "to": door, "offset": [3, 0] },
                "PointLight2D": { "intensity": 1.0, "color": [1.0, 0.5, 0.0, 1.0] }
            })));
            (door, lamp)
        });
        doc.mark_saved();
        (doc, ids.0, ids.1)
    }

    fn shows(doc: &mut Document, root: &Who, text: &str, time: f32) -> Catches {
        shows_but(doc, root, text, time, &BTreeSet::new())
    }

    fn shows_but(doc: &mut Document, root: &Who, text: &str, time: f32, loose: &BTreeSet<(Id, String)>) -> Catches {
        let timeline = Timeline::from_json(text).unwrap();
        let (catalog, mut found) = (Catalog::default(), Found::default());
        let mut file = |_: &str| None;
        let mut laying = Laying::new(&catalog, &mut file, &mut found, loose);
        let mut catches = Catches::default();
        doc.pose(|tx| {
            laying.lay(tx, root, &timeline, time);
            catches = laying.catches.clone();
            Catches::default()
        });
        catches
    }

    const OPEN: &str = r#"{ "format": "ponko-timeline", "seconds": 2, "tracks": [
        { "value": "position", "keys": [{ "at": 0, "is": [0, 0], "curve": "linear" }, { "at": 2, "is": [4, 0] }] },
        { "part": "Lamp", "value": "position", "keys": [{ "at": 0, "is": [7, 1] }] },
        { "part": "Lamp", "value": "PointLight.intensity", "keys": [{ "at": 0, "is": 0, "curve": "linear" }, { "at": 2, "is": 8 }] },
        { "part": "Lamp", "value": "alpha", "keys": [{ "at": 0, "is": 0.25 }] },
        { "part": "Lamp", "value": "shown", "keys": [{ "at": 0, "is": true }, { "at": 1, "is": false }] }
    ] }"#;

    #[test]
    fn a_moment_of_a_timeline_is_laid_over_the_level() {
        let (mut doc, door, lamp) = door();
        let (text, steps) = (doc.text(), doc.steps());
        let catches = shows(&mut doc, &Who::Own(door), OPEN, 1.0);
        let (of_door, of_lamp) = (Who::Own(door), Who::Own(lamp));
        let catalog = Catalog::default();
        let at = |who: &Who, value: &str| read(&catalog, &doc, who, &value.parse().unwrap()).unwrap();
        // The door goes two ahead from where it stands, as it is turned.
        let [x, y] = floats(&at(&of_door, "position"));
        assert!((x - (10.0 + 2.0 * 0.5_f32.cos())).abs() < 1e-4 && (y - 2.0 * 0.5_f32.sin()).abs() < 1e-4);
        assert_eq!(at(&of_lamp, "position"), json!([7.0, 1.0]).into());
        assert_eq!(at(&of_lamp, "PointLight2D.intensity"), KeyValue::from(4.0));
        assert_eq!(at(&of_lamp, "color"), json!([1.0, 0.5, 0.0, 0.25]).into());
        assert_eq!(at(&of_lamp, "shown"), json!(false).into());
        assert!(catches.values[&lamp].contains("PointLight2D.color") && catches.values[&lamp].contains("shown"));
        assert_eq!((doc.text(), doc.steps()), (text, steps));
        doc.unpose();
        assert!(!doc.entity(lamp).unwrap().has("Hidden"));
    }

    #[test]
    fn a_value_that_was_set_by_hand_stays_and_is_still_kept_out_of_the_level() {
        let (mut doc, door, lamp) = door();
        let loose = [(lamp, "PointLight2D.intensity".to_string())].into();
        let catches = shows_but(&mut doc, &Who::Own(door), OPEN, 1.0, &loose);
        assert_eq!(doc.component(lamp, "PointLight2D").unwrap()["intensity"], 1.0);
        assert!(catches.values[&lamp].contains("PointLight2D.intensity"));
    }

    #[test]
    fn the_parts_of_an_instance_are_moved_too() {
        let mut doc = Document::new();
        let link = doc.edit("Add", |tx| tx.spawn(crate::prefabs::link_to("door.json")));
        let part = json!({ "EntityName": "Lamp", "Transform2D": {}, "Attached": { "offset": [3, 0] },
            "PointLight2D": { "intensity": 1.0, "color": [1.0, 0.5, 0.0, 1.0] } });
        let given = Given {
            root: json!({ "EntityName": "Door", "Transform2D": {} })
                .as_object()
                .unwrap()
                .clone(),
            parts: [("2".to_string(), part.as_object().unwrap().clone())].into(),
            on: [("2".to_string(), String::new())].into(),
        };
        doc.give("door.json", Some(given));
        let text = doc.text();
        shows(&mut doc, &Who::Own(link), OPEN, 1.0);
        let lamp = Who::Part(link, "2".into());
        let at = |value: &str| read(&Catalog::default(), &doc, &lamp, &value.parse().unwrap()).unwrap();
        assert_eq!(at("position"), json!([7.0, 1.0]).into());
        assert_eq!(at("PointLight2D.intensity"), KeyValue::from(4.0));
        assert_eq!(at("shown"), json!(false).into());
        assert_eq!(doc.text(), text);
    }

    #[test]
    fn a_key_of_the_entity_itself_says_how_far_it_went() {
        let flat = Stand::Flat(d2::Transform {
            position: Vec2::new(5.0, 1.0),
            rotation: 1.0,
            scale: Vec2::new(2.0, 3.0),
        });
        let solid = Stand::Solid(d3::Transform {
            position: Vec3::new(5.0, 1.0, 2.0),
            rotation: Quat::from_rotation_y(1.0),
            scale: Vec3::splat(2.0),
        });
        for (home, value, now) in [
            (flat, Property::Position, list(&[1.0, 2.0])),
            (flat, Property::Rotation, 0.5.into()),
            (flat, Property::Scale, list(&[1.0, 2.0])),
            (solid, Property::Position, list(&[1.0, 2.0, 3.0])),
            (solid, Property::Rotation, list(&Quat::from_rotation_x(0.5).to_array())),
            (solid, Property::Scale, list(&[1.0, 2.0, 3.0])),
        ] {
            let back = home.from_here(&value, &home.seen_from(&value, &now));
            let (back, now) = (floats::<4>(&back), floats::<4>(&now));
            assert!(
                back.iter().zip(now).all(|(a, b)| (a - b).abs() < 1e-5),
                "{value}: {back:?} {now:?}"
            );
        }
    }

    #[test]
    fn clips_are_shown_where_they_are_by_then() {
        let (mut doc, _, lamp) = door();
        doc.edit("Add", |tx| {
            tx.set(lamp, "SpriteAnimator", json!({ "file": "crab.json", "clip": "idle" }))
        });
        let text = r#"{ "format": "ponko-timeline", "seconds": 2, "tracks": [
            { "clips": [{ "at": 0.5, "clip": "walk" }] }] }"#;
        shows(&mut doc, &Who::Own(lamp), text, 0.25);
        assert_eq!(doc.component(lamp, "SpriteAnimator").unwrap()["clip"], "idle");
        shows(&mut doc, &Who::Own(lamp), text, 1.0);
        let now = doc.component(lamp, "SpriteAnimator").unwrap();
        assert_eq!((&now["clip"], &now["at"]["time"]), (&json!("walk"), &json!(500.0)));
    }

    #[test]
    fn the_smallest_changed_fields_are_named() {
        let before = json!({ "color": { "r": 1, "g": 1, "b": 1, "a": 1 }, "shape": { "radius": 1, "half": [1, 2] }, "on": true });
        let mut now = before.clone();
        now["color"]["g"] = json!(0.5);
        now["shape"]["radius"] = json!(2);
        assert_eq!(leaves(&before, &now, ""), ["color", "shape.radius"]);
        assert_eq!(leaves(&before["on"], &json!(false), "on"), ["on"]);
    }
}
