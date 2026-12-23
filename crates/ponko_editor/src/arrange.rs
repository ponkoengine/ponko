//! Putting entities in order, under each other, into groups and into
//! folders. The hierarchy's drags and the commands call these; each call is
//! one undo step.

use std::collections::{HashMap, HashSet};

use ponko::{d2, d3};
use serde_json::json;

use crate::document::{Document, Entity, Id, LINKS, Spot, Tx};
use crate::entities::{Names, describe, topmost};
use crate::folders::{self, FolderId, Item, Shelves};
use crate::level::{Level, Selection};
use crate::transform;

/// Where in the hierarchy something goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Put {
    /// Under an entity or into a folder, after what is there.
    Into(Item),
    Before(Item),
    After(Item),
    /// Off everything, at the end.
    End,
}

/// The same, as the document has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Home {
    parent: Option<Id>,
    folder: Option<FolderId>,
    spot: Spot,
}

/// Its parent, if that is there.
pub fn parent(doc: &Document, id: Id) -> Option<Id> {
    doc.entity(id)?.parent().filter(|&up| doc.entity(up).is_some())
}

/// What `id` hangs off in the end; itself if it hangs off nothing.
pub fn top(doc: &Document, id: Id) -> Id {
    let mut at = id;
    for _ in 0..256 {
        let Some(up) = parent(doc, at) else { break };
        at = up;
    }
    at
}

fn folder_of(doc: &Document, id: Id) -> Option<FolderId> {
    doc.entity(id).and_then(|e| folders::of(e))
}

/// The items beside `item`: in its folder, or at the top.
fn beside(shelves: &Shelves, folder: Option<FolderId>) -> &[Item] {
    folder.map_or(&shelves.top, |folder| shelves.items(folder))
}

/// Finds the place `to` when `moved` go there.
fn home(doc: &Document, shelves: &Shelves, to: Put, moved: &HashSet<Id>) -> Home {
    let stays = |id: &Id| !moved.contains(id);
    let first = |item: Item| match item {
        Item::Entity(id) => Some(id),
        Item::Folder(id) => shelves.entities(id).into_iter().find(stays),
    };
    let last = |folder: FolderId| {
        let last = shelves.entities(folder).into_iter().rev().find(stays);
        last.map_or(Spot::End, Spot::After)
    };
    let end = Home {
        parent: None,
        folder: None,
        spot: Spot::End,
    };
    match to {
        Put::End => end,
        Put::Into(Item::Entity(id)) => {
            let tree = doc.tree();
            let after = tree.children(id).iter().copied().rev().find(stays);
            Home {
                parent: Some(id),
                folder: None,
                spot: Spot::After(after.unwrap_or(id)),
            }
        }
        Put::Into(Item::Folder(id)) => Home {
            folder: Some(id),
            spot: last(id),
            ..end
        },
        Put::Before(Item::Entity(id)) | Put::After(Item::Entity(id)) => {
            let parent = parent(doc, id);
            Home {
                parent,
                folder: folder_of(doc, id).filter(|_| parent.is_none()),
                spot: if matches!(to, Put::Before(_)) {
                    Spot::Before(id)
                } else {
                    Spot::After(id)
                },
            }
        }
        Put::Before(item @ Item::Folder(id)) => Home {
            folder: shelves.folders.get(&id).and_then(|f| f.within),
            spot: first(item).map_or(Spot::End, Spot::Before),
            ..end
        },
        Put::After(item @ Item::Folder(id)) => {
            let folder = shelves.folders.get(&id).and_then(|f| f.within);
            // A folder is listed where its first entity is, so what comes
            // after it says where that is.
            let next = beside(shelves, folder).iter().skip_while(|&&other| other != item);
            let next = next.skip(1).find_map(|&item| first(item).filter(stays));
            Home {
                folder,
                spot: next.map_or_else(|| last(id), Spot::Before),
                ..end
            }
        }
    }
}

