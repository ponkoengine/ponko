//! Looking at the entities of the level, and changing their components.

use ponko::endpoint::{Page, Search, Stats};
use serde_json::{Map, Value, json};

use super::{Does, Method, NO_LEVEL, near, params};
use crate::document::{Document, Entity, Id};
use crate::editor::Editor;
use crate::level::Level;
use crate::schema::{self, Catalog};
use crate::{arrange, components, entities, transform};

/// Component `name` of an entity with all its fields, where it is in the
/// world; `None` if it has none.
fn value_of(catalog: &Catalog, doc: &Document, id: Id, name: &str) -> Option<Value> {
    components::has(doc, id, name).then(|| components::value(catalog, doc, id, name, true))
}

pub fn described(catalog: &Catalog, doc: &Document, id: Id) -> Value {
    let all: Map<String, Value> = components::names(doc, id)
        .filter_map(|name| Some((name.to_string(), value_of(catalog, doc, id, name)?)))
        .collect();
    let mut said = json!({ "entity": id, "name": doc.label(id), "components": all });
    let entity = doc.entity(id);
    if let Some(prefab) = entity.and_then(|entity| entity.prefab()) {
        said["prefab"] = json!(prefab);
    }
    said
}

/// Checks that there are such components: a misspelled one would look like
/// one that nothing has.
fn check_names<'n>(catalog: &Catalog, doc: &Document, names: impl Iterator<Item = &'n str>) -> Result<(), String> {
    for name in names {
        let there = || doc.ids().iter().any(|&id| components::has(doc, id, name));
        if catalog.get(name).is_none() && !there() {
            return Err(unknown(catalog, name));
        }
    }
    Ok(())
}

fn unknown(catalog: &Catalog, name: &str) -> String {
    let all: Vec<&str> = catalog.iter().map(|c| c.name.as_str()).collect();
    let near = near(name, &all);
    let hint = if near.is_empty() && !catalog.iter().any(|c| c.from_game) {
        "; those of the game's own code are known once the editor has built it"
    } else {
        ""
    };
    format!("the editor knows no component `{name}`{near}{hint}")
}

inventory::submit! {
    Method::new(
        "entities.list",
        Does::Reads,
        &["with", "where", "limit", "offset"],
        "The level's entities with their components, page by page; `with` and `where` as for a running game",
        |editor, params| {
            let search = Search::of(params)?;
            let mut page = Page::of(params)?;
            let level = editor.level().ok_or(NO_LEVEL)?;
            let (doc, catalog) = (&level.doc, &editor.catalog);
            check_names(catalog, doc, search.components())?;
            for &id in doc.ids() {
                if search.finds(|name| value_of(catalog, doc, id, name)) {
                    page.next(|| Ok(described(catalog, doc, id)))?;
                }
            }
            Ok(page.answer("entities"))
        },
    )
}

inventory::submit! {
    Method::new(
        "entities.stats",
        Does::Reads,
        &["fields", "with", "where"],
        "How many entities there are, and the least, most and mean of `fields`",
        |editor, params| {
            let search = Search::of(params)?;
            let mut stats = Stats::of(params)?;
            let level = editor.level().ok_or(NO_LEVEL)?;
            let (doc, catalog) = (&level.doc, &editor.catalog);
            check_names(catalog, doc, search.components().chain(stats.components()))?;
            for &id in doc.ids() {
                if search.finds(|name| value_of(catalog, doc, id, name)) {
                    stats.add(|name| value_of(catalog, doc, id, name));
                }
            }
            Ok(stats.answer())
        },
    )
}

inventory::submit! {
    Method::new("entity.get", Does::Reads, &["entity"], "One entity, by its id or name, with its components", |editor, params| {
        let id = params::entity(editor, params, "entity")?;
        let level = editor.level().ok_or(NO_LEVEL)?;
        let mut said = described(&editor.catalog, &level.doc, id);
        said["parent"] = json!(arrange::parent(&level.doc, id));
        said["children"] = json!(level.doc.tree().children(id));
        Ok(said)
    })
}

