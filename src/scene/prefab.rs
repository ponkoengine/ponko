//! Prefab files, and spawning them: into the game's world, or into a scratch
//! world where a level is put together before the game's world changes
//! ([`level`](super::level)).
//!
//! Every entity a prefab spawns has a name: its id in the file, and `"4/1"`
//! for entity 1 of the prefab that entity 4 includes. Changes to a prefab,
//! in a level or in a prefab that includes it, call its parts by those
//! names, so they stay with their part however the file is reordered.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use ponko_ecs::{Component, Entity, EntityNames, World};
use serde_json::{Map, Value, json};

use super::{PREFAB_FORMAT, PREFAB_TREE_VERSION, PREFAB_VERSION, PrefabParts};
use crate::error::{Error, ErrorKind};
use crate::reflect::WorldReflect;

/// Prefabs included in prefabs deeper than this are refused (a loop, most likely).
const MAX_PREFAB_DEPTH: usize = 16;

/// The prefab files read so far, by path.
pub(crate) type PrefabFiles = HashMap<String, Rc<PrefabFile>>;

/// Entities a prefab spawned with their names, its root first.
pub(crate) type Members = Vec<(String, Entity)>;

/// A prefab file, checked: its entities, root first.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct PrefabFile {
    pub(crate) entries: Vec<PrefabEntry>,
    /// The number the next entity gets, if the file says: one was removed
    /// that had the highest. No id is given out twice.
    pub(crate) next_id: Option<u64>,
    /// Keys the engine doesn't read (`"editor"`), kept when it is saved.
    pub(crate) extra: Map<String, Value>,
}

/// One entity of a prefab file, or of a level.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct PrefabEntry {
    /// Its id in the file, which components use to name it. Files of one
    /// entity have none.
    pub(crate) id: Option<Entity>,
    /// An included prefab, spawned here; the rest then changes it.
    pub(crate) prefab: Option<String>,
    pub(crate) components: Map<String, Value>,
    /// Of an included prefab: components its root doesn't keep here.
    pub(crate) remove: Vec<String>,
    /// Of an included prefab: changes to its other entities.
    pub(crate) parts: Vec<PartChange>,
    /// Keys the engine doesn't read, kept when it is saved.
    pub(crate) extra: Map<String, Value>,
}

/// A change to one part of an included prefab
/// (`"parts": { "3": { "components": {..}, "remove": [..] }, "5": { "gone": true } }`).
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct PartChange {
    /// Its name in the included prefab.
    pub(crate) part: String,
    pub(crate) components: Map<String, Value>,
    pub(crate) remove: Vec<String>,
    /// It isn't spawned here, nor what is attached to it.
    pub(crate) gone: bool,
}

/// A list of component names (`"remove"`), or an error naming `what`.
fn names(value: Option<&Value>, what: &str) -> Result<Vec<String>, String> {
    match value {
        None => Ok(Vec::new()),
        Some(Value::Array(list)) => list
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| format!("{what}: \"remove\" lists component names, not {v}"))
            })
            .collect(),
        Some(other) => Err(format!("{what}: \"remove\" is a list of component names, not {other}")),
    }
}

impl PartChange {
    fn parse(part: &str, change: &Value, what: &str) -> Result<Self, String> {
        let what = format!("{what}, part {part}");
        let Value::Object(change) = change else {
            return Err(format!(
                "{what}: expected {{ \"components\", \"remove\", \"gone\" }}, not {change}"
            ));
        };
        if let Some(key) = change
            .keys()
            .find(|k| !["components", "remove", "gone"].contains(&k.as_str()))
        {
            return Err(format!(
                "{what}: a part has \"components\", \"remove\" and \"gone\", not \"{key}\""
            ));
        }
        Ok(Self {
            part: part.to_string(),
            components: match change.get("components") {
                None => Map::new(),
                Some(Value::Object(c)) => c.clone(),
                Some(other) => return Err(format!("{what}: \"components\" is an object, not {other}")),
            },
            remove: names(change.get("remove"), &what)?,
            gone: match change.get("gone") {
                None => false,
                Some(Value::Bool(gone)) => *gone,
                Some(other) => return Err(format!("{what}: \"gone\" is true or false, not {other}")),
            },
        })
    }

