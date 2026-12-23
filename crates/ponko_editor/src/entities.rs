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

use crate::about;
use crate::document::{Document, Entity, Id, LINKS, Tx, words};
use crate::level::Level;
use crate::schema::Catalog;
use crate::settings;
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
    let doc = &level.doc;
    let list = with_children(doc, level.selection.ids());
    if list.is_empty() {
        return None;
    }
    let entities: Vec<Value> = list
        .iter()
        .filter_map(|&id| {
            let Entity { mut components, extra } = (**doc.entity(id)?).clone();
            // Where it is in the world: pasted without its parent it stays
            // there.
            if let Some(at) = transform::world_2d(doc, id) {
                let at = transform::different(doc, id, "Transform2D", transform::write_2d(&at));
                components.insert("Transform2D".into(), at);
            }
            if let Some(at) = transform::world_3d(doc, id) {
                let at = transform::different(doc, id, "Transform3D", transform::write_3d(&at));
                components.insert("Transform3D".into(), at);
            }
            // An instance of a prefab says so beside its components.
            let mut entry = extra;
            entry.insert("entity".into(), json!(id));
            entry.insert("components".into(), Value::Object(components));
            Some(Value::Object(entry))
        })
        .collect();
    Some(crate::json::write(&json!({
        "format": "ponko-entities",
        "version": 1,
        "level": settings::key(&level.path),
        "entities": entities,
    })))
}

fn with_children(doc: &Document, ids: &[Id]) -> Vec<Id> {
    let tree = doc.tree();
    let roots = topmost(doc, ids);
    roots.into_iter().flat_map(|id| tree.with_descendants(id)).collect()
}

/// Adds the entities of clipboard text `text`; whether it held any.
pub fn paste(level: &mut Level, catalog: &Catalog, text: &str) -> bool {
    let Ok(mut value) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    if let Some((name, value)) = component_text(text) {
        return paste_component(level, &name, &value);
    }
    if value["format"] != "ponko-entities" {
        return false;
    }
    let entry = |entry: &mut Value| {
        let mut extra = std::mem::take(entry.as_object_mut()?);
        let id = extra.remove("entity")?.as_u64()?;
        let components = extra.remove("components").unwrap_or_default();
        Some((
            id,
            Entity {
                extra,
                ..Entity::new(components)
            },
        ))
    };
    let list = value["entities"].as_array_mut();
    let list: Vec<(Id, Entity)> = list.into_iter().flatten().filter_map(entry).collect();
    // In another level the ids of what wasn't copied are strangers'.
    let home = value["level"] == json!(settings::key(&level.path));
    let made = insert(level, catalog, "Paste", list, None, home);
    !made.is_empty()
}

/// Component `name` of `id` as text for the clipboard.
pub fn copy_component(doc: &Document, id: Id, name: &str) -> Option<String> {
    let value = doc.component(id, name)?;
    Some(crate::json::write(&json!({
        "format": "ponko-component",
        "version": 1,
        "component": name,
        "value": value,
    })))
}

/// The component text of the clipboard holds, if it holds one.
pub fn component_text(text: &str) -> Option<(String, Value)> {
    if !text.contains("ponko-component") {
        return None;
    }
    let mut value: Value = serde_json::from_str(text).ok()?;
    if value["format"] != "ponko-component" {
        return None;
    }
    Some((value["component"].as_str()?.to_string(), value["value"].take()))
}

/// Gives the selected entities component `name`, in place of the one they
/// have; whether there were any.
fn paste_component(level: &mut Level, name: &str, value: &Value) -> bool {
    let ids = level.selection.ids().to_vec();
    level.doc.edit(format!("Paste {}", words(name)), |tx| {
        for &id in &ids {
            match name {
                "Transform2D" => transform::place_2d(tx, id, &transform::read_2d(value)),
                "Transform3D" => transform::place_3d(tx, id, &transform::read_3d(value)),
                _ => tx.set(id, name, value.clone()),
            }
        }
    });
    !ids.is_empty()
}

/// The components of `entity` that are switched off: kept beside the others
/// in its entry of the file, where the game doesn't see them.
pub fn components_off(entity: &Entity) -> impl Iterator<Item = (&String, &Value)> {
    let off = entity.extra.get("editor").and_then(|e| e["off"].as_object());
    off.into_iter().flatten()
}