inventory::submit! {
    Method::new("world.summary", Does::Reads, &[], "How many entities have which components, and what there is to add", |editor, _| {
        let level = editor.level().ok_or(NO_LEVEL)?;
        let mut used: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
        for &id in level.doc.ids() {
            for name in components::names(&level.doc, id) {
                *used.entry(name).or_default() += 1;
            }
        }
        let all = editor.catalog.iter().map(|c| c.name.as_str());
        let all: Vec<&str> = all.filter(|name| !schema::INTERNAL.contains(name)).collect();
        Ok(json!({
            "level": level.name,
            "entities": level.doc.len(),
            "components": used,
            "reflected_components": all,
            "reflected_resources": level.doc.resources().keys().collect::<Vec<_>>(),
        }))
    })
}

inventory::submit! {
    Method::new(
        "editor.hierarchy",
        Does::Reads,
        &["entity", "depth", "limit", "offset"],
        "The level as the Hierarchy shows it: each entity followed by what hangs off it",
        |editor, params| {
            let mut page = Page::of(params)?;
            let deepest = match params::said(params, "depth") {
                None => usize::MAX,
                Some(depth) => depth.as_u64().ok_or("`depth` must be a whole number")? as usize,
            };
            let top = match params::said(params, "entity") {
                None => None,
                Some(_) => Some(params::entity(editor, params, "entity")?),
            };
            let doc = &editor.level().ok_or(NO_LEVEL)?.doc;
            let tree = doc.tree();
            let folders = crate::folders::all(doc);
            let mut stack: Vec<(Id, usize)> = match top {
                Some(top) => vec![(top, 0)],
                None => tree.roots.iter().rev().map(|&id| (id, 0)).collect(),
            };
            while let Some((id, depth)) = stack.pop() {
                let children = tree.children(id);
                if depth < deepest {
                    stack.extend(children.iter().rev().map(|&child| (child, depth + 1)));
                }
                page.next(|| {
                    let entity = doc.entity(id);
                    let folder = entity.and_then(|e| crate::folders::of(e)).and_then(|id| folders.get(&id));
                    Ok(json!({
                        "entity": id,
                        "name": doc.label(id),
                        "parent": arrange::parent(doc, id),
                        "depth": depth,
                        "folder": folder.map(|folder| &folder.name),
                        "prefab": entity.and_then(|e| e.prefab()),
                        "children": children.len(),
                        "components": components::names(doc, id).collect::<Vec<_>>(),
                    }))
                })?;
            }
            Ok(page.answer("nodes"))
        },
    )
}

// Changing them ------------------------------------------------------------

/// `new` for component `name`, checked and with what nobody said filled in.
fn checked(catalog: &Catalog, name: &str, new: Value, known: bool) -> Result<Value, String> {
    let Some(component) = catalog.get(name) else {
        // Already there, so it is somebody's.
        return if known { Ok(new) } else { Err(unknown(catalog, name)) };
    };
    let Some(schema) = &component.schema else {
        return Ok(new);
    };
    if let (Some(fields), Some(given)) = (schema["properties"].as_object(), new.as_object()) {
        let all: Vec<&str> = fields.keys().map(String::as_str).collect();
        if let Some(wrong) = given.keys().find(|field| !fields.contains_key(*field)) {
            return Err(format!(
                "`{name}` has no field `{wrong}`{} (it has `{}`)",
                near(wrong, &all),
                all.join("`, `")
            ));
        }
    }
    if !schema::accepts(schema, &new) {
        let example = catalog.new_value(name);
        return Err(format!("`{name}` can't be {new}; a new one is {example}"));
    }
    Ok(new)
}