/// `ids` in the order they are listed in the file.
fn in_order(doc: &Document, ids: &[Id]) -> Vec<Id> {
    let set: HashSet<Id> = ids.iter().copied().collect();
    doc.ids().iter().copied().filter(|id| set.contains(id)).collect()
}

/// The numbers the inspector shows for its place.
struct Numbers(Option<d2::Transform>, Option<d3::Transform>);

impl Numbers {
    fn of(doc: &Document, id: Id) -> Self {
        Self(
            transform::local_2d(doc, id).or_else(|| transform::world_2d(doc, id)),
            transform::local_3d(doc, id).or_else(|| transform::world_3d(doc, id)),
        )
    }

    fn give(self, tx: &mut Tx, id: Id) {
        if let Some(at) = self.1 {
            transform::place_local_3d(tx, id, &at);
        } else if let Some(at) = self.0 {
            transform::place_local_2d(tx, id, &at);
        }
    }
}

/// Hangs `id` off `parent`: where it is, or with the `numbers` of its place
/// that it had.
fn hang(tx: &mut Tx, id: Id, to: Option<Id>, numbers: bool) {
    if parent(tx.doc(), id) != to {
        let kept = numbers.then(|| Numbers::of(tx.doc(), id));
        transform::set_parent(tx, id, to);
        if let Some(kept) = kept {
            kept.give(tx, id);
        }
    }
}

/// Puts `ids`, with everything under them, where `to` says. They stay
/// where they are in the world, or with `numbers` keep the numbers of their
/// place. Whether anything changed.
pub fn put(level: &mut Level, ids: &[Id], to: Put, numbers: bool) -> bool {
    let doc = &level.doc;
    let shelves = Shelves::new(doc);
    let ids = in_order(doc, &topmost(doc, ids));
    let Home {
        parent: up,
        folder,
        spot,
    } = home(doc, &shelves, to, &ids.iter().copied().collect());
    let fits = |id: &Id| {
        let Some(up) = up else { return true };
        let can = match (doc.entity(*id), doc.entity(up)) {
            (Some(child), Some(to)) => transform::can_hang(child, to),
            _ => false,
        };
        can && !doc.is_under(up, *id)
    };
    let ids: Vec<Id> = ids.into_iter().filter(fits).collect();
    if ids.is_empty() {
        return false;
    }
    let what = describe(doc, &ids);
    let label = match up {
        _ if ids.iter().all(|&id| parent(doc, id) == up) => format!("Move {what}"),
        Some(up) => format!("Attach {what} to {}", doc.label(up)),
        None => format!("Detach {what}"),
    };
    let before = doc.revision();
    level.doc.edit(label, |tx| {
        for &id in &ids {
            hang(tx, id, up, numbers);
            folders::put(tx, id, folder);
        }
        tx.place(&ids, spot);
    });
    level.doc.revision() != before
}

/// Puts a folder with everything in it where `to` says; not into itself,
/// and not under an entity. Whether anything changed.
pub fn put_folder(level: &mut Level, id: FolderId, to: Put) -> bool {
    let doc = &level.doc;
    let shelves = Shelves::new(doc);
    let ids = shelves.entities(id);
    let home = home(doc, &shelves, to, &ids.iter().copied().collect());
    let Some(folder) = shelves.folders.get(&id) else {
        return false;
    };
    if home.parent.is_some() || home.folder.is_some_and(|to| shelves.is_in(to, id)) {
        return false;
    }
    let before = doc.revision();
    level.doc.edit(format!("Move {}", folder.name), |tx| {
        folders::put_folder(tx, id, home.folder);
        tx.place(&ids, home.spot);
    });
    level.doc.revision() != before
}

