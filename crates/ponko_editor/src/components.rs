//! The components of entities as the inspector shows them, with what an
//! instance has from its prefab, and every change to them: to one entity or
//! to many, all or none.

use std::borrow::Cow;
use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::about::title;
use crate::document::{Document, Entity, Id, Tx, words};
use crate::entities;
use crate::fields::differs;
use crate::level::Level;
use crate::many::{self, Began, Change, How};
use crate::schema::{Catalog, INTERNAL};
use crate::transform;

/// The components of `entity`, those from its prefab too, without the ones
/// the editor keeps for itself.
pub fn names(doc: &Document, id: Id) -> impl Iterator<Item = &str> {
    let entity = doc.entity(id);
    let own = entity.into_iter().flat_map(|e| e.components.keys());
    let given = doc.given(id).into_iter().flat_map(Map::keys);
    let given = given.filter(move |name| entity.is_some_and(|e| !e.has(name) && !e.is_removed(name)));
    let names = own.chain(given).map(String::as_str);
    names.filter(|name| !INTERNAL.contains(name))
}

/// Whether `id` has component `name`, itself or from its prefab.
pub fn has(doc: &Document, id: Id, name: &str) -> bool {
    transform::has(doc, id, name)
}

/// Whether component `name` of `id` comes from its prefab.
pub fn is_given(doc: &Document, id: Id, name: &str) -> bool {
    doc.given(id).is_some_and(|given| given.contains_key(name))
}

/// The place of something attached, in the world or from its parent, and of
/// a link to a prefab; `None` for other components, and where the component
/// itself says it.
fn place(doc: &Document, id: Id, name: &str, world: bool) -> Option<Value> {
    let link = || transform::of_link(doc, id, name);
    match name {
        "Transform2D" if world => transform::world_2d(doc, id).map(|at| transform::write_2d(&at)),
        "Transform3D" if world => transform::world_3d(doc, id).map(|at| transform::write_3d(&at)),
        "Transform2D" => transform::local_2d(doc, id)
            .map(|at| transform::write_2d(&at))
            .or_else(link),
        "Transform3D" => transform::local_3d(doc, id)
            .map(|at| transform::write_3d(&at))
            .or_else(link),
        _ => None,
    }
}

/// The whole value of a component: what the files say over what is usual.
pub fn value(catalog: &Catalog, doc: &Document, id: Id, name: &str, world: bool) -> Value {
    place(doc, id, name, world).unwrap_or_else(|| {
        let saved = transform::whole(doc, id, name).unwrap_or(Cow::Owned(Value::Null));
        catalog.filled(name, &saved)
    })
}

/// The same with what the engine makes of the rest, for one that is drawn.
pub fn drawn(catalog: &Catalog, level: &mut Level, id: Id, name: &str, world: bool) -> Value {
    if let Some(place) = place(&level.doc, id, name, world) {
        return place;
    }
    let saved = transform::whole(&level.doc, id, name).map_or(Value::Null, Cow::into_owned);
    if saved.is_null() && catalog.get(name).is_some_and(|c| c.default.is_none()) {
        return saved;
    }
    let (_, _, stage) = level.parts();
    // In place of a prefab that is missing something else is drawn.
    let stage = stage.filter(|stage| stage.problem(id, "prefab").is_none());
    match stage.and_then(|stage| stage.value(id, name)) {
        Some(whole) => over(whole, &saved),
        None => catalog.filled(name, &saved),
    }
}

/// What a component is where nobody changed it: the default, and for an
/// instance what its prefab says.
pub fn base(catalog: &Catalog, doc: &Document, id: Id, name: &str) -> Option<Value> {
    let usual = catalog.get(name).and_then(|c| c.default.clone());
    match doc.given(id).and_then(|given| given.get(name)) {
        Some(given) => Some(over(usual.unwrap_or(Value::Null), given)),
        None => usual,
    }
}