/// Gives `id` component `name`, or changes the fields of it that `given`
/// says.
fn put(level: &mut Level, catalog: &Catalog, id: Id, name: &str, given: &Value) -> Result<(), String> {
    let had = value_of(catalog, &level.doc, id, name);
    let there = had.is_some();
    let base = match had {
        Some(had) => had,
        None if catalog.get(name).is_some() => entities::new_component(level, catalog, id, name),
        None => Value::Null,
    };
    let new = checked(catalog, name, components::over(base, given), there)?;
    let title = crate::about::title(name);
    let who = level.doc.label(id);
    if name.starts_with("Transform") {
        level
            .doc
            .edit(format!("Move {who}"), |tx| components::write(tx, id, name, new, true));
    } else if there {
        level.doc.edit(format!("Change {title} of {who}"), |tx| {
            components::put(tx, catalog, id, name, new)
        });
    } else {
        entities::add_component(level, catalog, &[id], name);
        level.doc.edit(format!("Add {title}"), |tx| {
            // One that a prefab gave and this took away is there again.
            tx.update(id, |entity| entity.set_removed(name, false));
            tx.set(id, name, new);
        });
    }
    Ok(())
}

inventory::submit! {
    Method::new(
        "component.set",
        Does::Changes,
        &["entity", "component", "value"],
        "Adds a component, or changes the fields of it that `value` says; a transform is where it is in the world",
        |editor, params| {
            let id = params::entity(editor, params, "entity")?;
            let name = params::needed_text(params, "component")?;
            let given = params::needed(params, "value")?;
            let (level, catalog) = editor.level_and_catalog();
            let level = level.ok_or(NO_LEVEL)?;
            put(level, catalog, id, name, given)?;
            Ok(json!({ "entity": id, "component": name, "value": value_of(catalog, &level.doc, id, name) }))
        },
    )
}

inventory::submit! {
    Method::new("component.remove", Does::Changes, &["entity", "component"], "Takes a component from an entity", |editor, params| {
        let id = params::entity(editor, params, "entity")?;
        let name = params::needed_text(params, "component")?;
        let level = editor.level_mut().ok_or(NO_LEVEL)?;
        if !components::has(&level.doc, id, name) {
            let has: Vec<&str> = components::names(&level.doc, id).collect();
            return Err(format!(
                "`{}` has no `{name}`{} (it has `{}`)",
                level.doc.label(id),
                near(name, &has),
                has.join("`, `")
            ));
        }
        components::remove(level, &[id], name);
        Ok(json!({ "entity": id }))
    })
}

inventory::submit! {
    Method::new(
        "entity.spawn",
        Does::Changes,
        &["components", "name", "parent"],
        "Adds an entity with `components`; `{}` for one of them is a new one as the editor adds it",
        |editor, params| {
            let given = params::needed(params, "components")?.as_object();
            let given = given.ok_or("`components` must be an object, by the components' names")?.clone();
            let parent = params::said(params, "parent").map(|_| params::entity(editor, params, "parent"));
            let (parent, name) = (parent.transpose()?, params::text(params, "name")?);
            let (level, catalog) = editor.level_and_catalog();
            let level = level.ok_or(NO_LEVEL)?;
            let mut entity = Entity::default();
            for (name, value) in given {
                let empty = value.as_object().is_some_and(Map::is_empty);
                let new = if empty && catalog.get(&name).is_some() { catalog.new_value(&name) } else { value };
                let new = checked(catalog, &name, new, false)?;
                entity.components.insert(name, new);
            }
            if let Some(name) = name {
                entity.components.insert("EntityName".into(), json!(name));
            }
            // One without a place, such as the rules of a game, stays so.
            let id = if entity.has("Transform2D") || entity.has("Transform3D") {
                let place = crate::level_view::middle(level);
                entities::add(level, entity, place)
            } else {
                let label = format!("Add {}", entity.label());
                level.doc.edit(label, |tx| tx.spawn(entity))
            };
            if let Some(parent) = parent {
                super::place::hang(level, id, Some(parent))?;
            }
            Ok(json!({ "entity": id, "name": level.doc.label(id) }))
        },
    )
}

/// Deletes `ids` with everything under them.
fn delete(editor: &mut Editor, ids: Vec<Id>) -> Result<Value, String> {
    let level = editor.level_mut().ok_or(NO_LEVEL)?;
    if level.doc.is_prefab() && level.doc.root().is_some_and(|root| ids.contains(&root)) {
        return Err("that is the prefab itself: everything in it hangs off this entity".into());
    }
    let before = level.doc.len();
    level.selection.set(ids);
    entities::delete(level);
    Ok(json!({ "despawned": before - level.doc.len() }))
}

