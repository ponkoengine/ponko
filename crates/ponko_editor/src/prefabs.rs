//! Prefabs in a level. The level has a link to the file and what is
//! different here; this puts the two together, to show the parts and to
//! know what an instance has from its prefab.
//!
//! It works on the files alone: the components of a game are no types here.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use serde_json::{Map, Value};

use crate::document::{Entity, Given, Id, LINKS};

pub type Components = Map<String, Value>;

/// Prefabs in prefabs in prefabs; the engine stops here, too.
const DEPTH: usize = 16;

/// What is different from a prefab, on its root or on a part.
#[derive(Clone, Debug, Default)]
struct Change {
    components: Components,
    remove: Vec<String>,
    gone: bool,
}

impl Change {
    fn read(value: &Value) -> Self {
        let names = value.get("remove").and_then(Value::as_array);
        Self {
            components: value
                .get("components")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default(),
            remove: names.map_or_else(Vec::new, |list| {
                list.iter().filter_map(|n| Some(n.as_str()?.to_string())).collect()
            }),
            gone: value.get("gone").and_then(Value::as_bool).unwrap_or(false),
        }
    }

    fn apply(&self, to: &mut Components) {
        for name in &self.remove {
            to.remove(name);
        }
        for (name, value) in &self.components {
            match to.get_mut(name) {
                Some(there) => merge(there, value),
                None => drop(to.insert(name.clone(), value.clone())),
            }
        }
    }
}

/// Whether it is a variant with fields: `{ "Circle": { "radius": 8.0 } }`.
fn variant(value: &Map<String, Value>) -> Option<&String> {
    let only = value.keys().next().filter(|_| value.len() == 1)?;
    only.starts_with(|c: char| c.is_ascii_uppercase()).then_some(only)
}

/// Changes `to` field by field; another variant takes the place of the old.
fn merge(to: &mut Value, change: &Value) {
    match (to, change) {
        (Value::Object(to), Value::Object(change)) if variant(change).is_none() || variant(change) == variant(to) => {
            for (key, value) in change {
                match to.get_mut(key) {
                    Some(there) => merge(there, value),
                    None => drop(to.insert(key.clone(), value.clone())),
                }
            }
        }
        (to, change) => *to = change.clone(),
    }
}

/// `components` of an instance on top of what its prefab gives.
pub fn with_changes(given: &Value, change: &Value) -> Value {
    let mut out = given.clone();
    merge(&mut out, change);
    out
}

/// Makes what `by` says, the changes to one part of an instance, in
/// `entity`: one of the file's, or an instance in it.
pub fn change(entity: &mut Entity, by: &Value) {
    let change = Change::read(by);
    if entity.prefab().is_none() {
        change.apply(&mut entity.components);
        return;
    }
    // It says itself only what differs from its own prefab.
    for name in &change.remove {
        entity.components.remove(name);
        entity.set_removed(name, true);
    }
    for (name, value) in &change.components {
        entity.set_removed(name, false);
        match entity.components.get_mut(name) {
            Some(there) => merge(there, value),
            None => drop(entity.components.insert(name.clone(), value.clone())),
        }
    }
}

/// A link to prefab `path`, with nothing different.
pub fn link_to(path: &str) -> Entity {
    let mut link = Entity::default();
    link.extra.insert("prefab".into(), path.into());
    link
}

/// An entity of a prefab file.
#[derive(Clone, Debug)]
struct Entry {
    name: String,
    prefab: Option<String>,
    change: Change,
    parts: BTreeMap<String, Change>,
}

impl Entry {
    fn new(name: String, prefab: Option<&str>, item: &Value) -> Self {
        let parts = item.get("parts").and_then(Value::as_object);
        Self {
            name,
            prefab: prefab.map(str::to_string),
            change: Change::read(item),
            parts: parts.map_or_else(BTreeMap::new, |parts| {
                parts.iter().map(|(n, c)| (n.clone(), Change::read(c))).collect()
            }),
        }
    }
}

/// An entity of an instance, put together.
#[derive(Clone, Debug)]
pub struct Part {
    /// What the prefab calls it: `2`, or `2/3` in a prefab it includes. The
    /// root has no name.
    pub name: String,
    pub components: Components,
    /// The part its place is relative to; the root for the root.
    pub on: usize,
    /// Whether it hangs off that one, by [`LINKS`], or only stands there.
    pub hangs: bool,
}

/// A prefab that is no file: what is around one that is edited where it
/// stands.
#[derive(Clone, Debug)]
pub struct Made(Arc<Vec<Entry>>);

impl Made {
    /// Of `entities` under their ids, the root first.
    pub fn of<'e>(entities: impl IntoIterator<Item = (Id, &'e Entity)>) -> Self {
        let entry = |(id, entity): (Id, &Entity)| {
            let mut item = entity.extra.clone();
            item.insert("components".into(), Value::Object(entity.components.clone()));
            Entry::new(id.to_string(), entity.prefab(), &Value::Object(item))
        };
        Self(Arc::new(entities.into_iter().map(entry).collect()))
    }
}

