//! Prefabs as they are being changed. Everything that shows a prefab reads
//! it here first, so all its instances follow each change at once, though
//! the file is written only when it is saved.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The unsaved texts, by their files.
static TEXTS: Mutex<Option<HashMap<PathBuf, String>>> = Mutex::new(None);

fn texts() -> MutexGuard<'static, Option<HashMap<PathBuf, String>>> {
    TEXTS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Has `text` stand for what is in file `path`; `None` once the file itself
/// counts again. Whether that is something new.
pub fn set(path: &Path, text: Option<String>) -> bool {
    let mut texts = texts();
    let texts = texts.get_or_insert_default();
    match text {
        Some(text) if texts.get(path) == Some(&text) => false,
        Some(text) => {
            texts.insert(path.to_path_buf(), text);
            true
        }
        None => texts.remove(path).is_some(),
    }
}

/// Whether a text stands for file `path`, which need not be there yet.
pub fn has(path: &Path) -> bool {
    texts().as_ref().is_some_and(|texts| texts.contains_key(path))
}

/// What file `path` has, or is about to have.
pub fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    if let Some(text) = texts().as_ref().and_then(|texts| texts.get(path)) {
        return Ok(text.clone().into_bytes());
    }
    if let Some(map) = crate::maps::read(path) {
        return Ok(map);
    }
    std::fs::read(path)
}
