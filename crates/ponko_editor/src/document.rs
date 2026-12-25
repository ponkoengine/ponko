//! A level as it is saved, and every way to change it.
//!
//! The document is the truth: JSON components per entity, exactly what the
//! file holds, so a component of the game's that the editor doesn't know is
//! kept as it is. The world the views draw is made from it (`stage.rs`).
//!
//! All changes go through [`Document::edit`], which makes one undo step of
//! whatever happens inside, files that are written with it included.
//!
//! A prefab opened to be changed is a document too: its first entity is the
//! one the others hang off.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Map, Value, json};

use crate::ids::{ById, Ids};
use crate::maps;
use crate::posed::{self, Catches, Posed};
use crate::references::Step as Way;

/// An entity's id: the one it has in the file, and in the drawn world.
pub type Id = u64;

/// The components that attach an entity to its parent, 2D and 3D.
pub const LINKS: [&str; 2] = ["Attached", "Attached3D"];

/// One entity as saved.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Entity {
    /// Its components by name.
    pub components: Map<String, Value>,
    /// Whatever else its entry in the file holds.
    pub extra: Map<String, Value>,
}

impl Entity {
    pub fn new(components: Value) -> Self {
        Self {
            components: match components {
                Value::Object(map) => map,
                _ => Map::new(),
            },
            extra: Map::new(),
        }
    }

    pub fn get(&self, component: &str) -> Option<&Value> {
        self.components.get(component)
    }

    pub fn has(&self, component: &str) -> bool {
        self.components.contains_key(component)
    }

    /// The prefab file it is an instance of; the entity then says only what
    /// differs from it.
    pub fn prefab(&self) -> Option<&str> {
        self.extra.get("prefab")?.as_str()
    }

    /// Whether component `name` of its prefab is left out here.
    pub fn is_removed(&self, name: &str) -> bool {
        self.removed().any(|removed| removed == name)
    }

    /// The components of its prefab that are left out here.
    pub fn removed(&self) -> impl Iterator<Item = &str> {
        let list = self.extra.get("remove").and_then(Value::as_array);
        list.into_iter().flatten().filter_map(Value::as_str)
    }

    /// Leaves out component `name` of its prefab, or has it again.
    pub fn set_removed(&mut self, name: &str, removed: bool) {
        let mut list: Vec<Value> = self.removed().filter(|n| *n != name).map(Value::from).collect();
        if removed {
            list.push(name.into());
        }
        if list.is_empty() {
            self.extra.remove("remove");
        } else {
            self.extra.insert("remove".into(), Value::Array(list));
        }
    }

    /// The entity it hangs off; for a part of a prefab's instance, which
    /// the file calls `"12/3"`, the instance.
    pub fn parent(&self) -> Option<Id> {
        let to = LINKS.iter().find_map(|link| self.get(link)?.get("to"))?;
        to.as_u64().or_else(|| to.as_str()?.split('/').next()?.parse().ok())
    }

    /// What to call it: its name, else what it shows.
    pub fn label(&self) -> String {
        if let Some(name) = self.get("EntityName").and_then(Value::as_str)
            && !name.is_empty()
        {
            return name.to_string();
        }
        let asset = |component: &str, field: &str| self.get(component)?.get(field)?.as_str().map(file_stem);
        asset("Sprite", "texture")
            .or_else(|| asset("Model", "mesh"))
            .or_else(|| self.prefab().map(file_stem))
            .or_else(|| {
                let shown = self
                    .components
                    .keys()
                    .find(|name| !name.starts_with("Transform") && !LINKS.contains(&name.as_str()));
                shown.map(|name| words(name))
            })
            .unwrap_or_else(|| "Entity".to_string())
    }
}

