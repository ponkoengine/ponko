//! Tile maps while they are painted. A map stays a file of Tiled's: what
//! the editor doesn't know in it is written back as it was. Here it is held
//! with its cells at hand, for the tool that paints, the stages that show
//! it and the threads that read files.
//!
//! What changes a map goes through [`crate::document::Tx::map`], so it is a
//! step to undo like everything else in a level; it is written when the
//! level is saved.

pub mod block;
pub mod cells;
pub mod decor;
pub mod guess;
pub mod look;
pub mod sets;
pub mod shape;
mod stand_in;
pub mod terrain;

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use glam::{IVec2, Vec2, ivec2, vec2};
use ponko::tilemap::{Decoration, TileShape};
use serde_json::{Map as Object, Value, json};

use crate::land::store as land;
use crate::scatter::store as scatter;
use crate::{json, recovery, settings};
use cells::{Coding, Grid};
use sets::Set;

/// A map as it is at one time. A copy costs next to nothing.
#[derive(Debug, Clone, Default)]
pub struct Map {
    /// The file but for the cells.
    pub head: Arc<Value>,
    /// The cells of the tile layers, by the number of the layer.
    pub grids: BTreeMap<u32, Arc<Grid>>,
}

/// What a layer holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Tiles,
    Objects,
    Image,
}

/// A layer, with what the groups it is in add to it.
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    pub id: u32,
    pub name: String,
    pub kind: Kind,
    /// Its number among those the engine counts.
    pub index: usize,
    /// Whether the game draws it.
    pub visible: bool,
    pub solid: bool,
    pub one_way: bool,
    pub opacity: f32,
    pub offset: Vec2,
    pub parallax: Vec2,
    /// The layer it holds the decorations of.
    pub decorates: Option<u32>,
    /// The way to it: its place in the list, or in that of a group.
    way: Vec<usize>,
}

/// Something that happened to a map or a tileset.
#[derive(Debug, Clone)]
pub enum Change {
    /// Cells of a layer: which, and what was and is in each.
    Cells {
        map: PathBuf,
        layer: u32,
        cells: Vec<(IVec2, u32, u32)>,
    },
    Map {
        map: PathBuf,
        before: Map,
        after: Map,
    },
    /// The file of a tileset.
    Set {
        file: PathBuf,
        before: Arc<Value>,
        after: Arc<Value>,
    },
    /// The ground of a terrain file, which is painted alike.
    Ground {
        file: PathBuf,
        change: land::Change,
    },
    /// Where the pieces of a scatter file are dense, and its rules.
    Scatter {
        file: PathBuf,
        change: scatter::Change,
    },
}

impl Change {
    /// What `with` does to the map in `file`; `None` if that is nothing, or
    /// there is no such map.
    pub fn map(file: &Path, with: impl FnOnce(&mut Map)) -> Option<Self> {
        let before = get(file).ok()?;
        let mut after = before.clone();
        with(&mut after);
        let same = after.head == before.head && after.grids == before.grids;
        (!same).then(|| Self::Map {
            map: file.to_path_buf(),
            before,
            after,
        })
    }

    pub fn file(&self) -> &Path {
        match self {
            Self::Cells { map, .. } | Self::Map { map, .. } => map,
            Self::Set { file, .. } | Self::Ground { file, .. } | Self::Scatter { file, .. } => file,
        }
    }
}

/// Adds `later` to the changes of a step.
pub fn join(changes: &mut Vec<Change>, later: Vec<Change>) {
    for change in later {
        if let (
            Some(Change::Ground {
                file,
                change: land::Change::Whole { after, .. },
            }),
            Change::Ground {
                file: of,
                change: land::Change::Whole { after: new, .. },
            },
        ) = (changes.last_mut(), &change)
            && file == of
        {
            // Large ones: what was between isn't kept.
            *after = new.clone();
        } else if let (Some(Change::Scatter { file, change: old }), Change::Scatter { file: of, change: new }) =
            (changes.last_mut(), &change)
            && file == of
        {
            old.after = new.after.clone();
        } else {
            changes.push(change);
        }
    }
}

/// Cells that were painted, for whoever shows the map.
#[derive(Debug, Clone)]
pub struct Painted {
    at: u64,
    pub layer: u32,
    pub cells: Arc<Vec<(IVec2, u32)>>,
}

/// What happened to a map since somebody last looked.
pub enum Since {
    Nothing,
    Painted(Vec<Painted>),
    /// It has to be made anew.
    More,
}

/// A map or a tileset that is open.
struct Open<T> {
    now: T,
    /// Not as in the file.
    dirty: bool,
    /// What the file had, as a hash.
    known: u64,
    /// When it last became another, but for cells.
    made: u64,
    /// When it last changed at all, and when it was kept for recovery.
    changed: u64,
    kept: u64,
    painted: VecDeque<Painted>,
    count: usize,
}