/// The prefab files read so far.
#[derive(Default)]
pub struct Prefabs {
    files: HashMap<String, Result<Arc<Vec<Entry>>, String>>,
}

fn parse(bytes: &[u8]) -> Result<Vec<Entry>, String> {
    let file: Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if file.get("format").and_then(Value::as_str) != Some("ponko-prefab") {
        return Err("this isn't a prefab".into());
    }
    if file.get("components").is_some() {
        return Ok(vec![Entry::new(String::new(), None, &file)]);
    }
    let list = file.get("entities").and_then(Value::as_array).filter(|l| !l.is_empty());
    let entry = |item: &Value| {
        let id = item
            .get("entity")
            .and_then(Value::as_u64)
            .ok_or("an entity has no id")?;
        let prefab = item.get("prefab").and_then(Value::as_str);
        Ok(Entry::new(id.to_string(), prefab, item))
    };
    list.ok_or("it has no entities")?.iter().map(entry).collect()
}

impl Prefabs {
    /// Forgets file `name`, because it changed; whether it was in use.
    pub fn forget(&mut self, name: &str) -> bool {
        self.files.remove(name).is_some()
    }

    /// Has `made` be known as file `name`; none, if it is `None`.
    pub fn put(&mut self, name: &str, made: Option<&Made>) {
        match made {
            Some(made) => drop(self.files.insert(name.to_string(), Ok(made.0.clone()))),
            None => drop(self.files.remove(name)),
        }
    }

    /// Whether prefab `outer` is `inner` or has it in it, as far as files
    /// were read.
    pub fn uses(&self, outer: &str, inner: &str) -> bool {
        let (mut seen, mut look) = (HashSet::new(), vec![outer]);
        while let Some(name) = look.pop() {
            if name == inner {
                return true;
            }
            if seen.insert(name)
                && let Some(Ok(file)) = self.files.get(name)
            {
                look.extend(file.iter().filter_map(|e| e.prefab.as_deref()));
            }
        }
        false
    }

    /// The entities of `instance`, a link to a prefab, the root first.
    /// `read` reads a file of the project.
    ///
    /// # Errors
    /// Says which file is missing or damaged.
    pub fn assemble(
        &mut self,
        instance: &Entity,
        read: &dyn Fn(&str) -> Result<Vec<u8>, String>,
    ) -> Result<Vec<Part>, String> {
        let mut item = instance.extra.clone();
        item.insert("components".into(), Value::Object(instance.components.clone()));
        let entry = Entry::new(String::new(), instance.prefab(), &Value::Object(item));
        self.entry(&entry, read, DEPTH)
    }

    /// What prefab `path` gives an instance of it.
    ///
    /// # Errors
    /// Says which file is missing or damaged.
    pub fn given(&mut self, path: &str, read: &dyn Fn(&str) -> Result<Vec<u8>, String>) -> Result<Given, String> {
        let mut parts = self.assemble(&link_to(path), read)?;
        let names: Vec<String> = parts.iter().map(|part| part.name.clone()).collect();
        Ok(Given {
            on: parts[1..]
                .iter()
                .map(|part| (part.name.clone(), names[part.on].clone()))
                .collect(),
            parts: parts.drain(1..).map(|part| (part.name, part.components)).collect(),
            root: parts.swap_remove(0).components,
        })
    }

    /// The entities of `entry`: one, or those of the prefab it includes.
    fn entry(
        &mut self,
        entry: &Entry,
        read: &dyn Fn(&str) -> Result<Vec<u8>, String>,
        depth: usize,
    ) -> Result<Vec<Part>, String> {
        let Some(path) = &entry.prefab else {
            return Ok(vec![Part {
                name: String::new(),
                components: entry.change.components.clone(),
                on: 0,
                hangs: false,
            }]);
        };
        if depth == 0 {
            return Err(format!("{path} has itself in it"));
        }
        let file = self
            .files
            .entry(path.clone())
            .or_insert_with(|| read(path).and_then(|bytes| parse(&bytes)).map(Arc::new));
        let file = file.clone().map_err(|e| format!("{path}: {e}"))?;
        let mut parts: Vec<Part> = Vec::new();
        for entry in file.iter() {
            let from = parts.len();
            for (i, mut part) in self.entry(entry, read, depth - 1)?.into_iter().enumerate() {
                part.name = match part.name.as_str() {
                    "" => entry.name.clone(),
                    inner => format!("{}/{inner}", entry.name),
                };
                part.on = if i == 0 { 0 } else { part.on + from };
                parts.push(part);
            }
        }
        hang(&mut parts);
        entry.change.apply(&mut parts[0].components);
        for part in &mut parts[1..] {
            if let Some(change) = entry.parts.get(&part.name) {
                // What it hangs off is named as in this file.
                change.apply(&mut part.components);
            }
        }
        let gone = |part: &Part| entry.parts.get(&part.name).is_some_and(|c| c.gone);
        let gone: Vec<usize> = (1..parts.len()).filter(|&i| gone(&parts[i])).collect();
        if !gone.is_empty() {
            remove(&mut parts, &gone);
        }
        parts[0].name.clear();
        Ok(parts)
    }
}

