//! Terrains while they are shaped. A terrain stays the files the game reads;
//! here it is held with its heights and layers at hand, for the brushes, the
//! stages that show it, what looks for the ground under the pointer and the
//! threads that read files.
//!
//! What changes one goes through [`crate::document::Tx::map`] like a tile
//! map, so it is a step to undo; it is written when the level is saved. In
//! the middle of a stroke the brush changes it here first.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ponko::terrain::{GridRect, Parts, TerrainMap, TerrainPatch};
use serde_json::{Value, json};

use crate::{recovery, settings};

/// Something that happened to a terrain.
#[derive(Debug, Clone)]
pub enum Change {
    /// Pieces of it, as they were and as they are.
    Pieces(Arc<Vec<(TerrainPatch, TerrainPatch)>>),
    /// All of it: its layers, how high it can go, its size.
    Whole {
        before: Arc<TerrainMap>,
        after: Arc<TerrainMap>,
    },
}

/// What happened since a moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Since {
    Nothing,
    /// These grid points and weight points are others.
    There(GridRect, GridRect),
    /// Everything can be.
    All,
}

struct Touched {
    at: u64,
    ground: GridRect,
    weights: GridRect,
}

struct Open {
    map: TerrainMap,
    /// Not as in the files, and which pictures aren't.
    dirty: bool,
    parts: Parts,
    /// The files it was read from or written to, each with a hash.
    known: HashMap<PathBuf, u64>,
    /// When it last became another as a whole, and when it changed at all.
    made: u64,
    changed: u64,
    /// The last change that was kept for recovery.
    kept: u64,
    touched: VecDeque<Touched>,
}

/// The most changes that are remembered one by one.
const REMEMBERED: usize = 240;
const NO_PARTS: Parts = Parts {
    ground: false,
    weights: false,
};

