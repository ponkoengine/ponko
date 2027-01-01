//! What a level shows that isn't in it: a moment of a timeline. The posed
//! entities stand in the place of the level's own while they are looked at,
//! so that the view, the inspector and the tools need to know nothing of
//! it. The file, the unsaved mark and undo only ever see the level's own.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde_json::{Map, Value};

use crate::document::{Entity, Id};
use crate::ids::{ById, Ids};

/// Components that say where an entity is, with the place of each word in
/// them.
const PLACES: [(&str, &[(&str, &str)]); 4] = [
    ("Transform2D", &IN_TRANSFORM),
    ("Transform3D", &IN_TRANSFORM),
    ("Attached", &[("/offset", "position"), ("/rotation", "rotation")]),
    (
        "Attached3D",
        &[
            ("/offset/position", "position"),
            ("/offset/rotation", "rotation"),
            ("/offset/scale", "scale"),
        ],
    ),
];
const IN_TRANSFORM: [(&str, &str); 3] = [
    ("/position", "position"),
    ("/rotation", "rotation"),
    ("/scale", "scale"),
];

/// Changes of these are never a value that a timeline has.
const NEVER: [&str; 4] = ["EntityName", "Timelines", "PlayingTimelines", "HeldItem"];

/// Which changes are about what is shown, not about the level.
#[derive(Debug, Clone, Default)]
pub struct Catches {
    /// Every change of a value: it is being recorded.
    pub all: bool,
    /// The values that are posed: `position` and the like, or
    /// `PointLight3D.color`, the first field alone.
    pub values: ById<BTreeSet<String>>,
}

impl Catches {
    fn has(&self, id: Id, word: &str) -> bool {
        self.all || self.values.get(&id).is_some_and(|values| values.contains(word))
    }
}

/// What a [`Document`](crate::document::Document) shows in place of its own.
#[derive(Debug, Default)]
pub struct Posed {
    /// What the level has of those that are shown otherwise.
    real: ById<Arc<Entity>>,
    catches: Option<Catches>,
    /// The values that somebody changed while they were shown.
    caught: BTreeSet<(Id, String)>,
    /// The change that was going on was taken back.
    pub cancelled: bool,
}

impl Posed {
    pub fn is_empty(&self) -> bool {
        self.real.is_empty() && self.catches.is_none()
    }

    /// What the level has of `id`, if something else is shown.
    pub fn real(&self, id: Id) -> Option<&Arc<Entity>> {
        self.real.get(&id)
    }

    pub fn forget(&mut self, id: Id) {
        self.real.remove(&id);
    }

    pub fn real_mut(&mut self, id: Id) -> Option<&mut Arc<Entity>> {
        self.real.get_mut(&id)
    }

    pub fn take(&mut self) -> ById<Arc<Entity>> {
        self.catches = None;
        std::mem::take(&mut self.real)
    }

    pub fn put(&mut self, real: ById<Arc<Entity>>, catches: Catches) {
        self.real = real;
        self.catches = Some(catches);
    }

    /// What somebody changed since the last call, by the words of
    /// [`Catches::values`].
    pub fn take_caught(&mut self) -> BTreeSet<(Id, String)> {
        std::mem::take(&mut self.caught)
    }

    /// `id` was changed from `before` to `after` as shown: what the level
    /// had of it, and what it has now.
    pub fn changed(
        &mut self,
        id: Id,
        before: Option<Arc<Entity>>,
        after: Option<Arc<Entity>>,
    ) -> [Option<Arc<Entity>>; 2] {
        let was = self.real.get(&id).cloned();
        let (Some(shown), Some(now), Some(catches)) = (&before, &after, &self.catches) else {
            self.real.remove(&id);
            return [was.or(before), after];
        };
        let real = was.unwrap_or_else(|| shown.clone());
        let mut words = BTreeSet::new();
        let becomes = kept(&real, shown, now, |word| {
            let caught = catches.has(id, word);
            if caught {
                words.insert(word.to_string());
            }
            caught
        });
        self.caught.extend(words.into_iter().map(|word| (id, word)));
        let becomes = if becomes == **now {
            now.clone()
        } else {
            Arc::new(becomes)
        };
        if Arc::ptr_eq(&becomes, now) {
            self.real.remove(&id);
        } else {
            self.real.insert(id, becomes.clone());
        }
        [Some(real), Some(becomes)]
    }
}