#[derive(Default)]
struct Store {
    maps: HashMap<PathBuf, Open<Map>>,
    sets: HashMap<PathBuf, Open<Arc<Value>>>,
    /// Goes up with every change.
    now: u64,
    /// Files that go by another name since somebody noted the old one.
    moved: Vec<(PathBuf, PathBuf)>,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

/// The most cells that are remembered for those who show a map.
const REMEMBERED: usize = 1 << 21;

struct Held(MutexGuard<'static, Option<Store>>);

impl std::ops::Deref for Held {
    type Target = Store;

    fn deref(&self) -> &Store {
        static NONE: std::sync::LazyLock<Store> = std::sync::LazyLock::new(Store::default);
        self.0.as_ref().unwrap_or(&NONE)
    }
}

impl std::ops::DerefMut for Held {
    fn deref_mut(&mut self) -> &mut Store {
        self.0.get_or_insert_default()
    }
}

fn store() -> Held {
    Held(STORE.lock().unwrap_or_else(PoisonError::into_inner))
}

/// File `name` as file `from` calls it.
pub fn beside(from: &Path, name: &str) -> PathBuf {
    let mut out = from.parent().map(Path::to_path_buf).unwrap_or_default();
    for part in Path::new(&name.replace('\\', "/")).components() {
        match part {
            Component::ParentDir => drop(out.pop()),
            Component::CurDir => {}
            part => out.push(part),
        }
    }
    out
}

/// What file `from` calls file `to`.
pub fn called_from(from: &Path, to: &Path) -> String {
    let folder: Vec<_> = from.parent().into_iter().flat_map(Path::components).collect();
    let to: Vec<_> = to.components().collect();
    let same = folder.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let up = folder[same..].iter().map(|_| "..".to_string());
    let down = to[same..]
        .iter()
        .map(|part| part.as_os_str().to_string_lossy().into_owned());
    up.chain(down).collect::<Vec<_>>().join("/")
}

/// Whether file `name` is a map or a tileset of Tiled's in JSON, which can be
/// painted; those in XML are only shown.
pub fn can_paint(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.ends_with(".tmj") || name.ends_with(".tsj")
}

/// The tilesets and maps in Tiled's older format, as in the newer one.
fn typed(file: &Path, bytes: &[u8]) -> Result<Value, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "it isn't text")?;
    let name = file.to_string_lossy();
    ponko::tilemap::tiled_json(&name, text).map_err(|e| e.message().to_string())
}

impl Store {
    fn moved_to(&self, file: &Path) -> PathBuf {
        let mut now = file.to_path_buf();
        for (from, to) in &self.moved {
            if let Ok(rest) = now.strip_prefix(from) {
                now = if rest.as_os_str().is_empty() {
                    to.clone()
                } else {
                    to.join(rest)
                };
            }
        }
        now
    }

    fn next(&mut self) -> u64 {
        self.now += 1;
        self.now
    }

    fn map(&mut self, file: &Path) -> Result<&mut Open<Map>, String> {
        if !self.maps.contains_key(file) {
            let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
            let map = Map::read(typed(file, &bytes)?)?;
            let now = self.next();
            self.maps.insert(file.to_path_buf(), Open::new(map, &bytes, now));
        }
        self.maps.get_mut(file).ok_or_else(|| "it is gone".into())
    }

    fn set(&mut self, file: &Path) -> Result<&mut Open<Arc<Value>>, String> {
        if !self.sets.contains_key(file) {
            let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
            let set = Arc::new(typed(file, &bytes)?);
            let now = self.next();
            self.sets.insert(file.to_path_buf(), Open::new(set, &bytes, now));
        }
        self.sets.get_mut(file).ok_or_else(|| "it is gone".into())
    }

    /// The tilesets of a map in `file`.
    fn sets_of(&mut self, map: &Map, file: &Path) -> Vec<Set> {
        let list = map.head["tilesets"].as_array().into_iter().flatten();
        list.enumerate()
            .map(|(index, entry)| {
                let first = entry["firstgid"].as_u64().unwrap_or(1) as u32;
                let source = entry["source"].as_str().map(|source| beside(file, source));
                let (json, broken) = match &source {
                    Some(source) => match self.set(source) {
                        Ok(set) => (set.now.clone(), None),
                        Err(why) => (Arc::default(), Some(why)),
                    },
                    None => (Arc::new(entry.clone()), None),
                };
                Set::new(index, first, source, file, json, broken)
            })
            .collect()
    }

    /// Notes that all maps with the tileset in `file` have to be made anew.
    fn set_changed(&mut self, file: &Path) {
        let now = self.next();
        for (of, map) in &mut self.maps {
            let uses = |entry: &Value| entry["source"].as_str().is_some_and(|s| beside(of, s) == file);
            if map.now.head["tilesets"].as_array().into_iter().flatten().any(uses) {
                map.anew(now);
            }
        }
    }