/// `top` over `base`, field by field.
pub fn over(mut base: Value, top: &Value) -> Value {
    match (&mut base, top) {
        // Another shape than there was: nothing of the old one is left.
        (Value::Object(old), Value::Object(top)) if top.len() == 1 && old.len() == 1 && old.keys().ne(top.keys()) => {
            return Value::Object(top.clone());
        }
        (Value::Object(base), Value::Object(top)) => {
            for (key, value) in top {
                let merged = match base.remove(key) {
                    Some(below) => over(below, value),
                    None => value.clone(),
                };
                base.insert(key.clone(), merged);
            }
        }
        (_, Value::Null) => {}
        (base, top) => *base = top.clone(),
    }
    base
}

/// Which component is changed, of whom, and how what is typed counts.
pub struct Edit<'a> {
    pub catalog: &'a Catalog,
    pub ids: &'a [Id],
    pub name: &'a str,
    /// The entity whose value is shown, and all of that.
    pub shown: Option<(Id, &'a Value)>,
    /// Transforms are meant in the world, not from the parent.
    pub world: bool,
    /// Edits with the same key are one step to undo.
    pub key: u64,
    pub label: String,
}

impl Edit<'_> {
    /// Makes `changes` in all of them.
    ///
    /// # Errors
    /// Says who can't have it, and why. Then nothing is changed, and what
    /// this step changed before is taken back.
    pub fn make(&self, level: &mut Level, changes: &[Change], began: &mut Began) -> Result<(), (Id, String)> {
        let Self { name, world, .. } = *self;
        let is_place = name.starts_with("Transform");
        let mut ids = Cow::Borrowed(self.ids);
        if is_place && ids.len() > 1 {
            if changes.iter().any(|change| change.how.is_relative()) {
                // What hangs off something that moves goes along anyway.
                ids = Cow::Owned(entities::topmost(&level.doc, &ids));
            } else {
                // Parents first: their children are placed as seen from them.
                let mut by_depth: Vec<(usize, Id)> = ids.iter().map(|&id| (depth(&level.doc, id), id)).collect();
                if by_depth.iter().any(|(depth, _)| *depth > 0) {
                    by_depth.sort_by_key(|(depth, _)| *depth);
                    ids = Cow::Owned(by_depth.into_iter().map(|(_, id)| id).collect());
                }
            }
        }
        let doc = &level.doc;
        let mut values: Vec<(Id, Value)> = Vec::with_capacity(ids.len());
        for &id in &*ids {
            let own = || doc.component(id, name).cloned();
            let mut now = place(doc, id, name, world).or_else(own).unwrap_or(Value::Null);
            let lacks = |change: &Change| many::get(&now, &change.path).is_none_or(Value::is_null);
            if changes.iter().any(lacks) {
                let whole = match self.shown {
                    Some((shown, whole)) if shown == id => Cow::Borrowed(whole),
                    _ => Cow::Owned(value(self.catalog, doc, id, name, world)),
                };
                let below = doc.given(id).and_then(|given| given.get(name)).unwrap_or(&Value::Null);
                for change in changes {
                    many::complete(&mut now, &whole, below, &change.path);
                }
            }
            values.push((id, now));
        }
        for change in changes {
            let done = if matches!(change.how, How::Reset) {
                for (id, value) in &mut values {
                    let base = base(self.catalog, doc, *id, name);
                    let to = base.as_ref().and_then(|base| many::get(base, &change.path));
                    if let Some(slot) = many::slot(value, &change.path) {
                        slot.clone_from(to.unwrap_or(&change.to));
                    }
                }
                Ok(())
            } else {
                began.apply(change, &mut values)
            };
            if let Err(refused) = done {
                level.doc.take_back(self.key);
                return Err(refused);
            }
        }
        for (id, value) in &mut values {
            if is_given(doc, *id, name) && !is_place {
                self.leave_out_given(doc, *id, value, changes);
            }
        }
        level.doc.edit_merged(self.label.clone(), self.key, |tx| {
            for (id, value) in values {
                let given = is_given(tx.doc(), id, name);
                if given && !is_place && (value.is_null() || value.as_object().is_some_and(Map::is_empty)) {
                    tx.remove(id, name);
                } else {
                    write(tx, id, name, value, world);
                }
            }
        });
        Ok(())
    }

    /// Takes out of `value`, the change an instance makes, what `changes`
    /// made the same as in the prefab again.
    fn leave_out_given(&self, doc: &Document, id: Id, value: &mut Value, changes: &[Change]) {
        let Some(base) = base(self.catalog, doc, id, self.name) else {
            return;
        };
        for change in changes {
            // A list is one thing: it is changed as a whole.
            let field = one_field(doc.given(id).and_then(|given| given.get(self.name)), &change.path);
            let same = match (many::get(value, &field), many::get(&base, &field)) {
                (Some(now), Some(base)) => !differs(base, now),
                _ => false,
            };
            if same && field.is_empty() {
                *value = Value::Null;
            } else if same {
                many::take_out(value, &field);
            }
        }
    }
}