fn file_stem(path: &str) -> String {
    let file = path.rsplit(['/', ':']).next().unwrap_or(path);
    let stem = file.split('.').next().unwrap_or(file);
    let mut letters = stem.chars();
    letters
        .next()
        .map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// A Rust name as words: `PointLight2D` is "Point Light 2D", `max_speed`
/// "Max speed".
pub fn words(name: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = name.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        let before = i.checked_sub(1).map(|i| chars[i]);
        let new_word = match before {
            Some('_') => true,
            Some(b) => {
                (c.is_uppercase() && b.is_lowercase())
                    || (c.is_ascii_digit() && b.is_alphabetic())
                    || (c.is_uppercase() && b.is_uppercase() && chars.get(i + 1).is_some_and(|n| n.is_lowercase()))
            }
            None => false,
        };
        if c == '_' {
            continue;
        }
        if new_word {
            out.push(' ');
        }
        // The first word, and axes: "Flip X".
        let alone = new_word && matches!(chars.get(i + 1), None | Some('_'));
        if out.is_empty() || alone {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// Something before and after a step.
type Change<T> = (T, T);

/// An entity before and after a step; `None` where it isn't there.
type Touched = (Id, Option<Arc<Entity>>, Option<Arc<Entity>>);

/// One undo step: what the entities it touched were before and after.
#[derive(Debug, Clone)]
struct Step {
    serial: u64,
    label: String,
    merge: Option<u64>,
    entities: Vec<Touched>,
    order: Option<Change<Arc<Vec<Id>>>>,
    rest: Option<Change<Rest>>,
    files: Vec<FileChange>,
    maps: Vec<maps::Change>,
}

/// A file of the project that a step writes, by its name in the assets
/// folder; `None` where it isn't there.
#[derive(Debug, Clone, PartialEq)]
pub struct FileChange {
    pub name: String,
    pub before: Option<Arc<str>>,
    pub after: Option<Arc<str>>,
}

impl FileChange {
    fn back(&self) -> Self {
        Self {
            name: self.name.clone(),
            before: self.after.clone(),
            after: self.before.clone(),
        }
    }
}

/// What a document's file is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Format {
    #[default]
    Level,
    Prefab {
        /// The entity the others belong to: written first.
        root: Id,
        /// Whether the file is written in the short way of one that is a
        /// single entity.
        short: bool,
    },
}

/// What a level has beside its entities.
#[derive(Debug, Clone, Default, PartialEq)]
struct Rest {
    format: Format,
    resources: Map<String, Value>,
    /// Top-level keys that aren't the engine's, kept. The editor's own are
    /// under `"editor"`.
    extra: Map<String, Value>,
}

/// Where in the list something goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    Before(Id),
    /// After this one and everything under it.
    After(Id),
    End,
}

/// Who is whose child, in the order they are listed.
#[derive(Debug, Default)]
pub struct Tree {
    pub roots: Vec<Id>,
    children: ById<Vec<Id>>,
}

impl Tree {
    pub fn children(&self, id: Id) -> &[Id] {
        self.children.get(&id).map_or(&[], Vec::as_slice)
    }

    /// `id` and everything under it, parents first.
    pub fn with_descendants(&self, id: Id) -> Vec<Id> {
        let mut out = vec![id];
        let mut at = 0;
        while at < out.len() {
            out.extend_from_slice(self.children(out[at]));
            at += 1;
        }
        out
    }
}

/// Where a change of several steps began; see [`Document::begin`].
pub struct Begun {
    steps: usize,
    redo: Vec<Step>,
}

/// The components of a prefab's entities.
#[derive(Debug, Clone, Default)]
pub struct Given {
    pub root: Map<String, Value>,
    /// By the name the prefab has for them: `2`, or `2/3` in another prefab
    /// that it includes.
    pub parts: BTreeMap<String, Map<String, Value>>,
    /// The part each of them is on; the root has no name.
    pub on: BTreeMap<String, String>,
}

/// An open level.
#[derive(Debug, Default)]
pub struct Document {
    entities: ById<Arc<Entity>>,
    order: Arc<Vec<Id>>,
    rest: Rest,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// What could be redone before the change that is still going on.
    set_aside: Vec<Step>,
    /// The step the file on disk has, 0 being the file as opened.
    saved: Option<u64>,
    serial: u64,
    revision: u64,
    /// The revision that last changed more than values of components.
    outline: u64,
    /// The revision that last had something at another place.
    placed: u64,
    next_id: Id,
    /// What the prefabs in use give, by their file: a link's own components
    /// say only what is different. Not part of the level.
    given: HashMap<String, Arc<Given>>,
    /// Entities changed since the stage last asked.
    dirty: Ids,
    /// Files the last steps want written, for [`take_files`](Self::take_files).
    to_write: Vec<FileChange>,
    /// The tile maps, and their tilesets, that steps changed.
    maps: BTreeSet<PathBuf>,
    /// Steps are only taken back for a look at how it was: maps stay.
    looks: bool,
    /// What is shown in place of some entities; `entities` has that.
    posed: Posed,
    tree: std::cell::RefCell<Option<(u64, Arc<Tree>)>>,
}

impl Document {
    /// An empty level.
    pub fn new() -> Self {
        // Lists are kept until the revision changes: no two documents have
        // the same, also not one that takes the place of another.
        static OPENED: AtomicU64 = AtomicU64::new(1);
        let revision = OPENED.fetch_add(1, Ordering::Relaxed) << 32;
        Self {
            saved: Some(0),
            revision,
            outline: revision,
            placed: revision,
            ..Self::default()
        }
    }

    /// A level with nothing in it but daylight.
    pub fn new_3d() -> Self {
        let mut doc = Self::new();
        doc.rest
            .resources
            .insert("LevelLook".into(), json!({ "based_on": "look:sunny_day" }));
        doc
    }

    /// A prefab of `entities`, the root first, under the ids they are to have.
    pub fn new_prefab(entities: Vec<(Id, Entity)>) -> Self {
        let mut doc = Self::new();
        let order: Vec<Id> = entities.iter().map(|(id, _)| *id).collect();
        doc.rest.format = Format::Prefab {
            root: order.first().copied().unwrap_or(0),
            short: false,
        };
        doc.next_id = order.iter().max().map_or(0, |id| id + 1);
        doc.dirty = order.iter().copied().collect();
        doc.order = Arc::new(order);
        doc.entities = entities
            .into_iter()
            .map(|(id, entity)| (id, Arc::new(entity)))
            .collect();
        doc
    }

    /// The entity a prefab's others belong to; `None` in a level.
    pub fn root(&self) -> Option<Id> {
        let Format::Prefab { root, .. } = self.rest.format else {
            return None;
        };
        // Once that is deleted, the next one takes its place.
        let there = self.entities.contains_key(&root);
        there.then_some(root).or_else(|| self.order.first().copied())
    }

    pub fn is_prefab(&self) -> bool {
        self.rest.format != Format::Level
    }

    /// Reads a level file (`ponko-world`) or a prefab (`ponko-prefab`).
    ///
    /// # Errors
    /// Says what is wrong with the file.
    pub fn parse(text: &str) -> Result<Self, String> {
        let value: Value = serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
        let Value::Object(mut top) = value else {
            return Err("not a level: expected a JSON object".into());
        };
        let prefab = match top.remove("format").as_ref().and_then(Value::as_str) {
            Some("ponko-world") => false,
            Some("ponko-prefab") => true,
            _ => return Err("not a level: it has no \"format\": \"ponko-world\"".into()),
        };
        let mut short = false;
        match top.remove("version").as_ref().and_then(Value::as_u64) {
            Some(1) if prefab => {
                // One entity, without a list around it.
                let components = top.remove("components").unwrap_or_else(|| json!({}));
                let entity = json!({ "entity": 1, "components": components });
                top.insert("entities".into(), json!([entity]));
                short = true;
            }
            Some(2) if prefab => {}
            Some(1) => {}
            Some(newer) => return Err(format!("saved by a newer engine (version {newer})")),
            None => return Err("it has no version".into()),
        }
        let mut doc = Self::new();
        if let Some(Value::Object(resources)) = top.remove("resources") {
            doc.rest.resources = resources;
        }
        let list = match top.remove("entities") {
            Some(Value::Array(list)) => list,
            None => Vec::new(),
            Some(_) => return Err("its \"entities\" is not a list".into()),
        };
        // Written by the engine for the save it came from; never true of ours.
        top.remove("not_saved");
        doc.rest.extra = top;
        let mut order = Vec::with_capacity(list.len());
        for (i, entry) in list.into_iter().enumerate() {
            let Value::Object(mut entry) = entry else {
                return Err(format!("entity number {i} is not an object"));
            };
            let id = entry
                .remove("entity")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| format!("entity number {i} has no id"))?;
            let components = match entry.remove("components") {
                Some(Value::Object(map)) => map,
                None => Map::new(),
                Some(_) => return Err(format!("the components of entity {id} are not an object")),
            };
            let entity = Entity {
                components,
                extra: entry,
            };
            if doc.entities.insert(id, Arc::new(entity)).is_some() {
                return Err(format!("entity {id} is there twice"));
            }
            order.push(id);
        }
        if prefab {
            let root = *order.first().ok_or("it has no entities")?;
            doc.rest.format = Format::Prefab { root, short };
        }
        doc.next_id = order.iter().map(|id| (id & 0xffff_ffff) + 1).max().unwrap_or(0);
        doc.dirty = order.iter().copied().collect();
        doc.order = Arc::new(order);
        doc.take_children_lists();
        Ok(doc)
    }

    /// Puts children in the order their parent's saved `Children` says and
    /// takes that list away: the engine lists them in the file's order, so
    /// one order says it all.
    fn take_children_lists(&mut self) {
        let mut lists = Vec::new();
        for &id in self.order.iter() {
            if let Some(entity) = self.entities.get_mut(&id).filter(|e| e.has("Children"))
                && let Some(Value::Array(list)) = Arc::make_mut(entity).components.remove("Children")
            {
                lists.push((id, list));
            }
        }
        if lists.is_empty() {
            return;
        }
        let at: ById<usize> = self.order.iter().enumerate().map(|(i, id)| (*id, i)).collect();
        let order = Arc::make_mut(&mut self.order);
        for (parent, list) in lists {
            let hangs = |id: &Id| self.entities.get(id).is_some_and(|e| e.parent() == Some(parent));
            let mut seen = HashSet::new();
            let list = list.iter().filter_map(Value::as_u64).filter(hangs);
            let children: Vec<Id> = list.filter(|id| seen.insert(*id)).collect();
            // They share out the places they have among themselves.
            let mut places: Vec<usize> = children.iter().map(|id| at[id]).collect();
            places.sort_unstable();
            for (place, id) in places.into_iter().zip(children) {
                order[place] = id;
            }
        }
    }

    /// The level as the file's text.
    pub fn text(&self) -> String {
        let mut top = self.rest.extra.clone();
        let root = self.root();
        if let (Format::Prefab { short: true, .. }, [only]) = (self.rest.format, &**self.order)
            && let Some(entity) = self.own(*only).filter(|e| e.extra.is_empty())
        {
            top.insert("format".into(), json!("ponko-prefab"));
            top.insert("version".into(), json!(1));
            top.insert("components".into(), Value::Object(entity.components.clone()));
            return crate::json::write(&Value::Object(top));
        }
        let others = self.order.iter().filter(|id| Some(**id) != root);
        let entities: Vec<Value> = root
            .iter()
            .chain(others)
            .filter_map(|id| Some((id, self.own(*id)?)))
            .map(|(id, entity)| {
                let mut entry = entity.extra.clone();
                entry.insert("entity".into(), json!(id));
                entry.insert("components".into(), Value::Object(entity.components.clone()));
                Value::Object(entry)
            })
            .collect();
        let (format, version) = if root.is_some() {
            ("ponko-prefab", 2)
        } else {
            ("ponko-world", 1)
        };
        top.insert("format".into(), json!(format));
        top.insert("version".into(), json!(version));
        top.insert("entities".into(), Value::Array(entities));
        if !self.rest.resources.is_empty() {
            top.insert("resources".into(), Value::Object(self.rest.resources.clone()));
        }
        crate::json::write(&Value::Object(top))
    }

    /// The entities, in the file's order.
    pub fn ids(&self) -> &[Id] {
        &self.order
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn entity(&self, id: Id) -> Option<&Arc<Entity>> {
        self.entities.get(&id)
    }

    /// Entity `id` as the level has it, whatever is shown of it now.
    pub fn own(&self, id: Id) -> Option<&Arc<Entity>> {
        self.posed.real(id).or_else(|| self.entities.get(&id))
    }

    /// Shows what `change` makes of the level's own entities, in place of
    /// what was shown before. That is no change of the level: only later
    /// ones are, without the values that `change` says it has.
    pub fn pose(&mut self, change: impl FnOnce(&mut Tx) -> Catches) {
        let was = self.put_back();
        let mut tx = Tx::new(self);
        let catches = change(&mut tx);
        let before = std::mem::take(&mut tx.before);
        let mut real = ById::default();
        for (id, before) in before {
            if let (Some(before), Some(now)) = (before, self.entities.get(&id))
                && *before != **now
            {
                real.insert(id, before);
            }
        }
        self.posed.put(real, catches);
        self.shown_since(was);
    }

    /// Shows the level as it is again.
    pub fn unpose(&mut self) {
        if !self.posed.is_empty() {
            let was = self.put_back();
            self.shown_since(was);
        }
    }

    pub fn is_posed(&self) -> bool {
        !self.posed.is_empty()
    }

    pub fn posed_mut(&mut self) -> &mut Posed {
        &mut self.posed
    }

    /// Puts the level's own entities back; what was shown of them.
    fn put_back(&mut self) -> ById<Arc<Entity>> {
        let real = self.posed.take();
        let back = real
            .into_iter()
            .filter_map(|(id, own)| Some((id, self.entities.insert(id, own)?)));
        back.collect()
    }

    /// Notes which entities look other than when `was` was shown.
    fn shown_since(&mut self, was: ById<Arc<Entity>>) {
        let (mut any, mut more, mut moved) = (false, false, false);
        let mut ids = posed::all(&self.posed);
        ids.extend(was.keys());
        for id in ids {
            let Some(now) = self.entities.get(&id) else { continue };
            let Some(before) = was.get(&id).or_else(|| self.posed.real(id)) else {
                continue;
            };
            if **before == **now {
                continue;
            }
            let (names, place) = posed::differs(before, now);
            (any, more, moved) = (true, more || names, moved || place);
            self.dirty.insert(id);
        }
        if any {
            self.revision += 1;
            if more {
                self.outline = self.revision;
            }
            if more || moved {
                self.placed = self.revision;
            }
        }
    }

    pub fn component(&self, id: Id, name: &str) -> Option<&Value> {
        self.entities.get(&id)?.get(name)
    }

    /// What entity `id` has from its prefab, if it is a link to one that
    /// was read.
    pub fn given(&self, id: Id) -> Option<&Map<String, Value>> {
        self.given.get(self.entity(id)?.prefab()?).map(|given| &given.root)
    }

    /// The same for the other parts of its prefab, by their name.
    pub fn given_parts(&self, id: Id) -> Option<&BTreeMap<String, Map<String, Value>>> {
        self.given.get(self.entity(id)?.prefab()?).map(|given| &given.parts)
    }

    /// The parts of link `id` that are on its part `on`.
    pub fn parts_on(&self, id: Id, on: &str) -> Vec<String> {
        let given = self.entity(id).and_then(|e| self.given.get(e.prefab()?));
        let all = given.into_iter().flat_map(|given| &given.on);
        all.filter(|(_, up)| *up == on).map(|(part, _)| part.clone()).collect()
    }

    /// Notes what prefab `file` gives; `None` once it changed.
    pub fn give(&mut self, file: &str, given: Option<Given>) {
        self.changed();
        match given {
            Some(given) => drop(self.given.insert(file.to_string(), Arc::new(given))),
            None => drop(self.given.remove(file)),
        }
    }

    /// Forgets what prefabs give, before they are read again.
    pub fn forget_given(&mut self) {
        self.given.clear();
        self.changed();
    }

    /// Forgets what the prefabs give that `changed` says so of, whether or not
    /// something links to them now: undoing can bring a link back.
    pub fn forget_given_of(&mut self, changed: impl Fn(&str) -> bool) {
        self.given.retain(|file, _| !changed(file));
        self.changed();
    }

    pub fn is_given(&self, file: &str) -> bool {
        self.given.contains_key(file)
    }

    /// The name shown for an entity.
    pub fn label(&self, id: Id) -> String {
        self.entity(id).map_or_else(|| "(gone)".into(), |e| e.label())
    }

    /// Goes up with every change, undo and redo included.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Goes up when an entity or a component comes, goes, or gets another
    /// name or parent, but not when only another value of one changes.
    pub fn outline(&self) -> u64 {
        self.outline
    }

    /// Goes up with [`outline`](Self::outline), and when something is moved.
    pub fn placed(&self) -> u64 {
        self.placed
    }

    fn changed(&mut self) {
        self.revision += 1;
        self.outline = self.revision;
        self.placed = self.revision;
    }

    pub fn is_dirty(&self) -> bool {
        self.saved != Some(self.at())
    }

    fn at(&self) -> u64 {
        self.undo.last().map_or(0, |step| step.serial)
    }

    /// Notes that the file has what the document has.
    pub fn mark_saved(&mut self) {
        self.saved = Some(self.at());
        self.seal();
    }

    /// Notes that the file has something else.
    pub fn mark_unsaved(&mut self) {
        self.saved = None;
    }

    /// The hierarchy; made again only after a change.
    pub fn tree(&self) -> Arc<Tree> {
        if let Some((revision, tree)) = &*self.tree.borrow()
            && *revision == self.outline
        {
            return tree.clone();
        }
        let mut tree = Tree::default();
        for &id in self.order.iter() {
            match self.entities[&id].parent().filter(|p| self.entities.contains_key(p)) {
                Some(parent) if parent != id && !self.is_under(parent, id) => {
                    tree.children.entry(parent).or_default().push(id);
                }
                _ => tree.roots.push(id),
            }
        }
        let tree = Arc::new(tree);
        *self.tree.borrow_mut() = Some((self.outline, tree.clone()));
        tree
    }

    /// Whether `id` is `above` or somewhere under it.
    pub fn is_under(&self, id: Id, above: Id) -> bool {
        let mut at = Some(id);
        for _ in 0..256 {
            match at {
                Some(e) if e == above => return true,
                Some(e) => at = self.entities.get(&e).and_then(|e| e.parent()),
                None => return false,
            }
        }
        false
    }

    /// Has the stage look at `ids` again, though they didn't change.
    pub fn touch(&mut self, ids: &[Id]) {
        self.dirty.extend(ids);
    }

    /// Has the stage make every entity new.
    pub fn touch_all(&mut self) {
        self.dirty.extend(self.order.iter());
    }

    /// Whether something changed since the stage last asked.
    pub fn has_changes(&self) -> bool {
        !self.dirty.is_empty()
    }

    /// The entities changed since the last call.
    pub fn take_changes(&mut self) -> Ids {
        std::mem::take(&mut self.dirty)
    }

    /// Makes every change `change` asks for one undo step called `label`
    /// ("Move Crab"). Nothing is recorded if nothing changed.
    pub fn edit<R>(&mut self, label: impl Into<String>, change: impl FnOnce(&mut Tx) -> R) -> R {
        self.record(label.into(), None, change)
    }

    /// As [`edit`](Self::edit), joining the step before it if that was made
    /// with the same `merge` key: a drag, or typing in one field. A
    /// [`seal`](Self::seal) ends the joining.
    pub fn edit_merged<R>(&mut self, label: impl Into<String>, merge: u64, change: impl FnOnce(&mut Tx) -> R) -> R {
        self.record(label.into(), Some(merge), change)
    }

    /// Makes it what `other` is, as one step to undo. Entities that are the
    /// same in both are left alone.
    pub fn replace(&mut self, label: impl Into<String>, other: Self) {
        self.unpose();
        self.next_id = self.next_id.max(other.next_id);
        self.edit(label, |tx| {
            let gone: Vec<Id> = tx.doc.order.iter().copied().collect();
            for id in gone.into_iter().filter(|id| !other.entities.contains_key(id)) {
                tx.note(id);
                tx.doc.entities.remove(&id);
            }
            for (id, entity) in other.entities {
                if tx.doc.entities.get(&id) != Some(&entity) {
                    tx.note(id);
                    tx.doc.entities.insert(id, entity);
                }
            }
            tx.doc.order = other.order;
            tx.rest = Some(std::mem::replace(&mut tx.doc.rest, other.rest));
        });
    }

    /// The next edit starts a step of its own.
    pub fn seal(&mut self) {
        if let Some(step) = self.undo.last_mut() {
            step.merge = None;
        }
        self.set_aside.clear();
    }

    /// Has the next edits with the `merge` key join the last step: what was
    /// just copied is dragged on in the same step.
    pub fn reopen(&mut self, merge: u64) {
        if let Some(step) = self.undo.last_mut() {
            step.merge = Some(merge);
        }
    }

    fn record<R>(&mut self, label: String, merge: Option<u64>, change: impl FnOnce(&mut Tx) -> R) -> R {
        let mut tx = Tx::new(self);
        let result = change(&mut tx);
        let Tx {
            order: order_before,
            rest: rest_before,
            files,
            maps,
            before,
            only_values,
            moved,
            ..
        } = tx;
        // The engine loads no entity without components, so one whose last
        // was taken away keeps the name it went by.
        for (id, before) in &before {
            if let Some(entity) = self.entities.get_mut(id)
                && entity.components.is_empty()
                && entity.prefab().is_none()
            {
                let name = before.as_ref().map_or_else(|| "Entity".to_string(), |e| e.label());
                Arc::make_mut(entity)
                    .components
                    .insert("EntityName".into(), json!(name));
            }
        }
        let mut seen = Vec::new();
        let posed = !self.posed.is_empty();
        let mut entities = Vec::with_capacity(before.len());
        for (id, mut before) in before {
            let mut after = self.entities.get(&id).cloned();
            if posed {
                seen.push(id);
                [before, after] = self.posed.changed(id, before, after);
            }
            // A value is only set where it is another one.
            if (only_values && !posed) || before != after {
                entities.push((id, before, after));
            }
        }
        if !seen.is_empty() {
            self.revision += 1;
            self.placed = self.revision;
            if !only_values {
                self.outline = self.revision;
            }
            self.dirty.extend(seen);
        }
        let order = (order_before != self.order).then(|| (order_before, self.order.clone()));
        let rest = rest_before
            .filter(|before| *before != self.rest)
            .map(|before| (before, self.rest.clone()));
        if entities.is_empty() && order.is_none() && rest.is_none() && files.is_empty() && maps.is_empty() {
            return result;
        }
        self.to_write.extend(files.iter().cloned());
        self.dirty.extend(entities.iter().map(|(id, ..)| *id));
        self.revision += 1;
        if !only_values || order.is_some() || rest.is_some() {
            self.outline = self.revision;
        }
        if moved || self.outline == self.revision {
            self.placed = self.revision;
        }
        let redo = std::mem::take(&mut self.redo);
        self.serial += 1;
        let step = Step {
            serial: self.serial,
            label,
            merge,
            entities,
            order,
            rest,
            files,
            maps,
        };
        // A step the file has must stay one to come back to.
        let joins = merge.is_some() && self.saved != Some(self.at());
        match self.undo.last_mut() {
            Some(last) if joins && last.merge == merge => last.join(step),
            _ => {
                self.undo.push(step);
                self.set_aside = if merge.is_some() { redo } else { Vec::new() };
            }
        }
        result
    }

    /// How many steps there are to undo.
    pub fn steps(&self) -> usize {
        self.undo.len()
    }

    /// Makes one step of all that were made since there were `steps`.
    pub fn join_since(&mut self, steps: usize) {
        while self.undo.len() > steps + 1 {
            if let Some(later) = self.undo.pop()
                && let Some(last) = self.undo.last_mut()
            {
                last.join(later);
            }
        }
    }

    /// Begins a change of several steps that becomes one, or none:
    /// [`end`](Self::end) or [`take_all_back`](Self::take_all_back) goes on.
    pub fn begin(&mut self) -> Begun {
        self.seal();
        Begun {
            steps: self.undo.len(),
            redo: self.redo.clone(),
        }
    }

    /// Makes one step of all since `begun`, called `label`; whether there
    /// was anything.
    pub fn end(&mut self, begun: &Begun, label: impl FnOnce(&Self) -> String) -> bool {
        self.seal();
        if self.undo.len() <= begun.steps {
            return false;
        }
        self.join_since(begun.steps);
        let label = label(self);
        if let Some(step) = self.undo.last_mut() {
            step.label = label;
        }
        true
    }

    /// Undoes all since `begun`, as if it never was.
    pub fn take_all_back(&mut self, begun: Begun) {
        while self.undo.len() > begun.steps {
            self.undo();
        }
        self.redo = begun.redo;
    }

    /// Undoes what [`edit_merged`](Self::edit_merged) did since the last
    /// [`seal`](Self::seal) with this `merge` key, as if it never was.
    pub fn take_back(&mut self, merge: u64) {
        if self.undo.last().is_some_and(|step| step.merge == Some(merge)) {
            self.cancel();
        }
        self.posed.cancelled |= !self.posed.is_empty();
    }

    /// Changes entity `id` as if the last step that touched it had made it
    /// so: for what is known only a moment later.
    pub fn amend(&mut self, id: Id, change: impl Fn(&mut Entity)) {
        let Some(entity) = self.entities.get_mut(&id) else {
            return;
        };
        change(Arc::make_mut(entity));
        let mut now = entity.clone();
        if let Some(real) = self.posed.real_mut(id) {
            change(Arc::make_mut(real));
            now = real.clone();
        }
        let touched = |step: &'_ mut Step| step.entities.iter().position(|e| e.0 == id);
        for step in self.undo.iter_mut().rev() {
            if let Some(at) = touched(step) {
                step.entities[at].2 = Some(now);
                break;
            }
        }
        if !self.is_dirty() {
            self.saved = None;
        }
        self.dirty.insert(id);
        self.revision += 1;
    }

    /// The label of the step [`undo`](Self::undo) would take back.
    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|step| step.label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|step| step.label.as_str())
    }

    /// Takes back the change that is still going on, as if it never was: the
    /// last step, if later edits could still have joined it.
    pub fn cancel(&mut self) {
        self.posed.cancelled |= !self.posed.is_empty();
        if self.undo.last().is_some_and(|step| step.merge.is_some()) {
            let redo = std::mem::take(&mut self.set_aside);
            self.undo();
            self.redo = redo;
        }
    }

    pub fn resources(&self) -> &Map<String, Value> {
        &self.rest.resources
    }

    /// What the file's top level has that isn't the engine's.
    pub fn extra(&self) -> &Map<String, Value> {
        &self.rest.extra
    }

    /// Takes the last step back; returns the entities it touched that are
    /// there now, to select.
    pub fn undo(&mut self) -> Option<Vec<Id>> {
        let step = self.undo.pop()?;
        let touched = self.apply(&step, false);
        self.redo.push(step);
        self.seal();
        Some(touched)
    }

    pub fn redo(&mut self) -> Option<Vec<Id>> {
        let step = self.redo.pop()?;
        let touched = self.apply(&step, true);
        self.undo.push(step);
        self.seal();
        Some(touched)
    }

    /// How many steps there are, with those that were taken back.
    pub fn all_steps(&self) -> usize {
        self.undo.len() + self.redo.len()
    }

    /// The step that led to state `i`, counted from 1; 0 is how the level was
    /// opened.
    fn step(&self, i: usize) -> Option<&Step> {
        let i = i.checked_sub(1)?;
        // Those to redo have the next one last.
        self.undo
            .get(i)
            .or_else(|| self.redo.iter().rev().nth(i - self.undo.len()))
    }

    /// What the step that led to state `i` is called.
    pub fn step_label(&self, i: usize) -> Option<&str> {
        Some(self.step(i)?.label.as_str())
    }

    /// Whether the file has state `i`.
    pub fn is_saved_at(&self, i: usize) -> bool {
        self.saved == Some(self.step(i).map_or(0, |step| step.serial))
    }

    /// The entities that the step that led to state `i` changed.
    pub fn touched(&self, i: usize) -> Vec<Id> {
        let entities = self.step(i).map_or(&[][..], |step| &step.entities);
        entities.iter().map(|(id, ..)| *id).collect()
    }

    /// What entity `id` went by in the step that led to state `i`.
    pub fn name_at(&self, i: usize, id: Id) -> String {
        if self.entities.contains_key(&id) {
            return self.label(id);
        }
        let mut entities = self.step(i).into_iter().flat_map(|step| &step.entities);
        let change = entities.find(|change| change.0 == id);
        let there = change.and_then(|(_, before, after)| after.as_ref().or(before.as_ref()));
        there.map_or_else(|| self.label(id), |entity| entity.label())
    }

    /// Goes to state `i`, back or forwards; returns the entities that
    /// changed on the way and are there now.
    pub fn go_to(&mut self, i: usize) -> Vec<Id> {
        let mut touched = Vec::new();
        while self.undo.len() != i {
            let back = self.undo.len() > i;
            match if back { self.undo() } else { self.redo() } {
                Some(ids) => touched.extend(ids),
                None => break,
            }
        }
        let mut seen = HashSet::new();
        touched.retain(|id| self.entities.contains_key(id) && seen.insert(*id));
        touched
    }

    /// The file as it was in state `i`.
    pub fn text_at(&mut self, i: usize) -> String {
        let (now, files) = (self.undo.len(), std::mem::take(&mut self.to_write));
        let looked = std::mem::replace(&mut self.looks, true);
        self.go_to(i);
        let text = self.text();
        self.go_to(now);
        // Nothing was written for a look.
        self.to_write = files;
        self.looks = looked;
        text
    }

    fn apply(&mut self, step: &Step, forwards: bool) -> Vec<Id> {
        for (id, before, after) in &step.entities {
            // It is posed anew where it is still looked at.
            self.posed.forget(*id);
            match if forwards { after } else { before } {
                Some(entity) => {
                    self.entities.insert(*id, entity.clone());
                }
                None => {
                    self.entities.remove(id);
                }
            }
            self.dirty.insert(*id);
        }
        if let Some((before, after)) = &step.order {
            self.order = if forwards { after.clone() } else { before.clone() };
        }
        if let Some((before, after)) = &step.rest {
            self.rest = if forwards { after.clone() } else { before.clone() };
        }
        match (self.looks, forwards) {
            (true, _) => {}
            (_, true) => step.maps.iter().for_each(|change| maps::apply(change, true)),
            (_, false) => step.maps.iter().rev().for_each(|change| maps::apply(change, false)),
        }
        if forwards {
            self.to_write.extend(step.files.iter().cloned());
        } else {
            self.to_write.extend(step.files.iter().rev().map(FileChange::back));
        }
        self.changed();
        let there = |(id, ..): &(Id, _, _)| self.entities.contains_key(id).then_some(*id);
        step.entities.iter().filter_map(there).collect()
    }
}