/// Switches component `name` of `ids` off, or on again as it was.
pub fn switch_component(level: &mut Level, ids: &[Id], name: &str, on: bool) {
    let verb = if on { "Switch On" } else { "Switch Off" };
    level.doc.edit(format!("{verb} {}", about::title(name)), |tx| {
        for &id in ids {
            let off = |(of, value): (&String, &Value)| (of == name).then(|| value.clone());
            let kept = tx.doc().entity(id).and_then(|e| components_off(e).find_map(off));
            let there = tx.doc().component(id, name).cloned();
            match (on, there, kept) {
                (true, there, Some(value)) => tx.update(id, |entity| {
                    forget_off(entity, name);
                    if there.is_none() {
                        entity.components.insert(name.to_string(), value);
                    }
                }),
                (false, Some(value), _) => tx.update(id, |entity| {
                    entity.components.remove(name);
                    let editor = entity.extra.entry("editor").or_insert_with(|| json!({}));
                    // Whatever else somebody wrote there can hold nothing.
                    if !editor.is_object() {
                        *editor = json!({});
                    }
                    if !editor["off"].is_object() {
                        editor["off"] = json!({});
                    }
                    editor["off"][name] = value;
                }),
                _ => {}
            }
        }
    });
}

/// Throws the switched off component `name` away.
pub fn forget_off(entity: &mut Entity, name: &str) {
    let Some(editor) = entity.extra.get_mut("editor").and_then(Value::as_object_mut) else {
        return;
    };
    if let Some(off) = editor.get_mut("off").and_then(Value::as_object_mut) {
        off.remove(name);
        if off.is_empty() {
            editor.remove("off");
        }
    }
    if editor.is_empty() {
        entity.extra.remove("editor");
    }
}

/// Gives the selected entities component `name` as a new one is, and what
/// comes along with it, where they don't have it yet.
pub fn add_component(level: &mut Level, catalog: &Catalog, name: &str) {
    let ids = level.selection.ids().to_vec();
    let mut new = Vec::new();
    for &id in &ids {
        for name in about::with(name).iter().copied().chain([name]) {
            if level.doc.component(id, name).is_none() {
                new.push((id, name, new_component(level, catalog, id, name)));
            }
        }
    }
    level.doc.edit(format!("Add {}", about::title(name)), |tx| {
        for (id, name, value) in new {
            tx.set(id, name, value);
            tx.update(id, |entity| forget_off(entity, name));
        }
    });
}

/// What component `name` starts as on `id`: as large as what that shows.
pub fn new_component(level: &Level, catalog: &Catalog, id: Id, name: &str) -> Value {
    let mut value = catalog.new_value(name);
    if value.is_null() && catalog.get(name).is_none_or(|c| c.default.is_none()) {
        return json!({});
    }
    let (size, model) = size_of(level, id);
    let picture = level
        .doc
        .component(id, "Sprite")
        .and_then(|s| s.get("texture")?.as_str());
    // A box is nearest to most things.
    match name {
        "Collider" if picture == Some("shape:circle") => value["shape"] = json!({ "Circle": { "radius": 0.0 } }),
        "Collider" => value["shape"] = json!({ "Rect": { "size": [0.0, 0.0] } }),
        "Collider3D" if model.as_deref() == Some("shape:sphere") => {
            value["shape"] = json!({ "Sphere": { "radius": 0.0 } });
        }
        "Collider3D" => value["shape"] = json!({ "Cuboid": { "size": [0.0, 0.0, 0.0] } }),
        _ => {}
    }
    crate::fields::fit(&mut value, size, model.as_deref());
    // The ground: some depth under it, or things fall through.
    let tall = value.pointer_mut("/shape/Cuboid/size/1");
    if name == "Collider3D"
        && let Some(tall) = tall.filter(|tall| tall.as_f64().is_some_and(|y| y < 0.05))
    {
        *tall = json!(0.5);
        value["offset"] = json!([0.0, -0.25, 0.0]);
    }
    value
}

/// How large what `id` shows is in the world, and its model if it has one.
pub fn size_of(level: &Level, id: Id) -> ([f32; 3], Option<String>) {
    let solid = level.doc.component(id, "Transform3D").is_some();
    let model = level.doc.component(id, "Model").and_then(|m| m.get("mesh")?.as_str());
    let model = model.map(str::to_string);
    let usual = if solid { 1.0 } else { 32.0 };
    let measured = level.stage_now().and_then(|stage| {
        let spot = stage.spot(id)?;
        if let Some(quad) = &spot.quad {
            let [a, b, c, _] = quad.corners;
            return Some([a.distance(b), b.distance(c), 0.0]);
        }
        let body = spot.body.as_ref()?;
        Some(((body.shape.max - body.shape.min) * body.at.scale.abs()).to_array())
    });
    let neat = |side: f32| (side * 1000.0).round() / 1000.0;
    (measured.unwrap_or([usual; 3]).map(neat), model)
}