/// Finds what each part hangs off, by the names of their file.
fn hang(parts: &mut [Part]) {
    let names: HashMap<String, usize> = parts.iter().enumerate().map(|(i, p)| (p.name.clone(), i)).collect();
    let on = |(i, part): (usize, &Part)| {
        if i == 0 || part.hangs {
            return None; // In the prefab it comes from.
        }
        let to = LINKS.iter().find_map(|link| part.components.get(*link)?.get("to"))?;
        let name = match to {
            Value::String(name) => name.clone(),
            other => other.as_u64()?.to_string(),
        };
        names.get(&name).copied().filter(|&on| on != i)
    };
    let ties: Vec<Option<usize>> = parts.iter().enumerate().map(on).collect();
    for (part, on) in parts.iter_mut().zip(ties) {
        if let Some(on) = on {
            (part.on, part.hangs) = (on, true);
        }
    }
}

/// Takes the parts `gone` out, with all that is on them.
fn remove(parts: &mut Vec<Part>, gone: &[usize]) {
    let mut out: HashSet<usize> = gone.iter().copied().collect();
    loop {
        let more: Vec<usize> = (1..parts.len())
            .filter(|i| !out.contains(i) && parts[*i].on != 0 && out.contains(&parts[*i].on))
            .collect();
        if more.is_empty() {
            break;
        }
        out.extend(more);
    }
    let mut now = vec![0; parts.len()];
    let mut next = 0;
    for (i, at) in now.iter_mut().enumerate() {
        if !out.contains(&i) {
            *at = next;
            next += 1;
        }
    }
    let mut i = 0;
    parts.retain_mut(|part| {
        part.on = now[part.on];
        i += 1;
        !out.contains(&(i - 1))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(name: &str) -> Result<Vec<u8>, String> {
        let file = match name {
            "wheel.json" => json!({ "format": "ponko-prefab", "version": 2, "entities": [
                { "entity": 1, "components": { "Transform2D": {}, "Wheel": { "size": 3, "turns": true } } },
                { "entity": 2, "components": { "Nut": {}, "Attached": { "to": 1 } } },
                { "entity": 3, "components": { "Shine": {}, "Attached": { "to": 2 } } }
            ] }),
            "cart.json" => json!({ "format": "ponko-prefab", "version": 2, "entities": [
                { "entity": 0, "components": { "Cart": {}, "Shape": { "Circle": { "radius": 2.0 } } } },
                { "entity": 4, "prefab": "wheel.json", "components": {
                    "Wheel": { "size": 5 }, "Attached": { "to": 0 } } },
                { "entity": 5, "prefab": "wheel.json", "parts": { "2": { "gone": true } } }
            ] }),
            "loop.json" => json!({ "format": "ponko-prefab", "version": 2, "entities": [
                { "entity": 1, "prefab": "loop.json" }
            ] }),
            "crab.json" => json!({ "format": "ponko-prefab", "version": 1, "components": { "Crab": {} } }),
            _ => return Err("no such file".into()),
        };
        Ok(file.to_string().into_bytes())
    }

    fn instance(item: Value) -> Entity {
        let mut entity = Entity::new(item["components"].clone());
        entity.extra = item.as_object().unwrap().clone();
        entity.extra.remove("components");
        entity
    }

    #[test]
    fn an_instance_is_its_prefab_with_what_is_different_here() {
        let cart = instance(json!({ "prefab": "cart.json",
            "components": { "Name": "Mine", "Shape": { "Rect": { "size": 1 } } },
            "remove": ["Cart"],
            "parts": { "4/2": { "components": { "Nut": { "rusty": true } } } }
        }));
        let mut prefabs = Prefabs::default();
        let parts = prefabs.assemble(&cart, &read).unwrap();
        let names: Vec<&str> = parts.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            ["", "4", "4/2", "4/3", "5"],
            "without the lost nut and its shine"
        );
        let root = json!({ "Name": "Mine", "Shape": { "Rect": { "size": 1 } } });
        assert_eq!(Value::Object(parts[0].components.clone()), root);
        assert_eq!(parts[1].components["Wheel"], json!({ "size": 5, "turns": true }));
        assert_eq!(parts[2].components["Nut"], json!({ "rusty": true }));
        let on: Vec<_> = parts.iter().map(|p| (p.on, p.hangs)).collect();
        assert_eq!(on, [(0, false), (0, true), (1, true), (2, true), (0, false)]);
        assert!(prefabs.uses("cart.json", "wheel.json") && !prefabs.uses("wheel.json", "cart.json"));
        assert!(prefabs.forget("wheel.json") && !prefabs.forget("wheel.json"));
    }

    #[test]
    fn what_is_wrong_names_the_file() {
        let mut prefabs = Prefabs::default();
        let mut try_one = |name: &str| prefabs.assemble(&instance(json!({ "prefab": name, "components": {} })), &read);
        assert_eq!(try_one("crab.json").unwrap().len(), 1);
        assert_eq!(try_one("gone.json").unwrap_err(), "gone.json: no such file");
        assert_eq!(try_one("loop.json").unwrap_err(), "loop.json has itself in it");
    }
}
