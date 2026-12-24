//! Where the texts are asked for: in levels, prefabs and menus, and in the
//! code, also there where a key is put together (`"item." + name`).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use ponko_cli::json_patch::{self as patch, Way};
use serde_json::Value;

use super::{Book, Files, folder_of};
use crate::document::{Entity, Id};
use crate::editor::Editor;
use crate::literals::{Lang, literals};
use crate::moving::Line;
use crate::project::{AssetKind, Project};

/// One place that asks for a text.
#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    Asset {
        name: String,
        line: u32,
        /// Of a level or a prefab: the entity and what it is called.
        entity: Option<(Option<Id>, String)>,
        /// `Text3D: text`.
        field: String,
    },
    Code(Line),
}

#[derive(Debug, Default)]
pub struct Uses {
    of: HashMap<String, Vec<Place>>,
    /// Beginnings of keys in the code, longest first.
    beginnings: Vec<(String, Place)>,
}

impl Uses {
    /// The places that name `key`, and those that name how it begins.
    pub fn places(&self, key: &str) -> impl Iterator<Item = &Place> {
        let begins = self
            .beginnings
            .iter()
            .filter(|(start, _)| key.starts_with(start.as_str()));
        self.of
            .get(key)
            .into_iter()
            .flatten()
            .chain(begins.map(|(_, place)| place))
    }

    pub fn is_used(&self, key: &str) -> bool {
        self.places(key).next().is_some()
    }
}

/// [`Uses`] that are looked for beside the window.
#[derive(Default)]
pub struct Search {
    pub found: Uses,
    /// Whether everything has been looked through once.
    pub done: bool,
    of: Option<(u64, u64)>,
    running: Option<Receiver<Uses>>,
}

