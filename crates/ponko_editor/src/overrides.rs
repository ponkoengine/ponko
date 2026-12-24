//! What an instance of a prefab changes: found, taken back, and given to
//! the prefab, so that all its instances have it.
//!
//! With prefabs in prefabs a part has several files it could be changed in:
//! a crab's claw in `crab.json`, for the claws of crabs, or in `claw.json`,
//! for all claws. [`Files::targets`] lists them.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use serde_json::{Map, Value, json};

use crate::components::{one_field, over};
use crate::document::{Document, Entity, Given, Id, LINKS, Tx, words};
use crate::editor::Editor;
use crate::entities;
use crate::fields::differs;
use crate::level::Level;
use crate::live;
use crate::many;
use crate::prefabs::Prefabs;
use crate::project::{AssetKind, Project};
use crate::schema::{Catalog, INTERNAL};
use crate::transform;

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
    /// An entity of the level that hangs off it.
    Child(Id),
    /// Something the prefab doesn't have any more: a component and a field,
    /// or without a component the whole part.
    Lost(String, String),
}

impl Difference {
    /// Whether it is ticked in the list until somebody says otherwise. What
    /// was added belongs to this one more often than to all of them.
    pub fn usually(&self) -> bool {
        !matches!(self.what, What::Child(_) | What::Lost(..))
    }

    /// Whether the prefab can get it.
    pub fn can_give(&self) -> bool {
        !matches!(self.what, What::Lost(..))
    }

    /// Whether it is about field `path` of component `component` of the
    /// instance itself, or something in it.
    pub fn is_in(&self, component: &str, path: &str) -> bool {
        self.part.is_none()
            && match &self.what {
                What::Field(name, at, ..) => {
                    let inside = |a: &str, b: &str| {
                        a.strip_prefix(b)
                            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
                            || b.is_empty()
                    };
                    name == component && (inside(at, path) || inside(path, at))
                }
                What::Added(name) | What::Removed(name) => name == component,
                What::Gone | What::Child(_) | What::Lost(..) => false,
            }
    }
}

