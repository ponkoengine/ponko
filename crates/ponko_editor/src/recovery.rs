//! Unsaved work that outlives a crash: every changed level is written to a
//! file beside the settings while it is being worked on, and offered again
//! when the level is opened.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::settings;

/// How often changed levels are written, in seconds.
pub const EVERY: f64 = 15.0;

fn file(level: &Path) -> Option<PathBuf> {
    Some(
        settings::folder()?
            .join("recovery")
            .join(settings::key(level) + ".json"),
    )
}

/// Keeps `text`, the unsaved state of `level`.
pub fn keep(level: &Path, text: &str) -> std::io::Result<()> {
    file(level).map_or(Ok(()), |path| settings::write_file(&path, text))
}

/// Forgets what was kept: the level was saved, or closed on purpose.
pub fn forget(level: &Path) {
    if let Some(path) = file(level) {
        let _ = std::fs::remove_file(path);
    }
}

/// What was kept of `level` and when, if it isn't what the file has.
pub fn find(level: &Path, saved: &str) -> Option<(String, u64)> {
    let path = file(level)?;
    let text = std::fs::read_to_string(&path).ok()?;
    if text == saved {
        forget(level);
        return None;
    }
    let written = path.metadata().ok()?.modified().ok()?;
    let when = written.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    Some((text, when.as_secs()))
}