    fn to_json(&self) -> Value {
        let mut out = Map::new();
        if self.gone {
            out.insert("gone".into(), true.into());
        }
        write_changes(&mut out, &self.components, &self.remove);
        Value::Object(out)
    }
}

/// Writes `"components"` and `"remove"`, each if it has something.
fn write_changes(out: &mut Map<String, Value>, components: &Map<String, Value>, remove: &[String]) {
    if !components.is_empty() {
        out.insert("components".into(), Value::Object(components.clone()));
    }
    if !remove.is_empty() {
        out.insert("remove".into(), json!(remove));
    }
}

impl PrefabEntry {
    /// One item of a file's `"entities"`.
    pub(crate) fn parse(item: &Value) -> Result<Self, String> {
        let id = item["entity"]
            .as_u64()
            .ok_or_else(|| format!("entity id missing or not a number: {}", item["entity"]))?;
        let what = format!("entity {id}");
        let prefab = match item.get("prefab") {
            None => None,
            Some(Value::String(p)) => Some(p.clone()),
            Some(other) => return Err(format!("{what}: \"prefab\" is a file name, not {other}")),
        };
        let components = match item.get("components") {
            Some(Value::Object(c)) if !c.is_empty() || prefab.is_some() => c.clone(),
            None if prefab.is_some() => Map::new(),
            _ => return Err(format!("{what} needs a non-empty \"components\" object")),
        };
        if prefab.is_none() && (item.get("remove").is_some() || item.get("parts").is_some()) {
            return Err(format!(
                "{what}: \"remove\" and \"parts\" change an included prefab, and it has no \"prefab\""
            ));
        }
        let parts = match item.get("parts") {
            None => Vec::new(),
            Some(Value::Object(parts)) => parts
                .iter()
                .map(|(part, change)| PartChange::parse(part, change, &what))
                .collect::<Result<_, _>>()?,
            Some(other) => {
                return Err(format!(
                    "{what}: \"parts\" names parts by their id in the prefab, {{ \"3\": {{ .. }} }}, not {other}"
                ));
            }
        };
        let mut extra = item.as_object().cloned().unwrap_or_default();
        extra.retain(|key, _| !["entity", "prefab", "components", "remove", "parts"].contains(&key.as_str()));
        Ok(Self {
            id: Some(Entity::from_bits(id)),
            prefab,
            components,
            remove: names(item.get("remove"), &what)?,
            parts,
            extra,
        })
    }

    pub(crate) fn to_json(&self) -> Value {
        let mut out = self.extra.clone();
        if let Some(id) = self.id {
            out.insert("entity".into(), id.to_bits().into());
        }
        if let Some(prefab) = &self.prefab {
            out.insert("prefab".into(), prefab.as_str().into());
        }
        write_changes(&mut out, &self.components, &self.remove);
        if !self.parts.is_empty() {
            let parts = self.parts.iter().map(|p| (p.part.clone(), p.to_json())).collect();
            out.insert("parts".into(), Value::Object(parts));
        }
        Value::Object(out)
    }

    /// What components of its file call it.
    pub(crate) fn name(&self) -> String {
        self.id.map_or_else(String::new, |id| id.to_bits().to_string())
    }

    /// Every component it names, to give or to take away.
    pub(crate) fn component_names(&self) -> impl Iterator<Item = &String> {
        let parts = self.parts.iter().flat_map(|p| p.components.keys().chain(&p.remove));
        self.components.keys().chain(&self.remove).chain(parts)
    }
}