/// Hangs `ids` off `parent`, or takes them off what they hang off and puts
/// them after it. They stay where they are. Whether anything changed.
pub fn set_parent(level: &mut Level, ids: &[Id], to: Option<Id>) -> bool {
    if let Some(up) = to {
        return put(level, ids, Put::Into(Item::Entity(up)), false);
    }
    let doc = &level.doc;
    let mut ids = in_order(doc, &topmost(doc, ids));
    ids.retain(|&id| parent(doc, id).is_some());
    if ids.is_empty() {
        return false;
    }
    let mut after: Vec<(Id, Vec<Id>)> = Vec::new();
    let mut at: HashMap<Id, usize> = HashMap::new();
    for &id in &ids {
        let top = top(doc, id);
        let i = *at.entry(top).or_insert_with(|| {
            after.push((top, Vec::new()));
            after.len() - 1
        });
        after[i].1.push(id);
    }
    level.doc.edit(format!("Detach {}", describe(&level.doc, &ids)), |tx| {
        for (top, ids) in after {
            let folder = folder_of(tx.doc(), top);
            for &id in &ids {
                transform::set_parent(tx, id, None);
                folders::put(tx, id, folder);
            }
            tx.place(&ids, Spot::After(top));
        }
    });
    true
}

/// Where something new goes in the list: after what is selected.
pub fn after_selection(doc: &Document, selection: &Selection) -> (Option<FolderId>, Spot) {
    if let Some(folder) = selection.folder() {
        let last = Shelves::new(doc).entities(folder).last().copied();
        return (Some(folder), last.map_or(Spot::End, Spot::After));
    }
    match selection.primary().filter(|&id| doc.entity(id).is_some()) {
        Some(id) => {
            let top = top(doc, id);
            (folder_of(doc, top), Spot::After(top))
        }
        None => (None, Spot::End),
    }
}

/// Puts the selected entities under a new empty one in their middle, which
/// takes the place of the first of them. The one picked last says whether
/// that is a 2D or a 3D group; what can't join it stays as it is.
pub fn group(level: &mut Level) {
    let doc = &level.doc;
    let kind = ["Transform3D", "Transform2D"].into_iter().find(|kind| {
        let last = level.selection.ids().iter().rev().copied();
        let placed = last.filter_map(|id| doc.entity(id));
        let mut placed = placed.filter(|e| e.has("Transform2D") || e.has("Transform3D"));
        placed.next().is_some_and(|e| e.has(kind))
    });
    let Some(kind) = kind else { return };
    let joins = level.selection.ids().iter().copied();
    let joins: Vec<Id> = joins.filter(|&id| doc.component(id, kind).is_some()).collect();
    let ids = in_order(doc, &topmost(doc, &joins));
    let Some(&first) = ids.first() else { return };
    let count = ids.len() as f32;
    let place = if kind == "Transform3D" {
        let at = ids
            .iter()
            .filter_map(|&id| Some(transform::world_3d(doc, id)?.position));
        transform::write_3d(&d3::Transform::at(at.sum::<ponko::prelude::Vec3>() / count))
    } else {
        let at = ids
            .iter()
            .filter_map(|&id| Some(transform::world_2d(doc, id)?.position));
        transform::write_2d(&d2::Transform::at(at.sum::<ponko::prelude::Vec2>() / count))
    };
    let up = parent(doc, first);
    let shared = ids.iter().all(|&id| parent(doc, id) == up);
    let (up, spot) = if shared {
        (up, Spot::Before(first))
    } else {
        (None, Spot::After(top(doc, first)))
    };
    let folder = folder_of(doc, top(doc, first)).filter(|_| up.is_none());
    let mut entity = Entity::new(json!({ "EntityName": "Group", kind: place }));
    Names::of(doc).give(&mut entity);
    let group = level.doc.edit(format!("Group {}", describe(doc, &ids)), |tx| {
        let group = tx.spawn(entity);
        transform::set_parent(tx, group, up);
        folders::put(tx, group, folder);
        tx.place(&[group], spot);
        for &id in &ids {
            transform::set_parent(tx, id, Some(group));
            folders::put(tx, id, None);
        }
        tx.place(&ids, Spot::After(group));
        group
    });
    level.selection.set([group]);
}

