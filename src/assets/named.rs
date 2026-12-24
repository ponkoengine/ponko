//! Which files the game's data may name. The game's code can open any file it
//! likes. A world, a level or a prefab may come from another player or from
//! the net, so what they name lies in the game's own folders.

use std::cell::Cell;
use std::path::Path;
#[cfg(not(target_arch = "wasm32"))]
use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{Mutex, PoisonError},
};

thread_local! {
    static BY_DATA: Cell<bool> = const { Cell::new(false) };
}

/// The folders outside of the game's own that its code opened a file in: a
/// level that lies there names the files beside it.
#[cfg(not(target_arch = "wasm32"))]
static OPENED: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

/// Whether `text` could name a file or a server outside of the game.
pub(crate) fn leaves_the_game(text: &str) -> bool {
    let text = text.trim_start();
    let drive = matches!(text.as_bytes(), [letter, b':', rest @ ..]
        if letter.is_ascii_alphabetic() && !rest.first().is_some_and(u8::is_ascii_whitespace));
    text.starts_with(['/', '\\']) || drive || text.contains("://") || text.split(['/', '\\']).any(|part| part == "..")
}

/// Runs `load`, which loads files that data names and not the game's code.
pub(crate) fn by_data<R>(load: impl FnOnce() -> R) -> R {
    struct Before(bool);
    impl Drop for Before {
        fn drop(&mut self) {
            BY_DATA.set(self.0);
        }
    }
    let _before = Before(BY_DATA.replace(true));
    load()
}

/// Whether a world, a level or a prefab may name `name`.
pub(crate) fn data_may_name(name: &str) -> bool {
    !leaves_the_game(name) || beside_an_opened(name)
}

/// Whether data names `name` right now and may not.
pub(super) fn refused(name: &str) -> bool {
    BY_DATA.get() && !data_may_name(name)
}

#[cfg(not(target_arch = "wasm32"))]
fn beside_an_opened(name: &str) -> bool {
    let path = Path::new(name);
    if !path.is_absolute() || name.split(['/', '\\']).any(|part| part == "..") {
        return false;
    }
    let opened = OPENED.lock().unwrap_or_else(PoisonError::into_inner);
    opened.iter().any(|folder| path.starts_with(folder))
}

#[cfg(target_arch = "wasm32")]
fn beside_an_opened(_: &str) -> bool {
    false // a page has only the files it fetched
}

/// The game's code opened file `name`.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn opened(name: &str) {
    let path = Path::new(name);
    if BY_DATA.get() || !path.is_absolute() {
        return;
    }
    if let Some(folder) = path.parent().filter(|folder| folder.parent().is_some()) {
        let mut opened = OPENED.lock().unwrap_or_else(PoisonError::into_inner);
        if !opened.contains(folder) {
            opened.insert(folder.to_path_buf());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_names_files_of_the_game_and_beside_what_its_code_opened() {
        for outside in [
            "/home/me/secret.png",
            "\\\\server\\share\\a.png",
            "C:\\a.png",
            "C:a.png",
            "../a.png",
            "a/../../b.png",
            "https://x/y.png",
        ] {
            assert!(!data_may_name(outside), "{outside}");
        }
        for inside in ["levels/beach.json", "Who goes there?..", "", "3:15", "A: no", "and/or"] {
            assert!(data_may_name(inside), "{inside}");
        }
        #[cfg(unix)]
        {
            opened("/tmp/ponko-named/level.json");
            assert!(data_may_name("/tmp/ponko-named/art/crab.png"));
            assert!(!data_may_name("/tmp/ponko-named/../crab.png"));
            assert!(!data_may_name("/tmp/ponko-named-too/crab.png"));
        }
    }

    #[test]
    fn a_name_is_refused_only_while_data_gives_it() {
        assert!(!refused("/a.png"));
        assert!(by_data(|| refused("/a.png")
            && by_data(|| refused("/a.png"))
            && refused("/a.png")));
        assert!(!refused("/a.png"));
    }
}
