//! What can be done with the entities of a level: adding, copying,
//! deleting, naming and hanging them off each other. The commands, the
//! hierarchy and the views all call these.
//!
//! [`Preset`]s are the entities the Add menu offers; any file can register
//! more.

use std::collections::HashMap;

use ponko::prelude::*;
use ponko::{d2, d3};
use serde_json::{Value, json};

use crate::document::{Document, Entity, Id, LINKS, Tx};
use crate::level::Level;
use crate::schema::Catalog;
use crate::stage::Place;
use crate::transform;
use crate::view::Kind;

/// An entity ready to be added.
pub struct Preset {
    pub name: &'static str,
    pub icon: &'static str,
    /// The part of the menu it is in.
    pub group: &'static str,
    /// Where it goes: flat, solid, or either for `None`.
    pub kind: Option<Kind>,
    pub order: i32,
    /// Its components, without its transform. A component given as `{}`
    /// starts with its defaults.
    pub components: fn() -> Value,
}

inventory::collect!(Preset);

/// The presets for a view of `kind`, in the menu's order.
pub fn presets(kind: Kind) -> Vec<&'static Preset> {
    let mut list: Vec<&Preset> = inventory::iter::<Preset>
        .into_iter()
        .filter(|p| p.kind.is_none_or(|k| k == kind))
        .collect();
    list.sort_by_key(|p| (p.order, p.name));
    list
}

/// Adds `preset` at `place` and selects it.
pub fn add_preset(level: &mut Level, catalog: &Catalog, preset: &Preset, place: Place) {
    let mut entity = Entity::new((preset.components)());
    for (name, value) in &mut entity.components {
        if value.as_object().is_some_and(serde_json::Map::is_empty) {
            *value = catalog.new_value(name);
        }
    }
    entity.components.insert("EntityName".into(), json!(preset.name));
    add(level, entity, place);
}

/// Adds `entity` at `place` and selects it.
pub fn add(level: &mut Level, mut entity: Entity, place: Place) -> Id {
    if !entity.has("Transform2D") && !entity.has("Transform3D") {
        match place {
            Place::Flat(at) => {
                let at = transform::write_2d(&d2::Transform::at(at));
                entity.components.insert("Transform2D".into(), at);
            }
            Place::Solid(at) => {
                let at = transform::write_3d(&d3::Transform::at(at));
                entity.components.insert("Transform3D".into(), at);
            }
        }
    }
    name_uniquely(&level.doc, &mut entity);
    let label = format!("Add {}", entity.label());
    let id = level.doc.edit(label, |tx| tx.spawn(entity, None));
    level.selection.set([id]);
    id
}

/// Gives `entity` a number if another one has its name: Crab, Crab 2.
fn name_uniquely(doc: &Document, entity: &mut Entity) {
    let Some(name) = entity.get("EntityName").and_then(Value::as_str) else {
        return;
    };
    let taken: std::collections::HashSet<&str> = doc
        .ids()
        .iter()
        .filter_map(|&id| doc.component(id, "EntityName")?.as_str())
        .collect();
    if !taken.contains(name) {
        return;
    }
    let base = name.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end();
    let base = if base.is_empty() { name } else { base };
    let free = (2..)
        .map(|n| format!("{base} {n}"))
        .find(|n| !taken.contains(n.as_str()));
    if let Some(free) = free {
        entity.components.insert("EntityName".into(), json!(free));
    }
}

/// "Crab", or "3 entities".
pub fn describe(doc: &Document, ids: &[Id]) -> String {
    match ids {
        [one] => doc.label(*one),
        many => format!("{} entities", many.len()),
    }
}

/// `ids` without those that are under another one of them.
pub fn topmost(doc: &Document, ids: &[Id]) -> Vec<Id> {
    let set: std::collections::HashSet<Id> = ids.iter().copied().collect();
    let under = |id: Id| {
        let mut up = doc.entity(id).and_then(|e| e.parent());
        for _ in 0..256 {
            match up {
                Some(parent) if set.contains(&parent) => return true,
                Some(parent) => up = doc.entity(parent).and_then(|e| e.parent()),
                None => return false,
            }
        }
        false
    };
    ids.iter().copied().filter(|&id| !under(id)).collect()
}

pub fn delete(level: &mut Level) {
    let ids = level.selection.ids().to_vec();
    if ids.is_empty() {
        return;
    }
    let label = format!("Delete {}", describe(&level.doc, &ids));
    level.doc.edit(label, |tx| tx.despawn(&ids));
    level.selection.clear();
}

