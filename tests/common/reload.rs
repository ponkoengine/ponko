use std::fs::{FileTimes, OpenOptions};
use std::path::Path;
use std::time::Duration;

// A headless frame advances past the watcher's next scan.
pub const FRAME: Duration = Duration::from_secs(1);

/// Updates an already-loaded file with a different stamp even when the file
/// length stays the same and the filesystem has coarse timestamp resolution.
pub fn edit(path: &Path, write: impl FnOnce()) {
    let before = std::fs::metadata(path).unwrap().modified().unwrap();
    write();
    let file = OpenOptions::new().write(true).open(path).unwrap();
    file.set_times(FileTimes::new().set_modified(before - Duration::from_secs(4)))
        .unwrap();
    assert_ne!(file.metadata().unwrap().modified().unwrap(), before);
}

pub fn rewrite(path: &Path, bytes: impl AsRef<[u8]>) {
    edit(path, || std::fs::write(path, bytes).unwrap());
}