impl Document {
    /// The files that steps made, undone or done again since the last call
    /// want written.
    pub fn take_files(&mut self) -> Vec<FileChange> {
        std::mem::take(&mut self.to_write)
    }

    /// The tile maps and tilesets that were changed with this level: they
    /// are saved with it.
    pub fn maps(&self) -> &BTreeSet<PathBuf> {
        &self.maps
    }
}

/// A place of a level and the text there before and after.
type Text = (Option<Id>, Vec<Way>, String, String);

/// Says what a text becomes, given the entity it is in and the way to it.
type NewText<'a> = dyn FnMut(Option<Id>, &[Way], &str) -> Option<String> + 'a;

/// What [`Document::rename`] changed, to put it back exactly.
#[derive(Debug, Default, Clone)]
pub struct Renamed {
    /// All that were there, the same twice where nothing changed.
    entities: Vec<Change<Arc<Entity>>>,
    rests: Vec<Change<Rest>>,
    texts: Vec<Text>,
}

impl Renamed {
    pub fn is_empty(&self) -> bool {
        self.texts.is_empty()
    }
}

impl Document {
    /// Has files go by other names in the level, and in all that undo and
    /// redo bring back: `change` gets the way to a text in the saved file
    /// and the text, and says what it becomes. No step to undo: the files
    /// themselves have the new names.
    pub fn rename(&mut self, change: &mut dyn FnMut(&[Way], &str) -> Option<String>) -> Renamed {
        let mut done = Renamed::default();
        let texts = std::cell::RefCell::new(Vec::new());
        let mut one = |id: Option<Id>, way: &[Way], text: &str| {
            let new = change(way, text)?;
            texts
                .borrow_mut()
                .push((id, way.to_vec(), text.to_string(), new.clone()));
            Some(new)
        };
        self.each_state(&mut done, &mut one);
        done.texts = texts.into_inner();
        done
    }