    fn apply(&mut self, change: &Change, forwards: bool) {
        let file = self.moved_to(change.file());
        let now = self.next();
        match change {
            Change::Ground { change, .. } => land::apply(&file, change, forwards),
            Change::Scatter { change, .. } => scatter::apply(&file, change, forwards),
            Change::Cells { layer, cells, .. } => {
                let Ok(open) = self.map(&file) else { return };
                let grows = open.now.is_infinite();
                let Some(grid) = open.now.grids.get_mut(layer).map(Arc::make_mut) else {
                    return;
                };
                let cells: Vec<(IVec2, u32)> = if forwards {
                    cells.iter().map(|(cell, _, after)| (*cell, *after)).collect()
                } else {
                    cells.iter().rev().map(|(cell, before, _)| (*cell, *before)).collect()
                };
                let filled = || cells.iter().filter(|c| c.1 != 0).map(|c| c.0);
                if let (Some(lo), Some(hi), true) = (filled().reduce(IVec2::min), filled().reduce(IVec2::max), grows) {
                    grid.reach(lo, hi);
                }
                for (cell, gid) in &cells {
                    grid.set(*cell, *gid);
                }
                (open.dirty, open.changed) = (true, now);
                open.count += cells.len();
                open.painted.push_back(Painted {
                    at: now,
                    layer: *layer,
                    cells: Arc::new(cells),
                });
                if open.count > REMEMBERED {
                    open.anew(now);
                }
            }
            Change::Map { before, after, .. } => {
                let Ok(open) = self.map(&file) else { return };
                open.now = if forwards { after } else { before }.clone();
                (open.dirty, open.changed) = (true, now);
                open.anew(now);
            }
            Change::Set { before, after, .. } => {
                let Ok(open) = self.set(&file) else { return };
                open.now = if forwards { after } else { before }.clone();
                (open.dirty, open.changed) = (true, now);
                self.set_changed(&file);
            }
        }
    }
}

impl<T> Open<T> {
    fn new(now: T, bytes: &[u8], made: u64) -> Self {
        Self {
            now,
            dirty: false,
            known: settings::hash(bytes),
            made,
            changed: made,
            kept: made,
            painted: VecDeque::new(),
            count: 0,
        }
    }

    fn anew(&mut self, now: u64) {
        self.made = now;
        self.painted.clear();
        self.count = 0;
    }
}

/// The map in `file`.
///
/// # Errors
/// Says why it can't be painted.
pub fn get(file: &Path) -> Result<Map, String> {
    Ok(store().map(file)?.now.clone())
}

/// The tilesets of the map in `file`, by the numbers of their tiles.
pub fn sets(map: &Map, file: &Path) -> Vec<Set> {
    store().sets_of(map, file)
}

/// The tileset in `file`.
///
/// # Errors
/// Says why it can't be read.
pub fn set(file: &Path) -> Result<Arc<Value>, String> {
    Ok(store().set(file)?.now.clone())
}

/// Does `change`, or takes it back.
pub fn apply(change: &Change, forwards: bool) {
    store().apply(change, forwards);
}

/// Now, for [`since`].
pub fn now() -> u64 {
    store().now
}

/// What happened to the map in `file` since `then`.
pub fn since(file: &Path, then: u64) -> Since {
    let store = store();
    let Some(open) = store.maps.get(file) else {
        return Since::Nothing;
    };
    if open.made > then {
        return Since::More;
    }
    let new: Vec<Painted> = open.painted.iter().filter(|p| p.at > then).cloned().collect();
    if new.is_empty() {
        Since::Nothing
    } else {
        Since::Painted(new)
    }
}

/// What `file` has, or is about to have; `None` where the file itself says
/// it. An image that is missing from a tileset is drawn as numbered boxes.
pub fn read(file: &Path) -> Option<Vec<u8>> {
    if let Some(bytes) = land::read(file).or_else(|| scatter::read(file)) {
        return Some(bytes);
    }
    let mut store = store();
    if let Some(open) = store.maps.get(file).filter(|open| open.dirty) {
        let map = open.now.clone();
        // Writing it can take a moment: meanwhile it may be painted on.
        drop(store);
        return Some(map.text(true).into_bytes());
    }
    if let Some(open) = store.sets.get(file).filter(|open| open.dirty) {
        return Some(json::write(&open.now).into_bytes());
    }
    if file.exists() {
        return None;
    }
    let maps: Vec<(PathBuf, Map)> = store
        .maps
        .iter()
        .map(|(f, open)| (f.clone(), open.now.clone()))
        .collect();
    let mut all = maps.iter().flat_map(|(of, map)| store.sets_of(map, of));
    let set = all.find(|set| set.image().as_deref() == Some(file))?;
    drop(store);
    stand_in::draw(&set)
}

/// What `files` hold now, where that isn't what is on the disk.
pub fn unsaved(files: &BTreeSet<PathBuf>) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for file in files {
        let store = store();
        let file = store.moved_to(file);
        if let Some(open) = store.maps.get(&file).filter(|open| open.dirty) {
            let map = open.now.clone();
            drop(store);
            out.push((file, map.text(false).into_bytes()));
        } else if let Some(open) = store.sets.get(&file).filter(|open| open.dirty) {
            out.push((file, json::write(&open.now).into_bytes()));
        } else {
            drop(store);
            out.extend(land::unsaved(&file));
            out.extend(scatter::unsaved(&file));
        }
    }
    out
}