impl Search {
    /// Looks again, if the keys or the project are others now.
    pub fn look(&mut self, editor: &Editor, book: &Book) {
        if let Some(running) = &self.running {
            match running.try_recv() {
                Ok(found) => {
                    self.found = found;
                    self.done = true;
                    self.running = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(_) => self.running = None,
            }
        }
        let Some(project) = &editor.project else { return };
        let now = Some((project.revision, book.version));
        if self.of == now {
            return;
        }
        self.of = now;
        let work = Work {
            root: project.root.clone(),
            assets: assets(project, &book.folder),
            code: crate::index::code_files(&project.root)
                .into_iter()
                .map(|a| a.name)
                .collect(),
            keys: book.keys.iter().cloned().collect(),
        };
        let (send, receive) = channel();
        let ctx = editor.ctx.clone();
        let look = move || {
            let _ = send.send(work.run());
            ctx.request_repaint();
        };
        if std::thread::Builder::new().name("texts".into()).spawn(look).is_ok() {
            self.running = Some(receive);
        }
    }
}

/// The files that may name texts: not the languages themselves.
fn assets(project: &Project, folder: &str) -> Vec<(String, AssetKind)> {
    let own = |name: &str| {
        folder_of(name) == folder && {
            name.ends_with(super::NOTES) || project.index.facts(name).is_some_and(|f| f.language)
        }
    };
    let files = project
        .assets
        .iter()
        .filter(|a| !a.folder && a.name.ends_with(".json") && !own(&a.name));
    files.map(|a| (a.name.clone(), a.kind)).collect()
}

struct Work {
    root: PathBuf,
    assets: Vec<(String, AssetKind)>,
    code: Vec<String>,
    keys: HashSet<String>,
}

impl Work {
    fn run(self) -> Uses {
        let mut uses = Uses::default();
        for (name, kind) in &self.assets {
            let Ok(text) = std::fs::read_to_string(self.root.join("assets").join(name)) else {
                continue;
            };
            let Ok(whole) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            let menu = is_menu(&whole);
            patch::walk(&text, &mut |way, at, word| {
                if !self.keys.contains(word) || !can_be_key(way, menu) {
                    return;
                }
                let line = text[..at.start].matches('\n').count() as u32 + 1;
                let entity = match (kind, way) {
                    (AssetKind::Level | AssetKind::Prefab | AssetKind::Effect, [Way::Key(list), Way::At(i), ..])
                        if list == "entities" =>
                    {
                        Some(entity(&whole["entities"][*i]))
                    }
                    _ => None,
                };
                let place = Place::Asset {
                    name: name.clone(),
                    line,
                    entity,
                    field: field(way),
                };
                uses.of.entry(word.to_string()).or_default().push(place);
            });
        }
        let mut sorted: Vec<&str> = self.keys.iter().map(String::as_str).collect();
        sorted.sort_unstable();
        for file in self.code.iter().filter(|f| f.ends_with(".rs")) {
            let Ok(bytes) = std::fs::read(self.root.join(file)) else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
            let mut lines = text.lines().enumerate();
            let mut last = (0, "");
            for literal in literals(&bytes, Lang::Code) {
                let mut place = |number: u32| {
                    while last.0 < number {
                        let Some((i, line)) = lines.next() else { break };
                        last = (i as u32 + 1, line.trim());
                    }
                    Place::Code(Line {
                        file: file.clone(),
                        line: number,
                        text: last.1.to_string(),
                    })
                };
                if self.keys.contains(&literal.text) {
                    uses.of
                        .entry(literal.text.clone())
                        .or_default()
                        .push(place(literal.line));
                } else if let Some(start) = beginning(&literal.text) {
                    let at = sorted.partition_point(|key| *key < start);
                    if sorted.get(at).is_some_and(|key| key.starts_with(start)) {
                        uses.beginnings.push((start.to_string(), place(literal.line)));
                    }
                }
            }
        }
        uses
    }
}

/// What a text of the code says of a key that is put together: `item.` in
/// `"item."` and in `format!("item.{name}")`.
fn beginning(text: &str) -> Option<&str> {
    let start = text.split_once('{').map_or(text, |(start, _)| start);
    let ends = start.ends_with(['.', '_', '-', '/', ':']) && start.len() > 1;
    (ends && !start.contains(char::is_whitespace)).then_some(start)
}

fn is_menu(whole: &Value) -> bool {
    whole["format"] == "ponko-ui"
}

/// Whether a text there may be a key: in a menu only where it says so, and
/// what an entity is called is no text for the player.
fn can_be_key(way: &[Way], menu: bool) -> bool {
    let last = way.iter().rev().find_map(|step| match step {
        Way::Key(key) => Some(key.as_str()),
        Way::At(_) => None,
    });
    match last {
        Some(key) if menu => key.ends_with("_key") || key == "item_keys",
        Some(key) => key != "EntityName" && key != "format",
        None => false,
    }
}

fn entity(value: &Value) -> (Option<Id>, String) {
    let mut entity = Entity::new(value["components"].clone());
    if let Some(prefab) = value.get("prefab") {
        entity.extra.insert("prefab".into(), prefab.clone());
    }
    (value["entity"].as_u64(), entity.label())
}

/// `Text3D: text`, or `root › play: text_key`.
fn field(way: &[Way]) -> String {
    let keys = way.iter().filter_map(|step| match step {
        Way::Key(key) if key != "entities" && key != "components" => Some(key.as_str()),
        _ => None,
    });
    let mut keys: Vec<&str> = keys.collect();
    let last = keys.pop().unwrap_or_default();
    if keys.is_empty() {
        last.to_string()
    } else {
        format!("{}: {last}", keys.join(" › "))
    }
}

/// `old` is called `new` now: changes the levels that are open, and gives
/// the other files as they are to be then.
pub fn follow(editor: &mut Editor, folder: &str, old: &str, new: &str) -> Files {
    let Some(project) = &editor.project else {
        return Files::new();
    };
    let mut files = Files::new();
    for (name, _) in assets(project, folder) {
        if let Some(mut level) = editor.take_level(&name) {
            let mut changed = Vec::new();
            for &id in level.doc.ids() {
                let Some(entity) = level.doc.entity(id) else { continue };
                for (component, value) in &entity.components {
                    if component != "EntityName" {
                        let mut value = value.clone();
                        if replace(&mut value, old, new) {
                            changed.push((id, component.clone(), value));
                        }
                    }
                }
            }
            if !changed.is_empty() {
                level.doc.edit(format!("{old} is {new} now"), |tx| {
                    for (id, component, value) in changed {
                        tx.set(id, &component, value);
                    }
                });
            }
            editor.put_level(level);
            continue;
        }
        let Some(project) = &editor.project else { break };
        let Ok(text) = std::fs::read_to_string(project.file(&name)) else {
            continue;
        };
        if let Some(text) = with_new_key(&text, old, new) {
            files.push((name, Some(text.into_bytes())));
        }
    }
    files
}

fn replace(value: &mut Value, old: &str, new: &str) -> bool {
    match value {
        Value::String(text) if text == old => {
            *text = new.to_string();
            true
        }
        Value::Array(list) => list.iter_mut().fold(false, |any, v| replace(v, old, new) | any),
        Value::Object(map) => map.values_mut().fold(false, |any, v| replace(v, old, new) | any),
        _ => false,
    }
}

/// The JSON `text` with the key `old` called `new`, if it names it.
fn with_new_key(text: &str, old: &str, new: &str) -> Option<String> {
    if !text.contains(old) {
        return None;
    }
    let menu = is_menu(&serde_json::from_str(text).ok()?);
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    patch::walk(text, &mut |way, at, word| {
        if word == old && can_be_key(way, menu) {
            out.push_str(&text[from..at.start]);
            out.push_str(&Value::from(new).to_string());
            from = at.end;
        }
    });
    (from > 0).then(|| out + &text[from..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_key_goes_where_the_old_one_was_meant() {
        let level = r#"{"entities": [ { "entity": 1, "components": { "EntityName": "shop.open",
            "Text3D": { "text":"shop.open" , "shop.open": [ "shop.open" ] } } } ] }"#;
        let new = with_new_key(level, "shop.open", "shop.\"o\"").unwrap();
        assert_eq!(
            new,
            level
                .replacen(r#""text":"shop.open""#, r#""text":"shop.\"o\"""#, 1)
                .replace(r#"[ "shop.open" ]"#, r#"[ "shop.\"o\"" ]"#)
        );
        let menu = r#"{ "format": "ponko-ui", "root": { "text": "a.b", "text_key": "a.b", "item_keys": ["a.b"] } }"#;
        let new = with_new_key(menu, "a.b", "c").unwrap();
        assert_eq!(
            new,
            r#"{ "format": "ponko-ui", "root": { "text": "a.b", "text_key": "c", "item_keys": ["c"] } }"#
        );
    }

    #[test]
    fn a_key_that_is_put_together_is_known_by_its_beginning() {
        assert_eq!(beginning("item."), Some("item."));
        assert_eq!(beginning("item.{name}.title"), Some("item."));
        assert_eq!(beginning("{name}"), None);
        assert_eq!(beginning("Press any key: "), None);
    }
}