    /// Takes a [`rename`](Self::rename) back; what does it again.
    pub fn rename_back(&mut self, before: &Renamed) -> Renamed {
        let mut places: HashMap<(Option<Id>, &[Way], &str), &str> = HashMap::new();
        for (id, way, old, new) in &before.texts {
            places.insert((*id, way, new), old);
        }
        let back = |(a, b): &Change<Arc<Entity>>| (b.clone(), a.clone());
        let mut done = Renamed {
            entities: before.entities.iter().map(back).collect(),
            rests: before.rests.iter().map(|(a, b)| (b.clone(), a.clone())).collect(),
            texts: Vec::new(),
        };
        // What was edited since then is looked up place by place.
        let mut one = |id: Option<Id>, way: &[Way], text: &str| places.get(&(id, way, text)).map(|t| (*t).to_string());
        self.each_state(&mut done, &mut one);
        let turn = |(id, way, old, new): &Text| (*id, way.clone(), new.clone(), old.clone());
        done.texts = before.texts.iter().map(turn).collect();
        done
    }

    /// Changes the texts of every entity as it is, was, and may be again.
    /// Those in `done` become what it says.
    fn each_state(&mut self, done: &mut Renamed, change: &mut NewText<'_>) {
        let mut known: HashMap<*const Entity, usize> = HashMap::new();
        for (i, (old, _)) in done.entities.iter().enumerate() {
            known.insert(Arc::as_ptr(old), i);
        }
        let mut entity = |id: Id, at: &mut Arc<Entity>| {
            if let Some(&i) = known.get(&Arc::as_ptr(at)) {
                let changed = !Arc::ptr_eq(at, &done.entities[i].1);
                *at = done.entities[i].1.clone();
                return changed;
            }
            let mut new = Entity::clone(at);
            let mut way = vec![Way::Key("entities".into()), Way::At(0), Way::Key("components".into())];
            let mut change = |way: &[Way], text: &str| change(Some(id), way, text);
            let mut changed = change_map(&mut new.components, &mut way, &mut change);
            way.pop();
            changed |= change_map(&mut new.extra, &mut way, &mut change);
            let new = if changed { Arc::new(new) } else { at.clone() };
            known.insert(Arc::as_ptr(at), done.entities.len());
            done.entities.push((at.clone(), new.clone()));
            *at = new;
            changed
        };
        let mut touched = Vec::new();
        for (id, at) in &mut self.entities {
            if entity(*id, at) {
                touched.push(*id);
            }
        }
        for step in self.undo.iter_mut().chain(&mut self.redo).chain(&mut self.set_aside) {
            for (id, before, after) in &mut step.entities {
                for at in [before, after].into_iter().flatten() {
                    entity(*id, at);
                }
            }
        }
        let way = [Way::Key("prefab".into())];
        for step in self.undo.iter_mut().chain(&mut self.redo).chain(&mut self.set_aside) {
            for file in &mut step.files {
                if let Some(new) = change(None, &way, &file.name) {
                    file.name = new;
                }
            }
        }
        let mut rest = |rest: &mut Rest| {
            if let Some((_, new)) = done.rests.iter().find(|(old, _)| old == rest) {
                *rest = new.clone();
                return;
            }
            let old = rest.clone();
            let mut change = |way: &[Way], text: &str| change(None, way, text);
            let mut changed = change_map(
                &mut rest.resources,
                &mut vec![Way::Key("resources".into())],
                &mut change,
            );
            changed |= change_map(&mut rest.extra, &mut Vec::new(), &mut change);
            if changed {
                done.rests.push((old, rest.clone()));
            }
        };
        rest(&mut self.rest);
        for step in self.undo.iter_mut().chain(&mut self.redo).chain(&mut self.set_aside) {
            for state in step.rest.iter_mut().flat_map(|(before, after)| [before, after]) {
                rest(state);
            }
        }
        self.given.clear();
        self.dirty.extend(touched);
        self.revision += 1;
    }
}