impl PrefabFile {
    /// Reads a version-1 file (one entity) or a version-2 file (a tree).
    pub(crate) fn parse(prefab: &Value) -> Result<Self, String> {
        if prefab["format"] != PREFAB_FORMAT {
            let what = match &prefab["format"] {
                Value::String(f) if f == "ponko-world" => {
                    "it is a scene or save: load it with `ctx.load_scene`, or `Ctx::load_world` for a save slot"
                        .to_string()
                }
                Value::String(f) => format!("its \"format\" is {f:?}"),
                Value::Null => "it has no \"format\" field, so it isn't a file ponko wrote".to_string(),
                other => format!("its \"format\" is {other}"),
            };
            return Err(format!(
                "not a prefab (expected \"format\": \"{PREFAB_FORMAT}\"): {what}. A prefab is written by `save_prefab` or the editor"
            ));
        }
        let mut extra = prefab.as_object().cloned().unwrap_or_default();
        extra.retain(|key, _| !["format", "version", "components", "entities", "next_id"].contains(&key.as_str()));
        let next_id = match prefab.get("next_id") {
            None => None,
            Some(id) => Some(
                id.as_u64()
                    .ok_or_else(|| format!("\"next_id\" is a number, not {id}"))?,
            ),
        };
        let entries = match prefab["version"].as_u64() {
            Some(PREFAB_VERSION) => match &prefab["components"] {
                Value::Object(c) if !c.is_empty() => vec![PrefabEntry {
                    components: c.clone(),
                    ..PrefabEntry::default()
                }],
                _ => return Err("a prefab needs a non-empty \"components\" object".into()),
            },
            Some(PREFAB_TREE_VERSION) => {
                let list = match &prefab["entities"] {
                    Value::Array(list) if !list.is_empty() => list,
                    _ => return Err("a version-2 prefab needs a non-empty \"entities\" list".into()),
                };
                parse_entries(list)?
            }
            version => {
                let cause = match version {
                    Some(v) if v > PREFAB_TREE_VERSION => {
                        "the prefab was written by a newer ponko: update the engine, or save it again from this version"
                    }
                    _ => "the file's \"version\" is missing or damaged: restore the prefab from version control",
                };
                return Err(format!(
                    "unsupported prefab version {} (this engine reads {PREFAB_VERSION} and {PREFAB_TREE_VERSION}): {cause}",
                    prefab["version"]
                ));
            }
        };
        Ok(Self {
            entries,
            next_id,
            extra,
        })
    }

    pub(crate) fn to_json(&self) -> Value {
        let mut out = self.extra.clone();
        out.insert("format".into(), PREFAB_FORMAT.into());
        if let [only] = &self.entries[..]
            && only.id.is_none()
        {
            out.insert("version".into(), PREFAB_VERSION.into());
            out.insert("components".into(), Value::Object(only.components.clone()));
            return Value::Object(out);
        }
        out.insert("version".into(), PREFAB_TREE_VERSION.into());
        if let Some(next) = self.next_id.filter(|&next| next > self.after_highest()) {
            out.insert("next_id".into(), next.into());
        }
        let entities = self.entries.iter().map(PrefabEntry::to_json).collect();
        out.insert("entities".into(), Value::Array(entities));
        Value::Object(out)
    }

    /// One more than its highest id.
    fn after_highest(&self) -> u64 {
        let ids = self.entries.iter().filter_map(|e| Some(e.id?.to_bits()));
        ids.max().unwrap_or(0).saturating_add(1)
    }

    /// The id for the next entity: one no entity of the file ever had.
    pub(crate) fn next_id(&self) -> u64 {
        self.next_id.unwrap_or(1).max(self.after_highest())
    }

    /// The prefab files it includes.
    pub(crate) fn includes(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().filter_map(|e| e.prefab.as_deref())
    }

    /// Whether it is one entity of its own.
    pub(crate) fn single(&self) -> Option<&PrefabEntry> {
        match &self.entries[..] {
            [only] if only.prefab.is_none() => Some(only),
            _ => None,
        }
    }
}

/// The `"entities"` of a file; no id appears twice.
pub(crate) fn parse_entries(list: &[Value]) -> Result<Vec<PrefabEntry>, String> {
    let mut seen = HashSet::with_capacity(list.len());
    list.iter()
        .map(|item| {
            let entry = PrefabEntry::parse(item)?;
            if !seen.insert(entry.id) {
                return Err(format!("entity id {} appears twice", entry.name()));
            }
            Ok(entry)
        })
        .collect()
}

/// Whether prefab `outer` is `inner` or includes it, directly or through
/// others, as far as `files` were read.
pub(crate) fn uses(files: &PrefabFiles, outer: &str, inner: &str) -> bool {
    let (mut seen, mut look) = (HashSet::new(), vec![outer]);
    while let Some(path) = look.pop() {
        if path == inner {
            return true;
        }
        if seen.insert(path)
            && let Some(file) = files.get(path)
        {
            look.extend(file.includes());
        }
    }
    false
}

/// Marks an entity of a prefab whose components aren't set yet.
#[derive(Clone, Component)]
pub(crate) struct Spawning;