/// Whether an entity is hidden or switched off, and by what.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Off {
    pub itself: bool,
    /// Something it hangs off is.
    pub above: bool,
}

/// `Hidden` or `Disabled` of an entity.
pub fn off(doc: &Document, id: Id, switch: &str) -> Off {
    let itself = |id: Id| {
        let value = doc.component(id, switch);
        value.is_some_and(|v| v.get("itself").and_then(Value::as_bool).unwrap_or(false))
    };
    let mut up = doc.entity(id).and_then(|e| e.parent());
    let mut above = false;
    for _ in 0..256 {
        let Some(parent) = up.filter(|_| !above) else { break };
        above = itself(parent);
        up = doc.entity(parent).and_then(|e| e.parent());
    }
    Off {
        itself: itself(id),
        above,
    }
}

/// Sets or takes away `Hidden` or `Disabled` of `ids`. What hangs off them
/// follows by itself.
pub fn set_off(level: &mut Level, ids: &[Id], switch: &str, off: bool) {
    let verb = match (switch, off) {
        ("Hidden", true) => "Hide",
        ("Hidden", false) => "Show",
        (_, true) => "Switch Off",
        (_, false) => "Switch On",
    };
    let label = format!("{verb} {}", describe(&level.doc, ids));
    level.doc.edit(label, |tx| {
        for &id in ids {
            if off {
                tx.set(id, switch, json!({ "itself": true }));
            } else if tx.doc().component(id, switch).is_some() {
                tx.remove(id, switch);
            }
        }
    });
}

/// Copies the selected entities in place, each after its original.
pub fn duplicate(level: &mut Level, catalog: &Catalog) {
    let list = with_children(&level.doc, level.selection.ids());
    let after = list.last().copied();
    let list = list
        .into_iter()
        .filter_map(|id| Some((id, (**level.doc.entity(id)?).clone())))
        .collect();
    insert(level, catalog, "Duplicate", list, after, true);
}

/// Adds copies of `list` under new ids, with the links among them kept,
/// and selects the ones nothing of the list is above. At `home`, in the
/// level they come from, they also keep their links to its other entities.
fn insert(
    level: &mut Level,
    catalog: &Catalog,
    verb: &str,
    list: Vec<(Id, Entity)>,
    mut after: Option<Id>,
    home: bool,
) -> Vec<Id> {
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
            relink(tx, catalog, id, &new, home);
        }
        new
    });
    let made: Vec<Id> = tops.iter().filter_map(|id| new.get(id).copied()).collect();
    level.selection.set(made.iter().copied());
    made
}

/// Points the entity references of `id` at the copies in `new`. At `home`
/// those to other entities stay; elsewhere they name nobody, and links to
/// parents are cut.
fn relink(tx: &mut Tx, catalog: &Catalog, id: Id, new: &HashMap<Id, Id>, home: bool) {
    let copies: std::collections::HashSet<Id> = new.values().copied().collect();
    let Some(entity) = tx.doc().entity(id).cloned() else {
        return;
    };
    for (name, value) in &entity.components {
        let mut value = value.clone();
        // A copy may have got the very id of something that is gone.
        let stays = |to: Id| home && !copies.contains(&to) && tx.doc().entity(to).is_some();
        if LINKS.contains(&name.as_str()) {
            let to = value.get("to").and_then(Value::as_u64);
            match to.and_then(|to| new.get(&to).copied()) {
                Some(copy) => value["to"] = json!(copy),
                None if to.is_some_and(stays) => {}
                None => {
                    tx.remove(id, name);
                    continue;
                }
            }
        } else if let Some(schema) = catalog.get(name).and_then(|c| c.schema.as_ref()) {
            let to = |old: Id| match new.get(&old) {
                Some(copy) => *copy,
                None if stays(old) => old,
                None => ponko::prelude::Entity::NOBODY.to_bits(),
            };
            replace_entities(schema, &mut value, &to);
        }
        tx.set(id, name, value);
    }
}

/// Puts `to` of each entity `value` names in its place.
fn replace_entities(schema: &Value, value: &mut Value, to: &dyn Fn(Id) -> Id) {
    if schema["format"] == "entity" {
        if let Some(id) = value.as_u64() {
            *value = json!(to(id));
        }
        return;
    }
    for option in schema["anyOf"].as_array().into_iter().flatten() {
        replace_entities(option, value, to);
    }
    match value {
        Value::Object(map) => {
            for (key, item) in map {
                replace_entities(&schema["properties"][key.as_str()], item, to);
            }
        }
        Value::Array(items) => {
            for item in items {
                replace_entities(&schema["items"], item, to);
            }
        }
        _ => {}
    }
}

