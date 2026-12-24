//! Scatters while they are painted: where the trees and stones of a level
//! are dense, held for the tool, the panel, the stages that show them and
//! the threads that read files. A copy costs next to nothing, as copies share
//! what they have in common, so a change is what was and what is.
//!
//! What changes one goes through [`crate::document::Tx::map`] like a tile
//! map, so it is a step to undo; it is written when the level is saved.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ponko::terrain::ScatterMap;

use crate::land::store::{name_of, packed, path_of, title, unpacked};
use crate::{recovery, settings};

/// Something that happened to a scatter.
#[derive(Debug, Clone)]
pub struct Change {
    pub before: Arc<ScatterMap>,
    pub after: Arc<ScatterMap>,
}

struct Open {
    map: ScatterMap,
    /// Not as in the files.
    dirty: bool,
    /// The files it was read from or written to, each with a hash.
    known: HashMap<PathBuf, u64>,
    /// When it last changed.
    changed: u64,
    /// The last change that was kept for recovery.
    kept: u64,
}

#[derive(Default)]
struct Store {
    open: BTreeMap<PathBuf, Open>,
    now: u64,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

fn store<R>(with: impl FnOnce(&mut Store) -> R) -> R {
    let mut guard: MutexGuard<Option<Store>> = STORE.lock().unwrap_or_else(PoisonError::into_inner);
    with(guard.get_or_insert_default())
}

/// Reads the scatter in `file`, noting what its files hold.
fn read_from(file: &Path) -> Result<(ScatterMap, HashMap<PathBuf, u64>), String> {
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
    let map = ScatterMap::read(&name_of(file), &text, &mut beside).map_err(|e| e.to_string())?;
    Ok((map, known))
}

impl Store {
    fn next(&mut self) -> u64 {
        self.now += 1;
        self.now
    }

    fn open(&mut self, file: &Path) -> Result<&mut Open, String> {
        if !self.open.contains_key(file) {
            let read = read_from(file)?;
            self.take(file, read);
        }
        self.open.get_mut(file).ok_or_else(|| "it is gone".into())
    }

    fn take(&mut self, file: &Path, (map, known): (ScatterMap, HashMap<PathBuf, u64>)) {
        let now = self.next();
        let open = Open {
            map,
            dirty: false,
            known,
            changed: now,
            kept: now,
        };
        self.open.insert(file.to_path_buf(), open);
    }

    fn put(&mut self, file: &Path, map: ScatterMap) {
        let now = self.next();
        if let Ok(open) = self.open(file) {
            (open.map, open.dirty, open.changed) = (map, true, now);
        }
    }

    /// The scatter that `file` is a picture of, or is itself.
    fn owner(&self, file: &Path) -> Option<PathBuf> {
        if self.open.contains_key(file) {
            return Some(file.to_path_buf());
        }
        let has = |(of, open): &(&PathBuf, &Open)| {
            let names = || ScatterMap::file_names(&name_of(of));
            open.known.contains_key(file) || open.dirty && names().iter().any(|name| path_of(name) == file)
        };
        self.open.iter().find(has).map(|(of, _)| of.clone())
    }