/// Whether an entity does nothing but hold others together.
fn only_groups(entity: &Entity) -> bool {
    let bare = |name: &String| ["EntityName", "Transform2D", "Transform3D"].contains(&name.as_str());
    let link = |name: &String| LINKS.contains(&name.as_str());
    entity.prefab().is_none() && entity.components.keys().all(|name| bare(name) || link(name))
}

/// Whether there is something [`ungroup`] takes apart.
pub fn can_ungroup(level: &Level) -> bool {
    let tree = level.doc.tree();
    level.selection.folder().is_some() || level.selection.ids().iter().any(|&id| !tree.children(id).is_empty())
}

/// Puts what is under the selected entities where these are, and removes
/// those that were only there to hold it. A folder is taken away from
/// around its contents.
pub fn ungroup(level: &mut Level) {
    if let Some(folder) = level.selection.folder() {
        let name = folders::all(&level.doc)
            .remove(&folder)
            .map_or(String::new(), |f| f.name);
        let ids = level.selection.ids().to_vec();
        level
            .doc
            .edit(format!("Ungroup {name}"), |tx| folders::remove(tx, folder));
        level.selection.set(ids);
        return;
    }
    let doc = &level.doc;
    let tree = doc.tree();
    let mut groups = topmost(doc, level.selection.ids());
    groups.retain(|&id| !tree.children(id).is_empty());
    if groups.is_empty() {
        return;
    }
    let label = format!("Ungroup {}", describe(doc, &groups));
    let free = level.doc.edit(label, |tx| {
        let mut free = Vec::new();
        for group in groups {
            let children = tree.children(group);
            let (up, folder) = (parent(tx.doc(), group), folder_of(tx.doc(), group));
            for &id in children {
                transform::set_parent(tx, id, up);
                folders::put(tx, id, folder.filter(|_| up.is_none()));
            }
            tx.place(children, Spot::After(group));
            if tx.doc().entity(group).is_some_and(|e| only_groups(e)) {
                tx.despawn(&[group]);
            }
            free.extend_from_slice(children);
        }
        free
    });
    level.selection.set(free);
}

/// Makes a folder around the selected entities that hang off nothing, or an
/// empty one inside the selected folder, and selects it.
pub fn new_folder(level: &mut Level) -> FolderId {
    let doc = &level.doc;
    let within = level.selection.folder();
    let mut ids = in_order(doc, level.selection.ids());
    ids.retain(|&id| within.is_none() && parent(doc, id).is_none());
    let within = within.or_else(|| ids.first().and_then(|&id| folder_of(doc, id)));
    let all = folders::all(doc);
    let taken = |name: &str| all.values().any(|f| f.name == name);
    let name = std::iter::once("Folder".to_string())
        .chain((2..).map(|n| format!("Folder ({n})")))
        .find(|name| !taken(name))
        .unwrap_or_default();
    let folder = level.doc.edit("New Folder", |tx| {
        let folder = folders::add(tx, &name, within);
        for &id in &ids {
            folders::put(tx, id, Some(folder));
        }
        if let Some(&first) = ids.first() {
            tx.place(&ids, Spot::Before(first));
        }
        folder
    });
    level.selection.set_folder(folder, ids);
    folder
}