/// Changes the texts in `map` and its keys; whether any was.
fn change_map(
    map: &mut Map<String, Value>,
    way: &mut Vec<Way>,
    change: &mut dyn FnMut(&[Way], &str) -> Option<String>,
) -> bool {
    let mut changed = false;
    let mut keys = Vec::new();
    for (key, value) in map.iter_mut() {
        way.push(Way::Key(key.clone()));
        changed |= change_texts(value, way, change);
        // Only a key with an ending can be a file's name.
        if key.contains('.')
            && let Some(new) = change(way, key)
        {
            keys.push((key.clone(), new));
        }
        way.pop();
    }
    if !keys.is_empty() {
        changed = true;
        let old = std::mem::take(map);
        *map = old
            .into_iter()
            .map(|(key, value)| {
                let new = keys.iter().find(|(old, _)| *old == key);
                (new.map_or(key, |(_, new)| new.clone()), value)
            })
            .collect();
    }
    changed
}

fn change_texts(value: &mut Value, way: &mut Vec<Way>, change: &mut dyn FnMut(&[Way], &str) -> Option<String>) -> bool {
    match value {
        Value::String(text) => {
            let new = change(way, text);
            new.map(|new| *text = new).is_some()
        }
        Value::Array(list) => {
            let mut changed = false;
            for (i, value) in list.iter_mut().enumerate() {
                way.push(Way::At(i));
                changed |= change_texts(value, way, change);
                way.pop();
            }
            changed
        }
        Value::Object(map) => change_map(map, way, change),
        _ => false,
    }
}