inventory::submit! {
    Method::new("editor.delete", Does::Changes, &["entities"], "Deletes entities with everything that hangs off them", |editor, params| {
        let ids = params::needed_entities(editor, params)?;
        delete(editor, ids)
    })
}

inventory::submit! {
    Method::new("entity.despawn", Does::Changes, &["entity"], "Deletes an entity with everything that hangs off it", |editor, params| {
        let id = params::entity(editor, params, "entity")?;
        delete(editor, vec![id])
    })
}

inventory::submit! {
    Method::new(
        "editor.duplicate",
        Does::Changes,
        &["entities", "offset"],
        "Copies entities with everything that hangs off them, `offset` away; answers the copies",
        |editor, params| {
            let ids = params::needed_entities(editor, params)?;
            let by = super::place::offset(params)?;
            let (level, catalog) = editor.level_and_catalog();
            let level = level.ok_or(NO_LEVEL)?;
            level.selection.set(ids);
            entities::duplicate(level, catalog);
            let copies = level.selection.ids().to_vec();
            if let Some(by) = by {
                level.doc.edit("Move", |tx| {
                    for &id in &copies {
                        if let Some(mut at) = transform::world_3d(tx.doc(), id) {
                            at.position += by;
                            transform::place_3d(tx, id, &at);
                        } else if let Some(mut at) = transform::world_2d(tx.doc(), id) {
                            at.position += by.truncate();
                            transform::place_2d(tx, id, &at);
                        }
                    }
                });
            }
            Ok(json!({ "entities": copies }))
        },
    )
}

// What belongs to the whole level --------------------------------------------

inventory::submit! {
    Method::new("resources.list", Does::Reads, &[], "What the level says for the whole game, such as its light and sky", |editor, _| {
        let level = editor.level().ok_or(NO_LEVEL)?;
        let list = level.doc.resources().iter();
        let list = list.map(|(name, value)| json!({ "resource": name, "value": value }));
        Ok(json!({ "resources": list.collect::<Vec<_>>() }))
    })
}

inventory::submit! {
    Method::new("resource.get", Does::Reads, &["resource"], "One of the level's resources", |editor, params| {
        let name = params::needed_text(params, "resource")?;
        let level = editor.level().ok_or(NO_LEVEL)?;
        let all: Vec<&str> = level.doc.resources().keys().map(String::as_str).collect();
        match level.doc.resources().get(name) {
            Some(value) => Ok(json!({ "resource": name, "value": value })),
            None => Err(format!("the level says nothing of `{name}`{}", near(name, &all))),
        }
    })
}

inventory::submit! {
    Method::new(
        "resource.set",
        Does::Changes,
        &["resource", "value"],
        "Gives the level a resource, or changes the fields of it that `value` says; `null` takes it away",
        |editor, params| {
            let name = params::needed_text(params, "resource")?;
            let given = params.get("value").ok_or("missing param `value`")?;
            let (level, catalog) = editor.level_and_catalog();
            let level = level.ok_or(NO_LEVEL)?;
            let had = level.doc.resources().get(name).cloned();
            let known = catalog.resource(name);
            if known.is_none() && had.is_none() {
                return Err(format!("the editor knows no resource `{name}`"));
            }
            let base = had.or_else(|| known?.default.clone()).unwrap_or(Value::Null);
            let new = (!given.is_null()).then(|| components::over(base, given));
            let wrong = |new: &Value| known.and_then(|c| c.schema.as_ref()).is_some_and(|s| !schema::accepts(s, new));
            if let Some(new) = new.as_ref().filter(|new| wrong(new)) {
                return Err(format!("`{name}` can't be {new}"));
            }
            let title = crate::about::title(name);
            level.doc.edit(format!("Change {title}"), |tx| tx.set_resource(name, new.clone()));
            Ok(json!({ "resource": name, "value": new }))
        },
    )
}