/// The way to what is changed as one thing at `path`: a list, or a colour,
/// not one number of it.
fn whole_field(value: &Value, given: &Value, path: &str) -> String {
    let path = path.split('.').take_while(|part| part.parse::<usize>().is_err());
    let path = path.collect::<Vec<_>>().join(".");
    let above = path.rsplit_once('.').map_or("", |(above, _)| above);
    let color = many::get(value, above).is_some_and(|v| ["r", "g", "b"].iter().all(|c| v.get(c).is_some()));
    let path = if color { above.to_string() } else { path };
    one_field(Some(given), &path)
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
            let schema = catalog.get(name).and_then(|c| c.schema.as_ref());
            let known = schema.and_then(|s| s["properties"].as_object());
            let is_lost =
                |field: &String| known.is_some_and(|known| !known.contains_key(field)) && there.get(field).is_none();
            let mut change = change.clone();
            if let Value::Object(fields) = &mut change {
                let lost: Vec<String> = fields.keys().filter(|field| is_lost(field)).cloned().collect();
                for field in lost {
                    fields.remove(&field);
                    out.push(What::Lost(name.clone(), field));
                }
            }
            let before = catalog.filled(name, there);
            let after = over(before.clone(), &change);
            let mut fields: Vec<String> = Vec::new();
            for change in many::changes(&before, &after, &BTreeMap::new()) {
                let field = whole_field(&after, there, &change.path);
                if fields.contains(&field) {
                    continue;
                }
                let at = |value: &Value| many::get(value, &field).cloned().unwrap_or_default();
                let (was, now) = (at(&before), at(&after));
                if differs(&was, &now) {
                    out.push(What::Field(name.clone(), field.clone(), was, now));
                    fields.push(field);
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
    let left_out = |name: &str, there: &Map<String, Value>| {
        if there.contains_key(name) {
            What::Removed(name.to_string())
        } else {
            What::Lost(name.to_string(), String::new())
        }
    };
    for name in entity.removed() {
        note(None, left_out(name, given));
    }
    let parts = entity.extra.get("parts").and_then(Value::as_object);
    for (part, change) in parts.into_iter().flatten() {
        let Some(there) = doc.given_parts(id).and_then(|parts| parts.get(part)) else {
            note(Some(part), What::Lost(String::new(), String::new()));
            continue;
        };
        if change["gone"] == true {
            note(Some(part), What::Gone);
            continue;
        }
        let nothing = Map::new();
        for what in between(change["components"].as_object().unwrap_or(&nothing), there) {
            note(Some(part), what);
        }
        let removed = change["remove"].as_array().into_iter().flatten();
        for name in removed.filter_map(Value::as_str) {
            note(Some(part), left_out(name, there));
        }
    }
    out
}

/// The entities of the level that hang off instance `id`: added to it here.
pub fn added(doc: &Document, id: Id) -> Vec<Difference> {
    let children = doc.tree().children(id).to_vec();
    let child = |child| Difference {
        part: None,
        what: What::Child(child),
    };
    children.into_iter().map(child).collect()
}

/// What to call part `part` of instance `id`.
pub fn part_name(doc: &Document, id: Id, part: &str) -> String {
    let there = doc.given_parts(id).and_then(|parts| parts.get(part));
    there.map_or_else(
        || format!("Part {part}"),
        |components| Entity::new(Value::Object(components.clone())).label(),
    )
}

/// Where the changes to an instance are written: beside its components for
/// its root, under its name for a part.
struct Changes<'e> {
    entity: &'e mut Entity,
    part: Option<String>,
}

impl<'e> Changes<'e> {
    const fn of(entity: &'e mut Entity, part: Option<String>) -> Self {
        Self { entity, part }
    }

    /// What is written of the part.
    fn own(&mut self) -> Option<&mut Map<String, Value>> {
        let part = self.part.as_deref()?;
        let parts = self.entity.extra.entry("parts").or_insert_with(|| json!({}));
        if !parts.is_object() {
            *parts = json!({});
        }
        let own = parts.as_object_mut()?.entry(part).or_insert_with(|| json!({}));
        if !own.is_object() {
            *own = json!({});
        }
        own.as_object_mut()
    }

    fn change(&mut self, change: impl FnOnce(&mut Value)) {
        if self.part.is_none() {
            let mut all = Value::Object(std::mem::take(&mut self.entity.components));
            change(&mut all);
            if let Value::Object(all) = all {
                self.entity.components = all;
            }
        } else if let Some(own) = self.own() {
            change(own.entry("components").or_insert_with(|| json!({})));
        }
    }

    fn set_removed(&mut self, name: &str, removed: bool) {
        if self.part.is_none() {
            self.entity.set_removed(name, removed);
        } else if let Some(own) = self.own() {
            let list = own.entry("remove").or_insert_with(|| json!([]));
            if let Some(list) = list.as_array_mut() {
                list.retain(|other| other != name);
                if removed {
                    list.push(name.into());
                }
            }
        }
    }

    fn set_gone(&mut self, gone: bool) {
        if let Some(own) = self.own() {
            if gone {
                own.clear();
                own.insert("gone".into(), json!(true));
            } else {
                own.remove("gone");
            }
        }
    }

    /// Takes out what says nothing.
    fn tidy(mut self) {
        let Some(own) = self.own() else { return };
        own.retain(|_, value| match value {
            Value::Object(map) => !map.is_empty(),
            Value::Array(list) => !list.is_empty(),
            _ => true,
        });
        let empty = own.is_empty();
        if let (Some(part), Some(parts)) = (&self.part, self.entity.extra.get_mut("parts"))
            && let Some(parts) = parts.as_object_mut()
        {
            if empty {
                parts.remove(part);
            }
            if parts.is_empty() {
                self.entity.extra.remove("parts");
            }
        }
    }
}

/// Has field `field` of a part of instance `id` be `value`; what the prefab
/// says with `None`.
pub fn set_in_part(tx: &mut Tx, id: Id, part: &str, component: &str, field: &str, value: Option<Value>) {
    tx.update(id, |entity| {
        let mut own = Changes::of(entity, Some(part.to_string()));
        own.change(|all| match value {
            Some(value) => {
                if !all[component].is_object() {
                    all[component] = json!({});
                }
                all[component][field] = value;
            }
            None => many::take_out(all, &format!("{component}.{field}")),
        });
        own.tidy();
    });
}

/// `3 changes`, `a change`.
fn how_many(differences: &[Difference]) -> String {
    match differences.len() {
        1 => "a Change".to_string(),
        n => format!("{n} Changes"),
    }
}

/// Has instance `id` be like its prefab again in `differences`.
pub fn take_back(level: &mut Level, id: Id, differences: &[Difference]) {
    let label = format!("Take Back {}", how_many(differences));
    level.doc.edit(label, |tx| take_back_in(tx, id, differences));
}

fn take_back_in(tx: &mut Tx, id: Id, differences: &[Difference]) {
    let children: Vec<Id> = differences.iter().filter_map(|d| d.child()).collect();
    if !children.is_empty() {
        tx.despawn(&children);
    }
    if children.len() == differences.len() {
        return;
    }
    tx.update(id, |entity| {
        for Difference { part, what } in differences {
            let mut own = Changes::of(entity, part.clone());
            match what {
                What::Field(name, path, ..) => {
                    let at = if path.is_empty() {
                        name.clone()
                    } else {
                        format!("{name}.{path}")
                    };
                    own.change(|all| many::take_out(all, &at));
                }
                What::Added(name) => own.change(|all| many::take_out(all, name)),
                What::Removed(name) => own.set_removed(name, false),
                What::Gone => own.set_gone(false),
                What::Child(_) => {}
                What::Lost(name, _) if name.is_empty() => {
                    if let Some(own) = own.own() {
                        own.clear();
                    }
                }
                What::Lost(name, path) if path.is_empty() => own.set_removed(name, false),
                What::Lost(name, path) => own.change(|all| many::take_out(all, &format!("{name}.{path}"))),
            }
            own.tidy();
        }
    });
}

impl Difference {
    const fn child(&self) -> Option<Id> {
        match self.what {
            What::Child(id) => Some(id),
            _ => None,
        }
    }
}

// The files ----------------------------------------------------------------

/// `prefabs/big_crab.json` as people call it: "Big crab".
pub fn title(file: &str) -> String {
    let name = file.rsplit('/').next().unwrap_or(file);
    let stem = name.split('.').next().unwrap_or(name);
    words(&stem.replace(['-', ' '], "_"))
}

/// A name that is still free for a prefab made of something called `label`,
/// beside the other prefabs.
pub fn free_file(project: &Project, label: &str) -> String {
    let mut stem = String::new();
    for c in label.chars() {
        if c.is_alphanumeric() {
            stem.extend(c.to_lowercase());
        } else if !stem.is_empty() && !stem.ends_with('_') {
            stem.push('_');
        }
    }
    let stem = stem.trim_end_matches('_');
    let stem = if stem.is_empty() { "prefab" } else { stem };
    let mut others = project.assets.iter().filter(|a| a.kind == AssetKind::Prefab);
    let folder = match others.next() {
        Some(other) if !project.assets.iter().any(|a| a.folder && a.name == "prefabs") => {
            other.name.rsplit_once('/').map_or("", |(folder, _)| folder)
        }
        _ => "prefabs",
    };
    project.free_name(folder, stem, ".json")
}

/// How many instances of prefab `file` there are in all levels, those in
/// other prefabs counted as often as these are used. `held` is a level that
/// is open, but taken out of the editor now.
pub fn count(editor: &Editor, held: Option<&Level>, file: &str) -> usize {
    fn go(editor: &Editor, held: Option<&Level>, file: &str, depth: usize) -> usize {
        let open = |level: &Level| {
            let doc = &level.doc;
            let is = |id: &&Id| doc.entity(**id).is_some_and(|e| e.prefab() == Some(file));
            doc.ids().iter().filter(is).count()
        };
        let times = |name: &str, times: usize| match editor.project.as_ref().and_then(|p| p.asset(name)) {
            Some(asset) if asset.kind == AssetKind::Prefab && depth > 0 => times * go(editor, held, name, depth - 1),
            Some(asset) if asset.kind == AssetKind::Level => times,
            _ => 0,
        };
        let is_open = |name: &str| editor.levels().chain(held).any(|level| level.name == name);
        let here = editor.levels().chain(held).map(|level| times(&level.name, open(level)));
        let uses = editor.project.iter().flat_map(|p| p.index.uses(file));
        let others = uses.filter(|u| !is_open(&u.file));
        here.sum::<usize>() + others.map(|u| times(&u.file, u.times as usize)).sum::<usize>()
    }
    go(editor, held, file, 8)
}

/// An entity of a prefab file that a change can go to.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub file: String,
    /// The entity in it, and of an instance there the part.
    entity: Id,
    part: Option<String>,
    /// What to call it: "Crab", "Crab's Claw".
    pub label: String,
}

