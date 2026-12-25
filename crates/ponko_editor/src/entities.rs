//! What can be done with the entities of a level: adding, copying,
//! deleting, naming and hanging them off each other. The commands, the
//! hierarchy and the views all call these.
//!
//! [`Preset`]s are the entities the Add menu offers; any file can register
//! more.

use std::collections::{HashMap, HashSet};

use glam::{Vec2, Vec3};
use ponko::{d2, d3};
use serde_json::{Value, json};

use crate::about;
use crate::arrange;
use crate::components;
use crate::document::{Document, Entity, Id, LINKS, Spot, Tx, words};
use crate::editor::{Editor, Request};
use crate::folders::{self, Item};
use crate::level::{Level, Selection};
use crate::level_view;
use crate::order;
use crate::schema::{Catalog, accepts};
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
    /// The components of another one under it, `null` for none: what a
    /// character looks like, whose own place is at its feet.
    pub part: fn() -> Value,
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
pub fn add_preset(level: &mut Level, catalog: &Catalog, preset: &Preset, place: Place) -> Id {
    let mut entity = Entity::new((preset.components)());
    for (name, value) in &mut entity.components {
        if value.as_object().is_some_and(serde_json::Map::is_empty) {
            *value = catalog.new_value(name);
        }
    }
    entity.components.insert("EntityName".into(), json!(preset.name));
    // It may say how large it is, but not where.
    match place {
        Place::Flat(at) => {
            let mut to = entity
                .get("Transform2D")
                .map_or_else(d2::Transform::default, transform::read_2d);
            to.position = at;
            entity.components.insert("Transform2D".into(), transform::write_2d(&to));
        }
        Place::Solid(at) => {
            let to = entity
                .get("Transform3D")
                .map_or_else(d3::Transform::default, transform::read_3d);
            // Its own place there lifts it onto the ground.
            let to = d3::Transform {
                position: to.position + at,
                ..to
            };
            entity.components.insert("Transform3D".into(), transform::write_3d(&to));
        }
    }
    let steps = level.doc.steps();
    let id = add(level, entity, place);
    let part = (preset.part)();
    if !part.is_null() {
        let part = Entity::new(part);
        level.doc.edit("Add", |tx| {
            let at = part.get("Transform3D").map(transform::read_3d);
            let part = tx.spawn(part);
            transform::set_parent(tx, part, Some(id));
            if let Some(at) = at {
                transform::place_local_3d(tx, part, &at);
            }
            tx.place(&[part], Spot::After(id));
        });
        level.doc.join_since(steps);
    }
    id
}

/// Whether `parts` are water that goes on to the horizon and has no place of
/// its own.
pub fn is_sea(water: Option<&Value>) -> bool {
    water.and_then(|w| w.pointer("/desc/follow_camera")) == Some(&json!(true))
}

/// Adds `preset` to the level in front, at `place` or where the view looks,
/// and has its name typed.
pub fn add_from_menu(editor: &mut Editor, preset: &Preset, place: Option<Place>) {
    editor.request(Request::LevelInFront);
    let (Some(level), catalog, layers) = editor.level_and_layers() else {
        return;
    };
    let parts = (preset.components)();
    let (map, path) = (parts.get("TileMapFile").is_some(), parts.get("Path").is_some());
    let blocks = parts.get(crate::blocks::NAME).is_some();
    let sea = is_sea(parts.get("Water"));
    if path && place.is_none() {
        // The first click says where it starts.
        level.selection.clear();
        editor.tool = crate::tools::path::PATH;
        return;
    }
    // The cells of a map begin where those of others do.
    let place = place.filter(|_| !map).unwrap_or_else(|| level_view::middle(level));
    let place = match (map, blocks) {
        (true, _) => Place::Flat(Vec2::ZERO),
        (_, true) => on_cells(place),
        _ if sea => Place::Solid(Vec3::ZERO),
        _ => place,
    };
    let steps = level.doc.steps();
    let id = add_preset(level, catalog, preset, place);
    order::settle(level, catalog, layers, id, place);
    level.doc.join_since(steps);
    if map {
        editor.tool = crate::painter::TILES;
        return;
    }
    if blocks {
        editor.tool = crate::blocks::BLOCKS;
        return;
    }
    if path {
        crate::tools::path::go_on(id);
        editor.tool = crate::tools::path::PATH;
        return;
    }
    editor.renaming = Some(Item::Entity(id));
}

/// `place` for a map of blocks: its cells begin where those of others do, and
/// its lowest level is on the ground.
fn on_cells(place: Place) -> Place {
    let cell = ponko::blocks::BlockMap::default().cell_size();
    match place {
        Place::Solid(at) => {
            let whole = |v: f32, cell: f32| (v / cell).round() * cell;
            Place::Solid(Vec3::new(
                whole(at.x, cell.x),
                (at.y * 10.0).ceil() / 10.0,
                whole(at.z, cell.z),
            ))
        }
        flat @ Place::Flat(_) => flat,
    }
}

