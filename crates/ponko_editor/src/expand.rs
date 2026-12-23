//! A level or a prefab with everything in it: the prefabs it links to
//! stand in it whole. For pictures only; nothing made here is saved.

use ponko::{d2, d3};
use serde_json::{Map, Value, json};

use crate::document::{Document, Entity};
use crate::transform;

/// The most entities a picture is made of.
const MOST: usize = 5000;
/// How deep the engine lets prefabs hold prefabs.
const DEPTH: usize = 16;

type Components = Map<String, Value>;

/// An entity on its way: the ids it had in its file and the files around
/// it (`2/3`), and what it hangs off by the same name.
struct Part {
    path: String,
    parent: Option<String>,
    components: Components,
}

/// The document of a level's or a prefab's `text`; `read` gives the text of
/// other files.
///
/// # Errors
/// If it is neither.
pub fn document(text: &str, read: &mut dyn FnMut(&str) -> Option<String>) -> Result<Document, String> {
    let mut parts = parts(text, read, 0)?;
    parts.truncate(MOST);
    let mut doc = Document::new();
    doc.edit("Expand", |tx| {
        let mut ids = std::collections::HashMap::new();
        for part in &parts {
            let entity = Entity {
                components: part.components.clone(),
                extra: Map::new(),
            };
            ids.insert(part.path.as_str(), tx.spawn(entity, None));
        }
        for part in &parts {
            let Some(link) = ["Attached", "Attached3D"].iter().find(|l| part.components.contains_key(**l)) else {
                continue;
            };
            let id = ids[part.path.as_str()];
            match part.parent.as_ref().and_then(|p| ids.get(p.as_str())) {
                Some(parent) => {
                    let mut value = part.components[*link].clone();
                    value["to"] = json!(parent);
                    tx.set(id, link, value);
                }
                None => tx.remove(id, link),
            }
        }
        // What hangs off something is where that is.
        for id in ids.into_values() {
            if let Some(at) = transform::world_2d(tx.doc(), id) {
                tx.set(id, "Transform2D", transform::write_2d(&at));
            }
            if let Some(at) = transform::world_3d(tx.doc(), id) {
                tx.set(id, "Transform3D", transform::write_3d(&at));
            }
        }
    });
    Ok(doc)
}

fn parts(text: &str, read: &mut dyn FnMut(&str) -> Option<String>, depth: usize) -> Result<Vec<Part>, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| format!("its JSON is wrong: {e}"))?;
    if !matches!(value["format"].as_str(), Some("ponko-world" | "ponko-prefab")) {
        return Err("neither a level nor a prefab".into());
    }
    let single = [value.clone()];
    // The first prefabs were one entity.
    let list = value["entities"].as_array().map_or(&single[..], Vec::as_slice);
    let mut all = Vec::new();
    for (i, entry) in list.iter().enumerate().take(MOST) {
        let own = entry["entity"].as_u64().unwrap_or(i as u64).to_string();
        let components = entry["components"].as_object().cloned().unwrap_or_default();
        let parent = parent_of(&components);
        let Some(prefab) = entry["prefab"].as_str() else {
            all.push(Part {
                path: own,
                parent,
                components,
            });
            continue;
        };
        let inside = read(prefab)
            .filter(|_| depth < DEPTH)
            .and_then(|text| parts(&text, read, depth + 1).ok());
        let mut inside = inside.unwrap_or_default();
        let Some(root) = inside.first_mut() else {
            continue;
        };
        let root_path = root.path.clone();
        change(&mut root.components, &components, &entry["remove"]);
        root.parent = parent;
        let place_2d = root.components.get("Transform2D").map(transform::read_2d);
        let place_3d = root.components.get("Transform3D").map(transform::read_3d);
        let changes = &entry["parts"];
        inside.retain(|part| changes[&part.path]["gone"] != true);
        for (i, part) in inside.iter_mut().enumerate() {
            if i > 0 {
                let of = &changes[&part.path];
                let new = of["components"].as_object().cloned().unwrap_or_default();
                change(&mut part.components, &new, &of["remove"]);
                part.parent = part.parent.take().map(|up| within(&own, &root_path, &up));
                carry(&mut part.components, place_2d.as_ref(), place_3d.as_ref());
            }
            part.path = within(&own, &root_path, &part.path);
        }
        all.append(&mut inside);
        if all.len() > MOST {
            break;
        }
    }
    Ok(all)
}