/// The prefab files of a project, read and changed for one step.
pub struct Files {
    assets: PathBuf,
    open: HashMap<String, Document>,
    prefabs: Prefabs,
    /// What the changed ones have on the disk.
    before: BTreeMap<String, Option<String>>,
}

impl Files {
    /// Those of the project `level` is in.
    pub fn of(level: &Level) -> Self {
        let mut assets = level.path.clone();
        for _ in level.name.split('/') {
            assets.pop();
        }
        Self {
            assets,
            open: HashMap::new(),
            prefabs: Prefabs::default(),
            before: BTreeMap::new(),
        }
    }

    fn read(&self, name: &str) -> Result<Vec<u8>, String> {
        live::read(&self.assets.join(name)).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => "the file is missing".to_string(),
            _ => e.to_string(),
        })
    }

    /// Prefab `name` as a document.
    pub fn prefab(&mut self, name: &str) -> Result<&mut Document, String> {
        if !self.open.contains_key(name) {
            let bytes = self.read(name).map_err(|e| format!("{name}: {e}"))?;
            let doc = Document::parse(&String::from_utf8_lossy(&bytes)).map_err(|e| format!("{name}: {e}"))?;
            if !doc.is_prefab() {
                return Err(format!("{name} is not a prefab"));
            }
            self.open.insert(name.to_string(), doc);
        }
        self.open.get_mut(name).ok_or_else(|| format!("{name} is gone"))
    }

    /// What prefab `name` gives an instance of it.
    pub fn given(&mut self, name: &str) -> Result<Given, String> {
        let assets = self.assets.clone();
        let read = |name: &str| live::read(&assets.join(name)).map_err(|e| e.to_string());
        self.prefabs.given(name, &read)
    }

    /// Whether prefab `outer` is `inner` or has it in it.
    pub fn uses(&mut self, outer: &str, inner: &str) -> bool {
        let _ = self.given(outer);
        self.prefabs.uses(outer, inner)
    }

    /// Where a change to `part` of an instance of `file` can go, the
    /// instance's own prefab first.
    pub fn targets(&mut self, file: &str, part: Option<&str>) -> Result<Vec<Target>, String> {
        let mut out = Vec::new();
        let (mut file, mut rest) = (file.to_string(), part.unwrap_or_default().to_string());
        for _ in 0..16 {
            let given = self.given(&file)?;
            let doc = self.prefab(&file)?;
            let mut names = rest.splitn(2, '/');
            let own = names.next().filter(|name| !name.is_empty());
            let entity = match own {
                Some(name) => name.parse().ok(),
                None => doc.root(),
            };
            let entity = entity.ok_or_else(|| format!("{file} has no part {rest}"))?;
            let inner = names.next().unwrap_or_default().to_string();
            let prefab = doc.entity(entity).ok_or_else(|| format!("{file} has no part {rest}"))?;
            let prefab = prefab.prefab().map(str::to_string);
            let label = match given.parts.get(&rest) {
                Some(part) => {
                    let part = Entity::new(Value::Object(part.clone())).label();
                    format!("{}'s {part}", title(&file))
                }
                None => title(&file),
            };
            out.push(Target {
                file: file.clone(),
                entity,
                part: (!inner.is_empty()).then(|| inner.clone()),
                label,
            });
            match prefab {
                Some(next) => (file, rest) = (next, inner),
                None => break,
            }
        }
        Ok(out)
    }

    /// Notes that prefab `name` is about to change.
    fn touch(&mut self, name: &str) -> Result<(), String> {
        if self.before.contains_key(name) {
            return Ok(());
        }
        let path = self.assets.join(name);
        let text = std::fs::read_to_string(&path).ok();
        if live::read(&path).ok() != text.as_ref().map(|t| t.clone().into_bytes()) {
            return Err(format!("{} has changes that aren't saved. Save it first.", title(name)));
        }
        self.before.insert(name.to_string(), text);
        Ok(())
    }

    /// Has the changed files written with the step `tx`.
    fn write(self, tx: &mut Tx) {
        for (name, before) in self.before {
            if let Some(doc) = self.open.get(&name) {
                tx.write_file(&name, before, Some(doc.text()));
            }
        }
    }

    /// Changes `target` to have `what`, of a component that is `whole` in
    /// the instance.
    fn apply(&mut self, target: &Target, what: &What, whole: &Value) -> Result<(), String> {
        self.touch(&target.file)?;
        // What the target is put on itself, if it is an instance.
        let prefab = self
            .prefab(&target.file)?
            .entity(target.entity)
            .and_then(|e| e.prefab());
        let below = match prefab.map(str::to_string) {
            Some(prefab) => {
                let mut given = self.given(&prefab)?;
                match &target.part {
                    Some(part) => given.parts.remove(part).unwrap_or_default(),
                    None => given.root,
                }
            }
            None => Map::new(),
        };
        let entity = target.entity;
        self.prefab(&target.file)?.edit("Give", |tx| {
            if matches!((what, &target.part), (What::Gone, None)) {
                tx.despawn(&[entity]);
                return;
            }
            tx.update(entity, |entity| {
                let mut own = Changes::of(entity, target.part.clone());
                match what {
                    What::Field(name, path, _, now) => own.change(|all| {
                        let below = below.get(name).unwrap_or(&Value::Null);
                        let slot = &mut all[name.as_str()];
                        many::complete(slot, whole, below, path);
                        if let Some(slot) = many::slot(slot, path) {
                            slot.clone_from(now);
                        }
                    }),
                    What::Added(name) => {
                        own.change(|all| all[name.as_str()] = whole.clone());
                        own.set_removed(name, false);
                    }
                    What::Removed(name) => {
                        own.change(|all| many::take_out(all, name));
                        if below.contains_key(name) {
                            own.set_removed(name, true);
                        }
                    }
                    What::Gone => own.set_gone(true),
                    What::Child(_) | What::Lost(..) => {}
                }
                own.tidy();
            });
        });
        // Whoever has it in it is put together again.
        self.prefabs = Prefabs::default();
        Ok(())
    }
}