/// Adds what `file` is, such as an instance of a prefab, to the level in front.
pub fn add_file(editor: &mut Editor, file: &str, place: Option<Place>) {
    let (Some(level), Some(project)) = editor.level_and_project() else {
        return;
    };
    let place = place.unwrap_or_else(|| level_view::middle(level));
    match level.entity_for(project, file, place) {
        Ok(entity) => drop(add(level, entity, place)),
        Err(why) => editor.toast(crate::log::Level::Warn, why),
    }
}

/// Adds `entity` at `place`, in the list after what is selected, and
/// selects it.
pub fn add(level: &mut Level, entity: Entity, place: Place) -> Id {
    add_to(&mut level.doc, &mut level.selection, entity, place)
}

/// The same, for a tool that has only these two of a level.
pub fn add_to(doc: &mut Document, selection: &mut Selection, mut entity: Entity, place: Place) -> Id {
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
    Names::of(doc).give(&mut entity);
    let (folder, spot) = arrange::after_selection(doc, selection);
    let label = format!("Add {}", entity.label());
    let id = doc.edit(label, |tx| {
        let id = tx.spawn(entity);
        folders::put(tx, id, folder);
        tx.place(&[id], spot);
        id
    });
    selection.set([id]);
    id
}

/// The names a level has, to give new things others.
pub struct Names {
    taken: HashSet<String>,
    /// The number to try next, by name.
    next: HashMap<String, usize>,
}

impl Names {
    pub fn of(doc: &Document) -> Self {
        let name = |&id: &Id| doc.component(id, "EntityName")?.as_str().map(str::to_string);
        Self {
            taken: doc.ids().iter().filter_map(name).collect(),
            next: HashMap::new(),
        }
    }