/// The name of part `path` of the prefab that entity `own` links to: its
/// root is the entity itself.
fn within(own: &str, root: &str, path: &str) -> String {
    if path == root {
        own.to_string()
    } else {
        format!("{own}/{path}")
    }
}

fn parent_of(components: &Components) -> Option<String> {
    let link = components.get("Attached").or_else(|| components.get("Attached3D"))?;
    match &link["to"] {
        Value::String(path) => Some(path.clone()),
        Value::Number(id) => Some(id.to_string()),
        _ => None,
    }
}

/// Changes components field by field, as an instance's do.
fn change(components: &mut Components, new: &Components, remove: &Value) {
    for name in remove.as_array().into_iter().flatten().filter_map(Value::as_str) {
        components.remove(name);
    }
    for (name, value) in new {
        match components.get_mut(name) {
            Some(old) => merge(old, value),
            None => drop(components.insert(name.clone(), value.clone())),
        }
    }
}

fn merge(old: &mut Value, new: &Value) {
    match (old, new) {
        (Value::Object(old), Value::Object(new)) if new.keys().all(|k| old.contains_key(k)) || old.len() != 1 => {
            for (key, value) in new {
                match old.get_mut(key) {
                    Some(old) => merge(old, value),
                    None => drop(old.insert(key.clone(), value.clone())),
                }
            }
        }
        (old, new) => *old = new.clone(),
    }
}

/// Moves what stands in a prefab by itself to where its root is.
fn carry(components: &mut Components, flat: Option<&d2::Transform>, solid: Option<&d3::Transform>) {
    if let (Some(root), Some(own), false) = (flat, components.get("Transform2D"), components.contains_key("Attached")) {
        let own = transform::read_2d(own);
        let turned = ponko::prelude::Vec2::from_angle(root.rotation).rotate(own.position * root.scale);
        let at = d2::Transform {
            position: root.position + turned,
            rotation: root.rotation + own.rotation,
            scale: root.scale * own.scale,
        };
        components.insert("Transform2D".into(), transform::write_2d(&at));
    }
    if let (Some(root), Some(own), false) = (
        solid,
        components.get("Transform3D"),
        components.contains_key("Attached3D"),
    ) {
        let own = transform::read_3d(own);
        let at = d3::Transform {
            position: root.position + root.rotation * (root.scale * own.position),
            rotation: (root.rotation * own.rotation).normalize(),
            scale: root.scale * own.scale,
        };
        components.insert("Transform3D".into(), transform::write_3d(&at));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_instance_stands_there_whole_and_as_it_was_changed() {
        let wheel = r#"{ "format": "ponko-prefab", "version": 2, "entities": [
            { "entity": 7, "components": { "Transform2D": {}, "Sprite": { "texture": "wheel.png", "z": 1.0 } } },
            { "entity": 8, "components": { "Transform2D": { "position": [2.0, 0.0] }, "Hub": {} } },
            { "entity": 9, "components": { "Transform2D": {}, "Attached": { "to": 8, "offset": [1.0, 0.0] } } } ] }"#;
        let level = r#"{ "format": "ponko-world", "version": 1, "entities": [
            { "entity": 1, "components": { "Transform2D": {} } },
            { "entity": 2, "prefab": "wheel.json", "parts": { "8": { "components": { "Hub": { "size": 3 } } } },
              "components": { "Transform2D": { "position": [10.0, 0.0], "scale": [2.0, 2.0] }, "Sprite": { "z": 5.0 } } } ] }"#;
        let doc = document(level, &mut |name| (name == "wheel.json").then(|| wheel.to_string())).unwrap();
        let ids = doc.ids();
        assert_eq!(ids.len(), 4);
        assert_eq!(
            doc.component(ids[1], "Sprite"),
            Some(&json!({ "texture": "wheel.png", "z": 5.0 }))
        );
        assert_eq!(doc.component(ids[2], "Hub"), Some(&json!({ "size": 3 })));
        let at = |i: usize| transform::world_2d(&doc, ids[i]).unwrap().position.x;
        assert!((at(2) - 14.0).abs() < 1e-3, "twice as far out as in the prefab: {}", at(2));
        assert!((at(3) - 16.0).abs() < 1e-3, "it hangs off the hub: {}", at(3));
    }
}