/// The part of `path` an instance says or leaves out as one thing, on top
/// of what the prefab gives.
fn one_field(given: Option<&Value>, path: &str) -> String {
    let is_row = |part: &&str| part.parse::<usize>().is_err();
    let one = many::one_thing(given.unwrap_or(&Value::Null), path);
    let field: Vec<&str> = path.split('.').take(one).take_while(is_row).collect();
    field.join(".")
}

fn depth(doc: &Document, id: Id) -> usize {
    let up = |id: &Id| doc.entity(*id).and_then(|e| e.parent());
    std::iter::successors(up(&id), up).take(256).count()
}

/// Sets component `name`; a transform through the entity's attachment.
fn write(tx: &mut Tx, id: Id, name: &str, value: Value, world: bool) {
    let attached = tx.doc().entity(id).is_some_and(|e| e.parent().is_some());
    match name {
        // Kept as it is otherwise: also what the editor doesn't know.
        "Transform2D" | "Transform3D" if !attached => transform::set(tx, id, name, value),
        _ if !attached => tx.set(id, name, value),
        "Transform2D" if world => transform::place_2d(tx, id, &transform::read_2d(&value)),
        "Transform3D" if world => transform::place_3d(tx, id, &transform::read_3d(&value)),
        "Transform2D" => transform::place_local_2d(tx, id, &transform::read_2d(&value)),
        "Transform3D" => transform::place_local_3d(tx, id, &transform::read_3d(&value)),
        _ => tx.set(id, name, value),
    }
}

/// Takes component `name` from `ids`; one from a prefab is left out here.
pub fn remove(level: &mut Level, ids: &[Id], name: &str) {
    level.doc.edit(format!("Remove {}", title(name)), |tx| {
        for &id in ids {
            let given = is_given(tx.doc(), id, name);
            if tx.doc().component(id, name).is_some() {
                tx.remove(id, name);
            }
            if given {
                tx.update(id, |entity| entity.set_removed(name, true));
            }
        }
    });
}

/// Has component `name` of their prefab again in `ids`.
pub fn bring_back(level: &mut Level, ids: &[Id], name: &str) {
    level.doc.edit(format!("Bring Back {}", title(name)), |tx| {
        for &id in ids {
            tx.update(id, |entity| entity.set_removed(name, false));
        }
    });
}

/// Makes component `name` of `ids` what a new one is, or their prefab says.
pub fn reset(level: &mut Level, catalog: &Catalog, ids: &[Id], name: &str, world: bool) {
    let new: Vec<(Id, Option<Value>)> = ids
        .iter()
        .map(|&id| {
            let given = is_given(&level.doc, id, name) && !name.starts_with("Transform");
            let new = || match base(catalog, &level.doc, id, name) {
                Some(base) if is_given(&level.doc, id, name) => base,
                _ => entities::new_component(level, catalog, id, name),
            };
            (id, (!given).then(new))
        })
        .collect();
    level.doc.edit(format!("Reset {}", title(name)), |tx| {
        for (id, value) in new {
            match value {
                Some(value) => write(tx, id, name, value, world),
                None if tx.doc().component(id, name).is_some() => tx.remove(id, name),
                None => {}
            }
        }
    });
}