/// Entities taken with everything under them, as text for the clipboard.
pub fn copy(level: &Level) -> Option<String> {
    let list = with_children(&level.doc, level.selection.ids());
    if list.is_empty() {
        return None;
    }
    let entities: Vec<Value> = list
        .iter()
        .filter_map(|&id| {
            let entity = level.doc.entity(id)?;
            Some(json!({ "entity": id, "components": entity.components }))
        })
        .collect();
    Some(crate::json::write(
        &json!({ "format": "ponko-entities", "version": 1, "entities": entities }),
    ))
}

fn with_children(doc: &Document, ids: &[Id]) -> Vec<Id> {
    let tree = doc.tree();
    let roots = topmost(doc, ids);
    roots.into_iter().flat_map(|id| tree.with_descendants(id)).collect()
}

/// Adds the entities of clipboard text `text`; whether it held any.
pub fn paste(level: &mut Level, catalog: &Catalog, text: &str) -> bool {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    if value["format"] != "ponko-entities" {
        return false;
    }
    let list: Vec<(Id, Entity)> = value["entities"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| Some((e["entity"].as_u64()?, Entity::new(e["components"].clone()))))
        .collect();
    let made = insert(level, catalog, "Paste", list, None);
    !made.is_empty()
}

/// Copies the selected entities in place, each after its original.
pub fn duplicate(level: &mut Level, catalog: &Catalog) {
    let list = with_children(&level.doc, level.selection.ids());
    let after = list.last().copied();
    let list = list
        .into_iter()
        .filter_map(|id| Some((id, (**level.doc.entity(id)?).clone())))
        .collect();
    insert(level, catalog, "Duplicate", list, after);
}

/// Adds copies of `list` under new ids, with the links among them kept,
/// and selects the ones nothing of the list is above.
fn insert(level: &mut Level, catalog: &Catalog, verb: &str, list: Vec<(Id, Entity)>, mut after: Option<Id>) -> Vec<Id> {
    let Some((_, first)) = list.first() else {
        return Vec::new();
    };
    let label = match list.len() {
        1 => format!("{verb} {}", first.label()),
        n => format!("{verb} {n} entities"),
    };
    let there: std::collections::HashSet<Id> = list.iter().map(|(id, _)| *id).collect();
    let tops: Vec<Id> = list
        .iter()
        .filter(|(_, e)| e.parent().is_none_or(|up| !there.contains(&up)))
        .map(|(id, _)| *id)
        .collect();
    let new: HashMap<Id, Id> = level.doc.edit(label, |tx| {
        let mut new = HashMap::new();
        for (old, mut entity) in list {
            name_uniquely(tx.doc(), &mut entity);
            // The engine makes the list of children from the links.
            entity.components.remove("Children");
            let id = tx.spawn(entity, after);
            after = after.map(|_| id);
            new.insert(old, id);
        }
        let ids: Vec<Id> = new.values().copied().collect();
        for id in ids {
            relink(tx, catalog, id, &new);
        }
        new
    });
    let made: Vec<Id> = tops.iter().filter_map(|id| new.get(id).copied()).collect();
    level.selection.set(made.iter().copied());
    made
}

/// Points the entity references of `id` at the copies in `new`. Links to
/// parents that aren't there are cut.
fn relink(tx: &mut Tx, catalog: &Catalog, id: Id, new: &HashMap<Id, Id>) {
    let Some(entity) = tx.doc().entity(id).cloned() else {
        return;
    };
    for (name, value) in &entity.components {
        let mut value = value.clone();
        if LINKS.contains(&name.as_str()) {
            let to = value.get("to").and_then(Value::as_u64);
            match to.and_then(|to| new.get(&to).copied()) {
                Some(copy) => value["to"] = json!(copy),
                None if to.is_some_and(|to| tx.doc().entity(to).is_some()) => {}
                None => {
                    tx.remove(id, name);
                    continue;
                }
            }
        } else if let Some(schema) = catalog.get(name).and_then(|c| c.schema.as_ref()) {
            replace_entities(schema, &mut value, new);
        }
        tx.set(id, name, value);
    }
}