/// What `real` becomes when what is shown of it went from `before` to
/// `after`, without the values that are `caught`.
fn kept(real: &Entity, before: &Entity, after: &Entity, mut caught: impl FnMut(&str) -> bool) -> Entity {
    let mut out = real.clone();
    let names: BTreeSet<&String> = before.components.keys().chain(after.components.keys()).collect();
    for name in names {
        let (was, now) = (before.get(name), after.get(name));
        if was == now {
            continue;
        }
        let switch = match name.as_str() {
            "Hidden" => Some("shown"),
            "Disabled" => Some("on"),
            _ => None,
        };
        if switch.is_some_and(&mut caught) {
            continue;
        }
        let (Some(was), Some(now)) = (was, now) else {
            // An instance says a component only once it changes something.
            let some = was.or(now).filter(|_| real.prefab().is_some() && switch.is_none());
            let fields = some.and_then(Value::as_object).filter(|f| !f.is_empty());
            let is_value = |fields: &Map<String, Value>| {
                let all: Vec<bool> = words(name, fields.keys()).into_iter().map(|w| caught(&w.1)).collect();
                all.iter().all(|c| *c)
            };
            if !NEVER.contains(&name.as_str()) && fields.is_some_and(is_value) {
                continue;
            }
            match now {
                Some(now) => drop(out.components.insert(name.clone(), now.clone())),
                None => drop(out.components.remove(name)),
            }
            continue;
        };
        if NEVER.contains(&name.as_str()) || was.get("to") != now.get("to") && name.starts_with("Attached") {
            out.components.insert(name.clone(), now.clone());
            continue;
        }
        let (Some(old), Some(new)) = (was.as_object(), now.as_object()) else {
            if !caught(name) {
                out.components.insert(name.clone(), now.clone());
            }
            continue;
        };
        for (at, word) in words(name, old.keys().chain(new.keys())) {
            let (was, now) = (was.pointer(&at), now.pointer(&at));
            if was == now || caught(&word) {
                continue;
            }
            let slot = out
                .components
                .entry(name.clone())
                .or_insert_with(|| Value::Object(Map::new()));
            set(slot, &at, now.cloned());
        }
        if out.get(name) == Some(&Value::Object(Map::new())) && real.get(name).is_none() {
            out.components.remove(name);
        }
    }
    if before.extra != after.extra {
        extra(&mut out, before, after);
    }
    out
}

/// The changes of what else an entity says: which parts of its prefab are
/// other here.
fn extra(out: &mut Entity, before: &Entity, after: &Entity) {
    let keys: BTreeSet<&String> = before.extra.keys().chain(after.extra.keys()).collect();
    for key in keys {
        let (was, now) = (before.extra.get(key), after.extra.get(key));
        if was == now {
            continue;
        }
        let parts = |v: Option<&Value>| v.and_then(Value::as_object).cloned().unwrap_or_default();
        if key != "parts" {
            put(&mut out.extra, key, now.cloned());
            continue;
        }
        let (was, now) = (parts(was), parts(now));
        let mut mine = parts(out.extra.get(key));
        let names: BTreeSet<&String> = was.keys().chain(now.keys()).collect();
        for name in names.into_iter().filter(|name| was.get(*name) != now.get(*name)) {
            put(&mut mine, name, now.get(name).cloned());
        }
        put(&mut out.extra, key, (!mine.is_empty()).then_some(Value::Object(mine)));
    }
}

fn put(map: &mut Map<String, Value>, key: &str, value: Option<Value>) {
    match value {
        Some(value) => drop(map.insert(key.to_string(), value)),
        None => drop(map.remove(key)),
    }
}

/// The values of component `name` with these fields: where each is in it,
/// and what it is called.
fn words<'k>(name: &str, fields: impl Iterator<Item = &'k String>) -> BTreeSet<(String, String)> {
    if let Some((_, places)) = PLACES.iter().find(|(place, _)| *place == name) {
        return places.iter().map(|(at, word)| ((*at).into(), (*word).into())).collect();
    }
    fields
        .map(|field| {
            (
                format!("/{}", field.replace('~', "~0").replace('/', "~1")),
                format!("{name}.{field}"),
            )
        })
        .collect()
}

/// Puts `to` at the pointer `at`, with what must be around it.
fn set(value: &mut Value, at: &str, to: Option<Value>) {
    let parts: Vec<String> = at
        .split('/')
        .skip(1)
        .map(|p| p.replace("~1", "/").replace("~0", "~"))
        .collect();
    let Some((last, before)) = parts.split_last() else {
        return;
    };
    let mut slot = value;
    for part in before {
        if !slot.is_object() {
            *slot = Value::Object(Map::new());
        }
        let Some(map) = slot.as_object_mut() else { return };
        slot = map.entry(part.clone()).or_insert_with(|| Value::Object(Map::new()));
    }
    if !slot.is_object() {
        *slot = Value::Object(Map::new());
    }
    if let Some(map) = slot.as_object_mut() {
        put(map, last, to);
    }
}

/// Which of `ids` changed how: whether more than values did, and whether
/// something is somewhere else.
pub fn differs(before: &Entity, after: &Entity) -> (bool, bool) {
    let same_names = before.components.len() == after.components.len()
        && before.components.keys().all(|name| after.components.contains_key(name));
    let more = !same_names || before.extra != after.extra || before.parent() != after.parent();
    let place = |name: &&(&str, &[(&str, &str)])| before.get(name.0) != after.get(name.0);
    (more, PLACES.iter().any(|name| place(&name)))
}