    /// Gives `entity` a number if another one has its name: Crab, Crab (2).
    pub fn give(&mut self, entity: &mut Entity) {
        let Some(name) = entity.get("EntityName").and_then(Value::as_str) else {
            return;
        };
        if self.taken.insert(name.to_string()) {
            return;
        }
        let number = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
        let numbered = name.strip_suffix(')').and_then(|s| s.rsplit_once(" ("));
        let base = numbered.filter(|(_, n)| number(n)).map_or(name, |(base, _)| base);
        let next = self.next.entry(base.to_string()).or_insert(2);
        loop {
            let name = format!("{base} ({next})");
            *next += 1;
            if self.taken.insert(name.clone()) {
                entity.components.insert("EntityName".into(), json!(name));
                return;
            }
        }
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
    let set: HashSet<Id> = ids.iter().copied().collect();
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

/// Deletes the selected entities with everything under them, and the
/// selected folder. Says how many went that weren't selected.
pub fn delete(level: &mut Level) -> Option<String> {
    let ids = level.selection.ids().to_vec();
    let folder = level.selection.folder();
    let name = folder.and_then(|id| folders::all(&level.doc).remove(&id));
    let what = name.map_or_else(|| describe(&level.doc, &ids), |f| f.name);
    let before = level.doc.len();
    level.doc.edit(format!("Delete {what}"), |tx| {
        tx.despawn(&ids);
        if let Some(folder) = folder {
            folders::remove_all(tx, folder);
        }
    });
    level.selection.clear();
    let more = (before - level.doc.len()).saturating_sub(ids.len());
    let under = if ids.len() == 1 { "it" } else { "them" };
    (more > 0).then(|| format!("Deleted {what} and {more} under {under}"))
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

/// Adds the entities of clipboard text `text`, under `parent` or in the
/// list after what is selected; whether it held any.
pub fn paste(level: &mut Level, catalog: &Catalog, text: &str, parent: Option<Id>) -> bool {
    let Ok(mut value) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    let ids = level.selection.ids().to_vec();
    if component_text(text).is_some() || components::read_fields(text).is_some() {
        return paste_values(level, catalog, &ids, text);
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
    let into = parent.map_or(Where::AfterSelection, Where::Under);
    let made = insert(level, catalog, "Paste", list, into, home);
    !made.is_empty()
}

/// Component `name` of `id` as text for the clipboard.
pub fn copy_component(doc: &Document, id: Id, name: &str) -> Option<String> {
    let value = transform::whole(doc, id, name)?;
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

/// Gives `ids` the component or the fields that clipboard text `text`
/// holds; whether it held any and there was somebody to get them.
pub fn paste_values(level: &mut Level, catalog: &Catalog, ids: &[Id], text: &str) -> bool {
    if let Some(fields) = components::read_fields(text) {
        return components::paste_fields(level, catalog, ids, &fields) > 0;
    }
    let Some((name, value)) = component_text(text) else {
        return false;
    };
    level.doc.edit(format!("Paste {}", words(&name)), |tx| {
        for &id in ids {
            match name.as_str() {
                "Transform2D" => transform::place_2d(tx, id, &transform::read_2d(&value)),
                "Transform3D" => transform::place_3d(tx, id, &transform::read_3d(&value)),
                _ => tx.set(id, &name, value.clone()),
            }
            tx.update(id, |entity| entity.set_removed(&name, false));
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
            let given = components::is_given(tx.doc(), id, name);
            let there = tx.doc().component(id, name).cloned();
            // What an instance has from its prefab only is left out of it.
            let from_prefab = given && components::has(tx.doc(), id, name);
            let there = there.or(from_prefab.then_some(Value::Null));
            match (on, there, kept) {
                (true, there, Some(value)) => tx.update(id, |entity| {
                    forget_off(entity, name);
                    entity.set_removed(name, false);
                    if there.is_none() && !(given && value.is_null()) {
                        entity.components.insert(name.to_string(), value);
                    }
                }),
                (false, Some(value), _) => tx.update(id, |entity| {
                    entity.components.remove(name);
                    if given {
                        entity.set_removed(name, true);
                    }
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

/// Gives `ids` component `name` as a new one is, and what comes along with
/// it, where they don't have it yet.
pub fn add_component(level: &mut Level, catalog: &Catalog, ids: &[Id], name: &str) {
    let mut new = Vec::new();
    for &id in ids {
        for name in about::with(name).iter().copied().chain([name]) {
            if !components::has(&level.doc, id, name) {
                new.push((id, name, new_component(level, catalog, id, name)));
            }
        }
    }
    level.doc.edit(format!("Add {}", about::title(name)), |tx| {
        for (id, name, value) in new {
            // One of its prefab that was left out is there again as it was.
            if !components::is_given(tx.doc(), id, name) {
                tx.set(id, name, value);
            }
            tx.update(id, |entity| {
                forget_off(entity, name);
                entity.set_removed(name, false);
            });
        }
    });
}

/// What component `name` starts as on `id`: as large as what that shows.
pub fn new_component(level: &Level, catalog: &Catalog, id: Id, name: &str) -> Value {
    if name == "PathFollower" {
        return crate::tools::path::follower(catalog, &level.doc, id);
    }
    let mut value = catalog.new_value(name);
    if let Some(mut fitted) = crate::fit::fitted(level, id, name, &value, crate::fit::As::Best) {
        thicken(&mut fitted);
        return fitted;
    }
    let known = catalog.get(name);
    if value.is_null() && known.is_none_or(|c| c.default.is_none()) {
        // One without fields is nothing but its name.
        let bare = known
            .and_then(|c| c.schema.as_ref())
            .is_some_and(|s| s["type"] == "null");
        return if bare { Value::Null } else { json!({}) };
    }
    let (size, model) = size_of(level, id);
    let size = size_for(level, id, name, size);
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
    // A material has a file too, but not a model.
    let model = model.filter(|_| !name.contains("Material"));
    crate::fields::fit(&mut value, size, model.as_deref());
    if name == "Collider3D" {
        thicken(&mut value);
    }
    value
}

/// The ground: some depth under it, or things fall through.
pub fn thicken(collider: &mut Value) {
    let tall = collider.pointer_mut("/shape/Cuboid/size/1");
    let Some(tall) = tall.filter(|tall| tall.as_f64().is_some_and(|y| y < 0.05)) else {
        return;
    };
    *tall = json!(0.5);
    let above = collider.pointer("/offset/1").and_then(Value::as_f64).unwrap_or(0.0);
    if let Some(offset) = collider.get_mut("offset").and_then(|o| o.get_mut(1)) {
        *offset = json!(above - 0.25);
    }
}

/// How large what `id` shows is in the world, and its model if it has one.
pub fn size_of(level: &Level, id: Id) -> ([f32; 3], Option<String>) {
    let solid = transform::has(&level.doc, id, "Transform3D");
    let model = transform::whole(&level.doc, id, "Model");
    let model = model.and_then(|m| m.get("mesh")?.as_str().map(str::to_string));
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

/// `size`, how large `id` is in the world, as the sizes in its component
/// `name` count: the physics makes a body as large as its transform's scale.
pub fn size_for(level: &Level, id: Id, name: &str, size: [f32; 3]) -> [f32; 3] {
    let scale = match name {
        "Collider" => transform::world_2d(&level.doc, id).map(|t| t.scale.extend(1.0)),
        "Collider3D" | "Character3D" => transform::world_3d(&level.doc, id).map(|t| t.scale),
        _ => None,
    };
    let scale = scale.unwrap_or(Vec3::ONE).abs().to_array();
    let neat = |side: f32| (side * 1000.0).round() / 1000.0;
    std::array::from_fn(|i| {
        if scale[i] > 1e-6 {
            neat(size[i] / scale[i])
        } else {
            size[i]
        }
    })
}

/// Puts `id`, which hangs off `parent`, exactly where that is.
pub fn place_like(level: &mut Level, id: Id, parent: Id) {
    let doc = &level.doc;
    let (flat, solid) = (transform::world_2d(doc, parent), transform::world_3d(doc, parent));
    level.doc.edit("Move", |tx| {
        if let (Some(mut at), Some(own)) = (flat, transform::world_2d(tx.doc(), id)) {
            at.scale = own.scale;
            transform::place_2d(tx, id, &at);
        }
        if let (Some(mut at), Some(own)) = (solid, transform::world_3d(tx.doc(), id)) {
            at.scale = own.scale;
            transform::place_3d(tx, id, &at);
        }
    });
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

/// Copies the selected entities in place, after them in the list.
pub fn duplicate(level: &mut Level, catalog: &Catalog) {
    let ids = topmost(&level.doc, level.selection.ids());
    let last: HashSet<Id> = ids.into_iter().collect();
    let last = level.doc.ids().iter().rev().find(|id| last.contains(id)).copied();
    let list = with_children(&level.doc, level.selection.ids());
    let list = list
        .into_iter()
        .filter_map(|id| Some((id, (**level.doc.entity(id)?).clone())))
        .collect();
    if let Some(last) = last {
        insert(level, catalog, "Duplicate", list, Where::After(last), true);
    }
}

/// Where copies go in the hierarchy.
#[derive(Debug, Clone, Copy)]
enum Where {
    /// In the folder of what is selected, after it.
    AfterSelection,
    /// Beside their originals, after this one.
    After(Id),
    Under(Id),
}

/// Adds copies of `list` under new ids, with the links among them kept,
/// and selects the ones nothing of the list is above. At `home`, in the
/// level they come from, they also keep their links to its other entities.
fn insert(
    level: &mut Level,
    catalog: &Catalog,
    verb: &str,
    list: Vec<(Id, Entity)>,
    into: Where,
    home: bool,
) -> Vec<Id> {
    let Some((_, first)) = list.first() else {
        return Vec::new();
    };
    let label = match list.len() {
        1 => format!("{verb} {}", first.label()),
        n => format!("{verb} {n} entities"),
    };
    let there: HashSet<Id> = list.iter().map(|(id, _)| *id).collect();
    let tops: Vec<Id> = list
        .iter()
        .filter(|(_, e)| e.parent().is_none_or(|up| !there.contains(&up)))
        .map(|(id, _)| *id)
        .collect();
    let mut names = Names::of(&level.doc);
    let beside = arrange::after_selection(&level.doc, &level.selection);
    let made: Vec<Id> = level.doc.edit(label, |tx| {
        let mut new = HashMap::new();
        for (old, mut entity) in list {
            names.give(&mut entity);
            // The engine makes the list of children from the links.
            entity.components.remove("Children");
            new.insert(old, tx.spawn(entity));
        }
        let copies: HashSet<Id> = new.values().copied().collect();
        for &id in &copies {
            relink(tx, catalog, id, &new, &copies, home);
        }
        let made: Vec<Id> = tops.iter().filter_map(|id| new.get(id).copied()).collect();
        let spot = match into {
            Where::AfterSelection => beside.1,
            Where::After(id) => Spot::After(id),
            Where::Under(id) => Spot::After(tx.doc().tree().children(id).last().copied().unwrap_or(id)),
        };
        for &id in &made {
            if let Where::Under(parent) = into {
                transform::set_parent(tx, id, Some(parent));
            }
            let attached = arrange::parent(tx.doc(), id).is_some();
            match into {
                Where::After(_) => {}
                _ if attached => folders::put(tx, id, None),
                _ => folders::put(tx, id, beside.0),
            }
        }
        tx.place(&made, spot);
        made
    });
    level.selection.set(made.iter().copied());
    made
}

/// Points the entity references of `id` at the copies in `new`. At `home`
/// those to other entities stay; elsewhere they name nobody, and links to
/// parents are cut.
fn relink(tx: &mut Tx, catalog: &Catalog, id: Id, new: &HashMap<Id, Id>, copies: &HashSet<Id>, home: bool) {
    let Some(entity) = tx.doc().entity(id).cloned() else {
        return;
    };
    // A copy may have got the very id of something that is gone.
    let stays = |id: Id| home && !copies.contains(&id) && tx.doc().entity(id).is_some();
    let to = |old: Id| new.get(&old).copied().or_else(|| stays(old).then_some(old));
    let mut changed = Vec::new();
    for (name, value) in &entity.components {
        let mut value = value.clone();
        if LINKS.contains(&name.as_str()) {
            match value.get("to").and_then(|link| pointed(link, &to)) {
                Some(link) => value["to"] = link,
                None => {
                    changed.push((name, None));
                    continue;
                }
            }
        } else if let Some(schema) = catalog.get(name).and_then(|c| c.schema.as_ref()) {
            replace_entities(schema, &mut value, &to);
        }
        changed.push((name, Some(value)));
    }
    for (name, value) in changed {
        match value {
            Some(value) => tx.set(id, name, value),
            None => tx.remove(id, name),
        }
    }
}

/// `reference` to the entity that `to` gives for the one it names: an id,
/// or for a part of a prefab's instance the instance's with the part's
/// name, `"12/3"`. `None` if it is to name nobody.
fn pointed(reference: &Value, to: &dyn Fn(Id) -> Option<Id>) -> Option<Value> {
    if let Some(id) = reference.as_u64() {
        return to(id).map(|id| json!(id));
    }
    let (id, part) = reference.as_str()?.split_once('/')?;
    let id = to(id.parse().ok()?)?;
    Some(json!(format!("{id}/{part}")))
}

/// Has each entity `value` names be the one that `to` gives for it, or
/// nobody.
fn replace_entities(schema: &Value, value: &mut Value, to: &dyn Fn(Id) -> Option<Id>) {
    repoint(schema, value, &|reference| pointed(reference, to));
}

/// The same for all of `entity`, with references as they are written: `12`,
/// or `"12/3"` for a part of an instance. A link to a parent that would be
/// nobody goes.
pub fn repoint_all(catalog: &Catalog, entity: &mut Entity, to: &dyn Fn(&Value) -> Option<Value>) {
    entity.components.retain(|name, value| {
        if LINKS.contains(&name.as_str()) {
            let link = value.get("to").and_then(to);
            let stays = link.is_some();
            if let Some(link) = link {
                value["to"] = link;
            }
            return stays;
        }
        if let Some(schema) = catalog.get(name).and_then(|c| c.schema.as_ref()) {
            repoint(schema, value, to);
        }
        true
    });
}

/// What a field that names nobody has.
pub fn nobody() -> Value {
    json!(ponko::prelude::Entity::NOBODY.to_bits())
}

/// Has each reference to an entity in `value` be what `to` gives for it, or
/// nobody.
pub fn repoint(schema: &Value, value: &mut Value, to: &dyn Fn(&Value) -> Option<Value>) {
    if schema["format"] == "entity" {
        if (value.is_u64() || value.is_string()) && *value != nobody() {
            *value = to(value).unwrap_or_else(nobody);
        }
        return;
    }
    if let Some(options) = schema["anyOf"].as_array() {
        // Only one of them is what it is: done twice, a copy would be taken
        // for an original.
        let is = options.iter().find(|option| accepts(option, value));
        let before = value.clone();
        for option in is.map_or(&options[..], std::slice::from_ref) {
            repoint(option, value, to);
            if *value != before {
                break;
            }
        }
        return;
    }
    match value {
        Value::Object(map) => {
            for (key, item) in map {
                let field = &schema["properties"][key.as_str()];
                let field = if field.is_null() {
                    &schema["additionalProperties"]
                } else {
                    field
                };
                repoint(field, item, to);
            }
        }
        Value::Array(items) => {
            for (i, item) in items.iter_mut().enumerate() {
                let own = &schema["prefixItems"][i];
                repoint(if own.is_null() { &schema["items"] } else { own }, item, to);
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

/// The icon of an entity, from what it shows.
pub fn icon(entity: &Entity) -> (&'static str, Look) {
    use crate::icons as i;
    let has = |name: &str| entity.has(name);
    let solid = || if has("Transform3D") { Look::Solid } else { Look::Flat };
    let light = entity.components.keys().any(|k| k.contains("Light"));
    let particles = entity.components.keys().any(|k| k.contains("Particle"));
    if entity.prefab().is_some() {
        (i::PACKAGE, Look::Group)
    } else if light {
        (i::LIGHTBULB, Look::Light)
    } else if has("Character2D") || has("Character3D") {
        (i::PERSON, solid())
    } else if has("Model") || has("SkinnedModel") {
        (i::CUBE, Look::Solid)
    } else if has("Sprite") {
        (i::IMAGE, Look::Flat)
    } else if has("Text2D") || has("Text3D") {
        (i::TEXT_T, solid())
    } else if has("Path") {
        (i::PATH, Look::Group)
    } else if has("TileMapFile") {
        (i::GRID_NINE, Look::Flat)
    } else if has(crate::blocks::NAME) {
        (i::WALL, Look::Solid)
    } else if has("TerrainFile") {
        (i::MOUNTAINS, Look::Solid)
    } else if has("ScatterFile") {
        (i::TREE, Look::Solid)
    } else if has("Water") {
        (i::WAVES, Look::Solid)
    } else if has("Grass") {
        (i::FLOWER, Look::Solid)
    } else if particles {
        (i::SPARKLE, solid())
    } else if entity
        .components
        .keys()
        .any(|k| k.contains("Sound") || k.contains("Audio"))
    {
        (i::SPEAKER_HIGH, Look::Group)
    } else if let Some(trigger) = ["Collider", "Collider3D"].iter().find_map(|name| entity.get(name)) {
        // Nothing to see, but things bump into it or set it off.
        let sensor = trigger.get("sensor").and_then(Value::as_bool).unwrap_or(false);
        (if sensor { i::SELECTION } else { i::BOUNDING_BOX }, solid())
    } else {
        // What it is for, by the first of its components that says so.
        let known = about::ALL
            .iter()
            .find(|a| has(a.name) && !a.name.starts_with("Transform"));
        let own = entity
            .components
            .keys()
            .any(|name| about::of(name).is_none() && !internal(name));
        match known {
            Some(about) => (about::icon(about.name, false), solid()),
            None if own => (i::GAME_CONTROLLER, Look::Group),
            None => (i::CIRCLE_DASHED, Look::Group),
        }
    }
}

fn internal(component: &str) -> bool {
    crate::schema::INTERNAL.contains(&component)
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

/// The component of new water that is as `desc` says.
pub fn water(desc: ponko::water::WaterDesc) -> Value {
    serde_json::to_value(ponko::water::Water::new(desc)).unwrap_or_default()
}

/// A sea with waves that suit a small coast, whose bottom is out of sight
/// `deep` metres down.
pub fn sea(deep: f32) -> Value {
    let sea = ponko::water::WaterDesc::sea(0.0, Vec2::new(0.8, 0.5), 0.5);
    water(sea.with_bottom_shows(deep))
}

fn still(river: bool) -> Value {
    use ponko::water::WaterDesc;
    water(if river {
        WaterDesc::river(Vec2::ZERO, Vec2::new(8.0, 60.0), 0.0, Vec2::new(0.0, 1.5))
    } else {
        WaterDesc::lake(Vec2::ZERO, Vec2::splat(30.0), 0.0)
    })
}

macro_rules! part {
    () => {
        Value::Null
    };
    ($part:tt) => {
        json!($part)
    };
}

macro_rules! presets {
    ($($order:literal $group:literal $name:literal $icon:ident $kind:expr => $components:tt $(with $part:tt)?;)*) => {
        $(inventory::submit! {
            Preset {
                name: $name,
                icon: crate::icons::$icon,
                group: $group,
                kind: $kind,
                order: $order,
                components: || json!($components),
                part: || part!($($part)?),
            }
        })*
    };
}

presets! {
    0 "Shapes" "Square" SQUARE Some(Kind::Flat) => { "Sprite": { "texture": "shape:square" } };
    1 "Shapes" "Circle" CIRCLE Some(Kind::Flat) => { "Sprite": { "texture": "shape:circle" } };
    2 "Shapes" "Triangle" TRIANGLE Some(Kind::Flat) => { "Sprite": { "texture": "shape:triangle" } };
    0 "Shapes" "Cube" CUBE Some(Kind::Solid) => { "Model": { "mesh": "shape:cube" } };
    1 "Shapes" "Sphere" SPHERE Some(Kind::Solid) => { "Model": { "mesh": "shape:sphere" } };
    2 "Shapes" "Plane" SQUARE_HALF Some(Kind::Solid) => { "Model": { "mesh": "shape:plane" } };
    3 "Shapes" "Cylinder" CYLINDER Some(Kind::Solid) => { "Model": { "mesh": "shape:cylinder" } };
    4 "Shapes" "Cone" TRIANGLE Some(Kind::Solid) => { "Model": { "mesh": "shape:cone" } };
    5 "Shapes" "Capsule" CYLINDER Some(Kind::Solid) => { "Model": { "mesh": "shape:capsule" } };
    6 "Shapes" "Ring" CIRCLE Some(Kind::Solid) => { "Model": { "mesh": "shape:torus" } };
    // As large as the pictures of shapes are: 128 pixels, and the scale makes
    // both smaller.
    3 "Shapes" "Tilemap" GRID_NINE Some(Kind::Flat) => { "TileMapFile": { "path": "" } };
    7 "Shapes" "Block Map" WALL Some(Kind::Solid) => { "BlockMap": {} };
    10 "Physics" "Solid Ground" BOUNDING_BOX Some(Kind::Flat) => {
        "Transform2D": { "scale": [6.0, 0.5] },
        "Sprite": { "texture": "shape:square" },
        "Collider": { "shape": { "Rect": { "size": [128.0, 128.0] } } },
    };
    11 "Physics" "Falling Box" GAUGE Some(Kind::Flat) => {
        "Transform2D": { "scale": [0.5, 0.5] },
        "Sprite": { "texture": "shape:square" },
        "RigidBody": {},
        "Collider": { "shape": { "Rect": { "size": [128.0, 128.0] } } },
    };
    12 "Physics" "Character" PERSON Some(Kind::Flat) => {
        "Transform2D": { "scale": [0.25, 0.375] },
        "Sprite": { "texture": "shape:square", "color": { "r": 0.4, "g": 0.75, "b": 1.0, "a": 1.0 } },
        "Character2D": {},
        "Collider": { "shape": { "Rect": { "size": [128.0, 128.0] } } },
    };
    13 "Physics" "Trigger Area" SELECTION Some(Kind::Flat) => {
        "Collider": { "shape": { "Rect": { "size": [96.0, 96.0] } }, "sensor": true },
    };
    10 "Physics" "Solid Ground" BOUNDING_BOX Some(Kind::Solid) => {
        "Transform3D": { "position": [0.0, -0.25, 0.0], "scale": [12.0, 0.5, 12.0] },
        "Model": { "mesh": "shape:cube" },
        "Collider3D": { "shape": { "Cuboid": { "size": [1.0, 1.0, 1.0] } } },
    };
    11 "Physics" "Falling Box" GAUGE Some(Kind::Solid) => {
        "Transform3D": { "position": [0.0, 3.0, 0.0] },
        "Model": { "mesh": "shape:cube" },
        "RigidBody3D": {},
        "Collider3D": { "shape": { "Cuboid": { "size": [1.0, 1.0, 1.0] } } },
    };
    12 "Physics" "Character" PERSON Some(Kind::Solid) => { "Character3D": {} } with {
        "EntityName": "Body",
        "Transform3D": { "position": [0.0, 0.9, 0.0], "scale": [0.6, 0.9, 0.6] },
        "Model": { "mesh": "shape:capsule" },
    };
    13 "Physics" "Trigger Area" SELECTION Some(Kind::Solid) => {
        "Transform3D": { "position": [0.0, 1.0, 0.0] },
        "Collider3D": { "shape": { "Cuboid": { "size": [3.0, 2.0, 3.0] } }, "sensor": true },
    };
    14 "Movement" "Camera Area" FRAME_CORNERS Some(Kind::Flat) => { "CameraArea2D": { "size": [640.0, 360.0] } };
    15 "Movement" "Door for Agents" DOOR_OPEN Some(Kind::Flat) => {
        "NavLink2D": { "from": [0.0, 0.0], "to": [96.0, 0.0], "seconds": 0.0 },
    };
    16 "Movement" "Path" PATH None => { "Path": { "points": [[0.0, 0.0, 0.0]] } };
    20 "Light" "Point Light" LIGHTBULB Some(Kind::Flat) => { "PointLight2D": {} };
    21 "Light" "Spot Light" LIGHTBULB Some(Kind::Flat) => { "SpotLight2D": {} };
    20 "Light" "Point Light" LIGHTBULB Some(Kind::Solid) => { "PointLight3D": {} };
    21 "Light" "Spot Light" LIGHTBULB Some(Kind::Solid) => { "SpotLight3D": {} };
    30 "Effects" "Particles" SPARKLE Some(Kind::Flat) => { "ParticleEmitter2D": {} };
    30 "Effects" "Particles" SPARKLE Some(Kind::Solid) => {
        "ParticleEmitter3D": crate::effects::gallery::spray(true),
    };
    31 "Effects" "Grass" FLOWER Some(Kind::Solid) => { "Grass": {} };
    32 "Effects" "Sea" WAVES Some(Kind::Solid) => { "Water": sea(10.0) };
    33 "Effects" "Lake" WAVES Some(Kind::Solid) => { "Water": still(false) };
    34 "Effects" "River" WAVES Some(Kind::Solid) => { "Water": still(true) };
    35 "Text and sound" "Text" TEXT_T Some(Kind::Flat) => { "Text2D": { "text": "Text", "size": 48.0 } };
    35 "Text and sound" "Text" TEXT_T Some(Kind::Solid) => { "Text3D": { "text": "Text" } };
    36 "Text and sound" "Sound" SPEAKER_HIGH Some(Kind::Flat) => { "AudioSource2D": { "looping": true } };
    36 "Text and sound" "Sound" SPEAKER_HIGH Some(Kind::Solid) => { "AudioSource3D": { "looping": true } };
    37 "Text and sound" "Sound Room" WAVEFORM Some(Kind::Flat) => {
        "SoundRoom": { "size": [600.0, 400.0, 1.0], "echo": "Stone" },
    };
    37 "Text and sound" "Sound Room" WAVEFORM Some(Kind::Solid) => {
        "Transform3D": { "position": [0.0, 1.5, 0.0] },
        "SoundRoom": { "size": [6.0, 3.0, 6.0], "echo": "Stone" },
    };
    40 "Other" "Empty" CIRCLE_DASHED None => {};
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engine_takes_every_new_component() {
        use ponko::prelude::{Game, Vec2, Vec3};
        use ponko::reflect::WorldReflect as _;
        let mut catalog = Catalog::default();
        catalog.add(&crate::stage::components(), false);
        let mut level = Level::new("a.json", std::path::Path::new("a.json"), Document::new());
        let entity = Entity::new(json!({ "Transform2D": {}, "Transform3D": {} }));
        let id = level.doc.edit("Add", |tx| tx.spawn(entity));
        let game = Game::new("Test", 1, 1).physics(Vec2::ZERO).physics3d(Vec3::ZERO);
        let mut world = game.run_headless(0);
        let mut refused = Vec::new();
        for component in catalog.iter() {
            let name = component.name.as_str();
            let value = new_component(&level, &catalog, id, name);
            let entity = world.spawn((ponko::d3::Transform::default(),));
            // Which file, the person chooses, and a game loads it first.
            let file = |why: &str| why.contains("isn't loaded") || why.contains("a file in assets/");
            let done = world.set_json(entity, name, value).map_err(|e| e.to_string());
            if let Some(why) = done.err().filter(|why| !file(why)) {
                refused.push(format!("{name}: {why}"));
            }
        }
        assert_eq!(refused, Vec::<String>::new());
    }

    #[test]
    fn copies_keep_their_links_among_each_other() {
        let mut catalog = Catalog::default();
        let schema = json!({ "properties": { "target": { "anyOf": [{ "type": "integer", "format": "entity" }, { "type": "null" }] } } });
        catalog.add(&json!({ "components": [{ "name": "Chase", "schema": schema }] }), true);
        let mut doc = Document::new();
        let (cart, wheel) = doc.edit("Add", |tx| {
            let cart = tx.spawn(Entity::new(json!({ "EntityName": "Cart", "Transform2D": {} })));
            let wheel = json!({ "Transform2D": {}, "Attached": { "to": cart }, "Chase": { "target": cart } });
            (cart, tx.spawn(Entity::new(wheel)))
        });
        let new: HashMap<Id, Id> = doc.edit("Copy", |tx| {
            let new = HashMap::from([cart, wheel].map(|old| {
                let entity = (**tx.doc().entity(old).unwrap()).clone();
                (old, tx.spawn(entity))
            }));
            for id in new.values() {
                relink(tx, &catalog, *id, &new, &new.values().copied().collect(), true);
            }
            new
        });
        let copy = doc.entity(new[&wheel]).unwrap();
        assert_eq!(copy.parent(), Some(new[&cart]));
        assert_eq!(copy.get("Chase").unwrap()["target"], json!(new[&cart]));
        assert_eq!(topmost(&doc, &[new[&wheel], new[&cart], cart]), [new[&cart], cart]);
        let mut twin = Entity::new(json!({ "EntityName": "Cart" }));
        Names::of(&doc).give(&mut twin);
        assert_eq!(twin.label(), "Cart (2)");
    }

    #[test]
    fn copies_of_what_hangs_off_a_part_hang_off_the_same_part() {
        let schema = json!({ "type": "object", "properties": {
            "by_name": { "type": "object", "additionalProperties": { "type": "integer", "format": "entity" } },
            "pair": { "type": "array", "prefixItems": [{ "type": "integer", "format": "entity" }, { "type": "integer" }] },
        } });
        let mut catalog = Catalog::default();
        catalog.add(&json!({ "components": [{ "name": "Knows", "schema": schema }] }), true);
        let mut level = level("a.json", &[json!({ "Transform2D": at(5.0) })]);
        let crab = level.doc.ids()[0];
        let lamp = level.doc.edit("Lamp", |tx| {
            tx.update(crab, |e| drop(e.extra.insert("prefab".into(), json!("crab.json"))));
            let part = format!("{crab}/3");
            tx.spawn(Entity::new(json!({
                "Attached": { "to": part, "offset": [0.0, 4.0] },
                "Knows": { "by_name": { "home": crab, "claw": part }, "pair": [crab, crab] },
            })))
        });
        assert_eq!(level.doc.tree().children(crab), [lamp]);
        // Alone it stays on that part.
        level.selection.set([lamp]);
        duplicate(&mut level, &catalog);
        let alone = level.selection.primary().unwrap();
        assert_ne!(alone, lamp);
        assert_eq!(
            level.doc.entity(alone).unwrap().components,
            level.doc.entity(lamp).unwrap().components
        );
        // With the crab it goes to the new one's.
        level.selection.set([crab]);
        let text = copy(&level).unwrap();
        paste(&mut level, &catalog, &text, None);
        let new = level.selection.primary().unwrap();
        let children = level.doc.tree().children(new).to_vec();
        assert_eq!(children.len(), 2);
        let entity = level.doc.entity(children[0]).unwrap();
        assert_eq!(entity.get("Attached").unwrap()["to"], json!(format!("{new}/3")));
        assert_eq!(
            entity.get("Knows").unwrap(),
            &json!({ "by_name": { "home": new, "claw": format!("{new}/3") }, "pair": [new, crab] })
        );
        // In another level there is no such crab.
        level.selection.set([lamp]);
        let text = copy(&level).unwrap();
        let mut other = super::tests::level("b.json", &[json!({ "Transform2D": at(0.0) })]);
        paste(&mut other, &catalog, &text, None);
        let entity = other.doc.entity(other.selection.primary().unwrap()).unwrap();
        assert!(!entity.has("Attached"));
        assert_eq!(
            entity.get("Knows").unwrap()["pair"][0],
            json!(ponko::prelude::Entity::NOBODY.to_bits())
        );
    }

    fn level(path: &str, list: &[Value]) -> Level {
        let mut level = Level::new(path, std::path::Path::new(path), Document::new());
        level.doc.edit("Add", |tx| {
            for entity in list {
                tx.spawn(Entity::new(entity.clone()));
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
        assert!(paste(&mut b, &catalog, &text, None));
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

        assert!(paste(&mut a, &catalog, &text, None));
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
        arrange::group(&mut car);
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
            tx.spawn(entity);
        });
        level.selection.set([level.doc.ids()[0]]);
        let text = copy(&level).unwrap();
        assert!(paste(&mut level, &Catalog::default(), &text, None));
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
        add_component(&mut level, &catalog, &ids, "RigidBody");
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