fn replace_entities(schema: &Value, value: &mut Value, new: &HashMap<Id, Id>) {
    if schema["format"] == "entity" {
        if let Some(copy) = value.as_u64().and_then(|id| new.get(&id)) {
            *value = json!(copy);
        }
        return;
    }
    for option in schema["anyOf"].as_array().into_iter().flatten() {
        replace_entities(option, value, new);
    }
    match value {
        Value::Object(map) => {
            for (key, item) in map {
                replace_entities(&schema["properties"][key.as_str()], item, new);
            }
        }
        Value::Array(items) => {
            for item in items {
                replace_entities(&schema["items"], item, new);
            }
        }
        _ => {}
    }
}

pub fn rename(level: &mut Level, id: Id, name: &str) {
    let name = name.trim();
    let label = format!("Rename {}", level.doc.label(id));
    level.doc.edit(label, |tx| {
        if name.is_empty() {
            tx.remove(id, "EntityName");
        } else {
            tx.set(id, "EntityName", json!(name));
        }
    });
}

/// Hangs `ids` off `parent` (off nothing for `None`), where they are.
/// Whether at least one could.
pub fn set_parent(level: &mut Level, ids: &[Id], parent: Option<Id>) -> bool {
    let ids = topmost(&level.doc, ids);
    let fits = |id: &Id| {
        let Some(up) = parent else { return true };
        match (level.doc.entity(*id), level.doc.entity(up)) {
            (Some(child), Some(to)) => {
                !level.doc.is_under(up, *id) && child.parent() != Some(up) && transform::can_hang(child, to)
            }
            _ => false,
        }
    };
    let ids: Vec<Id> = ids.into_iter().filter(fits).collect();
    if ids.is_empty() {
        return false;
    }
    let what = describe(&level.doc, &ids);
    let label = parent.map_or_else(
        || format!("Detach {what}"),
        |up| format!("Attach {what} to {}", level.doc.label(up)),
    );
    level.doc.edit(label, |tx| {
        for id in ids {
            transform::set_parent(tx, id, parent);
        }
    });
    true
}

/// Puts the selected entities under a new empty one in their middle.
pub fn group(level: &mut Level) {
    let ids = topmost(&level.doc, level.selection.ids());
    let flat: Vec<Vec2> = ids
        .iter()
        .filter_map(|&id| Some(transform::world_2d(&level.doc, id)?.position))
        .collect();
    let solid: Vec<Vec3> = ids
        .iter()
        .filter_map(|&id| Some(transform::world_3d(&level.doc, id)?.position))
        .collect();
    let at = if !solid.is_empty() {
        let middle = solid.iter().sum::<Vec3>() / solid.len() as f32;
        json!({ "Transform3D": transform::write_3d(&d3::Transform::at(middle)) })
    } else if !flat.is_empty() {
        let middle = flat.iter().sum::<Vec2>() / flat.len() as f32;
        json!({ "Transform2D": transform::write_2d(&d2::Transform::at(middle)) })
    } else {
        return;
    };
    let mut entity = Entity::new(at);
    entity.components.insert("EntityName".into(), json!("Group"));
    name_uniquely(&level.doc, &mut entity);
    let label = format!("Group {}", describe(&level.doc, &ids));
    let group = level.doc.edit(label, |tx| {
        let group = tx.spawn(entity, None);
        for id in ids {
            transform::set_parent(tx, id, Some(group));
        }
        group
    });
    level.selection.set([group]);
}

/// The icon of an entity, from what it shows.
pub fn icon(entity: &Entity) -> (&'static str, Look) {
    use crate::icons as i;
    let has = |name: &str| entity.has(name);
    let light = entity.components.keys().any(|k| k.contains("Light"));
    let particles = entity.components.keys().any(|k| k.contains("Particle"));
    if light {
        (i::LIGHTBULB, Look::Light)
    } else if entity.prefab().is_some() {
        (i::PACKAGE, Look::Group)
    } else if has("Model") || has("SkinnedModel") {
        (i::CUBE, Look::Solid)
    } else if has("Sprite") {
        (i::IMAGE, Look::Flat)
    } else if particles {
        (i::SPARKLE, if has("Transform3D") { Look::Solid } else { Look::Flat })
    } else if entity
        .components
        .keys()
        .any(|k| k.contains("Sound") || k.contains("Audio"))
    {
        (i::SPEAKER_HIGH, Look::Group)
    } else {
        (i::CIRCLE_DASHED, Look::Group)
    }
}