/// Component `name` of `part` of instance `id`, with every field.
fn whole(catalog: &Catalog, doc: &Document, id: Id, part: Option<&str>, name: &str) -> Value {
    let given = match part {
        Some(part) => doc.given_parts(id).and_then(|parts| parts.get(part)),
        None => doc.given(id),
    };
    let entity = doc.entity(id);
    let own = match part {
        Some(part) => entity.and_then(|e| e.extra.get("parts")?.get(part)?.get("components")?.get(name)),
        None => entity.and_then(|e| e.get(name)),
    };
    match given.and_then(|given| given.get(name)) {
        Some(there) => over(catalog.filled(name, there), own.unwrap_or(&Value::Null)),
        None => own.cloned().unwrap_or(Value::Null),
    }
}

/// How something in the level around instance `id` is named in its prefab
/// `root` is the instance itself.
fn in_prefab(reference: &Value, id: Id, root: Id, moved: &HashMap<Id, Id>) -> Option<Value> {
    if let Some(of) = reference.as_u64() {
        return if of == id {
            Some(json!(root))
        } else {
            moved.get(&of).map(|new| json!(new))
        };
    }
    let (of, part) = reference.as_str()?.split_once('/')?;
    let of: Id = of.parse().ok()?;
    if of == id {
        // `12/3` is entity 3 there, `12/3/4` part 4 of that.
        return Some(part.parse::<Id>().map_or_else(|_| json!(part), |part| json!(part)));
    }
    moved.get(&of).map(|new| json!(format!("{new}/{part}")))
}

/// Gives `differences` of instance `id` to its prefab, and takes them back
/// here: all its instances have them from there. `inner` is which of their
/// [`Files::targets`] gets them, 0 the instance's own prefab.
///
/// # Errors
/// Says what can't be given, and why. Then nothing is changed.
pub fn give(
    level: &mut Level,
    catalog: &Catalog,
    id: Id,
    differences: &[Difference],
    inner: usize,
) -> Result<(), String> {
    let doc = &level.doc;
    let file = doc
        .entity(id)
        .and_then(|e| e.prefab())
        .ok_or("It isn't from a prefab.")?;
    let file = file.to_string();
    let mut files = Files::of(level);
    let root = files.prefab(&file)?.root().ok_or("The prefab is empty.")?;
    let given: Vec<Difference> = differences.iter().filter(|d| d.can_give()).cloned().collect();
    let mut into = String::new();
    for Difference { part, what } in &given {
        if let What::Child(child) = what {
            adopt(&mut files, catalog, &file, doc, id, *child)?;
            into = title(&file);
            continue;
        }
        let targets = files.targets(&file, part.as_deref())?;
        let target = &targets[inner.min(targets.len() - 1)];
        into.clone_from(&target.label);
        let mut what = what.clone();
        let mut now = Value::Null;
        if let What::Field(name, ..) | What::Added(name) = &what {
            now = whole(catalog, doc, id, part.as_deref(), name);
            let before = now.clone();
            let stranger = Cell::new(false);
            if let Some(schema) = catalog.get(name).and_then(|c| c.schema.as_ref()) {
                entities::repoint(schema, &mut now, &|reference| {
                    let new = in_prefab(reference, id, root, &HashMap::new());
                    stranger.set(stranger.get() || new.is_none());
                    new
                });
            }
            let path = match &what {
                What::Field(_, path, ..) => path.as_str(),
                _ => "",
            };
            let is = many::get(&now, path).cloned().unwrap_or_default();
            if stranger.get() && many::get(&before, path) != Some(&is) {
                return Err(format!(
                    "{} names something else in this level, which a prefab can't know.",
                    crate::about::title(name)
                ));
            }
            if let What::Field(_, _, _, value) = &mut what {
                *value = is;
            }
        }
        files.apply(target, &what, &now)?;
    }
    if given.is_empty() {
        return Err("What the prefab doesn't have any more can only be taken back.".into());
    }
    level.doc.edit(format!("Give {} to {into}", how_many(&given)), |tx| {
        files.write(tx);
        take_back_in(tx, id, &given);
    });
    Ok(())
}

/// Puts `values`, each a component, a path in it and what is there, into
/// prefab `file`: into its `part`, or its root. It is a step of `level`,
/// which may have nothing of that prefab.
///
/// # Errors
/// Says what can't be kept, and why. Then nothing is changed.
pub fn keep(
    level: &mut Level,
    catalog: &Catalog,
    file: &str,
    part: Option<&str>,
    values: &[(String, String, Value)],
    label: String,
) -> Result<(), String> {
    let mut files = Files::of(level);
    let targets = files.targets(file, part)?;
    let target = targets.first().ok_or("the prefab is empty.")?;
    let given = files.given(file)?;
    let given = match part {
        Some(part) => given.parts.get(part).cloned().unwrap_or_default(),
        None => given.root,
    };
    for (component, path, value) in values {
        let now = catalog.filled(component, given.get(component).unwrap_or(&Value::Null));
        let what = What::Field(component.clone(), path.clone(), Value::Null, value.clone());
        files.apply(target, &what, &now)?;
    }
    level.doc.edit(label, |tx| files.write(tx));
    Ok(())
}

/// Puts `child` of instance `id`, with all under it, into the prefab `file`.
fn adopt(files: &mut Files, catalog: &Catalog, file: &str, doc: &Document, id: Id, child: Id) -> Result<(), String> {
    files.touch(file)?;
    let prefab = files.prefab(file)?;
    let root = prefab.root().ok_or("The prefab is empty.")?;
    let ids = doc.tree().with_descendants(child);
    for &id in &ids {
        if let Some(inner) = doc.entity(id).and_then(|e| e.prefab()).map(str::to_string)
            && files.uses(&inner, file)
        {
            return Err(into_itself(&inner, file));
        }
    }
    let prefab = files.prefab(file)?;
    prefab.edit("Give", |tx| {
        let mut new = HashMap::new();
        for &old in &ids {
            if let Some(entity) = doc.entity(old) {
                new.insert(old, tx.spawn((**entity).clone()));
            }
        }
        settle(tx, catalog, &ids, &new, &|reference| {
            in_prefab(reference, id, root, &new)
        });
    });
    files.prefabs = Prefabs::default();
    Ok(())
}

