//! Folders of the hierarchy: they put the entities of a level in order and
//! do nothing in the game. The level keeps them under `"editor"`, which the
//! engine passes over:
//!
//! ```json
//! { "format": "ponko-world",
//!   "editor": { "folders": [{ "id": 1, "name": "Enemies" }, { "id": 2, "name": "Crabs", "in": 1 }] },
//!   "entities": [{ "entity": 7, "editor": { "folder": 2 }, "components": {} }] }
//! ```
//!
//! Only entities that hang off nothing are in one. A folder is listed where
//! the first of its entities is, and an empty one at the end.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::document::{Document, Entity, Id, Tx};

pub type FolderId = u64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    pub id: FolderId,
    pub name: String,
    /// The folder it is in.
    pub within: Option<FolderId>,
}

/// The folders of a level by their ids.
pub fn all(doc: &Document) -> BTreeMap<FolderId, Folder> {
    let list = doc.extra().get("editor").and_then(|e| e["folders"].as_array());
    let read = |value: &Value| {
        let id = value["id"].as_u64()?;
        let name = value["name"].as_str().unwrap_or("Folder").to_string();
        let within = value["in"].as_u64().filter(|&up| up != id);
        Some((id, Folder { id, name, within }))
    };
    let mut folders: BTreeMap<FolderId, Folder> = list.into_iter().flatten().filter_map(read).collect();
    // Whoever edits the file by hand may name one that isn't there, or go
    // round in circles.
    let ids: Vec<FolderId> = folders.keys().copied().collect();
    for id in ids {
        if above(&folders, id).is_none() {
            folders.entry(id).and_modify(|f| f.within = None);
        }
    }
    folders
}

/// The folders `id` is in, from the nearest up; `None` if they lead nowhere.
fn above(folders: &BTreeMap<FolderId, Folder>, id: FolderId) -> Option<Vec<FolderId>> {
    let mut out = Vec::new();
    let mut at = folders.get(&id)?;
    while let Some(up) = at.within {
        if up == id || out.contains(&up) {
            return None;
        }
        at = folders.get(&up)?;
        out.push(up);
    }
    Some(out)
}

/// The folder an entity says it is in.
pub fn of(entity: &Entity) -> Option<FolderId> {
    entity.extra.get("editor")?["folder"].as_u64()
}

/// One line of the list before it is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Item {
    Entity(Id),
    Folder(FolderId),
}

/// What is listed under what: the entities that hang off nothing, in their
/// folders.
#[derive(Debug, Default)]
pub struct Shelves {
    pub folders: BTreeMap<FolderId, Folder>,
    pub top: Vec<Item>,
    within: BTreeMap<FolderId, Vec<Item>>,
}

impl Shelves {
    pub fn new(doc: &Document) -> Self {
        let mut shelves = Self {
            folders: all(doc),
            ..Self::default()
        };
        let mut placed = HashSet::new();
        for &id in &doc.tree().roots {
            let folder = doc.entity(id).and_then(|e| of(e));
            match folder.filter(|f| shelves.folders.contains_key(f)) {
                Some(folder) => {
                    shelves.place(folder, &mut placed);
                    shelves.within.entry(folder).or_default().push(Item::Entity(id));
                }
                None => shelves.top.push(Item::Entity(id)),
            }
        }
        let empty: Vec<FolderId> = shelves.folders.keys().copied().collect();
        for folder in empty {
            shelves.place(folder, &mut placed);
        }
        shelves
    }

    fn place(&mut self, folder: FolderId, placed: &mut HashSet<FolderId>) {
        if !placed.insert(folder) {
            return;
        }
        match self.folders[&folder].within {
            Some(up) => {
                self.place(up, placed);
                self.within.entry(up).or_default().push(Item::Folder(folder));
            }
            None => self.top.push(Item::Folder(folder)),
        }
    }

    pub fn items(&self, folder: FolderId) -> &[Item] {
        self.within.get(&folder).map_or(&[], Vec::as_slice)
    }

    /// The entities in `folder` and the folders in it, as they are listed.
    pub fn entities(&self, folder: FolderId) -> Vec<Id> {
        let mut out = Vec::new();
        let mut open: Vec<Item> = self.items(folder).iter().rev().copied().collect();
        while let Some(item) = open.pop() {
            match item {
                Item::Entity(id) => out.push(id),
                Item::Folder(id) => open.extend(self.items(id).iter().rev()),
            }
        }
        out
    }

    /// Whether `folder` is `above` or somewhere in it.
    pub fn is_in(&self, folder: FolderId, above_it: FolderId) -> bool {
        folder == above_it || above(&self.folders, folder).is_some_and(|up| up.contains(&above_it))
    }
}

/// Writes the folders of the level.
fn write(tx: &mut Tx, folders: &BTreeMap<FolderId, Folder>) {
    let list: Vec<Value> = folders
        .values()
        .map(|f| match f.within {
            Some(up) => json!({ "id": f.id, "name": f.name, "in": up }),
            None => json!({ "id": f.id, "name": f.name }),
        })
        .collect();
    let mut editor = tx.doc().extra().get("editor").cloned().unwrap_or_else(|| json!({}));
    let Some(keys) = editor.as_object_mut() else { return };
    if list.is_empty() {
        keys.remove("folders");
    } else {
        keys.insert("folders".into(), Value::Array(list));
    }
    let empty = keys.is_empty();
    tx.set_extra("editor", (!empty).then_some(editor));
}