/// Spawns prefabs, with every entity's name, into a world. Transforms are
/// left as the files have them, relative to their prefab's root, until
/// [`compose`](Self::compose).
pub(crate) struct Spawner<'a> {
    files: &'a PrefabFiles,
    /// Makes an entity with [`Spawning`].
    new: &'a mut dyn FnMut(&mut World) -> Entity,
    /// The prefab files being spawned, outermost first, to stop loops.
    chain: Vec<String>,
    /// Every entity made, also when spawning failed: for the caller to take
    /// away again.
    pub(crate) spawned: Vec<Entity>,
    /// (part, the entity its transform is relative to), children first.
    pub(crate) relative: Vec<(Entity, Entity)>,
    /// Changes to parts their prefab doesn't have (any more).
    pub(crate) missing: Vec<String>,
}

impl<'a> Spawner<'a> {
    /// `files` holds every prefab that is going to be spawned, and those
    /// they include (`Ctx::read_prefab_files`).
    pub(crate) fn new(files: &'a PrefabFiles, new: &'a mut dyn FnMut(&mut World) -> Entity) -> Self {
        Self {
            files,
            new,
            chain: Vec::new(),
            spawned: Vec::new(),
            relative: Vec::new(),
            missing: Vec::new(),
        }
    }

    /// Spawns prefab file `path` and returns its entities.
    pub(crate) fn file(&mut self, world: &mut World, path: &str) -> Result<Members, Error> {
        if self.chain.iter().any(|p| p == path) || self.chain.len() >= MAX_PREFAB_DEPTH {
            let chain = self.chain.join(" -> ");
            return Err(Error::new(
                ErrorKind::Json,
                format!("prefabs include each other in a loop or too deep: {chain} -> {path}"),
            ));
        }
        let files = self.files;
        let file = files
            .get(path)
            .ok_or_else(|| Error::new(ErrorKind::NotFound, "the prefab wasn't read").with_path(path))?;
        self.chain.push(path.to_string());
        let members = self.entries(world, &file.entries);
        self.chain.pop();
        let members = members?;
        let root = members[0][0].1;
        self.relative
            .extend(members[1..].iter().map(|group| (group[0].1, root)));
        let members: Members = members.into_iter().flatten().collect();
        if members.len() > 1 {
            world.insert(root, PrefabParts(members[1..].iter().map(|m| m.1).collect()));
        }
        Ok(members)
    }

    /// Spawns the entities of a file, each with the ones it includes.
    pub(crate) fn entries(&mut self, world: &mut World, entries: &[PrefabEntry]) -> Result<Vec<Members>, Error> {
        // Every entity exists before any component is read, so a component
        // can name an entity that comes later in the file.
        let mut names = EntityNames::default();
        let mut groups = Vec::with_capacity(entries.len());
        for entry in entries {
            let group = self.entry(world, entry)?;
            for (name, e) in &group {
                names.insert(name.as_str(), *e);
            }
            groups.push(group);
        }
        if !self.chain.is_empty() {
            names.only_these();
        }
        Entity::with_names(&Rc::new(names), || {
            for (entry, group) in entries.iter().zip(&groups) {
                let changed = self.change(world, entry, group);
                changed.map_err(|e| match entry.id {
                    Some(id) => e.context(format!("entity {}", id.to_bits())),
                    None => e,
                })?;
            }
            Ok::<_, Error>(())
        })?;
        crate::hierarchy::list_in_order(world, groups.iter().flatten().map(|m| m.1));
        Ok(groups)
    }