/// Adds an empty entity under the primary selection, where that is, and
/// selects it.
pub fn add_child(level: &mut Level) -> Option<Id> {
    let doc = &level.doc;
    let up = level.selection.primary()?;
    let (kind, link) = match doc.entity(up)? {
        e if e.has("Transform3D") => ("Transform3D", "Attached3D"),
        e if e.has("Transform2D") => ("Transform2D", "Attached"),
        _ => return None,
    };
    let place = match kind {
        "Transform3D" => transform::write_3d(&transform::world_3d(doc, up)?),
        _ => transform::write_2d(&transform::world_2d(doc, up)?),
    };
    let mut entity = Entity::new(json!({ "EntityName": "Empty", kind: place, link: { "to": up } }));
    Names::of(doc).give(&mut entity);
    let last = doc.tree().children(up).last().copied();
    let id = level.doc.edit(format!("Add {}", entity.label()), |tx| {
        let id = tx.spawn(entity);
        // The scale is the entity's own: that of its parent is not its.
        if let Some(mut at) = transform::local_2d(tx.doc(), id) {
            at.scale = ponko::prelude::Vec2::ONE;
            transform::place_local_2d(tx, id, &at);
        }
        tx.place(&[id], Spot::After(last.unwrap_or(up)));
        id
    });
    level.selection.set([id]);
    Some(id)
}