/// Has the copies `new` of `ids`, parents first, name each other as `to`
/// says, and stand where they hang from.
fn settle(tx: &mut Tx, catalog: &Catalog, ids: &[Id], new: &HashMap<Id, Id>, to: &dyn Fn(&Value) -> Option<Value>) {
    for &id in ids.iter().filter_map(|id| new.get(id)) {
        tx.update(id, |entity| {
            entity.components.remove("Children");
            if let Some(editor) = entity.extra.get_mut("editor").and_then(Value::as_object_mut) {
                editor.remove("folder"); // Of the level it was in.
            }
            if entity.extra.get("editor") == Some(&json!({})) {
                entity.extra.remove("editor");
            }
            entities::repoint_all(catalog, entity, to);
        });
        stand(tx, id);
    }
}

/// Puts `id` where it is on what it hangs off.
fn stand(tx: &mut Tx, id: Id) {
    if let Some(at) = transform::local_2d(tx.doc(), id) {
        transform::place_local_2d(tx, id, &at);
    }
    if let Some(at) = transform::local_3d(tx.doc(), id) {
        transform::place_local_3d(tx, id, &at);
    }
}

/// Why prefab `inner` can't be put into `outer`.
fn into_itself(inner: &str, outer: &str) -> String {
    let (inner, outer) = (title(inner), title(outer));
    if inner == outer {
        format!("{inner} can't be put into itself.")
    } else {
        format!("{inner} has {outer} in it, so it can't be put into {outer}.")
    }
}

/// Whether prefab `file` can be put into `level`.
///
/// # Errors
/// Says why not: a prefab can't be in itself.
pub fn can_hold(level: &Level, file: &str) -> Result<(), String> {
    if level.doc.is_prefab() && Files::of(level).uses(file, &level.name) {
        return Err(into_itself(file, &level.name));
    }
    Ok(())
}

/// The first prefab named in clipboard text `text` that can't be put into
/// `level`, and why.
pub fn refuses(level: &Level, text: &str) -> Option<String> {
    if !level.doc.is_prefab() || !text.contains("\"prefab\"") {
        return None;
    }
    let value: Value = serde_json::from_str(text).ok()?;
    let list = value["entities"].as_array()?;
    list.iter()
        .filter_map(|e| e["prefab"].as_str())
        .find_map(|file| can_hold(level, file).err())
}

// Whole prefabs --------------------------------------------------------------

/// What stays with an instance when the rest of it becomes a prefab.
fn stays(name: &str) -> bool {
    INTERNAL.contains(&name) && name != "HeldLayers" && name != "SaveRegion"
}

/// Has `file` of the project be the prefab of `id` and all under it, which
/// becomes an instance of it.
///
/// # Errors
/// If it is in itself.
pub fn make(level: &mut Level, catalog: &Catalog, id: Id, file: &str) -> Result<(), String> {
    const ROOT: Id = 1;
    let doc = &level.doc;
    let ids = doc.tree().with_descendants(id);
    let new: HashMap<Id, Id> = ids.iter().zip(ROOT..).map(|(&old, new)| (old, new)).collect();
    let entity = |old: &Id| Some((new[old], (**doc.entity(*old)?).clone()));
    let mut prefab = Document::new_prefab(ids.iter().filter_map(entity).collect());
    // In the level they are named from the outside.
    let outside = |reference: &Value| match reference.as_u64() {
        Some(of) if of == id => Some(json!(id)),
        Some(of) => Some(
            new.get(&of)
                .map_or_else(|| json!(of), |new| json!(format!("{id}/{new}"))),
        ),
        None => {
            let (of, part) = reference.as_str()?.split_once('/')?;
            let of: Id = of.parse().ok()?;
            let inner = new.get(&of).filter(|_| of != id);
            Some(inner.map_or_else(|| reference.clone(), |new| json!(format!("{id}/{new}/{part}"))))
        }
    };
    // What names something else in the level stays said there.
    let mut kept: Vec<(Option<String>, String, String, Value)> = Vec::new();
    prefab.edit("Make", |tx| {
        tx.update(ROOT, |root| {
            root.components.retain(|name, _| !stays(name) || name == "EntityName");
            for name in ["Transform2D", "Transform3D"] {
                if let Some(at) = root.components.get_mut(name).and_then(Value::as_object_mut) {
                    at.remove("position");
                    at.remove("rotation");
                }
            }
        });
        settle(tx, catalog, &ids, &new, &|reference| {
            in_prefab(reference, id, ROOT, &new)
        });
        for old in &ids {
            let (Some(before), Some(now)) = (doc.entity(*old), tx.doc().entity(new[old])) else {
                continue;
            };
            for (name, value) in &now.components {
                let schema = catalog.get(name).and_then(|c| c.schema.as_ref());
                let (Some(schema), Some(before)) = (schema, before.get(name)) else {
                    continue;
                };
                let mut there = before.clone();
                entities::repoint(schema, &mut there, &outside);
                for change in many::changes(value, &there, &BTreeMap::new()) {
                    if many::get(value, &change.path) == Some(&entities::nobody()) && change.to != entities::nobody() {
                        let part = (*old != id).then(|| new[old].to_string());
                        kept.push((part, name.clone(), change.path, change.to));
                    }
                }
            }
        }
    });
    let text = prefab.text();
    let label = format!("Make {} a Prefab", doc.label(id));
    level.doc.edit(label, |tx| {
        tx.write_file(file, None, Some(text));
        let under: Vec<Id> = tx.doc().tree().children(id).to_vec();
        tx.despawn(&under);
        tx.update(id, |entity| {
            entity.components.retain(|name, value| {
                if let Some(at) = value.as_object_mut().filter(|_| name.starts_with("Transform")) {
                    at.remove("scale");
                }
                stays(name) || name.starts_with("Transform")
            });
            for name in ["remove", "parts"] {
                entity.extra.remove(name);
            }
            entity.extra.insert("prefab".into(), file.into());
            for (part, name, path, value) in kept {
                let mut own = Changes::of(entity, part);
                own.change(|all| {
                    if let Some(slot) = many::slot(all, &format!("{name}.{path}")) {
                        *slot = value;
                    }
                });
                own.tidy();
            }
        });
        name_anew(tx, catalog, &outside);
    });
    Ok(())
}

/// Has all entities of the level name others as `to` says.
fn name_anew(tx: &mut Tx, catalog: &Catalog, to: &dyn Fn(&Value) -> Option<Value>) {
    for id in tx.doc().ids().to_vec() {
        let Some(before) = tx.doc().entity(id).cloned() else {
            continue;
        };
        let mut entity = (*before).clone();
        entities::repoint_all(catalog, &mut entity, &|reference| {
            to(reference).or_else(|| Some(reference.clone()))
        });
        if entity != *before {
            tx.update(id, |e| *e = entity);
        }
    }
}