/// Writes those of `files` that changed.
///
/// # Errors
/// Names the first one that can't be written.
pub fn save(files: &BTreeSet<PathBuf>) -> Result<Vec<PathBuf>, String> {
    let mut written = Vec::new();
    for file in files {
        let file = store().moved_to(file);
        let now = unsaved(&BTreeSet::from([file.clone()]));
        for (file, bytes) in &now {
            settings::write_bytes(file, bytes).map_err(|e| format!("{}: {e}", title(file)))?;
            let known = settings::hash(bytes);
            let mut store = store();
            if let Some(open) = store.maps.get_mut(file) {
                (open.dirty, open.known) = (false, known);
            } else if let Some(open) = store.sets.get_mut(file) {
                (open.dirty, open.known) = (false, known);
            }
            drop(store);
            recovery::forget(file);
        }
        if !now.is_empty() {
            land::saved(&file, &now);
            scatter::saved(&file, &now);
            written.extend(now.into_iter().map(|(file, _)| file));
        }
    }
    Ok(written)
}

/// Forgets what was changed in `files` and not saved.
pub fn forget(files: &BTreeSet<PathBuf>) {
    let mut store = store();
    for file in files {
        let file = store.moved_to(file);
        recovery::forget(&file);
        land::forget(&file);
        scatter::forget(&file);
        if store.maps.get(&file).is_some_and(|open| open.dirty) {
            reread_map(&mut store, &file);
        }
        if store.sets.get(&file).is_some_and(|open| open.dirty) {
            store.sets.remove(&file);
            store.set_changed(&file);
        }
    }
}

/// Forgets everything: another project is opened.
pub fn close(assets: &Path) {
    land::close(assets);
    scatter::close(assets);
    let mut store = store();
    store.maps.retain(|file, _| !file.starts_with(assets));
    store.sets.retain(|file, _| !file.starts_with(assets));
    store.moved.retain(|(from, _)| !from.starts_with(assets));
}

fn reread_map(store: &mut Store, file: &Path) {
    let made = store.next();
    let read = std::fs::read(file).ok();
    let read = read.and_then(|bytes| Some((Map::read(typed(file, &bytes).ok()?).ok()?, bytes)));
    match read {
        Some((map, bytes)) => drop(store.maps.insert(file.to_path_buf(), Open::new(map, &bytes, made))),
        None => drop(store.maps.remove(file)),
    }
}

/// Looks at `file`, which something else may have written. Whether that is
/// so while there are changes here that aren't saved: they stay.
pub fn look_at(file: &Path) -> bool {
    if let Some(kept) = land::look_at(file).or_else(|| scatter::look_at(file)) {
        return kept;
    }
    let mut store = store();
    let known = store.maps.get(file).map(|open| (open.known, open.dirty));
    let known = known.or_else(|| store.sets.get(file).map(|open| (open.known, open.dirty)));
    let Some((known, dirty)) = known else { return false };
    let same = std::fs::read(file).is_ok_and(|bytes| settings::hash(&bytes) == known);
    if same || dirty {
        return !same;
    }
    if store.maps.contains_key(file) {
        reread_map(&mut store, file);
    } else {
        store.sets.remove(file);
        store.set_changed(file);
    }
    false
}

/// `from`, a file or a folder, is called `to` now.
pub fn renamed(from: &Path, to: &Path) {
    let mut store = store();
    store.moved.push((from.to_path_buf(), to.to_path_buf()));
    land::renamed(|file| store.moved_to(file));
    scatter::renamed(|file| store.moved_to(file));
    let maps: Vec<_> = store.maps.drain().collect();
    let sets: Vec<_> = store.sets.drain().collect();
    // What isn't saved goes on; the rest is read again, as files name each
    // other in them.
    for (file, open) in maps.into_iter().filter(|(_, open)| open.dirty) {
        let file = store.moved_to(&file);
        store.maps.insert(file, open);
    }
    for (file, open) in sets.into_iter().filter(|(_, open)| open.dirty) {
        let file = store.moved_to(&file);
        store.sets.insert(file, open);
    }
}

/// Keeps what of `files` isn't saved, for after a crash.
pub fn keep_for_recovery(files: &BTreeSet<PathBuf>) {
    let mut changed = BTreeSet::new();
    let mut store = store();
    for file in files {
        let file = store.moved_to(file);
        let newer = |kept: &mut u64, now: u64| std::mem::replace(kept, now) != now;
        let new = match (store.maps.contains_key(&file), store.sets.contains_key(&file)) {
            (true, _) => store
                .maps
                .get_mut(&file)
                .is_some_and(|o| o.dirty && newer(&mut o.kept, o.changed)),
            (_, true) => store
                .sets
                .get_mut(&file)
                .is_some_and(|o| o.dirty && newer(&mut o.kept, o.changed)),
            _ => false,
        };
        if new {
            changed.insert(file);
        } else {
            land::keep_for_recovery(&file);
            scatter::keep_for_recovery(&file);
        }
    }
    drop(store);
    for (file, bytes) in unsaved(&changed) {
        let _ = recovery::keep(&file, &String::from_utf8_lossy(&bytes));
    }
}

/// The map in `file` as `text`, kept from an earlier run, says it.
pub fn recovered(file: &Path, text: &str) -> Option<Change> {
    if let Some(change) = land::recovered(file, text) {
        let file = file.to_path_buf();
        return Some(Change::Ground { file, change });
    }
    if let Some(change) = scatter::recovered(file, text) {
        let file = file.to_path_buf();
        return Some(Change::Scatter { file, change });
    }
    let value = typed(file, text.as_bytes()).ok()?;
    if value["type"] == "tileset" {
        let before = set(file).ok()?;
        let after = Arc::new(value);
        let file = file.to_path_buf();
        return Some(Change::Set { file, before, after });
    }
    let after = Map::read(value).ok()?;
    Change::map(file, |map| *map = after)
}