impl Step {
    /// Takes in `later`, a step that follows this one.
    fn join(&mut self, later: Step) {
        self.serial = later.serial;
        let mut at: Option<ById<usize>> = None;
        for (i, (id, before, after)) in later.entities.into_iter().enumerate() {
            // A drag changes the same ones over and over.
            if let Some(same) = self.entities.get_mut(i).filter(|e| e.0 == id) {
                same.2 = after;
                continue;
            }
            let at = at.get_or_insert_with(|| self.entities.iter().enumerate().map(|(i, e)| (e.0, i)).collect());
            match at.get(&id) {
                Some(&i) => self.entities[i].2 = after,
                None => {
                    at.insert(id, self.entities.len());
                    self.entities.push((id, before, after));
                }
            }
        }
        if let Some((before, after)) = later.order {
            let first = self.order.take().map_or(before, |(first, _)| first);
            self.order = Some((first, after));
        }
        if let Some((before, after)) = later.rest {
            let first = self.rest.take().map_or(before, |(first, _)| first);
            self.rest = Some((first, after));
        }
        for file in later.files {
            match self.files.iter_mut().find(|f| f.name == file.name) {
                Some(first) => first.after = file.after,
                None => self.files.push(file),
            }
        }
        maps::join(&mut self.maps, later.maps);
    }
}

/// The changes of one undo step being made; see [`Document::edit`].
pub struct Tx<'d> {
    doc: &'d mut Document,
    order: Arc<Vec<Id>>,
    rest: Option<Rest>,
    files: Vec<FileChange>,
    maps: Vec<maps::Change>,
    before: Vec<(Id, Option<Arc<Entity>>)>,
    seen: Ids,
    /// Nothing else changed so far; see [`Document::outline`].
    only_values: bool,
    /// Something is at another place.
    moved: bool,
}

impl<'d> Tx<'d> {
    fn new(doc: &'d mut Document) -> Self {
        Self {
            order: doc.order.clone(),
            rest: None,
            files: Vec::new(),
            maps: Vec::new(),
            before: Vec::new(),
            seen: Ids::default(),
            only_values: true,
            moved: false,
            doc,
        }
    }
}