/// Renames `id` while the name is being typed: one step for all of it.
pub fn rename_live(level: &mut Level, id: Id, name: &str) {
    let label = format!("Rename to {}", name.trim());
    level.doc.edit_merged(label, id ^ 0x6e61_6d65, |tx| {
        if name.trim().is_empty() {
            tx.remove(id, "EntityName");
        } else {
            tx.set(id, "EntityName", json!(name));
        }
    });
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
        let doc = &level.doc;
        let there = doc.entity(*id).is_some_and(|child| child.parent() != Some(up));
        there && !doc.is_under(up, *id) && transform::can_hang(doc, *id, up)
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

/// Puts the selected entities under a new empty one in their middle, which
/// takes their place under the parent they share. The one picked last says
/// whether that is a 2D or a 3D group; what can't join it stays as it is.
pub fn group(level: &mut Level) {
    let doc = &level.doc;
    let kind = ["Transform3D", "Transform2D"].into_iter().find(|kind| {
        let last = level.selection.ids().iter().rev().copied();
        let has = |id, kind| transform::has(doc, id, kind);
        let mut placed = last.filter(|&id| has(id, "Transform2D") || has(id, "Transform3D"));
        placed.next().is_some_and(|id| has(id, kind))
    });
    let Some(kind) = kind else { return };
    let joins: Vec<Id> = level.selection.ids().to_vec();
    let joins: Vec<Id> = joins.into_iter().filter(|&id| transform::has(doc, id, kind)).collect();
    let ids = topmost(doc, &joins);
    let count = ids.len() as f32;
    let place = if kind == "Transform3D" {
        let at = ids
            .iter()
            .filter_map(|&id| Some(transform::world_3d(doc, id)?.position));
        transform::write_3d(&d3::Transform::at(at.sum::<Vec3>() / count))
    } else {
        let at = ids
            .iter()
            .filter_map(|&id| Some(transform::world_2d(doc, id)?.position));
        transform::write_2d(&d2::Transform::at(at.sum::<Vec2>() / count))
    };
    let parent = |id: &Id| doc.entity(*id).and_then(|e| e.parent());
    let shared = ids
        .first()
        .and_then(parent)
        .filter(|up| ids.iter().all(|id| parent(id) == Some(*up)));
    let mut entity = Entity::new(json!({ "EntityName": "Group", kind: place }));
    name_uniquely(doc, &mut entity);
    let label = format!("Group {}", describe(doc, &ids));
    let group = level.doc.edit(label, |tx| {
        let group = tx.spawn(entity, None);
        if shared.is_some() {
            transform::set_parent(tx, group, shared);
        }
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
                relink(tx, &catalog, *id, &new, true);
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

    fn level(path: &str, list: &[Value]) -> Level {
        let mut level = Level::new(path, std::path::Path::new(path), Document::new());
        level.doc.edit("Add", |tx| {
            for entity in list {
                tx.spawn(Entity::new(entity.clone()), None);
            }
        });
        level
    }

    fn at(x: f32) -> Value {
        json!({ "position": [x, 0.0] })
    }

    #[test]
    fn a_copy_leaves_strangers_alone_in_another_level_and_keeps_its_parent_at_home() {
        let mut catalog = Catalog::default();
        let schema = json!({ "properties": { "target": { "type": "integer", "format": "entity" } } });
        catalog.add(&json!({ "components": [{ "name": "Chase", "schema": schema }] }), true);
        let car = json!({ "Transform2D": at(50.0) });
        let link = json!({ "to": 0, "offset": [7.0, 0.0], "rotation": 0.0 });
        let lamp = json!({ "Transform2D": at(0.0), "Attached": link, "Chase": { "target": 0 } });
        let mut a = level("a.json", &[car, lamp]);
        a.selection.set([1]);
        let text = copy(&a).unwrap();
        let mut b = level("b.json", &[json!({ "EntityName": "Tree", "Transform2D": at(-9.0) })]);
        assert!(paste(&mut b, &catalog, &text));
        let id = b.selection.primary().unwrap();
        let pasted = b.doc.entity(id).unwrap();
        assert_eq!(pasted.parent(), None, "not the tree");
        assert_eq!(
            pasted.get("Chase").unwrap()["target"],
            json!(ponko::prelude::Entity::NOBODY.to_bits())
        );
        assert_eq!(
            transform::world_2d(&b.doc, id).unwrap().position.x,
            57.0,
            "where it was"
        );

        assert!(paste(&mut a, &catalog, &text));
        let pasted = a.doc.entity(a.selection.primary().unwrap()).unwrap();
        assert_eq!(pasted.parent(), Some(0));
        assert_eq!(pasted.get("Chase").unwrap()["target"], json!(0));
    }

    #[test]
    fn a_group_goes_under_the_parent_of_its_members_and_leaves_out_what_cannot_join() {
        let wheel =
            |x: f32| json!({ "Transform2D": at(x), "Attached": { "to": 0, "offset": [x, 0.0], "rotation": 0.0 } });
        let mut car = level(
            "car.json",
            &[
                json!({ "Transform2D": at(0.0) }),
                wheel(2.0),
                wheel(4.0),
                json!({ "Transform3D": {}, "Attached3D": { "to": 4 } }),
                json!({ "Transform3D": {} }),
            ],
        );
        car.selection.set([3, 1, 2]);
        group(&mut car);
        let id = car.selection.primary().unwrap();
        let parent = |id: Id| car.doc.entity(id).unwrap().parent();
        assert_eq!(parent(id), Some(0), "under the car");
        assert_eq!([parent(1), parent(2)], [Some(id); 2]);
        assert_eq!(parent(3), Some(4), "as it was");
        assert_eq!(transform::world_2d(&car.doc, id).unwrap().position.x, 3.0);
        assert_eq!(transform::world_2d(&car.doc, 2).unwrap().position.x, 4.0);
    }

    #[test]
    fn a_copied_instance_stays_one() {
        let mut level = level("a.json", &[json!({ "Transform2D": at(5.0) })]);
        let id = level.doc.ids()[0];
        let extra = json!({ "prefab": "crab.json", "remove": ["Sprite"], "parts": { "3": { "gone": true } } });
        level.doc.edit("Link", |tx| {
            let mut entity = (**tx.doc().entity(id).unwrap()).clone();
            entity.extra = extra.as_object().unwrap().clone();
            tx.despawn(&[id]);
            tx.spawn(entity, None);
        });
        level.selection.set([level.doc.ids()[0]]);
        let text = copy(&level).unwrap();
        assert!(paste(&mut level, &Catalog::default(), &text));
        let copy = level.doc.entity(level.selection.primary().unwrap()).unwrap();
        assert_eq!(json!(copy.extra), extra);
        assert_eq!(copy.get("Transform2D").unwrap()["position"], json!([5.0, 0.0]));
    }

    #[test]
    fn a_component_switched_off_is_out_of_the_game_until_it_is_switched_on() {
        let body = json!({ "kind": "Fixed" });
        let mut level = level(
            "a.json",
            &[json!({ "RigidBody": body, "Transform2D": at(0.0) }), json!({})],
        );
        let ids = level.doc.ids().to_vec();
        level.doc.edit("By hand", |tx| {
            tx.update(ids[0], |e| drop(e.extra.insert("editor".into(), json!({ "off": 3 }))));
        });
        switch_component(&mut level, &ids, "RigidBody", false);
        let entity = level.doc.entity(ids[0]).unwrap();
        assert!(!entity.has("RigidBody"));
        assert_eq!(components_off(entity).count(), 1);
        assert_eq!(components_off(level.doc.entity(ids[1]).unwrap()).count(), 0);
        switch_component(&mut level, &ids, "RigidBody", true);
        let entity = level.doc.entity(ids[0]).unwrap();
        assert_eq!(entity.get("RigidBody"), Some(&body));
        assert!(entity.extra.is_empty());
        assert!(!level.doc.entity(ids[1]).unwrap().has("RigidBody"));
    }

    #[test]
    fn a_body_brings_a_collider_and_keeps_the_one_there_is() {
        let mut catalog = Catalog::default();
        catalog.add(&crate::stage::components(), false);
        let round = json!({ "shape": { "Circle": { "radius": 3.0 } } });
        let mut level = level(
            "a.json",
            &[json!({ "Collider": round }), json!({ "Transform2D": at(0.0) })],
        );
        let ids = level.doc.ids().to_vec();
        level.selection.set(ids.iter().copied());
        add_component(&mut level, &catalog, "RigidBody");
        assert_eq!(level.doc.component(ids[0], "Collider"), Some(&round));
        assert_eq!(
            level.doc.component(ids[1], "Collider").unwrap()["shape"],
            json!({ "Rect": { "size": [32.0, 32.0] } })
        );
        assert!(ids.iter().all(|&id| level.doc.component(id, "RigidBody").is_some()));
        level.doc.undo();
        assert!(level.doc.component(ids[1], "Collider").is_none());
    }
}