fn title(file: &Path) -> String {
    file.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// Whether property `name` of `of` is a yes.
fn says(of: &Value, name: &str) -> bool {
    property(of, name) == Some(&Value::Bool(true))
}

/// Property `name` of a map, a layer or a tile.
pub fn property<'v>(of: &'v Value, name: &str) -> Option<&'v Value> {
    let list = of.get("properties")?.as_array()?;
    list.iter().find(|p| p["name"] == name)?.get("value")
}

/// Gives `of` property `name`, or takes it away.
pub fn set_property(of: &mut Value, name: &str, value: Option<Value>) {
    let Some(object) = of.as_object_mut() else { return };
    let list = object.entry("properties").or_insert_with(|| json!([]));
    let Some(list) = list.as_array_mut() else { return };
    list.retain(|p| p["name"] != name || value.is_some());
    if let Some(value) = value {
        let kind = match &value {
            Value::Bool(_) => "bool",
            Value::Number(n) if n.is_f64() => "float",
            Value::Number(_) => "int",
            _ => "string",
        };
        match list.iter_mut().find(|p| p["name"] == name) {
            Some(old) => {
                old["value"] = value;
                if old.get("propertytype").is_none() {
                    old["type"] = json!(kind);
                }
            }
            None => list.push(json!({ "name": name, "type": kind, "value": value })),
        }
    }
    if list.is_empty() {
        object.remove("properties");
    }
}

/// Lets `with` have every layer in `list`, those in groups too.
fn each_layer(list: &mut Value, with: &mut dyn FnMut(&mut Value)) {
    for layer in list.as_array_mut().into_iter().flatten() {
        if layer["type"] == "group" {
            each_layer(&mut layer["layers"], with);
        } else {
            with(layer);
        }
    }
}

impl Map {
    /// An empty map without an edge, of tiles of this size.
    pub fn new(tile: IVec2) -> Self {
        let head = json!({
            "type": "map",
            "version": "1.10",
            "tiledversion": "1.11.0",
            "orientation": "orthogonal",
            "renderorder": "right-down",
            "infinite": true,
            "compressionlevel": -1,
            "width": 0,
            "height": 0,
            "tilewidth": tile.x,
            "tileheight": tile.y,
            "nextlayerid": 1,
            "nextobjectid": 1,
            "tilesets": [],
            "layers": [],
        });
        let mut map = Self {
            head: Arc::new(head),
            grids: BTreeMap::new(),
        };
        map.add_layer("Ground", None);
        map
    }

    fn read(mut head: Value) -> Result<Self, String> {
        if head.get("layers").is_none_or(|layers| !layers.is_array()) {
            return Err("it isn't a map of Tiled's".into());
        }
        let mut most = 0;
        each_layer(&mut head["layers"], &mut |layer| {
            most = most.max(layer["id"].as_u64().unwrap_or(0));
        });
        let mut grids = BTreeMap::new();
        let mut failed = None;
        each_layer(&mut head["layers"], &mut |layer| {
            if layer["id"].as_u64().is_none_or(|id| id == 0) {
                most += 1;
                layer["id"] = json!(most);
            }
            if layer["type"] != "tilelayer" {
                return;
            }
            match Grid::read(layer) {
                Ok(grid) => drop(grids.insert(layer["id"].as_u64().unwrap_or(0) as u32, Arc::new(grid))),
                Err(why) => failed = Some(why),
            }
            if let Some(layer) = layer.as_object_mut() {
                layer.remove("data");
                layer.remove("chunks");
            }
        });
        if head["nextlayerid"].as_u64().is_none_or(|next| next <= most) {
            head["nextlayerid"] = json!(most + 1);
        }
        failed.map_or_else(
            || {
                Ok(Self {
                    head: Arc::new(head),
                    grids,
                })
            },
            Err,
        )
    }