    /// Makes an entry's entity or spawns the prefab it includes, without the
    /// parts that are gone from it.
    fn entry(&mut self, world: &mut World, entry: &PrefabEntry) -> Result<Members, Error> {
        let name = entry.name();
        let Some(prefab) = &entry.prefab else {
            let e = (self.new)(world);
            self.spawned.push(e);
            return Ok(vec![(name, e)]);
        };
        let mut members = self.file(world, prefab).map_err(|e| e.context(prefab.as_str()))?;
        let mut gone = HashSet::new();
        for change in entry.parts.iter().filter(|c| c.gone) {
            match members[1..].iter().find(|m| m.0 == change.part) {
                Some(&(_, part)) => drop(gone.insert(part)),
                None => self.no_part(prefab, &change.part),
            }
        }
        if !gone.is_empty() {
            // What is attached to them goes too, down to its last leaf.
            loop {
                let before = gone.len();
                for &(_, e) in &members[1..] {
                    if super::PARENT_LINKS
                        .iter()
                        .any(|link| super::link_target(world, e, link).is_some_and(|to| gone.contains(&to)))
                    {
                        gone.insert(e);
                    }
                }
                if gone.len() == before {
                    break;
                }
            }
            for &e in &gone {
                world.despawn(e);
            }
            let names: HashSet<&str> = members
                .iter()
                .filter(|m| gone.contains(&m.1))
                .map(|m| m.0.as_str())
                .collect();
            let above = super::level::with_above(&members, |name| names.contains(name));
            members.retain(|m| !gone.contains(&m.1));
            for &(_, e) in &members {
                if let Some(parts) = world.get_mut::<PrefabParts>(e) {
                    parts.0.retain(|p| !gone.contains(p));
                }
                crate::hierarchy::prune(world, e);
            }
            super::level::point_above(world, members.iter().map(|m| m.1), &above)?;
        }
        for (i, member) in members.iter_mut().enumerate() {
            member.0 = if i == 0 {
                name.clone()
            } else {
                format!("{name}/{}", member.0)
            };
        }
        Ok(members)
    }

    /// Gives the entities an entry made its components. Entity names are
    /// those of the entry's file.
    fn change(&mut self, world: &mut World, entry: &PrefabEntry, members: &Members) -> Result<(), Error> {
        let root = members[0].1;
        change_entity(world, root, &entry.components, &entry.remove)?;
        let Some(prefab) = &entry.prefab else {
            world.remove::<Spawning>(root);
            return Ok(());
        };
        let name = &members[0].0;
        for change in entry.parts.iter().filter(|c| !c.gone) {
            let named = |m: &&(String, Entity)| part_name(name, &m.0) == Some(change.part.as_str());
            match members[1..].iter().find(named) {
                Some(&(_, part)) => change_entity(world, part, &change.components, &change.remove)
                    .map_err(|e| e.context(format!("part {}", change.part)))?,
                None => self.no_part(prefab, &change.part),
            }
        }
        Ok(())
    }

    fn no_part(&mut self, prefab: &str, part: &str) {
        self.missing.push(format!(
            "{prefab} has no part {part} any more; the change to it stays in the file and does nothing"
        ));
    }

    /// Turns every part's transforms, relative to its root's, into world ones.
    pub(crate) fn compose(&self, world: &mut World) {
        let mut placing = Placing {
            relative: self.relative.iter().copied().collect(),
            left: self.spawned.iter().copied().collect(),
        };
        for &(part, _) in self.relative.iter().rev() {
            placing.place(world, part);
        }
    }
}

/// Spawned entities on their way to where they are in the world.
struct Placing {
    /// The root each part's transform is relative to.
    relative: HashMap<Entity, Entity>,
    /// Those not placed yet.
    left: HashSet<Entity>,
}

impl Placing {
    /// Places `e` after what it depends on: the root it is a part of, and
    /// what it hangs off, which may be a part of something else. A root
    /// takes its loose parts to where its parent puts it.
    fn place(&mut self, world: &mut World, e: Entity) {
        if !self.left.remove(&e) {
            return;
        }
        if let Some(&root) = self.relative.get(&e) {
            self.place(world, root);
            super::compose(world, e, root);
        }
        for on in super::attached_to(world, e) {
            self.place(world, on);
        }
        super::hang(world, e);
    }
}

/// Takes `remove` off `e`, then gives it `components`, merged into what it
/// has: a component in both is replaced whole.
fn change_entity(
    world: &mut World,
    e: Entity,
    components: &Map<String, Value>,
    remove: &[String],
) -> Result<(), Error> {
    for name in remove {
        world.remove_json(e, name)?;
    }
    for (name, value) in components {
        world
            .set_json(e, name, value.clone())
            .map_err(|err| crate::reflect::explain_error(world, err))?;
    }
    Ok(())
}

/// The name of the part `name` in its own prefab, if it is one of the link
/// called `link`: `"12/3"` is part `"3"` of `"12"`.
pub(crate) fn part_name<'a>(link: &str, name: &'a str) -> Option<&'a str> {
    name.strip_prefix(link)?.strip_prefix('/')
}