// Single fields ------------------------------------------------------------

/// Fields taken along: of which component, where in it, and the value.
pub type Fields = Vec<(String, String, Value)>;

/// `fields` as text for the clipboard.
pub fn fields_text(fields: &Fields) -> String {
    let list: Vec<Value> = fields
        .iter()
        .map(|(component, path, value)| json!({ "component": component, "path": path, "value": value }))
        .collect();
    crate::json::write(&json!({ "format": "ponko-fields", "version": 1, "fields": list }))
}

/// The fields the text of the clipboard holds, if it holds any.
pub fn read_fields(text: &str) -> Option<Fields> {
    if !text.contains("ponko-fields") {
        return None;
    }
    let mut value: Value = serde_json::from_str(text).ok()?;
    if value["format"] != "ponko-fields" {
        return None;
    }
    let read = |field: &mut Value| {
        let text = |key: &str| field[key].as_str().map(str::to_string);
        Some((text("component")?, text("path")?, field["value"].take()))
    };
    value["fields"].as_array_mut()?.iter_mut().map(read).collect()
}

/// Sets `fields` in those of `ids` that have the component; how many of
/// them there were.
pub fn paste_fields(level: &mut Level, catalog: &Catalog, ids: &[Id], fields: &Fields) -> usize {
    let mut by_component: BTreeMap<&str, Vec<Change>> = BTreeMap::new();
    for (component, path, value) in fields {
        by_component.entry(component).or_default().push(Change {
            path: path.clone(),
            how: How::Set,
            to: value.clone(),
        });
    }
    let steps = level.doc.steps();
    let mut given = std::collections::HashSet::new();
    for (name, changes) in by_component {
        let ids: Vec<Id> = ids.iter().copied().filter(|&id| has(&level.doc, id, name)).collect();
        given.extend(ids.iter().copied());
        let edit = Edit {
            catalog,
            ids: &ids,
            name,
            shown: None,
            world: false,
            key: 0,
            label: match fields.as_slice() {
                [(_, path, _)] => format!(
                    "Paste {}",
                    words(path.rsplit('.').next().unwrap_or(path)).to_lowercase()
                ),
                many => format!("Paste {} fields", many.len()),
            },
        };
        // Values that are set are refused by nobody but the engine.
        let _ = edit.make(level, &changes, &mut Began::default());
        level.doc.seal();
    }
    if level.doc.steps() > steps {
        level.doc.join_since(steps);
    }
    given.len()
}

// What an instance changes ---------------------------------------------------

/// Something an instance has other than its prefab.
#[derive(Debug, Clone, PartialEq)]
pub struct Difference {
    /// The part it is in, by the prefab's name for it; none for the root.
    pub part: Option<String>,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq)]
pub enum What {
    /// A field: of which component, where, and what it was and is.
    Field(String, String, Value, Value),
    /// A component the prefab doesn't have.
    Added(String),
    /// One that is left out here.
    Removed(String),
    /// The whole part is left out.
    Gone,
}