    /// The text of its file; `quick` for one that is read again at once.
    pub fn text(&self, quick: bool) -> String {
        let mut head = Value::clone(&self.head);
        let infinite = self.is_infinite();
        let mut data: Vec<String> = Vec::new();
        each_layer(&mut head["layers"], &mut |layer| {
            let id = layer["id"].as_u64().unwrap_or(0) as u32;
            let Some(grid) = self.grids.get(&id) else { return };
            let used = grid.used();
            let coding = if quick {
                Coding::Plain
            } else {
                Coding::of(layer, (grid.size.x * grid.size.y) as usize)
            };
            let [encoding, compression] = coding.names();
            let Some(layer) = layer.as_object_mut() else { return };
            if coding == Coding::Csv {
                layer.remove("encoding");
                layer.remove("compression");
            } else {
                layer.insert("encoding".into(), json!(encoding));
                layer.insert("compression".into(), json!(compression));
            }
            // They take the place of a text that is in no file.
            let mut hold = |text: String| {
                data.push(text);
                json!(format!("\u{1}{}\u{1}", data.len() - 1))
            };
            if !infinite {
                let whole = grid.part(grid.origin, grid.origin + grid.size - 1);
                layer.insert("data".into(), hold(coding.write(&whole, "        ")));
                return;
            }
            let [lo, hi] = used.unwrap_or([IVec2::ZERO, IVec2::NEG_ONE]);
            let side = IVec2::splat(16);
            let mut chunks = Vec::new();
            let (first, last) = (lo.div_euclid(side), hi.div_euclid(side));
            for block in cells::area(first, last).filter(|_| used.is_some()) {
                let at = block * side;
                let part = grid.part(at, at + side - 1);
                if !part.is_empty() {
                    let data = hold(coding.write(&part, "            "));
                    chunks.push(json!({ "x": at.x, "y": at.y, "width": 16, "height": 16, "data": data }));
                }
            }
            let (start, size) = if used.is_some() {
                (first * side, (last - first + 1) * side)
            } else {
                (IVec2::ZERO, IVec2::ZERO)
            };
            for (key, value) in [
                ("startx", start.x),
                ("starty", start.y),
                ("width", size.x),
                ("height", size.y),
            ] {
                layer.insert(key.into(), json!(value));
            }
            layer.insert("chunks".into(), Value::Array(chunks));
        });
        let text = json::write(&head);
        let mut out = String::with_capacity(text.len() + data.iter().map(String::len).sum::<usize>());
        for (i, part) in text.split("\\u0001").enumerate() {
            // Every second one is the number of what goes there.
            if i % 2 == 1 {
                out.push_str(part.parse::<usize>().ok().and_then(|i| data.get(i)).map_or("", |d| d));
            } else {
                let part = if i > 0 {
                    part.strip_prefix('"').unwrap_or(part)
                } else {
                    part
                };
                out.push_str(part.strip_suffix('"').unwrap_or(part));
            }
        }
        out
    }

    pub fn is_infinite(&self) -> bool {
        self.head["infinite"] == true
    }

    /// The size of a cell.
    pub fn tile(&self) -> Vec2 {
        self.lay().cell
    }

    /// The size of one with an edge, in cells.
    pub fn size(&self) -> IVec2 {
        let side = |key: &str| self.head[key].as_i64().unwrap_or(0) as i32;
        ivec2(side("width"), side("height"))
    }

    /// Its layers from the back to the front, those in groups in between.
    pub fn layers(&self) -> Vec<Layer> {
        fn walk(list: &Value, way: &mut Vec<usize>, from: &Layer, out: &mut Vec<Layer>) {
            for (i, layer) in list.as_array().into_iter().flatten().enumerate() {
                way.push(i);
                let num = |key: &str, usual: f32| layer[key].as_f64().map_or(usual, |v| v as f32);
                let mut here = Layer {
                    id: layer["id"].as_u64().unwrap_or(0) as u32,
                    name: layer["name"].as_str().unwrap_or("").to_string(),
                    kind: Kind::Tiles,
                    index: out.iter().filter(|l: &&Layer| l.index != usize::MAX).count(),
                    visible: from.visible && layer["visible"] != false,
                    solid: says(layer, "solid") || says(layer, "collides"),
                    one_way: says(layer, "one_way"),
                    opacity: from.opacity * num("opacity", 1.0),
                    offset: from.offset + vec2(num("offsetx", 0.0), num("offsety", 0.0)),
                    parallax: from.parallax * vec2(num("parallaxx", 1.0), num("parallaxy", 1.0)),
                    decorates: property(layer, Decoration::ON)
                        .and_then(Value::as_u64)
                        .map(|on| on as u32),
                    way: way.clone(),
                };
                here.solid |= ["collision", "collisions"]
                    .iter()
                    .any(|n| here.name.eq_ignore_ascii_case(n));
                here.kind = match layer["type"].as_str() {
                    Some("group") => {
                        walk(&layer["layers"], way, &here, out);
                        way.pop();
                        continue;
                    }
                    Some("tilelayer") => Kind::Tiles,
                    Some("objectgroup") => Kind::Objects,
                    _ => {
                        // The engine leaves out one without an image.
                        if layer["image"].as_str().is_none_or(str::is_empty) {
                            here.index = usize::MAX;
                        }
                        Kind::Image
                    }
                };
                out.push(here);
                way.pop();
            }
        }
        let start = Layer {
            id: 0,
            name: String::new(),
            kind: Kind::Tiles,
            index: 0,
            visible: true,
            solid: false,
            one_way: false,
            opacity: 1.0,
            offset: Vec2::ZERO,
            parallax: Vec2::ONE,
            decorates: None,
            way: Vec::new(),
        };
        let mut out = Vec::new();
        walk(&self.head["layers"], &mut Vec::new(), &start, &mut out);
        out
    }

    pub fn layer(&self, id: u32) -> Option<Layer> {
        self.layers().into_iter().find(|layer| layer.id == id)
    }

    fn list_mut(&mut self, way: &[usize]) -> Option<&mut Vec<Value>> {
        let mut list = &mut Arc::make_mut(&mut self.head)["layers"];
        for i in way {
            list = &mut list.get_mut(*i)?["layers"];
        }
        list.as_array_mut()
    }