/// Makes a folder called `name` in `within`.
pub fn add(tx: &mut Tx, name: &str, within: Option<FolderId>) -> FolderId {
    let mut folders = all(tx.doc());
    let id = folders.keys().next_back().map_or(1, |last| last + 1);
    let name = name.to_string();
    folders.insert(id, Folder { id, name, within });
    write(tx, &folders);
    id
}

pub fn rename(tx: &mut Tx, id: FolderId, name: &str) {
    let mut folders = all(tx.doc());
    if let Some(folder) = folders.get_mut(&id) {
        folder.name = name.to_string();
        write(tx, &folders);
    }
}

/// Puts folder `id` in `within`, unless it would be in itself.
pub fn put_folder(tx: &mut Tx, id: FolderId, within: Option<FolderId>) {
    let mut folders = all(tx.doc());
    let circle = |up: FolderId| up == id || above(&folders, up).is_some_and(|all| all.contains(&id));
    if within.is_some_and(circle) {
        return;
    }
    if let Some(folder) = folders.get_mut(&id) {
        folder.within = within;
        write(tx, &folders);
    }
}

/// Takes folder `id` away; what is in it goes to the folder it was in.
pub fn remove(tx: &mut Tx, id: FolderId) {
    let mut folders = all(tx.doc());
    let Some(gone) = folders.remove(&id) else { return };
    for folder in folders.values_mut().filter(|f| f.within == Some(id)) {
        folder.within = gone.within;
    }
    let ids = tx.doc().ids().to_vec();
    let inside = |&id_of: &Id| tx.doc().entity(id_of).is_some_and(|e| of(e) == Some(id));
    let inside: Vec<Id> = ids.into_iter().filter(inside).collect();
    write(tx, &folders);
    for entity in inside {
        put(tx, entity, gone.within);
    }
}

/// Takes folder `id` away with those in it. Entities that say they are in
/// one of them are in none then.
pub fn remove_all(tx: &mut Tx, id: FolderId) {
    let mut folders = all(tx.doc());
    let gone: HashSet<FolderId> = folders
        .keys()
        .copied()
        .filter(|&f| f == id || above(&folders, f).is_some_and(|up| up.contains(&id)))
        .collect();
    folders.retain(|id, _| !gone.contains(id));
    write(tx, &folders);
}

/// Says that entity `id` is in `folder`, or in none.
pub fn put(tx: &mut Tx, id: Id, folder: Option<FolderId>) {
    if tx.doc().entity(id).is_none_or(|e| of(e) == folder) {
        return;
    }
    tx.update(id, |entity| {
        let editor = entity.extra.entry("editor").or_insert_with(|| json!({}));
        let Some(keys) = editor.as_object_mut() else { return };
        match folder {
            Some(folder) => keys.insert("folder".into(), json!(folder)),
            None => keys.remove("folder"),
        };
        if keys.is_empty() {
            entity.extra.remove("editor");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(doc: &Document) -> String {
        fn list(shelves: &Shelves, doc: &Document, items: &[Item], out: &mut String) {
            for item in items {
                match item {
                    Item::Entity(id) => out.push_str(&doc.label(*id)),
                    Item::Folder(id) => {
                        out.push_str(&shelves.folders[id].name);
                        out.push('(');
                        list(shelves, doc, shelves.items(*id), out);
                        out.push(')');
                    }
                }
            }
        }
        let shelves = Shelves::new(doc);
        let mut out = String::new();
        list(&shelves, doc, &shelves.top, &mut out);
        out
    }

    #[test]
    fn folders_order_the_list_and_survive_saving() {
        let mut doc = Document::new();
        let ids = doc.edit("Add", |tx| {
            ["A", "B", "C"].map(|name| tx.spawn(Entity::new(json!({ "EntityName": name }))))
        });
        let (outer, inner) = doc.edit("Folders", |tx| {
            let outer = add(tx, "X", None);
            let inner = add(tx, "Y", Some(outer));
            add(tx, "Z", None);
            put(tx, ids[1], Some(inner));
            (outer, inner)
        });
        assert_eq!(names(&doc), "AX(Y(B))CZ()");
        assert_eq!(Shelves::new(&doc).entities(outer), [ids[1]]);
        let again = Document::parse(&doc.text()).unwrap();
        assert_eq!(names(&again), "AX(Y(B))CZ()");
        doc.edit("Into itself", |tx| put_folder(tx, outer, Some(inner)));
        assert_eq!(names(&doc), "AX(Y(B))CZ()");
        doc.edit("Remove", |tx| remove(tx, inner));
        assert_eq!(names(&doc), "AX(B)CZ()");
        doc.undo();
        assert_eq!(names(&doc), "AX(Y(B))CZ()");
        doc.undo();
        assert_eq!(names(&doc), "ABC");
        assert!(!doc.text().contains("editor"));
    }

    #[test]
    fn folders_that_go_round_in_circles_are_all_listed() {
        let text = r#"{ "format": "ponko-world", "version": 1, "entities": [],
            "editor": { "folders": [{ "id": 1, "name": "A", "in": 2 }, { "id": 2, "name": "B", "in": 1 },
                                    { "id": 3, "name": "C", "in": 9 }] } }"#;
        let doc = Document::parse(text).unwrap();
        let shelves = Shelves::new(&doc);
        assert_eq!(shelves.folders.len(), 3);
        assert_eq!(names(&doc).matches('(').count(), 3);
    }
}