/// The entities of `doc` that show something else than the level has.
pub fn all(posed: &Posed) -> Ids {
    posed.real.keys().copied().collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::document::Document;

    fn door() -> (Document, Id, Id) {
        let mut doc = Document::new();
        let ids = doc.edit("Add", |tx| {
            let door = tx.spawn(Entity::new(json!({
                "EntityName": "Door", "Transform2D": { "position": [10, 0] }, "Light": { "power": 1, "color": [1, 1, 1] }
            })));
            let knob = tx.spawn(Entity::new(json!({
                "EntityName": "Knob", "Transform2D": {}, "Attached": { "to": door, "offset": [3, 0] }
            })));
            (door, knob)
        });
        doc.mark_saved();
        (doc, ids.0, ids.1)
    }

    fn pose(doc: &mut Document, id: Id, all: bool) {
        let mut catches = Catches {
            all,
            ..Catches::default()
        };
        catches
            .values
            .insert(id, ["position".to_string(), "Light.power".into()].into());
        doc.pose(|tx| {
            tx.set(id, "Transform2D", json!({ "position": [50, 0] }));
            tx.set(id, "Light", json!({ "power": 9, "color": [1, 1, 1] }));
            catches
        });
    }

    #[test]
    fn a_pose_is_seen_by_everybody_but_the_file_and_undo() {
        let (mut doc, door, _) = door();
        let (text, steps, revision) = (doc.text(), doc.steps(), doc.revision());
        doc.take_changes();
        pose(&mut doc, door, false);
        assert_eq!(doc.component(door, "Light").unwrap()["power"], 9);
        assert!(doc.has_changes() && doc.revision() > revision, "the view draws it");
        assert!(doc.text() == text && doc.steps() == steps && !doc.is_dirty());
        // The same again is nothing new.
        doc.take_changes();
        let revision = doc.revision();
        pose(&mut doc, door, false);
        assert!(!doc.has_changes() && doc.revision() == revision);
        doc.unpose();
        assert_eq!(doc.component(door, "Light").unwrap()["power"], 1);
        assert!(doc.text() == text && doc.steps() == steps && !doc.is_dirty());
    }

    #[test]
    fn what_is_posed_is_caught_and_the_rest_is_a_change_of_the_level() {
        let (mut doc, door, _) = door();
        pose(&mut doc, door, false);
        doc.edit("Change", |tx| {
            tx.set(door, "Light", json!({ "power": 5, "color": [1, 0, 0] }));
            tx.set(door, "Transform2D", json!({ "position": [60, 0], "rotation": 2 }));
        });
        let caught = doc.posed_mut().take_caught();
        let expected = [(door, "Light.power".to_string()), (door, "position".into())];
        assert_eq!(caught, BTreeSet::from(expected));
        assert_eq!(
            doc.component(door, "Light").unwrap()["power"],
            5,
            "it goes on being shown"
        );
        doc.unpose();
        let light = json!({ "power": 1, "color": [1, 0, 0] });
        assert_eq!(doc.component(door, "Light"), Some(&light));
        let place = json!({ "position": [10, 0], "rotation": 2 });
        assert_eq!(doc.component(door, "Transform2D"), Some(&place));
        pose(&mut doc, door, false);
        doc.undo();
        doc.unpose();
        assert_eq!(doc.component(door, "Light").unwrap()["color"], json!([1, 1, 1]));
        assert!(!doc.is_dirty());
        doc.redo();
        assert_eq!(doc.component(door, "Light"), Some(&light));
    }

    #[test]
    fn while_recording_no_value_reaches_the_level_but_what_it_is_made_of_does() {
        let (mut doc, door, knob) = door();
        let text = doc.text();
        pose(&mut doc, door, true);
        let steps = doc.steps();
        doc.edit("Move", |tx| {
            tx.set(knob, "Attached", json!({ "to": door, "offset": [5, 0] }));
            tx.set(knob, "Hidden", json!({ "itself": true }));
            tx.set(door, "Light", json!({ "power": 9, "color": [0, 0, 1] }));
        });
        assert_eq!((doc.steps(), doc.is_dirty(), doc.text()), (steps, false, text));
        let caught = doc.posed_mut().take_caught();
        let expected = [(door, "Light.color"), (knob, "position"), (knob, "shown")];
        assert_eq!(caught, expected.map(|(id, word)| (id, word.to_string())).into());
        doc.edit("Rename and add", |tx| {
            tx.set(knob, "EntityName", json!("Handle"));
            tx.set(knob, "Sprite", json!({}));
        });
        doc.unpose();
        assert!(doc.steps() == steps + 1 && doc.entity(knob).unwrap().has("Sprite"));
        assert_eq!(doc.label(knob), "Handle");
        assert!(!doc.entity(knob).unwrap().has("Hidden"));
        // Gone is gone, and comes back as it was in the level.
        pose(&mut doc, door, true);
        doc.edit("Delete", |tx| tx.despawn(&[door]));
        assert!(doc.is_empty());
        doc.undo();
        assert_eq!(
            doc.component(door, "Transform2D"),
            Some(&json!({ "position": [10, 0] }))
        );
    }
}