    /// The JSON of layer `id`, to change it.
    pub fn layer_mut(&mut self, id: u32) -> Option<&mut Value> {
        let way = self.layer(id)?.way;
        let (last, groups) = way.split_last()?;
        self.list_mut(groups)?.get_mut(*last)
    }

    fn next_id(&mut self) -> u32 {
        let head = Arc::make_mut(&mut self.head);
        let id = head["nextlayerid"].as_u64().unwrap_or(1) as u32;
        head["nextlayerid"] = json!(id + 1);
        id
    }

    fn insert(&mut self, layer: Value, after: Option<u32>) {
        let way = after.and_then(|id| self.layer(id)).map(|layer| layer.way);
        let place = way.as_ref().and_then(|way| way.split_last());
        let (groups, at) = place.map_or((&[][..], usize::MAX), |(last, groups)| (groups, last + 1));
        if let Some(list) = self.list_mut(groups) {
            list.insert(at.min(list.len()), layer);
        }
    }

    /// Adds a layer for tiles in front of layer `after`, or of all; its number.
    pub fn add_layer(&mut self, name: &str, after: Option<u32>) -> u32 {
        let id = self.next_id();
        let size = if self.is_infinite() { IVec2::ZERO } else { self.size() };
        let layer = json!({
            "id": id, "name": name, "type": "tilelayer", "x": 0, "y": 0,
            "width": size.x, "height": size.y, "opacity": 1, "visible": true,
        });
        self.insert(layer, after);
        self.grids.insert(id, Arc::new(Grid::new(IVec2::ZERO, size)));
        id
    }

    /// The first layer with objects stands for the things of the level: tiles
    /// after it are in front of them. Adds one after layer `after`.
    pub fn add_things(&mut self, after: Option<u32>) -> u32 {
        let id = self.next_id();
        let layer = json!({
            "id": id, "name": "Things", "type": "objectgroup", "x": 0, "y": 0,
            "opacity": 1, "visible": true, "draworder": "topdown", "objects": [],
        });
        self.insert(layer, after);
        id
    }

    pub fn copy_layer(&mut self, id: u32) -> Option<u32> {
        let mut layer = self.layer_mut(id)?.clone();
        let new = self.next_id();
        layer["id"] = json!(new);
        layer["name"] = json!(format!("{} copy", layer["name"].as_str().unwrap_or("Layer")));
        self.insert(layer, Some(id));
        if let Some(grid) = self.grids.get(&id).cloned() {
            self.grids.insert(new, grid);
        }
        Some(new)
    }

    pub fn remove_layer(&mut self, id: u32) {
        if let Some(layer) = self.layer(id)
            && let Some((last, groups)) = layer.way.split_last()
            && let Some(list) = self.list_mut(groups)
        {
            list.remove(*last);
            self.grids.remove(&id);
        }
    }

    /// Puts layer `id` just in front of layer `after`, or behind all.
    pub fn move_layer(&mut self, id: u32, after: Option<u32>) {
        if after == Some(id) {
            return;
        }
        let Some(layer) = self.layer_mut(id).cloned() else {
            return;
        };
        let grid = self.grids.get(&id).cloned();
        self.remove_layer(id);
        if after.is_some() {
            self.insert(layer, after);
        } else if let Some(list) = self.list_mut(&[]) {
            list.insert(0, layer);
        }
        if let Some(grid) = grid {
            self.grids.insert(id, grid);
        }
    }

    pub fn set_tile(&mut self, tile: IVec2) {
        let head = Arc::make_mut(&mut self.head);
        (head["tilewidth"], head["tileheight"]) = (json!(tile.x), json!(tile.y));
    }

    /// Has the tileset at `index` of its list be the one in file `source`.
    pub fn rename_set(&mut self, index: usize, source: &str) {
        if let Some(entry) = Arc::make_mut(&mut self.head)["tilesets"].get_mut(index) {
            entry["source"] = json!(source);
        }
    }

    /// Takes the tileset at `index` of its list out, with all of its tiles.
    pub fn remove_set(&mut self, index: usize) {
        let firsts = self.head["tilesets"].as_array().into_iter().flatten();
        let firsts: Vec<u32> = firsts
            .map(|entry| entry["firstgid"].as_u64().unwrap_or(1) as u32)
            .collect();
        let Some(&first) = firsts.get(index) else { return };
        let end = firsts
            .iter()
            .copied()
            .filter(|&other| other > first)
            .min()
            .unwrap_or(u32::MAX);
        for grid in self.grids.values_mut() {
            if grid.tiles().any(|(_, gid)| (first..end).contains(&cells::tile(gid))) {
                Arc::make_mut(grid).renumber(|gid| {
                    if (first..end).contains(&cells::tile(gid)) {
                        0
                    } else {
                        gid
                    }
                });
            }
        }
        if let Some(list) = Arc::make_mut(&mut self.head)["tilesets"].as_array_mut() {
            list.remove(index);
        }
    }

    /// Gives one with an edge another size. What is outside then is gone. How
    /// far the map has to move for the rest to stay in place.
    pub fn set_size(&mut self, size: IVec2) -> Vec2 {
        let was = self.lay().first;
        let size = size.max(IVec2::ONE);
        self.write_size(size);
        self.resize(IVec2::ZERO, size);
        was - self.lay().first
    }