/// Which of the theme's colours an entity's icon has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Flat,
    Solid,
    Light,
    Group,
}

impl Look {
    pub fn color(self, t: &crate::theme::Theme) -> eframe::egui::Color32 {
        match self {
            Self::Flat => t.kind_2d,
            Self::Solid => t.kind_3d,
            Self::Light => t.kind_light,
            Self::Group => t.kind_group,
        }
    }
}

macro_rules! presets {
    ($($order:literal $group:literal $name:literal $icon:ident $kind:expr => $components:tt;)*) => {
        $(inventory::submit! {
            Preset {
                name: $name,
                icon: crate::icons::$icon,
                group: $group,
                kind: $kind,
                order: $order,
                components: || json!($components),
            }
        })*
    };
}

presets! {
    0 "" "Empty" CIRCLE_DASHED None => {};
    10 "Sprites" "Square" SQUARE Some(Kind::Flat) => { "Sprite": { "texture": "shape:square" } };
    11 "Sprites" "Circle" CIRCLE Some(Kind::Flat) => { "Sprite": { "texture": "shape:circle" } };
    12 "Sprites" "Triangle" TRIANGLE Some(Kind::Flat) => { "Sprite": { "texture": "shape:triangle" } };
    20 "Shapes" "Cube" CUBE Some(Kind::Solid) => { "Model": { "mesh": "shape:cube" } };
    21 "Shapes" "Sphere" SPHERE Some(Kind::Solid) => { "Model": { "mesh": "shape:sphere" } };
    22 "Shapes" "Plane" SQUARE_HALF Some(Kind::Solid) => { "Model": { "mesh": "shape:plane" } };
    23 "Shapes" "Cylinder" CYLINDER Some(Kind::Solid) => { "Model": { "mesh": "shape:cylinder" } };
    24 "Shapes" "Cone" TRIANGLE Some(Kind::Solid) => { "Model": { "mesh": "shape:cone" } };
    13 "Light" "Point Light" LIGHTBULB Some(Kind::Flat) => { "PointLight2D": {} };
    14 "Light" "Spot Light" LIGHTBULB Some(Kind::Flat) => { "SpotLight2D": {} };
    15 "Effects" "Particles" SPARKLE Some(Kind::Flat) => { "ParticleEmitter2D": {} };
    30 "Light" "Point Light" LIGHTBULB Some(Kind::Solid) => { "PointLight3D": {} };
    31 "Light" "Spot Light" LIGHTBULB Some(Kind::Solid) => { "SpotLight3D": {} };
    32 "Effects" "Particles" SPARKLE Some(Kind::Solid) => { "ParticleEmitter3D": {} };
    25 "Shapes" "Capsule" CYLINDER Some(Kind::Solid) => { "Model": { "mesh": "shape:capsule" } };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_keep_their_links_among_each_other() {
        let mut catalog = Catalog::default();
        let schema = json!({ "properties": { "target": { "anyOf": [{ "type": "integer", "format": "entity" }, { "type": "null" }] } } });
        catalog.add(&json!({ "components": [{ "name": "Chase", "schema": schema }] }), true);
        let mut doc = Document::new();
        let (cart, wheel) = doc.edit("Add", |tx| {
            let cart = tx.spawn(Entity::new(json!({ "EntityName": "Cart", "Transform2D": {} })), None);
            let wheel = json!({ "Transform2D": {}, "Attached": { "to": cart }, "Chase": { "target": cart } });
            (cart, tx.spawn(Entity::new(wheel), None))
        });
        let new: HashMap<Id, Id> = doc.edit("Copy", |tx| {
            let new = HashMap::from([cart, wheel].map(|old| {
                let entity = (**tx.doc().entity(old).unwrap()).clone();
                (old, tx.spawn(entity, None))
            }));
            for id in new.values() {
                relink(tx, &catalog, *id, &new);
            }
            new
        });
        let copy = doc.entity(new[&wheel]).unwrap();
        assert_eq!(copy.parent(), Some(new[&cart]));
        assert_eq!(copy.get("Chase").unwrap()["target"], json!(new[&cart]));
        assert_eq!(topmost(&doc, &[new[&wheel], new[&cart], cart]), [new[&cart], cart]);
        let mut twin = Entity::new(json!({ "EntityName": "Cart" }));
        name_uniquely(&doc, &mut twin);
        assert_eq!(twin.label(), "Cart 2");
    }
}