/// Has `file` be a prefab that is like that of instance `id` with what this
/// one changes, and makes it an instance of that.
///
/// # Errors
/// If it isn't an instance.
pub fn make_variant(level: &mut Level, id: Id, file: &str) -> Result<(), String> {
    let entity = level.doc.entity(id).cloned();
    let entity = entity
        .filter(|e| e.prefab().is_some())
        .ok_or("It isn't from a prefab.")?;
    let mut variant = (*entity).clone();
    variant.components.retain(|name, value| {
        if let Some(at) = value.as_object_mut().filter(|_| name.starts_with("Transform")) {
            at.remove("position");
            at.remove("rotation");
            return !at.is_empty();
        }
        !stays(name)
    });
    variant.extra.remove("editor");
    let text = Document::new_prefab(vec![(1, variant)]).text();
    level.doc.edit(format!("New Variant {}", title(file)), |tx| {
        tx.write_file(file, None, Some(text));
        tx.update(id, |entity| {
            entity.components.retain(|name, value| {
                if let Some(at) = value.as_object_mut().filter(|_| name.starts_with("Transform")) {
                    at.remove("scale");
                    return true;
                }
                stays(name)
            });
            entity.extra.remove("remove");
            entity.extra.remove("parts");
            entity.extra.insert("prefab".into(), file.into());
        });
    });
    Ok(())
}

/// Makes `ids` instances of prefab `file`, where they are. What they change
/// stays where the new one has it too; all of it if the old one is missing.
///
/// # Errors
/// If the new one can't be read, or can't be there.
pub fn swap(level: &mut Level, ids: &[Id], file: &str) -> Result<(), String> {
    can_hold(level, file)?;
    let mut files = Files::of(level);
    let given = files.given(file)?;
    let label = |components: &Map<String, Value>| Entity::new(Value::Object(components.clone())).label();
    let mut by_label: HashMap<String, &String> = HashMap::new();
    for (name, components) in given.parts.iter().rev() {
        by_label.insert(label(components), name);
    }
    let doc = &level.doc;
    let mut new = Vec::new();
    for &id in ids {
        let Some(entity) = doc.entity(id).filter(|e| e.prefab().is_some_and(|p| p != file)) else {
            continue;
        };
        let mut entity = (**entity).clone();
        entity.extra.insert("prefab".into(), file.into());
        if let (Some(before), Some(parts)) = (doc.given(id), doc.given_parts(id)) {
            let fits = |name: &str, new: &Map<String, Value>, old: &Map<String, Value>| {
                new.contains_key(name) || !old.contains_key(name)
            };
            entity.components.retain(|name, _| fits(name, &given.root, before));
            let removed: Vec<String> = entity.removed().map(str::to_string).collect();
            for name in removed.iter().filter(|name| !given.root.contains_key(*name)) {
                entity.set_removed(name, false);
            }
            if let Some(Value::Object(changes)) = entity.extra.remove("parts") {
                let mut kept = Map::new();
                for (name, mut change) in changes {
                    let Some(old) = parts.get(&name) else { continue };
                    let Some(&to) = by_label.get(&label(old)) else {
                        continue;
                    };
                    if let Some(own) = change.get_mut("components").and_then(Value::as_object_mut) {
                        own.retain(|name, _| fits(name, &given.parts[to], old));
                    }
                    kept.insert(to.clone(), change);
                }
                if !kept.is_empty() {
                    entity.extra.insert("parts".into(), Value::Object(kept));
                }
            }
        }
        new.push((id, entity));
    }
    level.doc.edit(format!("Use {}", title(file)), |tx| {
        for (id, entity) in new {
            tx.update(id, |e| *e = entity);
        }
    });
    Ok(())
}

/// Makes plain entities of the instances `ids`: with `all` of the prefabs in
/// them, too.
///
/// # Errors
/// Says which file can't be read. Then nothing is changed.
pub fn unpack(level: &mut Level, catalog: &Catalog, ids: &[Id], all: bool) -> Result<(), String> {
    let mut files = Files::of(level);
    let label = format!("Unpack {}", entities::describe(&level.doc, ids));
    let steps = level.doc.steps();
    let done = level.doc.edit(label, |tx| {
        let mut open = ids.to_vec();
        while let Some(id) = open.pop() {
            let inside = unpack_one(tx, &mut files, catalog, id)?;
            if all {
                open.extend(inside);
            }
        }
        Ok(())
    });
    if done.is_err() && level.doc.steps() > steps {
        level.doc.undo();
    }
    done
}