    fn write_size(&mut self, size: IVec2) {
        let head = Arc::make_mut(&mut self.head);
        (head["width"], head["height"]) = (json!(size.x), json!(size.y));
        each_layer(&mut head["layers"], &mut |layer| {
            if layer["type"] == "tilelayer"
                && let Some(layer) = layer.as_object_mut()
            {
                layer.insert("width".into(), json!(size.x));
                layer.insert("height".into(), json!(size.y));
                layer.remove("startx");
                layer.remove("starty");
            }
        });
    }

    /// Has it have an edge around what is painted, or none. Its first cell is
    /// another one then: how far the map has to move for all to stay in place.
    pub fn set_infinite(&mut self, infinite: bool) -> Vec2 {
        if infinite == self.is_infinite() {
            return Vec2::ZERO;
        }
        let was = self.lay();
        let used: Vec<[IVec2; 2]> = self.grids.values().filter_map(|grid| grid.used()).collect();
        let hi = used
            .iter()
            .map(|u| u[1] + 1)
            .reduce(IVec2::max)
            .unwrap_or(ivec2(40, 23));
        let lo = used.iter().map(|u| u[0]).reduce(IVec2::min).unwrap_or(IVec2::ZERO);
        let lo = was.even(lo.min(IVec2::ZERO));
        let head = Arc::make_mut(&mut self.head);
        head["infinite"] = json!(infinite);
        if infinite {
            return Vec2::ZERO;
        }
        // Its first cell is always 0, 0: what is before that moves.
        self.write_size(hi - lo);
        self.resize(lo, hi - lo);
        // Objects of isometric maps are counted along the cells.
        let by = if was.shape == TileShape::Isometric {
            lo.as_vec2() * was.cell.y
        } else {
            was.shape.corner(lo, was.cell)
        };
        if by != Vec2::ZERO {
            each_layer(&mut Arc::make_mut(&mut self.head)["layers"], &mut |layer| {
                for object in layer["objects"].as_array_mut().into_iter().flatten() {
                    for (key, by) in [("x", by.x), ("y", by.y)] {
                        object[key] = json!(object[key].as_f64().unwrap_or(0.0) - f64::from(by));
                    }
                }
            });
        }
        was.corner(lo) - self.lay().first
    }

    /// Has the cells from `lo` be all there are, `size` of them.
    fn resize(&mut self, lo: IVec2, size: IVec2) {
        for grid in self.grids.values_mut() {
            let mut now = Grid::new(IVec2::ZERO, size);
            for (cell, gid) in grid.tiles() {
                now.set(cell - lo, gid);
            }
            *grid = Arc::new(now);
        }
    }

    /// Adds the tileset in `file` to the map in `map`; the number of its
    /// first tile. One that is there already is that one.
    pub fn add_set(&mut self, map: &Path, file: &Path, count: u32) -> u32 {
        let source = called_from(map, file);
        let head = Arc::make_mut(&mut self.head);
        if !head["tilesets"].is_array() {
            head["tilesets"] = json!([]);
        }
        let mut next = 1;
        let list = head["tilesets"].as_array_mut();
        for entry in list.iter().flat_map(|list| list.iter()) {
            let first = entry["firstgid"].as_u64().unwrap_or(1) as u32;
            if entry["source"].as_str().is_some_and(|s| beside(map, s) == file) {
                return first;
            }
            next = next.max(first + 1);
            let there = entry["source"].as_str().and_then(|s| Set::alone(&beside(map, s)));
            let own = there.map_or_else(|| entry["tilecount"].as_u64().unwrap_or(0) as u32, |set| set.count());
            next = next.max(first + own);
        }
        for grid in self.grids.values() {
            next = grid.tiles().map(|(_, gid)| cells::tile(gid) + 1).fold(next, u32::max);
        }
        // Room, so that a picture can get more tiles later.
        let room = |count: u32| count.max(1).next_multiple_of(1024);
        let first = if next == 1 {
            1
        } else {
            (next - 1).next_multiple_of(1024) + 1
        };
        debug_assert!(
            first >= next && room(count) >= count,
            "no two tiles have the same number"
        );
        if let Some(list) = list {
            list.push(json!({ "firstgid": first, "source": source }));
        }
        first
    }

    /// The size and the place of all that is painted, in the map.
    pub fn bounds(&self) -> Option<[Vec2; 2]> {
        let lay = self.lay();
        let mut out: Option<[Vec2; 2]> = None;
        for layer in self.layers().iter().filter(|l| l.kind == Kind::Tiles) {
            let Some([lo, hi]) = self.grids.get(&layer.id).and_then(|grid| grid.used()) else {
                continue;
            };
            let [lo, hi] = lay.bounds(lo, hi).map(|at| at + layer.offset);
            out = Some(out.map_or([lo, hi], |[a, b]| [a.min(lo), b.max(hi)]));
        }
        out
    }
}

/// The JSON of a tileset file, without the keys that a map gives it.
pub fn bare(set: &Value) -> Value {
    let mut set = set.as_object().cloned().unwrap_or_else(Object::new);
    set.remove("firstgid");
    set.insert("type".into(), json!("tileset"));
    Value::Object(set)
}

#[cfg(test)]
mod tests;