impl Tx<'_> {
    /// The document as changed so far.
    pub fn doc(&self) -> &Document {
        self.doc
    }

    fn note(&mut self, id: Id) {
        self.only_values = false;
        *self.doc.tree.borrow_mut() = None;
        self.keep(id);
    }

    /// Keeps what `id` was before the first change of it.
    fn keep(&mut self, id: Id) {
        if self.seen.insert(id) {
            self.before.push((id, self.doc.entities.get(&id).cloned()));
        }
    }

    /// Changes entity `id` in place; nothing happens if it is gone.
    pub fn update(&mut self, id: Id, change: impl FnOnce(&mut Entity)) {
        self.note(id);
        if let Some(entity) = self.doc.entities.get_mut(&id) {
            change(Arc::make_mut(entity));
        }
    }

    /// Gives `id` component `name`, or replaces it.
    pub fn set(&mut self, id: Id, name: &str, value: Value) {
        let hangs = name.starts_with("Attached");
        match self.doc.component(id, name) {
            Some(before) if *before == value => {}
            Some(before)
                if !matches!(name, "EntityName" | "Hidden" | "Disabled")
                    && (!hangs || before.get("to") == value.get("to")) =>
            {
                self.moved |= hangs || name.starts_with("Transform");
                self.keep(id);
                let entity = self.doc.entities.get_mut(&id).map(Arc::make_mut);
                if let Some(slot) = entity.and_then(|e| e.components.get_mut(name)) {
                    *slot = value;
                }
            }
            _ => self.update(id, |e| {
                e.components.insert(name.to_string(), value);
            }),
        }
    }

    /// Has file `name` of the project written with this step, and put back
    /// when it is undone.
    pub fn write_file(&mut self, name: &str, before: Option<String>, after: Option<String>) {
        if before != after {
            self.files.push(FileChange {
                name: name.to_string(),
                before: before.map(Into::into),
                after: after.map(Into::into),
            });
        }
    }

    /// Changes a tile map or a tileset, as part of this step.
    pub fn map(&mut self, change: maps::Change) {
        maps::apply(&change, true);
        self.doc.maps.insert(change.file().to_path_buf());
        self.maps.push(change);
    }

    /// Gives the level resource `name`; takes it away for `None`.
    pub fn set_resource(&mut self, name: &str, value: Option<Value>) {
        self.set_rest(name, value, |rest| &mut rest.resources);
    }

    /// Writes `value` under `key` at the file's top level; takes it away
    /// for `None`.
    pub fn set_extra(&mut self, key: &str, value: Option<Value>) {
        self.set_rest(key, value, |rest| &mut rest.extra);
    }

    fn set_rest(&mut self, key: &str, value: Option<Value>, part: fn(&mut Rest) -> &mut Map<String, Value>) {
        if part(&mut self.doc.rest).get(key) == value.as_ref() {
            return;
        }
        if self.rest.is_none() {
            self.rest = Some(self.doc.rest.clone());
        }
        let map = part(&mut self.doc.rest);
        match value {
            Some(value) => map.insert(key.to_string(), value),
            None => map.remove(key),
        };
    }

    pub fn remove(&mut self, id: Id, name: &str) {
        self.update(id, |e| {
            e.components.remove(name);
        });
    }

    /// Adds `entity` at the end; [`place`](Self::place) puts it elsewhere.
    pub fn spawn(&mut self, entity: Entity) -> Id {
        let id = self.doc.next_id;
        self.doc.next_id += 1;
        self.note(id);
        self.doc.entities.insert(id, Arc::new(entity));
        Arc::make_mut(&mut self.doc.order).push(id);
        id
    }

    /// Removes `ids` with everything under them.
    pub fn despawn(&mut self, ids: &[Id]) {
        let tree = self.doc.tree();
        let gone: Ids = ids.iter().flat_map(|&id| tree.with_descendants(id)).collect();
        for &id in &gone {
            self.note(id);
            self.doc.entities.remove(&id);
        }
        Arc::make_mut(&mut self.doc.order).retain(|id| !gone.contains(id));
    }

    /// Puts `ids`, each with everything under it, at `spot` one after the
    /// other. Whose children they are doesn't change.
    pub fn place(&mut self, ids: &[Id], spot: Spot) {
        let tree = self.doc.tree();
        let moved: Ids = ids.iter().flat_map(|&id| tree.with_descendants(id)).collect();
        let spot = match spot {
            Spot::Before(id) | Spot::After(id) if moved.contains(&id) => {
                // It goes along: what stays beside it says where that is.
                let siblings = match self.doc.entities.get(&id).and_then(|e| e.parent()) {
                    Some(parent) if self.doc.entities.contains_key(&parent) => tree.children(parent),
                    _ => &tree.roots,
                };
                let at = siblings.iter().position(|&s| s == id).unwrap_or(0);
                let stays = |id: &&Id| !moved.contains(*id);
                let next = siblings.iter().skip(at).find(stays);
                let before = siblings.iter().take(at).rev().find(stays);
                match (next, before) {
                    (Some(&next), _) => Spot::Before(next),
                    (None, Some(&before)) => Spot::After(before),
                    (None, None) => Spot::End,
                }
            }
            spot => spot,
        };
        let mut blocks: ById<Vec<Id>> = ById::default();
        let mut rest = Vec::with_capacity(self.doc.order.len());
        // Which of them each of the moved goes with.
        let mut with = HashMap::new();
        for &top in ids {
            for id in tree.with_descendants(top) {
                with.entry(id).or_insert(top);
            }
        }
        for &id in self.doc.order.iter() {
            match with.get(&id) {
                Some(top) => blocks.entry(*top).or_default().push(id),
                None => rest.push(id),
            }
        }
        let find = |id: Id| rest.iter().position(|&other| other == id);
        let at = match spot {
            Spot::Before(id) => find(id),
            Spot::After(id) => find(id).map(|at| {
                let under: Ids = tree.with_descendants(id).into_iter().collect();
                at + rest[at..].iter().take_while(|id| under.contains(id)).count()
            }),
            Spot::End => None,
        };
        let at = at.unwrap_or(rest.len());
        let block: Vec<Id> = ids.iter().filter_map(|id| blocks.remove(id)).flatten().collect();
        rest.splice(at..at, block);
        if *self.doc.order != rest {
            *self.doc.tree.borrow_mut() = None;
            self.doc.order = Arc::new(rest);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sprite(x: f32) -> Entity {
        Entity::new(json!({ "Transform2D": { "position": [x, 0.0] } }))
    }

    fn x(doc: &Document, id: Id) -> f64 {
        doc.component(id, "Transform2D").unwrap()["position"][0]
            .as_f64()
            .unwrap()
    }

    fn move_to(doc: &mut Document, id: Id, x: f64, merge: Option<u64>) {
        let value = json!({ "position": [x, 0.0] });
        match merge {
            Some(key) => doc.edit_merged("Move", key, |tx| tx.set(id, "Transform2D", value)),
            None => doc.edit("Move", |tx| tx.set(id, "Transform2D", value)),
        }
    }

    #[test]
    fn a_file_comes_back_with_what_the_editor_does_not_know() {
        let text = r#"{ "format": "ponko-world", "version": 1, "mine": { "a": 1 },
            "entities": [ { "entity": 4294967303, "note": "hi", "components": { "Walker": { "speed": 2.5 } } } ],
            "resources": { "Score": 3 } }"#;
        let doc = Document::parse(text).unwrap();
        let mut again: Value = serde_json::from_str(&doc.text()).unwrap();
        assert_eq!(again, serde_json::from_str::<Value>(text).unwrap());
        assert_eq!(again["entities"][0]["components"]["Walker"]["speed"].take(), json!(2.5));
        assert!(Document::parse(r#"{ "format": "ponko-prefab", "version": 2 }"#).is_err());
    }

    #[test]
    fn a_prefab_comes_back_in_the_way_it_was_written_with_its_root_first() {
        let short = json!({ "format": "ponko-prefab", "version": 1, "components": { "Crab": {} } });
        let mut doc = Document::parse(&short.to_string()).unwrap();
        let written = |doc: &Document| serde_json::from_str::<Value>(&doc.text()).unwrap();
        assert_eq!(written(&doc), short);
        let root = doc.root().unwrap();
        let hat = doc.edit("Add", |tx| tx.spawn(sprite(1.0)));
        doc.edit("Move up", |tx| tx.place(&[hat], Spot::Before(root)));
        let long = written(&doc);
        assert_eq!(
            (&long["version"], &long["entities"][0]["entity"]),
            (&json!(2), &json!(root))
        );
        doc.undo();
        doc.undo();
        assert_eq!(written(&doc), short);
    }

    #[test]
    fn undoing_what_another_file_gave_also_gives_back_how_it_is_written() {
        let short = json!({ "format": "ponko-prefab", "version": 1, "components": { "Crab": {} } });
        let mut doc = Document::parse(&short.to_string()).unwrap();
        let first = doc.text();
        let long = json!({ "format": "ponko-prefab", "version": 2, "entities": [
            { "entity": 7, "components": { "Crab": {} } },
            { "entity": 3, "components": { "Hat": {} } }] });
        let other = Document::parse(&long.to_string()).unwrap();
        let second = other.text();
        doc.replace("Take", other);
        assert_eq!(doc.text(), second);
        doc.undo();
        assert_eq!(doc.text(), first);
        doc.redo();
        assert_eq!((doc.text(), doc.root()), (second, Some(7)));
    }

    #[test]
    fn the_files_of_a_step_go_back_and_forth_with_it() {
        let mut doc = Document::new();
        let text = |t: &str| Some(t.to_string());
        doc.edit("Make", |tx| tx.write_file("a.json", None, text("1")));
        doc.edit("Give", |tx| tx.write_file("a.json", text("1"), text("2")));
        doc.join_since(0);
        doc.take_files();
        doc.undo();
        let back = doc.take_files();
        assert_eq!(back.len(), 1);
        assert_eq!((back[0].before.as_deref(), back[0].after.as_deref()), (Some("2"), None));
        doc.redo();
        assert_eq!(doc.take_files()[0].after.as_deref(), Some("2"));
    }

    #[test]
    fn any_earlier_state_is_a_step_away_and_so_is_the_way_back() {
        let mut doc = Document::new();
        let crab = doc.edit("Add", |tx| tx.spawn(sprite(0.0)));
        move_to(&mut doc, crab, 1.0, None);
        doc.mark_saved();
        move_to(&mut doc, crab, 2.0, None);
        assert_eq!((doc.steps(), doc.all_steps()), (3, 3));
        let old = doc.text_at(1);
        assert!(old.contains("0.0") && doc.steps() == 3 && x(&doc, crab) == 2.0);
        let name = doc.label(crab);
        assert!(doc.go_to(0).is_empty() && doc.is_empty());
        assert_eq!(doc.name_at(1, crab), name, "though it is not there now");
        assert_eq!((0..=3).filter(|&i| doc.is_saved_at(i)).collect::<Vec<_>>(), [2]);
        assert_eq!((doc.step_label(1), doc.step_label(0)), (Some("Add"), None));
        assert_eq!(doc.touched(3), [crab]);
        assert_eq!(doc.go_to(2), [crab]);
        assert!(!doc.is_dirty() && x(&doc, crab) == 1.0 && doc.all_steps() == 3);
    }

    #[test]
    fn no_two_documents_have_the_same_revision() {
        let (a, mut b) = (Document::new(), Document::new());
        assert!(a.revision() != b.revision() && a.outline() != b.outline());
        let before = b.outline();
        b.replace("Restore", Document::parse(&a.text()).unwrap());
        b.edit("Add", |tx| tx.spawn(sprite(1.0)));
        assert!(b.outline() > before);
    }

    #[test]
    fn undo_and_redo_go_through_spawns_moves_and_deletes() {
        let mut doc = Document::new();
        let a = doc.edit("Add", |tx| tx.spawn(sprite(1.0)));
        let b = doc.edit("Add", |tx| tx.spawn(sprite(2.0)));
        doc.edit("Attach", |tx| tx.set(b, "Attached", json!({ "to": a })));
        move_to(&mut doc, a, 5.0, None);
        assert_eq!(doc.tree().children(a), [b]);
        doc.edit("Delete", |tx| tx.despawn(&[a]));
        assert!(doc.is_empty(), "with its child");
        let before = doc.text();
        doc.undo().unwrap();
        assert_eq!((doc.ids().to_vec(), x(&doc, a)), (vec![a, b], 5.0));
        doc.undo().unwrap();
        assert_eq!(x(&doc, a), 1.0);
        while doc.redo().is_some() {}
        assert_eq!(doc.text(), before);
        while doc.undo().is_some() {}
        assert!(doc.is_empty() && !doc.is_dirty(), "as it was opened");
    }

    #[test]
    fn only_names_and_what_there_is_change_the_outline() {
        let mut doc = Document::new();
        let id = doc.edit("Add", |tx| tx.spawn(sprite(1.0)));
        let mut changes = |name: &str, value: Value| {
            let before = (doc.outline(), doc.revision());
            doc.edit("Set", |tx| tx.set(id, name, value));
            assert!(doc.revision() > before.1);
            doc.outline() > before.0
        };
        assert!(changes("Sprite", json!({ "z": 1.0 })));
        assert!(!changes("Sprite", json!({ "z": 2.0 })));
        assert!(changes("Light", json!({})));
        assert!(!changes("Light", json!({ "radius": 3.0 })));
        assert!(changes("EntityName", json!("Lamp")));
        assert!(!changes("Transform2D", json!({ "position": [7.0, 0.0] })));
        assert!(changes("Attached", json!({ "to": 5 })));
        assert!(!changes("Attached", json!({ "to": 5, "offset": [1.0, 0.0] })));
        assert!(changes("Attached", json!({ "to": 6, "offset": [1.0, 0.0] })));
        let before = doc.placed();
        doc.edit("Set", |tx| tx.set(id, "Sprite", json!({ "z": 3.0 })));
        assert_eq!(doc.placed(), before);
        doc.edit("Move", |tx| {
            tx.set(id, "Transform2D", json!({ "position": [8.0, 0.0] }))
        });
        assert!(doc.placed() > before);
        let before = doc.outline();
        doc.undo();
        assert!(doc.outline() > before);
    }

    #[test]
    fn a_drag_is_one_step_and_does_not_swallow_a_save() {
        let mut doc = Document::new();
        let a = doc.edit("Add", |tx| tx.spawn(sprite(0.0)));
        for to in 1..5 {
            move_to(&mut doc, a, f64::from(to), Some(7));
        }
        doc.mark_saved();
        assert!(!doc.is_dirty());
        move_to(&mut doc, a, 9.0, Some(7));
        assert!(doc.is_dirty());
        doc.undo();
        assert_eq!(x(&doc, a), 4.0);
        assert!(!doc.is_dirty(), "back at what was saved");
        doc.undo();
        assert_eq!(x(&doc, a), 0.0, "the whole drag");
    }

    #[test]
    fn replacing_a_level_is_one_step_and_touches_only_what_differs() {
        let mut doc = Document::new();
        let a = doc.edit("Add", |tx| tx.spawn(sprite(1.0)));
        let b = doc.edit("Add", |tx| tx.spawn(sprite(2.0)));
        let mine = doc.text();
        let mut other = Document::parse(&mine).unwrap();
        other.edit("Delete", |tx| tx.despawn(&[a]));
        let c = other.edit("Add", |tx| tx.spawn(sprite(3.0)));
        let theirs = other.text();
        doc.take_changes();
        doc.replace("Take the file's", other);
        assert_eq!(doc.text(), theirs);
        assert_eq!(doc.take_changes(), Ids::from_iter([a, c]), "b is the same");
        assert!(doc.entity(b).is_some());
        doc.undo().unwrap();
        assert_eq!(doc.text(), mine);
    }

    /// Adds `name` under `parent`.
    fn add(doc: &mut Document, name: &str, parent: Option<Id>) -> Id {
        let mut entity = Entity::new(json!({ "EntityName": name, "Transform2D": {} }));
        if let Some(parent) = parent {
            entity.components.insert("Attached".into(), json!({ "to": parent }));
        }
        doc.edit("Add", |tx| tx.spawn(entity))
    }

    fn names(doc: &Document, ids: &[Id]) -> String {
        ids.iter().map(|&id| doc.label(id)).collect()
    }

    #[test]
    fn entities_go_where_they_are_put_with_what_is_under_them() {
        let mut doc = Document::new();
        let [a, b, c] = ["A", "B", "C"].map(|name| add(&mut doc, name, None));
        let d = add(&mut doc, "D", Some(a));
        let e = add(&mut doc, "E", Some(a));
        doc.edit("Order", |tx| tx.place(&[c], Spot::Before(a)));
        assert_eq!(names(&doc, &doc.tree().roots), "CAB");
        doc.edit("Order", |tx| tx.place(&[a], Spot::After(b)));
        assert_eq!(names(&doc, doc.ids()), "CBADE", "with its children");
        doc.edit("Order", |tx| tx.place(&[d], Spot::After(e)));
        assert_eq!(names(&doc, doc.tree().children(a)), "ED");
        doc.edit("Order", |tx| tx.place(&[b, a], Spot::Before(a)));
        assert_eq!(names(&doc, &doc.tree().roots), "CBA", "beside one that goes along");
        let again = Document::parse(&doc.text()).unwrap();
        assert_eq!(again.ids(), doc.ids());
        doc.undo();
        assert_eq!(names(&doc, doc.ids()), "CBADE");
        doc.undo();
        assert_eq!(names(&doc, &doc.tree().roots), "CAB");
    }

    #[test]
    fn a_renamed_file_is_followed_in_all_that_undo_brings_back() {
        let crab = |file: &str| Entity::new(json!({ "Sprite": { "texture": file } }));
        let mut doc = Document::new();
        let a = doc.edit("Add", |tx| tx.spawn(crab("crab.png")));
        let to = |file: &str| json!({ "texture": file });
        doc.edit("Change", |tx| tx.set(a, "Sprite", to("claw.png")));
        doc.mark_saved();
        let shown = |doc: &Document| {
            doc.component(a, "Sprite").unwrap()["texture"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let done = doc.rename(&mut |way, text| {
            assert_eq!(way.len(), 5, "as in the file: {way:?}");
            (text == "crab.png").then(|| "claw.png".to_string())
        });
        assert_eq!((shown(&doc).as_str(), doc.is_dirty()), ("claw.png", false));
        doc.undo();
        assert_eq!(shown(&doc), "claw.png", "it was the crab");
        doc.redo();
        // Another one that uses it since: that one is none of ours.
        let b = doc.edit("Add", |tx| tx.spawn(crab("claw.png")));
        doc.rename_back(&done);
        assert_eq!(shown(&doc), "claw.png", "it was the claw before, too");
        assert_eq!(doc.component(b, "Sprite"), Some(&to("claw.png")));
        doc.undo();
        doc.undo();
        assert_eq!(shown(&doc), "crab.png");
    }

    #[test]
    fn a_saved_list_of_children_becomes_the_files_order() {
        let child = |id: Id| json!({ "entity": id, "components": { "Attached": { "to": 1 } } });
        let file = json!({ "format": "ponko-world", "version": 1, "entities": [
            { "entity": 1, "components": { "Children": [4, 9, 3, 4] } }, child(2), child(3), child(4)
        ] });
        let doc = Document::parse(&file.to_string()).unwrap();
        assert_eq!(
            doc.tree().children(1),
            [2, 4, 3],
            "the one it leaves out keeps its place"
        );
        assert!(!doc.entity(1).unwrap().has("Children"));
    }

    #[test]
    fn an_edit_that_changes_nothing_is_no_step() {
        let mut doc = Document::new();
        let a = doc.edit("Add", |tx| tx.spawn(sprite(3.0)));
        let same = doc.component(a, "Transform2D").unwrap().clone();
        doc.edit("Nothing", |tx| tx.set(a, "Transform2D", same));
        assert_eq!(doc.undo_label(), Some("Add"));
    }

    #[test]
    fn an_entity_never_loses_its_last_component() {
        let mut doc = Document::new();
        let lone = Entity::new(json!({ "Sprite": { "texture": "art/crab.png" } }));
        let a = doc.edit("Add", |tx| tx.spawn(lone));
        doc.edit("Remove Sprite", |tx| tx.remove(a, "Sprite"));
        assert_eq!(doc.component(a, "EntityName"), Some(&json!("Crab")));
        doc.undo();
        assert_eq!(doc.component(a, "EntityName"), None);
    }

    #[test]
    fn names_read_as_words() {
        assert_eq!(words("PointLight2D"), "Point Light 2D");
        assert_eq!(words("max_speed"), "Max speed");
        assert_eq!(words("HUDText"), "HUD Text");
        let crab = Entity::new(json!({ "Transform2D": {}, "Sprite": { "texture": "art/crab.png" } }));
        assert_eq!(crab.label(), "Crab");
    }
}