/// The files of the prefabs whose instances the level has, the one added
/// last first.
pub fn prefabs_used(doc: &Document) -> Vec<String> {
    let mut newest: HashMap<&str, Id> = HashMap::new();
    for &id in doc.ids() {
        if let Some(file) = doc.entity(id).and_then(|e| e.prefab()) {
            let at = newest.entry(file).or_default();
            *at = id.max(*at);
        }
    }
    let mut list: Vec<(&str, Id)> = newest.into_iter().collect();
    list.sort_by_key(|&(file, id)| (std::cmp::Reverse(id), file));
    list.into_iter().map(|(file, _)| file.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A level with entities `names` in a row, 10 apart.
    fn level(names: &str) -> (Level, Vec<Id>) {
        let path = std::path::Path::new("a.json");
        let mut level = Level::new("a.json", path, Document::new());
        let ids = level.doc.edit("Add", |tx| {
            let each = names.chars().enumerate().map(|(i, name)| {
                let at = json!({ "position": [i as f32 * 10.0, 0.0] });
                json!({ "EntityName": name.to_string(), "Transform2D": at })
            });
            each.map(|value| tx.spawn(Entity::new(value))).collect()
        });
        (level, ids)
    }

    /// The hierarchy as text: `A(BC)` for children, `F[D]` for folders.
    fn shown(level: &Level) -> String {
        fn entity(level: &Level, id: Id, out: &mut String) {
            out.push_str(&level.doc.label(id));
            let tree = level.doc.tree();
            if !tree.children(id).is_empty() {
                out.push('(');
                tree.children(id).iter().for_each(|&id| entity(level, id, out));
                out.push(')');
            }
        }
        fn items(level: &Level, shelves: &Shelves, list: &[Item], out: &mut String) {
            for item in list {
                match *item {
                    Item::Entity(id) => entity(level, id, out),
                    Item::Folder(id) => {
                        out.push_str(&shelves.folders[&id].name);
                        out.push('[');
                        items(level, shelves, shelves.items(id), out);
                        out.push(']');
                    }
                }
            }
        }
        let shelves = Shelves::new(&level.doc);
        let mut out = String::new();
        items(level, &shelves, &shelves.top, &mut out);
        out
    }

    fn x(level: &Level, id: Id) -> f32 {
        transform::world_2d(&level.doc, id).unwrap().position.x
    }

    #[test]
    fn things_go_between_others_and_under_them_and_stay_where_they_are() {
        let (mut level, ids) = level("ABCD");
        let [a, b, c, d] = ids[..] else { unreachable!() };
        assert!(put(&mut level, &[d, b], Put::Before(Item::Entity(a)), false));
        assert_eq!(shown(&level), "BDAC", "in the order they had");
        assert!(put(&mut level, &[b], Put::Into(Item::Entity(c)), false));
        assert!(put(&mut level, &[a], Put::Before(Item::Entity(b)), false));
        assert_eq!(shown(&level), "DC(AB)");
        assert_eq!((x(&level, a), x(&level, b)), (0.0, 10.0));
        assert_eq!(level.doc.undo_label(), Some("Attach A to C"));
        assert!(
            !put(&mut level, &[c], Put::After(Item::Entity(a)), false),
            "not under itself"
        );
        assert!(put(&mut level, &[a], Put::After(Item::Entity(b)), false));
        assert_eq!(shown(&level), "DC(BA)");
        assert!(
            !put(&mut level, &[a], Put::After(Item::Entity(b)), false),
            "nothing to do"
        );
        // With its numbers it is as far from its parent as it was from 0.
        assert!(put(&mut level, &[d], Put::Into(Item::Entity(c)), true));
        assert_eq!(x(&level, d), 50.0);
        assert!(put(&mut level, &[d], Put::End, true));
        assert_eq!((shown(&level).as_str(), x(&level, d)), ("C(BA)D", 30.0));
        while level.doc.undo_label() != Some("Add") {
            level.doc.undo();
        }
        assert_eq!(shown(&level), "ABCD");
        let again = Document::parse(&level.doc.text()).unwrap();
        assert_eq!(again.ids(), level.doc.ids());
    }

    #[test]
    fn folders_take_things_in_and_move_with_them() {
        let (mut level, ids) = level("ABCDE");
        let [a, b, c, d, e] = ids[..] else { unreachable!() };
        level.selection.set([d, b]);
        let folder = new_folder(&mut level);
        assert_eq!(shown(&level), "AFolder[BD]CE");
        assert_eq!(level.selection.folder(), Some(folder));
        assert!(put(&mut level, &[e], Put::Before(Item::Entity(d)), false));
        assert!(put(&mut level, &[a], Put::After(Item::Folder(folder)), false));
        assert_eq!(shown(&level), "Folder[BED]AC");
        assert!(put(&mut level, &[b], Put::End, false));
        assert_eq!(shown(&level), "Folder[ED]ACB");
        assert!(put_folder(&mut level, folder, Put::After(Item::Entity(c))));
        assert_eq!(shown(&level), "ACFolder[ED]B");
        let empty = {
            level.selection.clear();
            new_folder(&mut level)
        };
        assert!(put_folder(&mut level, folder, Put::Into(Item::Folder(empty))));
        assert!(
            !put_folder(&mut level, empty, Put::Into(Item::Folder(folder))),
            "a circle"
        );
        assert!(!put_folder(&mut level, empty, Put::Into(Item::Entity(a))));
        assert_eq!(shown(&level), "ACBFolder (2)[Folder[ED]]");
        assert!(put(&mut level, &[d], Put::Into(Item::Entity(e)), false));
        assert_eq!(folder_of(&level.doc, d), None, "its parent says where it is");
        assert!(set_parent(&mut level, &[d], None));
        assert_eq!(shown(&level), "ACBFolder (2)[Folder[ED]]");
        level.selection.set_folder(folder, [e, d]);
        ungroup(&mut level);
        assert_eq!(shown(&level), "ACBFolder (2)[ED]");
        assert_eq!(level.selection.ids(), [e, d]);
    }

    #[test]
    fn a_group_takes_the_place_of_its_first_and_comes_apart_again() {
        let (mut level, ids) = level("ABCD");
        level.selection.set([ids[3], ids[1]]);
        group(&mut level);
        assert_eq!(shown(&level), "AGroup(BD)C");
        let group = level.selection.primary().unwrap();
        assert_eq!(x(&level, group), 20.0);
        let child = add_child(&mut level).unwrap();
        assert_eq!((shown(&level).as_str(), x(&level, child)), ("AGroup(BDEmpty)C", 20.0));
        level.doc.undo();
        level.selection.set([group]);
        assert!(can_ungroup(&level));
        ungroup(&mut level);
        assert_eq!(shown(&level), "ABDC");
        assert_eq!((x(&level, ids[1]), x(&level, ids[3])), (10.0, 30.0));
        assert_eq!(level.selection.ids(), [ids[1], ids[3]]);
        level.doc.undo();
        assert_eq!(shown(&level), "AGroup(BD)C");
        level.doc.undo();
        assert_eq!(shown(&level), "ABCD");
    }
}