/// What instance `id` has other than its prefab. Where it stands isn't
/// counted: that is what an instance is for.
pub fn differences(catalog: &Catalog, doc: &Document, id: Id) -> Vec<Difference> {
    let mut out = Vec::new();
    let (Some(entity), Some(given)) = (doc.entity(id), doc.given(id)) else {
        return out;
    };
    let mut note = |part: Option<&str>, what| {
        let part = part.map(str::to_string);
        out.push(Difference { part, what });
    };
    let between = |own: &Map<String, Value>, given: &Map<String, Value>| {
        let mut out = Vec::new();
        for (name, change) in own.iter().filter(|(name, _)| !INTERNAL.contains(&name.as_str())) {
            let Some(there) = given.get(name) else {
                out.push(What::Added(name.clone()));
                continue;
            };
            let before = catalog.filled(name, there);
            let after = over(before.clone(), change);
            for change in many::changes(&before, &after, &BTreeMap::new()) {
                let was = many::get(&before, &change.path).cloned().unwrap_or_default();
                if differs(&was, &change.to) {
                    out.push(What::Field(name.clone(), change.path, was, change.to));
                }
            }
        }
        out
    };
    for what in between(&entity.components, given) {
        let stands = |name: &str, path: &str| {
            name.starts_with("Transform") && (path.starts_with("position") || path.starts_with("rotation"))
        };
        match &what {
            What::Field(name, path, ..) if stands(name, path) => {}
            What::Added(name) if name.starts_with("Transform") => {}
            _ => note(None, what),
        }
    }
    for name in entity.removed() {
        note(None, What::Removed(name.to_string()));
    }
    let parts = entity.extra.get("parts").and_then(Value::as_object);
    for (part, change) in parts.into_iter().flatten() {
        let nothing = Map::new();
        let there = doc
            .given_parts(id)
            .and_then(|parts| parts.get(part))
            .unwrap_or(&nothing);
        if change["gone"] == true {
            note(Some(part), What::Gone);
            continue;
        }
        for what in between(change["components"].as_object().unwrap_or(&nothing), there) {
            note(Some(part), what);
        }
        for name in change["remove"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            note(Some(part), What::Removed(name.to_string()));
        }
    }
    out
}

/// What to call part `part` of instance `id`.
pub fn part_name(doc: &Document, id: Id, part: &str) -> String {
    let there = doc.given_parts(id).and_then(|parts| parts.get(part));
    there.map_or_else(
        || format!("Part {part}"),
        |components| Entity::new(Value::Object(components.clone())).label(),
    )
}

/// Has instance `id` be like its prefab again in `differences`.
pub fn take_back(level: &mut Level, id: Id, differences: &[Difference]) {
    let label = match differences {
        [_] => "Take Back a Change".to_string(),
        many => format!("Take Back {} Changes", many.len()),
    };
    level.doc.edit(label, |tx| {
        tx.update(id, |entity| {
            for Difference { part, what } in differences {
                let Some(part) = part else {
                    let mut own = Value::Object(std::mem::take(&mut entity.components));
                    take_out(&mut own, what);
                    if let Value::Object(own) = own {
                        entity.components = own;
                    }
                    if let What::Removed(name) = what {
                        entity.set_removed(name, false);
                    }
                    continue;
                };
                let Some(parts) = entity.extra.get_mut("parts").and_then(Value::as_object_mut) else {
                    continue;
                };
                let Some(change) = parts.get_mut(part).and_then(Value::as_object_mut) else {
                    continue;
                };
                if let Some(own) = change.get_mut("components") {
                    take_out(own, what);
                }
                match (what, change.get_mut("remove").and_then(Value::as_array_mut)) {
                    (What::Removed(name), Some(list)) => list.retain(|n| n != name),
                    (What::Gone, _) => drop(change.remove("gone")),
                    _ => {}
                }
                let nothing = |value: &Value| match value {
                    Value::Object(map) => map.is_empty(),
                    Value::Array(list) => list.is_empty(),
                    _ => false,
                };
                change.retain(|_, value| !nothing(value));
                if change.is_empty() {
                    parts.remove(part);
                }
                if parts.is_empty() {
                    entity.extra.remove("parts");
                }
            }
        });
    });
}

