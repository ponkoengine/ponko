//! Unsaved work that outlives a crash: every changed level is written to a
//! file beside the settings while it is being worked on. When the level is
//! opened again that file is set aside as an [`Offer`], which stays until
//! the person takes it or throws it away; new work gets a new file.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::settings;

/// Work of an earlier run that was never saved.
#[derive(Debug)]
pub struct Offer {
    pub text: String,
    /// When it was written, in seconds since 1970.
    pub when: u64,
    file: PathBuf,
}

impl Offer {
    /// One of a text that isn't kept in a file of its own.
    pub const fn of(text: String, when: u64) -> Self {
        let file = PathBuf::new();
        Self { text, when, file }
    }

    /// Deletes it: it was taken and is kept anew, or isn't wanted.
    pub fn forget(self) {
        let _ = std::fs::remove_file(self.file);
    }
}

fn folder() -> Option<PathBuf> {
    Some(settings::folder()?.join("recovery"))
}

/// The file of what is being worked on now.
fn file(level: &Path) -> Option<PathBuf> {
    Some(folder()?.join(settings::key(level) + ".json"))
}

/// The files of offers: the level's key, and the time they were written.
fn set_aside(level: &Path) -> Vec<PathBuf> {
    let start = settings::key(level) + ".";
    let files = folder().and_then(|folder| std::fs::read_dir(folder).ok());
    let mut list: Vec<PathBuf> = files
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let middle = name.strip_prefix(&start).and_then(|rest| rest.strip_suffix(".json"));
            middle.is_some_and(|middle| middle.starts_with("offer-"))
        })
        .map(|entry| entry.path())
        .collect();
    list.sort();
    list
}

/// Keeps `text`, the unsaved state of `level`.
pub fn keep(level: &Path, text: &str) -> std::io::Result<()> {
    file(level).map_or(Ok(()), |path| settings::write_file(&path, text))
}

/// Forgets what [`keep`] kept: the level was saved, or closed on purpose.
/// Offers stay.
pub fn forget(level: &Path) {
    if let Some(path) = file(level) {
        let _ = std::fs::remove_file(path);
    }
}

fn written(path: &Path) -> Option<u64> {
    let time = path.metadata().ok()?.modified().ok()?;
    Some(time.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs())
}

/// What earlier runs kept of `level` and nobody answered yet, the newest
/// first, leaving out what the file has anyway.
pub fn offers(level: &Path, saved: &str) -> Vec<Offer> {
    if let Some(last) = file(level)
        && let Some(when) = written(&last)
    {
        let name = |n: u32| last.with_file_name(format!("{}.offer-{when:012}-{n}.json", settings::key(level)));
        if let Some(free) = (0..100).map(name).find(|path| !path.exists()) {
            let _ = std::fs::rename(&last, free);
        }
    }
    let mut offers = Vec::new();
    for file in set_aside(level).into_iter().rev() {
        let (Ok(text), Some(when)) = (std::fs::read_to_string(&file), written(&file)) else {
            continue;
        };
        let offer = Offer { text, when, file };
        if offer.text == saved {
            offer.forget();
        } else {
            offers.push(offer);
        }
    }
    offers
}

/// Takes what is kept of a level along when its file is renamed.
pub fn rename(from: &Path, to: &Path) {
    let (before, after) = (settings::key(from), settings::key(to));
    for old in set_aside(from).into_iter().chain(file(from)) {
        if let Some(rest) = old.file_name().and_then(|n| n.to_str()?.strip_prefix(&before)) {
            let _ = std::fs::rename(&old, old.with_file_name(format!("{after}{rest}")));
        }
    }
}