#[derive(Default)]
struct Store {
    open: BTreeMap<PathBuf, Open>,
    now: u64,
    /// The one that another program wrote while there were changes here.
    theirs: Option<PathBuf>,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

fn store<R>(with: impl FnOnce(&mut Store) -> R) -> R {
    let mut guard: MutexGuard<Option<Store>> = STORE.lock().unwrap_or_else(PoisonError::into_inner);
    with(guard.get_or_insert_default())
}

pub fn title(file: &Path) -> String {
    file.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// `file` as the engine names files, and back: its pictures are named from the
/// folder it is in, or one above.
pub fn name_of(file: &Path) -> String {
    let name = file.to_string_lossy().replace('\\', "/");
    name.trim_start_matches('/').to_string()
}

pub fn path_of(name: &str) -> PathBuf {
    if cfg!(windows) {
        name.into()
    } else {
        Path::new("/").join(name)
    }
}

/// Reads the terrain in `file`, noting what its files hold.
fn read_from(file: &Path) -> Result<(TerrainMap, HashMap<PathBuf, u64>), String> {
    let mut known = HashMap::new();
    let mut read = |path: PathBuf| -> std::io::Result<Vec<u8>> {
        let bytes = std::fs::read(&path)?;
        known.insert(path, settings::hash(&bytes));
        Ok(bytes)
    };
    let text = read(file.to_path_buf()).map_err(|e| e.to_string())?;
    let text = String::from_utf8(text).map_err(|_| "it isn't text")?;
    let mut beside = |name: &str| {
        let bytes = read(path_of(name));
        bytes.map_err(|e| ponko::error::Error::from(e).with_path(title(Path::new(name))))
    };
    let map = TerrainMap::read(&name_of(file), &text, &mut beside).map_err(|e| e.to_string())?;
    Ok((map, known))
}

impl Open {
    fn new(map: TerrainMap, known: HashMap<PathBuf, u64>, now: u64) -> Self {
        Self {
            map,
            dirty: false,
            parts: NO_PARTS,
            known,
            made: now,
            changed: now,
            kept: now,
            touched: VecDeque::new(),
        }
    }

    fn touch(&mut self, now: u64, ground: GridRect, weights: GridRect) {
        self.dirty = true;
        self.parts.ground |= !ground.is_empty();
        self.parts.weights |= !weights.is_empty();
        self.changed = now;
        self.touched.push_back(Touched {
            at: now,
            ground,
            weights,
        });
        if self.touched.len() > REMEMBERED
            && let Some(first) = self.touched.pop_front()
        {
            self.made = self.made.max(first.at);
        }
    }

    fn anew(&mut self, now: u64) {
        (self.dirty, self.parts) = (true, Parts::ALL);
        (self.made, self.changed) = (now, now);
        self.touched.clear();
    }
}

impl Store {
    fn next(&mut self) -> u64 {
        self.now += 1;
        self.now
    }

    fn open(&mut self, file: &Path) -> Result<&mut Open, String> {
        if !self.open.contains_key(file) {
            let (map, known) = read_from(file)?;
            let now = self.next();
            self.open.insert(file.to_path_buf(), Open::new(map, known, now));
        }
        self.open.get_mut(file).ok_or_else(|| "it is gone".into())
    }

    /// The terrain that `file` is a picture of, or is itself.
    fn owner(&self, file: &Path) -> Option<PathBuf> {
        if self.open.contains_key(file) {
            return Some(file.to_path_buf());
        }
        let has = |(of, open): &(&PathBuf, &Open)| {
            let names = || open.map.file_names(&name_of(of));
            open.known.contains_key(file) || open.dirty && names().iter().any(|name| path_of(name) == file)
        };
        self.open.iter().find(has).map(|(of, _)| of.clone())
    }

    fn reread(&mut self, file: &Path) {
        let now = self.next();
        match read_from(file) {
            Ok((map, known)) => drop(self.open.insert(file.to_path_buf(), Open::new(map, known, now))),
            Err(_) => drop(self.open.remove(file)),
        }
    }
}

/// Lets `with` look at the terrain in `file`.
///
/// # Errors
/// Says why it can't be read.
pub fn with<R>(file: &Path, with: impl FnOnce(&TerrainMap) -> R) -> Result<R, String> {
    store(|store| store.open(file).map(|open| with(&open.map)))
}

/// Lets `with` change the terrain in `file`, at the grid points and weight
/// points it says it did, before that is a step to undo.
pub fn edit<R>(file: &Path, with: impl FnOnce(&mut TerrainMap) -> (GridRect, GridRect, R)) -> Option<R> {
    store(|store| {
        let now = store.next();
        let open = store.open(file).ok()?;
        let (ground, weights, out) = with(&mut open.map);
        if !(ground.is_empty() && weights.is_empty()) {
            open.touch(now, ground, weights);
        }
        Some(out)
    })
}

/// Whether the terrain in `file` differs from what is on the disk.
pub fn is_dirty(file: &Path) -> bool {
    store(|store| store.open.get(file).is_some_and(|open| open.dirty))
}

/// Notes that it is as on the disk again: a stroke was taken back.
pub fn clean(file: &Path) {
    store(|store| {
        if let Some(open) = store.open.get_mut(file) {
            (open.dirty, open.parts) = (false, NO_PARTS);
        }
    });
}

/// Now, for [`since`].
pub fn now() -> u64 {
    store(|store| store.now)
}

/// What happened to the terrain in `file` since `then`.
pub fn since(file: &Path, then: u64) -> Since {
    store(|store| {
        let Some(open) = store.open.get(file).filter(|open| open.changed > then) else {
            return Since::Nothing;
        };
        if open.made > then {
            return Since::All;
        }
        let new = open.touched.iter().rev().take_while(|t| t.at > then);
        let (mut ground, mut weights) = (GridRect::default(), GridRect::default());
        for touched in new {
            ground = ground.union(touched.ground);
            weights = weights.union(touched.weights);
        }
        Since::There(ground, weights)
    })
}

/// Does `change` to the terrain in `file`, or takes it back.
pub fn apply(file: &Path, change: &Change, forwards: bool) {
    store(|store| {
        let now = store.next();
        let Ok(open) = store.open(file) else { return };
        match change {
            Change::Pieces(pieces) => {
                let (mut ground, mut weights) = (GridRect::default(), GridRect::default());
                for (before, after) in pieces.iter() {
                    let patch = if forwards { after } else { before };
                    // Another program may have made it another terrain.
                    if open.map.fits(patch) {
                        open.map.swap(&mut patch.clone());
                        ground = ground.union(patch.ground());
                        weights = weights.union(patch.weights());
                    }
                }
                open.touch(now, ground, weights);
            }
            Change::Whole { before, after } => {
                open.map = TerrainMap::clone(if forwards { after } else { before });
                open.anew(now);
            }
        }
    });
}

/// A change that `with` makes to all of the terrain in `file`.
///
/// # Errors
/// Says why it can't be read, or what `with` says.
pub fn whole(file: &Path, change: impl FnOnce(&mut TerrainMap) -> Result<(), String>) -> Result<Change, String> {
    let before = with(file, TerrainMap::clone)?;
    let mut after = before.clone();
    change(&mut after)?;
    Ok(Change::Whole {
        before: Arc::new(before),
        after: Arc::new(after),
    })
}

/// What `file`, a terrain or one of its pictures, is about to have; `None`
/// where the file itself says it.
pub fn read(file: &Path) -> Option<Vec<u8>> {
    let (of, map) = store(|store| {
        let of = store.owner(file)?;
        let open = store.open.get(&of).filter(|open| open.dirty)?;
        Some((of, open.map.clone()))
    })?;
    // Packing the pictures takes a moment: the brush goes on meanwhile.
    let own = name_of(&of);
    let mut parts = NO_PARTS;
    if of != file {
        let names = map.file_names(&own);
        let at = names.iter().position(|name| path_of(name) == file)?;
        // The heights come first, and then the holes.
        parts.ground = at < 2;
        parts.weights = at > 0;
    }
    let mut files = map.files_of(&own, parts).into_iter();
    files.find(|(name, _)| path_of(name) == file).map(|(_, bytes)| bytes)
}

/// The files of the terrain in `file` as they are now, where they aren't what
/// is on the disk.
pub fn unsaved(file: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let open = store(|store| {
        let open = store.open.get(file).filter(|open| open.dirty)?;
        Some((open.map.clone(), open.parts))
    });
    let Some((map, parts)) = open else { return Vec::new() };
    let files = map.files_of(&name_of(file), parts).into_iter();
    files.map(|(name, bytes)| (path_of(&name), bytes)).collect()
}

/// Notes that `files`, all of the terrain in `file` that changed, were
/// written.
pub fn saved(file: &Path, files: &[(PathBuf, Vec<u8>)]) {
    store(|store| {
        if let Some(open) = store.open.get_mut(file) {
            (open.dirty, open.parts) = (false, NO_PARTS);
            let hashes = files.iter().map(|(path, bytes)| (path.clone(), settings::hash(bytes)));
            open.known.extend(hashes);
        }
    });
    recovery::forget(file);
}

/// Forgets what was changed in the terrain in `file` and not saved.
pub fn forget(file: &Path) {
    store(|store| {
        if store.open.get(file).is_some_and(|open| open.dirty) {
            store.reread(file);
        }
    });
}

/// Forgets everything in this folder.
pub fn close(assets: &Path) {
    store(|store| store.open.retain(|file, _| !file.starts_with(assets)));
}

/// Looks at `file`, which something else may have written: whether that is so
/// while there are changes here that aren't saved. `None` if it is of no
/// terrain here.
pub fn look_at(file: &Path) -> Option<bool> {
    store(|store| {
        let of = store.owner(file)?;
        let open = store.open.get(&of)?;
        let same = match open.known.get(file) {
            Some(known) => std::fs::read(file).is_ok_and(|bytes| settings::hash(&bytes) == *known),
            // One that will be written on saving.
            None => return Some(false),
        };
        if same {
            return Some(false);
        }
        if open.dirty {
            store.theirs = Some(of);
            return Some(true);
        }
        store.reread(&of);
        Some(false)
    })
}

/// The terrain that another program changed too, if one did.
pub fn theirs() -> Option<PathBuf> {
    store(|store| store.theirs.clone().filter(|file| store.open.contains_key(file)))
}

/// Whether `file` is that terrain, or one of its pictures.
pub fn is_theirs(file: &Path) -> bool {
    store(|store| store.theirs.is_some() && store.theirs == store.owner(file))
}

/// That terrain as the other program wrote it.
///
/// # Errors
/// Says why it can't be read.
pub fn take_theirs(file: &Path) -> Result<TerrainMap, String> {
    let (map, known) = read_from(file)?;
    store(|store| {
        store.theirs = None;
        if let Some(open) = store.open.get_mut(file) {
            open.known = known;
        }
    });
    Ok(map)
}

/// Files go by other names now, by `moved_to`.
pub fn renamed(moved_to: impl Fn(&Path) -> PathBuf) {
    store(|store| {
        for (file, open) in std::mem::take(&mut store.open) {
            // What isn't saved goes on; the rest is read again.
            if open.dirty {
                store.open.insert(moved_to(&file), open);
            }
        }
    });
}

/// Keeps what isn't saved of the terrain in `file` for after a crash.
/// Packing a large one takes a while: a thread does it.
pub fn keep_for_recovery(file: &Path) {
    let map = store(|store| {
        let open = store.open.get_mut(file).filter(|open| open.dirty)?;
        let newer = std::mem::replace(&mut open.kept, open.changed) != open.changed;
        newer.then(|| open.map.clone())
    });
    let Some(map) = map else { return };
    let file = file.to_path_buf();
    let work = move || {
        let _ = recovery::keep(&file, &as_text(&map, &title(&file)));
        // Saved in the meantime: nothing is left to recover.
        if !is_dirty(&file) {
            recovery::forget(&file);
        }
    };
    let _ = std::thread::Builder::new().name("keep terrain".into()).spawn(work);
}

/// The key that tells the text of a kept terrain from others.
const KEPT: &str = "kept-terrain";

fn as_text(map: &TerrainMap, name: &str) -> String {
    packed(KEPT, name, map.files(name))
}

/// The files of something as one text, under key `kept`.
pub fn packed(kept: &str, name: &str, files: Vec<(String, Vec<u8>)>) -> String {
    let files: serde_json::Map<String, Value> = files
        .into_iter()
        .map(|(name, bytes)| (name, json!(crate::shaders::base64(&bytes))))
        .collect();
    json!({ kept: name, "files": files }).to_string()
}

/// The name and the text of the main file in a text of [`packed`], and all of
/// its files for [`beside`].
pub fn unpacked(kept: &str, text: &str) -> Option<(String, String, Value)> {
    let mut all: Value = serde_json::from_str(text).ok()?;
    let name = all[kept].as_str()?.to_string();
    let files = all["files"].take();
    let main = String::from_utf8(beside(&files, &name).ok()?).ok()?;
    Some((name, main, files))
}

/// What file `name` of `files` holds.
///
/// # Errors
/// If there is none.
pub fn beside(files: &Value, name: &str) -> Result<Vec<u8>, ponko::error::Error> {
    let bytes = files[name].as_str().and_then(crate::from_model::from_base64);
    bytes.ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound).into())
}

/// The terrain in `file` as `text`, kept from an earlier run, says it.
pub fn recovered(file: &Path, text: &str) -> Option<Change> {
    let (name, text, files) = unpacked(KEPT, text)?;
    let mut read = |name: &str| beside(&files, name);
    let after = TerrainMap::read(&name, &text, &mut read).ok()?;
    let before = with(file, TerrainMap::clone).ok()?;
    Some(Change::Whole {
        before: Arc::new(before),
        after: Arc::new(after),
    })
}
