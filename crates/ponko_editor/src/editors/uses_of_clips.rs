//! The entities that play a clip, when that gets another name.

use serde_json::Value;

use crate::editor::Editor;

/// The component that plays the clips of a file, and its fields for the
/// file and for clips.
const PLAYERS: [(&str, &str, &[&str]); 2] = [
    ("SpriteAnimator", "file", &["clip", "next"]),
    ("CharacterAnimator", "file", &["play"]),
];

/// Has `component` play `new` instead of `old`; whether it did.
fn follow(name: &str, component: &mut Value, asset: &str, old: &str, new: &str) -> bool {
    let Some((_, file, fields)) = PLAYERS.iter().find(|(player, ..)| *player == name) else {
        return false;
    };
    if component[*file] != asset {
        return false;
    }
    let mut any = false;
    for field in *fields {
        if component[*field] == old {
            component[*field] = Value::from(new);
            any = true;
        }
    }
    // What a character plays over it, how fast, and what is told then.
    let list = |key: &str| component[key].as_array().map_or(0, Vec::len);
    for (key, count, field) in [
        ("once", list("once"), "play".into()),
        ("speeds", list("speeds"), Value::from(0)),
        ("events", list("events"), "clip".into()),
    ] {
        for i in 0..count {
            let one = &mut component[key][i];
            let place = match &field {
                Value::String(field) => one.get_mut(field.as_str()),
                _ => one.get_mut(0),
            };
            if let Some(place) = place.filter(|place| **place == old) {
                *place = Value::from(new);
                any = true;
            }
        }
    }
    any
}

/// The same for all components somewhere in `value`.
fn follow_in(value: &mut Value, asset: &str, old: &str, new: &str) -> bool {
    match value {
        Value::Object(map) => {
            let mut any = false;
            for (name, inner) in map.iter_mut() {
                any |= follow(name, inner, asset, old, new) || follow_in(inner, asset, old, new);
            }
            any
        }
        Value::Array(list) => {
            let mut any = false;
            for inner in list {
                any |= follow_in(inner, asset, old, new);
            }
            any
        }
        _ => false,
    }
}

/// Has everything that plays clip `old` of `asset` play `new`: open levels
/// with changes that aren't saved at once, and what the other files are to
/// have in them then.
pub fn renamed(editor: &mut Editor, asset: &str, old: &str, new: &str) -> Vec<(String, Option<Vec<u8>>)> {
    let Some(project) = &editor.project else {
        return Vec::new();
    };
    let used = project.index.uses(asset).iter();
    let used = used.filter_map(|u| u.file.strip_prefix("assets/").map(str::to_string));
    let files: Vec<String> = used.filter(|f| f.ends_with(".json")).collect();
    let mut written = Vec::new();
    for file in files {
        if editor.level_named(&file).is_some_and(|l| l.doc.is_dirty()) {
            let Some(mut level) = editor.take_level(&file) else {
                continue;
            };
            let mut changed = Vec::new();
            for &id in level.doc.ids() {
                for (player, ..) in PLAYERS {
                    let mut value = level.doc.component(id, player).cloned().unwrap_or_default();
                    if follow(player, &mut value, asset, old, new) {
                        changed.push((id, player, value));
                    }
                }
            }
            if !changed.is_empty() {
                level.doc.edit(format!("Rename clip {old} to {new}"), |tx| {
                    for (id, player, value) in changed {
                        tx.set(id, player, value);
                    }
                });
            }
            editor.put_level(level);
            continue;
        }
        let Some(project) = &editor.project else { break };
        let text = std::fs::read(project.file(&file)).unwrap_or_default();
        if let Ok(mut whole) = serde_json::from_slice::<Value>(&text)
            && follow_in(&mut whole, asset, old, new)
        {
            written.push((file, Some(crate::json::write(&whole).into_bytes())));
        }
    }
    written
}