/// Makes plain entities of instance `id`; those of them that are instances
/// themselves.
fn unpack_one(tx: &mut Tx, files: &mut Files, catalog: &Catalog, id: Id) -> Result<Vec<Id>, String> {
    let Some(instance) = tx.doc().entity(id).cloned() else {
        return Ok(Vec::new());
    };
    let Some(file) = instance.prefab() else {
        return Ok(Vec::new());
    };
    let (flat, solid) = (transform::world_2d(tx.doc(), id), transform::world_3d(tx.doc(), id));
    let nothing = json!({});
    let changes = instance.extra.get("parts").unwrap_or(&nothing);
    let prefab = files.prefab(file)?;
    let root = prefab.root().ok_or("The prefab is empty.")?;
    let tree = prefab.tree();
    let all = prefab.ids().iter().copied();
    let gone: Vec<Id> = all
        .clone()
        .filter(|part| changes[part.to_string()]["gone"] == true)
        .flat_map(|part| tree.with_descendants(part))
        .collect();
    // Parents first, so that their children find them in place.
    let tops = tree.roots.iter().copied().filter(|top| *top != root);
    let order = std::iter::once(root)
        .chain(tops)
        .flat_map(|top| tree.with_descendants(top));
    let order: Vec<Id> = order.filter(|part| !gone.contains(part)).collect();
    let mut new = HashMap::from([(root, id)]);
    for &part in order.iter().filter(|part| **part != root) {
        new.insert(part, tx.spawn(Entity::default()));
    }
    let inside = |reference: &Value| match reference.as_u64() {
        Some(part) => new.get(&part).map(|id| json!(id)),
        None => {
            let (part, rest) = reference.as_str()?.split_once('/')?;
            let id = new.get(&part.parse().ok()?)?;
            Some(json!(format!("{id}/{rest}")))
        }
    };
    for part in &order {
        let Some(entity) = prefab.entity(*part) else { continue };
        let mut entity = (**entity).clone();
        entities::repoint_all(catalog, &mut entity, &inside);
        if *part == root {
            let mut own = instance.extra.clone();
            own.insert("components".into(), Value::Object(instance.components.clone()));
            crate::prefabs::change(&mut entity, &Value::Object(own));
            if let Some(editor) = instance.extra.get("editor") {
                entity.extra.insert("editor".into(), editor.clone());
            }
        } else {
            let name = part.to_string();
            crate::prefabs::change(&mut entity, &changes[&name]);
        }
        // What is changed deeper inside belongs to the instance in it.
        let within = if *part == root && entity.prefab().is_some() {
            // The parts of a variant are those of what it is made of.
            String::new()
        } else {
            format!("{part}/")
        };
        for (name, change) in changes.as_object().into_iter().flatten() {
            let Some(rest) = name.strip_prefix(&within).filter(|_| entity.prefab().is_some()) else {
                continue;
            };
            let mut deeper = Changes::of(&mut entity, Some(rest.to_string()));
            if let (Some(own), Some(change)) = (deeper.own(), change.as_object()) {
                for (key, value) in change {
                    match own.get_mut(key) {
                        Some(there) if key == "components" => *there = crate::prefabs::with_changes(there, value),
                        _ => drop(own.insert(key.clone(), value.clone())),
                    }
                }
            }
        }
        tx.update(new[part], |e| *e = entity);
    }
    // The root stays where the instance was.
    if let Some(at) = flat {
        transform::place_2d(tx, id, &at);
    }
    if let Some(at) = solid {
        transform::place_3d(tx, id, &at);
    }
    for part in order.iter().filter(|part| **part != root) {
        let made = new[part];
        if LINKS.iter().any(|link| tx.doc().component(made, link).is_some()) {
            stand(tx, made);
            continue;
        }
        // It only stood there, and went along: now it hangs off the root.
        let own_2d = transform::whole(tx.doc(), made, "Transform2D").map(|at| transform::read_2d(&at));
        let own_3d = transform::whole(tx.doc(), made, "Transform3D").map(|at| transform::read_3d(&at));
        if let (Some(root), Some(own)) = (&flat, own_2d) {
            transform::place_2d(tx, made, &root.to_world(&own));
        }
        if let (Some(root), Some(own)) = (&solid, own_3d) {
            transform::place_3d(tx, made, &root.to_world(&own));
        }
        transform::set_parent(tx, made, Some(id));
    }
    let children = tx.doc().tree().children(id).to_vec();
    tx.place(&children, crate::document::Spot::After(id));
    // The level names the parts as what they are now.
    let named = |reference: &Value| {
        let (of, rest) = reference.as_str()?.split_once('/')?;
        if of.parse() != Ok(id) {
            return None;
        }
        let (part, rest) = match rest.split_once('/') {
            Some((part, rest)) => (part, Some(rest)),
            None => (rest, None),
        };
        let made = new.get(&part.parse().ok()?)?;
        Some(rest.map_or_else(|| json!(made), |rest| json!(format!("{made}/{rest}"))))
    };
    if !tx.doc().entity(id).is_some_and(|e| e.prefab().is_some()) {
        name_anew(tx, catalog, &named);
    }
    let made = order.iter().map(|part| new[part]);
    let doc = tx.doc();
    Ok(made
        .filter(|&id| doc.entity(id).is_some_and(|e| e.prefab().is_some()))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::tests::crab;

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
        assert_eq!(all.last().unwrap().what, What::Lost(String::new(), String::new()));
        let claw = all.iter().find(|d| d.part.as_deref() == Some("2")).unwrap();
        assert_eq!(claw.what, field("Sprite", "z", json!(1.0), json!(3.0)));
        assert_eq!(part_name(&level.doc, id, "2"), "Claw");
        take_back(&mut level, id, &all);
        assert_eq!(differences(&Catalog::default(), &level.doc, id), []);
        let entity = level.doc.entity(id).unwrap();
        assert_eq!(entity.extra.keys().collect::<Vec<_>>(), ["prefab"]);
        assert_eq!(entity.get("Transform2D"), Some(&json!({ "position": [5.0, 5.0] })));
    }

    /// A project folder that goes when the test ends.
    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            drop(std::fs::remove_dir_all(&self.0));
        }
    }

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("ponko-overrides-{name}-{}", std::process::id()));
            std::fs::create_dir_all(folder.join("prefabs")).unwrap();
            std::fs::create_dir_all(folder.join("levels")).unwrap();
            let folder = Self(folder);
            let claw = json!([{ "entity": 1, "components": {
                "EntityName": "Claw", "Transform2D": {}, "Sprite": { "texture": "claw.png" },
            } }]);
            let crab = json!([
                { "entity": 0, "components": { "EntityName": "Crab", "Transform2D": {}, "Crab": { "speed": 4.0 } } },
                { "entity": 2, "prefab": "prefabs/claw.json", "components": {
                    "Attached": { "to": 0, "offset": [4.0, 0.0], "rotation": 0.0 } } },
            ]);
            for (name, entities) in [("claw", claw), ("crab", crab)] {
                let text = json!({ "format": "ponko-prefab", "version": 2, "entities": entities }).to_string();
                std::fs::write(folder.0.join(format!("prefabs/{name}.json")), text).unwrap();
            }
            folder
        }

        /// A level with one entity.
        fn level(&self, entity: Entity) -> (Level, Id) {
            let path = self.0.join("levels/main.json");
            let mut level = Level::new("levels/main.json", &path, Document::new());
            let id = level.doc.edit("Add", |tx| tx.spawn(entity));
            self.look(&mut level);
            (level, id)
        }

        /// Writes what the last step wants written, and reads all prefabs.
        fn look(&self, level: &mut Level) {
            for file in level.doc.take_files() {
                match file.after {
                    Some(text) => std::fs::write(self.0.join(&file.name), &*text).unwrap(),
                    None => std::fs::remove_file(self.0.join(&file.name)).unwrap(),
                }
            }
            level.doc.forget_given();
            for file in crate::arrange::prefabs_used(&level.doc) {
                let given = Files::of(level).given(&file).ok();
                level.doc.give(&file, given);
            }
        }

        fn has(&self, file: &str) -> Value {
            serde_json::from_slice(&std::fs::read(self.0.join(file)).unwrap()).unwrap()
        }
    }

    fn crab_with(components: Value, parts: Value) -> Entity {
        let mut entity = Entity::new(components);
        entity.extra.insert("prefab".into(), "prefabs/crab.json".into());
        entity.extra.insert("parts".into(), parts);
        entity
    }

    #[test]
    fn changes_go_to_the_prefab_they_are_given_to_and_come_back_with_undo() {
        let folder = Folder::new("give");
        let parts = json!({ "2": { "components": { "Sprite": { "z": 3.0 } } } });
        let at = json!({ "position": [9.0, 9.0] });
        let (mut level, id) = folder.level(crab_with(json!({ "Crab": { "speed": 6.0 }, "Transform2D": at }), parts));
        let catalog = Catalog::default();
        let all = differences(&catalog, &level.doc, id);
        assert_eq!(all.len(), 2);
        let labels = |files: &mut Files, part| -> Vec<String> {
            let all = files.targets("prefabs/crab.json", part).unwrap();
            all.into_iter().map(|t| t.label).collect()
        };
        assert_eq!(labels(&mut Files::of(&level), Some("2")), ["Crab's Claw", "Claw"]);
        give(&mut level, &catalog, id, &all[..1], 0).unwrap();
        folder.look(&mut level);
        assert_eq!(
            folder.has("prefabs/crab.json")["entities"][0]["components"]["Crab"]["speed"],
            6.0
        );
        // The claw of all crabs, or every claw.
        let left = differences(&catalog, &level.doc, id);
        assert_eq!(left, all[1..]);
        give(&mut level, &catalog, id, &left, 1).unwrap();
        folder.look(&mut level);
        assert_eq!(
            folder.has("prefabs/claw.json")["entities"][0]["components"]["Sprite"]["z"],
            3.0
        );
        assert_eq!(differences(&catalog, &level.doc, id), []);
        assert_eq!(
            level.doc.entity(id).unwrap().components.keys().collect::<Vec<_>>(),
            ["Transform2D"]
        );
        level.doc.undo();
        folder.look(&mut level);
        assert_eq!(differences(&catalog, &level.doc, id), left);
        level.doc.undo();
        folder.look(&mut level);
        assert_eq!(differences(&catalog, &level.doc, id), all);
    }

    #[test]
    fn a_prefab_is_made_and_unpacked_with_everything_where_it_was() {
        let folder = Folder::new("make");
        let place = |x: f64, y: f64| json!({ "position": [x, y], "rotation": 0.0, "scale": [1.0, 1.0] });
        let (mut level, id) = folder.level(Entity::new(
            json!({ "EntityName": "Boat", "Transform2D": place(50.0, 20.0) }),
        ));
        let mast = level.doc.edit("Add", |tx| {
            let mast = tx.spawn(Entity::new(
                json!({ "EntityName": "Mast", "Transform2D": place(53.0, 10.0) }),
            ));
            transform::set_parent(tx, mast, Some(id));
            mast
        });
        let catalog = Catalog::default();
        make(&mut level, &catalog, id, "prefabs/boat.json").unwrap();
        folder.look(&mut level);
        assert_eq!((level.doc.len(), level.doc.entity(mast).is_some()), (1, false));
        assert_eq!(level.doc.label(id), "Boat");
        let boat = folder.has("prefabs/boat.json");
        assert!(
            boat["entities"][0]["components"]["Transform2D"]
                .get("position")
                .is_none()
        );
        assert_eq!(
            boat["entities"][1]["components"]["Attached"]["offset"],
            json!([3.0, -10.0])
        );
        assert_eq!(differences(&catalog, &level.doc, id), []);
        // Another place, and all is there still.
        level.doc.edit("Move", |tx| {
            transform::place_2d(tx, id, &ponko::d2::Transform::at(ponko::prelude::vec2(0.0, 0.0)))
        });
        unpack(&mut level, &catalog, &[id], false).unwrap();
        let mast = level.doc.tree().children(id)[0];
        assert_eq!(level.doc.label(mast), "Mast");
        let at = transform::world_2d(&level.doc, mast).unwrap().position;
        assert_eq!(at.to_array(), [3.0, -10.0]);
        assert!(level.doc.entity(id).unwrap().prefab().is_none());
        for _ in 0..3 {
            level.doc.undo();
            folder.look(&mut level);
        }
        assert_eq!(level.doc.len(), 2);
        assert!(!folder.0.join("prefabs/boat.json").exists());
    }

    #[test]
    fn another_prefab_keeps_what_fits_and_a_variant_has_the_changes() {
        let folder = Folder::new("swap");
        let parts = json!({ "2": { "components": { "Sprite": { "z": 3.0 } } } });
        let (mut level, id) = folder.level(crab_with(json!({ "Crab": { "speed": 6.0 } }), parts));
        make_variant(&mut level, id, "prefabs/fast.json").unwrap();
        folder.look(&mut level);
        assert_eq!(level.doc.entity(id).unwrap().prefab(), Some("prefabs/fast.json"));
        assert_eq!(differences(&Catalog::default(), &level.doc, id), []);
        assert_eq!(level.doc.given(id).unwrap()["Crab"]["speed"], 6.0);
        level.doc.undo();
        folder.look(&mut level);
        // A claw has no speed, and no claw.
        swap(&mut level, &[id], "prefabs/claw.json").unwrap();
        folder.look(&mut level);
        let entity = level.doc.entity(id).unwrap();
        assert_eq!(
            (entity.prefab(), entity.components.len()),
            (Some("prefabs/claw.json"), 0)
        );
        assert!(!entity.extra.contains_key("parts"));
        // A missing one loses nothing.
        level.doc.undo();
        level.doc.forget_given();
        swap(&mut level, &[id], "prefabs/claw.json").unwrap();
        let entity = level.doc.entity(id).unwrap();
        assert!(entity.has("Crab") && entity.extra.contains_key("parts"));
    }

    #[test]
    fn a_prefab_cant_be_put_into_itself() {
        let folder = Folder::new("itself");
        let path = folder.0.join("prefabs/claw.json");
        let level = Level::open(&path, "prefabs/claw.json").unwrap();
        let why = can_hold(&level, "prefabs/crab.json").unwrap_err();
        assert_eq!(why, "Crab has Claw in it, so it can't be put into Claw.");
        assert!(can_hold(&level, "prefabs/claw.json").is_err());
    }
}