    fn reread(&mut self, file: &Path) {
        match read_from(file) {
            Ok(read) => self.take(file, read),
            Err(_) => drop(self.open.remove(file)),
        }
    }
}

/// Lets `with` look at the scatter in `file`.
///
/// # Errors
/// Says why it can't be read.
pub fn with<R>(file: &Path, with: impl FnOnce(&ScatterMap) -> R) -> Result<R, String> {
    store(|store| store.open(file).map(|open| with(&open.map)))
}

/// Has the scatter in `file` be `map` before that is a step to undo.
pub fn put(file: &Path, map: ScatterMap) {
    store(|store| store.put(file, map));
}

/// Whether the scatter in `file` differs from what is on the disk.
pub fn is_dirty(file: &Path) -> bool {
    store(|store| store.open.get(file).is_some_and(|open| open.dirty))
}

/// Takes back what [`put`] did in a stroke that ended nowhere: `map` was
/// there, and as on the disk unless it was `dirty`.
pub fn put_back(file: &Path, map: ScatterMap, dirty: bool) {
    store(|store| {
        store.put(file, map);
        if let Some(open) = store.open.get_mut(file) {
            open.dirty = dirty;
        }
    });
}

/// Now, for [`changed_since`].
pub fn now() -> u64 {
    store(|store| store.now)
}

/// The scatter in `file`, if it changed since `then`.
pub fn changed_since(file: &Path, then: u64) -> Option<ScatterMap> {
    store(|store| {
        let open = store.open.get(file).filter(|open| open.changed > then)?;
        Some(open.map.clone())
    })
}

/// Does `change` to the scatter in `file`, or takes it back.
pub fn apply(file: &Path, change: &Change, forwards: bool) {
    let map = if forwards { &change.after } else { &change.before };
    put(file, ScatterMap::clone(map));
}

/// What `file`, a scatter or one of its pictures, is about to have; `None`
/// where the file itself says it.
pub fn read(file: &Path) -> Option<Vec<u8>> {
    let (of, map) = store(|store| {
        let of = store.owner(file)?;
        let open = store.open.get(&of).filter(|open| open.dirty)?;
        Some((of, open.map.clone()))
    })?;
    let mut files = map.files(&name_of(&of)).into_iter();
    files.find(|(name, _)| path_of(name) == file).map(|(_, bytes)| bytes)
}

/// The files of the scatter in `file` as they are now, if they aren't what is
/// on the disk.
pub fn unsaved(file: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let map = store(|store| {
        let open = store.open.get(file).filter(|open| open.dirty)?;
        Some(open.map.clone())
    });
    let files = map.map_or_else(Vec::new, |map| map.files(&name_of(file)));
    files.into_iter().map(|(name, bytes)| (path_of(&name), bytes)).collect()
}

/// Notes that `files`, all of the scatter in `file`, were written.
pub fn saved(file: &Path, files: &[(PathBuf, Vec<u8>)]) {
    store(|store| {
        if let Some(open) = store.open.get_mut(file) {
            open.dirty = false;
            let hashes = files.iter().map(|(path, bytes)| (path.clone(), settings::hash(bytes)));
            open.known.extend(hashes);
        }
    });
}

/// Forgets what was changed in the scatter in `file` and not saved.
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
/// scatter here.
pub fn look_at(file: &Path) -> Option<bool> {
    store(|store| {
        let of = store.owner(file)?;
        let open = store.open.get(&of)?;
        let same = open.known.get(file).is_none_or(|known| {
            let now = std::fs::read(file);
            now.is_ok_and(|bytes| settings::hash(&bytes) == *known)
        });
        if !same && !open.dirty {
            store.reread(&of);
            return Some(false);
        }
        Some(!same)
    })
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

/// Keeps what isn't saved of the scatter in `file` for after a crash.
pub fn keep_for_recovery(file: &Path) {
    let map = store(|store| {
        let open = store.open.get_mut(file).filter(|open| open.dirty)?;
        let newer = std::mem::replace(&mut open.kept, open.changed) != open.changed;
        newer.then(|| open.map.clone())
    });
    if let Some(map) = map {
        let name = title(file);
        let _ = recovery::keep(file, &packed(KEPT, &name, map.files(&name)));
    }
}

/// The key that tells the text of a kept scatter from others.
const KEPT: &str = "kept-scatter";

/// The scatter in `file` as `text`, kept from an earlier run, says it.
pub fn recovered(file: &Path, text: &str) -> Option<Change> {
    let (name, bytes) = unpacked(KEPT, text)?;
    let text = String::from_utf8(bytes(&name)?).ok()?;
    let mut read = |name: &str| bytes(name).ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound).into());
    let after = ScatterMap::read(&name, &text, &mut read).ok()?;
    let before = with(file, ScatterMap::clone).ok()?;
    Some(Change {
        before: Arc::new(before),
        after: Arc::new(after),
    })
}