fn take_out(components: &mut Value, what: &What) {
    match what {
        What::Field(name, path, ..) => {
            let is_row = |part: &&str| part.parse::<usize>().is_err();
            let field: Vec<&str> = path.split('.').take_while(is_row).collect();
            let field = field.join(".");
            many::take_out(
                components,
                &if field.is_empty() {
                    name.clone()
                } else {
                    format!("{name}.{field}")
                },
            );
        }
        What::Added(name) => many::take_out(components, name),
        What::Removed(_) | What::Gone => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Given;
    use crate::fields::number::Number;
    use crate::fields::sums::Op;
    use crate::many::Go;

    /// A level with a crab that is an instance, and what its prefab says.
    fn crab(own: Value, extra: Value) -> (Level, Id) {
        let mut level = Level::new(
            "levels/test.json",
            std::path::Path::new("levels/test.json"),
            Document::new(),
        );
        let root = json!({
            "Crab": { "speed": 4.5, "legs": [1, 2], "mood": { "Calm": { "for": 3 } } },
            "Shadow": { "size": 1 },
            "Transform2D": { "position": [0.0, 0.0], "scale": [2.0, 2.0] },
        });
        let claw = json!({ "EntityName": "Claw", "Sprite": { "z": 1.0, "color": 5 } });
        let given = Given {
            root: root.as_object().unwrap().clone(),
            parts: [("2".to_string(), claw.as_object().unwrap().clone())].into(),
        };
        level.doc.give("crab.json", Some(given));
        let mut entity = Entity::new(own);
        entity.extra = extra.as_object().unwrap().clone();
        entity.extra.insert("prefab".into(), "crab.json".into());
        let id = level.doc.edit("Add", |tx| tx.spawn(entity));
        (level, id)
    }

    fn edit(level: &mut Level, ids: &[Id], path: &str, how: How, to: Value) -> Result<(), (Id, String)> {
        let change = Change {
            path: path.into(),
            how,
            to,
        };
        let edit = Edit {
            catalog: &Catalog::default(),
            ids,
            name: "Crab",
            shown: None,
            world: false,
            key: 1,
            label: "Change".into(),
        };
        edit.make(level, &[change], &mut Began::default())
    }

    #[test]
    fn an_instance_says_only_what_it_changes_and_nothing_once_that_is_the_same() {
        let (mut level, id) = crab(json!({}), json!({}));
        assert_eq!(
            names(&level.doc, id).collect::<Vec<_>>(),
            ["Crab", "Shadow", "Transform2D"]
        );
        edit(&mut level, &[id], "speed", How::Set, json!(6.0)).unwrap();
        assert_eq!(level.doc.component(id, "Crab"), Some(&json!({ "speed": 6.0 })));
        edit(&mut level, &[id], "legs.2", How::Set, json!(9)).unwrap();
        assert_eq!(level.doc.component(id, "Crab").unwrap()["legs"], json!([1, 9]));
        edit(&mut level, &[id], "legs.2", How::Set, json!(2)).unwrap();
        assert_eq!(level.doc.component(id, "Crab"), Some(&json!({ "speed": 6.0 })));
        edit(&mut level, &[id], "speed", How::Reset, Value::Null).unwrap();
        assert_eq!(level.doc.component(id, "Crab"), None);
        assert_eq!(value(&Catalog::default(), &level.doc, id, "Crab", false)["speed"], 4.5);
    }

    #[test]
    fn a_colour_is_said_as_a_whole() {
        let (mut level, id) = crab(json!({}), json!({}));
        let plain = Entity::new(json!({ "Crab": {} }));
        let rock = level.doc.edit("Add", |tx| tx.spawn(plain));
        let white = json!({ "r": 1.0, "g": 1.0, "b": 1.0, "a": 1.0 });
        let default = json!({ "name": "Crab", "default": { "shell": white } });
        let mut catalog = Catalog::default();
        catalog.add(&json!({ "components": [default] }), true);
        let mut paint = |to: f64| {
            for id in [id, rock] {
                let ids = &[id];
                let edit = Edit {
                    catalog: &catalog,
                    ids,
                    name: "Crab",
                    shown: None,
                    world: false,
                    key: 0,
                    label: "Paint".into(),
                };
                let path = "shell.g".to_string();
                let change = Change {
                    path,
                    how: How::Set,
                    to: json!(to),
                };
                edit.make(&mut level, &[change], &mut Began::default()).unwrap();
            }
            [id, rock].map(|id| level.doc.component(id, "Crab").cloned())
        };
        let green = json!({ "shell": { "r": 1.0, "g": 0.5, "b": 1.0, "a": 1.0 } });
        assert_eq!(paint(0.5), [Some(green.clone()), Some(green)]);
        assert_eq!(paint(1.0)[0], None, "as in the prefab again");
    }

    #[test]
    fn a_component_of_the_prefab_can_be_left_out_and_brought_back() {
        let (mut level, id) = crab(json!({ "Shadow": { "size": 2 } }), json!({}));
        remove(&mut level, &[id], "Shadow");
        assert!(!has(&level.doc, id, "Shadow") && !names(&level.doc, id).any(|n| n == "Shadow"));
        let left = differences(&Catalog::default(), &level.doc, id);
        assert_eq!(left.len(), 1);
        bring_back(&mut level, &[id], "Shadow");
        assert!(has(&level.doc, id, "Shadow"));
        assert!(!level.doc.entity(id).unwrap().extra.contains_key("remove"));
    }

    #[test]
    fn what_an_instance_changes_is_listed_and_taken_back() {
        let own = json!({
            "Crab": { "speed": 6.0, "legs": [1, 2] }, "Lantern": {},
            "Transform2D": { "position": [5.0, 5.0], "scale": [1.0, 1.0] },
        });
        let extra = json!({ "remove": ["Shadow"], "parts": {
            "2": { "components": { "Sprite": { "z": 3.0 } } }, "4": { "gone": true },
        } });
        let (mut level, id) = crab(own, extra);
        let all = differences(&Catalog::default(), &level.doc, id);
        let field = |c: &str, p: &str, a: Value, b: Value| What::Field(c.into(), p.into(), a, b);
        assert_eq!(all[0].what, field("Crab", "speed", json!(4.5), json!(6.0)));
        assert_eq!(all[1].what, What::Added("Lantern".into()));
        assert!(all.iter().any(|d| d.what == What::Removed("Shadow".into())));
        assert_eq!(all.last().unwrap().what, What::Gone);
        let claw = all.iter().find(|d| d.part.as_deref() == Some("2")).unwrap();
        assert_eq!(claw.what, field("Sprite", "z", json!(1.0), json!(3.0)));
        assert_eq!(part_name(&level.doc, id, "2"), "Claw");
        take_back(&mut level, id, &all);
        assert_eq!(differences(&Catalog::default(), &level.doc, id), []);
        let entity = level.doc.entity(id).unwrap();
        assert_eq!(entity.extra.keys().collect::<Vec<_>>(), ["prefab"]);
        assert_eq!(entity.get("Transform2D"), Some(&json!({ "position": [5.0, 5.0] })));
    }

    #[test]
    fn all_get_it_or_none() {
        let (mut level, one) = crab(json!({}), json!({}));
        let two = json!({ "Crab": { "speed": 9.0 } });
        let two = level.doc.edit("Add", |tx| tx.spawn(Entity::new(two)));
        let each = |by: f64| How::Each {
            op: Op::Add(by),
            number: Number::between(0.0, 10.0),
            go: Go { id: 7, stops: false },
        };
        let steps = level.doc.steps();
        edit(&mut level, &[one, two], "speed", each(1.0), Value::Null).unwrap();
        assert_eq!(level.doc.component(one, "Crab"), Some(&json!({ "speed": 5.5 })));
        assert_eq!(level.doc.component(two, "Crab"), Some(&json!({ "speed": 10.0 })));
        let refused = edit(&mut level, &[one, two], "speed", each(2.0), Value::Null);
        assert_eq!(refused, Err((two, "At most 10".into())));
        assert_eq!(level.doc.component(one, "Crab"), None, "as before the typing began");
        assert_eq!(level.doc.steps(), steps);
    }

    #[test]
    fn fields_are_pasted_where_the_component_is() {
        let (mut level, one) = crab(json!({}), json!({}));
        let rock = level.doc.edit("Add", |tx| tx.spawn(Entity::new(json!({ "Rock": {} }))));
        let fields = vec![("Crab".to_string(), "speed".to_string(), json!(8.0))];
        let read = read_fields(&fields_text(&fields)).unwrap();
        assert_eq!(read, fields);
        assert_eq!(paste_fields(&mut level, &Catalog::default(), &[one, rock], &read), 1);
        assert_eq!(level.doc.component(one, "Crab"), Some(&json!({ "speed": 8.0 })));
        assert_eq!(level.doc.component(rock, "Crab"), None);
    }
}
