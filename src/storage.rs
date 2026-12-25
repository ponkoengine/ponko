//! [`Storage`] (`ctx.storage`): the player's own files, such as saves and
//! settings, kept in the per-user data folder on the desktop and in the
//! browser's storage on the web.
//!
//! ```
//! use ponko::prelude::*;
//!
//! Game::new("Crab Quest", 1280, 720).app_id("crab-quest").run_headless_with(0, |ctx| {
//!     ctx.storage.write("best.txt", b"1200").unwrap();
//!     assert_eq!(ctx.storage.read("best.txt").unwrap(), b"1200");
//! #   ctx.storage.delete("best.txt").unwrap();
//! });
//! ```
//!
//! See [Storage](https://ponko.dev/guide/storage.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
//!
//! The folder comes from the game's app id ([`Game::app_id`](crate::game::Game::app_id)):
//!
//! | System | Folder |
//! |---|---|
//! | Windows | `%APPDATA%\<app id>` |
//! | macOS | `~/Library/Application Support/<app id>` |
//! | iOS | `Library/Application Support/<app id>` in the app's own container (backed up with the device) |
//! | Android | `files/<app id>` in the app's own data folder (private to it, backed up with the device) |
//! | Linux and other Unix | `$XDG_DATA_HOME/<app id>`, else `~/.local/share/<app id>` |
//! | Web | The page's IndexedDB database `ponko:<app id>` (see below) |
//!
//! `PONKO_DATA_DIR` replaces the system's base folder (the app id is still
//! added), and [`Game::data_dir`](crate::game::Game::data_dir) names the exact
//! folder (tests, portable installs).
//!
//! # Safe writes
//!
//! [`write`](Storage::write) never leaves a half-written file under the
//! name: the bytes go to `<name>.tmp` first and are flushed to the disk,
//! the old file is kept as `<name>.bak`, and only then does a rename put the
//! new file in its place. A crash or power cut at any point leaves either
//! the old file or the new one, and [`read_backup`](Storage::read_backup)
//! has the one before. Names ending in `.tmp` or `.bak` are reserved for this.
//!
//! # The web
//!
//! Browser storage can only be reached asynchronously, so the web build reads
//! every stored file into memory while it loads the page's assets, before
//! setup runs. After that the same calls work the same way: reads and lists
//! answer from memory, and each write or delete changes memory at once and is
//! stored in one IndexedDB transaction (the file and its backup together, so
//! a closed tab never leaves half of it). A change the browser rejects later,
//! because the site's storage is full, is taken back in memory too, and
//! [`take_write_errors`](Storage::take_write_errors) reports it. Browsers may
//! clear a site's storage
//! when space runs low; [`is_persistent`](Storage::is_persistent) is `false`
//! when the page couldn't open its database (some private windows), and then
//! files last only until the page closes.
//!
//! # Large worlds
//!
//! [`save_world_in_background`](crate::ctx::Ctx::save_world_in_background) takes the
//! world's save on the game's thread and encodes and writes it on a
//! [`Job`] thread, and [`set_save_format`](Storage::set_save_format) with
//! [`SaveFormat::Binary`] writes slots in a compact binary encoding of the
//! same save. Loading reads either format.
#![deny(missing_docs)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use crate::error::{Error, ErrorKind};
use crate::reflect::{SaveFormat, WorldCapture};
use crate::streaming::Job;

/// The environment variable that replaces the system's data folder (the
/// app id is still added below it).
pub const ENV_DATA_DIR: &str = "PONKO_DATA_DIR";

/// Suffix of the file a write goes to before it is renamed into place.
const TEMP: &str = ".tmp";
/// Suffix of the previous version of a file.
const BACKUP: &str = ".bak";
/// Added to a file's name while its backup is copied, where a file can't
/// have two names.
const BACKUP_TEMP: &str = ".bak.tmp";
/// Where [`Ctx::save_world`](crate::ctx::Ctx::save_world) keeps its slots.
const SLOTS: &str = "saves/";

/// The player's own files: saves, settings, anything the game keeps between
/// runs. `ctx.storage`; see the [module](self) for where they live.
///
/// Names are relative, with `/` between folders (`"saves/slot1.json"`); each
/// part uses letters, digits, spaces, `-`, `_` and `.`, and doesn't start
/// with a `.`.
///
/// ```
/// use ponko::prelude::*;
/// # let dir = std::env::temp_dir().join(format!("ponko-doc-storage-{}", std::process::id()));
/// Game::new("Crabs", 800, 600).data_dir(&dir).run_headless_with(0, |ctx| {
///     ctx.storage.write("settings.json", br#"{"volume":0.5}"#).unwrap();
///     assert_eq!(ctx.storage.read("settings.json").unwrap(), br#"{"volume":0.5}"#);
///     assert_eq!(ctx.storage.list().unwrap(), ["settings.json"]);
/// });
/// # let _ = std::fs::remove_dir_all(dir);
/// ```
#[derive(Debug, Default)]
pub struct Storage {
    backend: Backend,
    /// The format [`save_world`](crate::ctx::Ctx::save_world) writes slots in.
    format: SaveFormat,
    /// Background saves not written yet.
    queue: SaveQueue,
    /// A path [`exists`](Self::exists) reuses, so asking every frame
    /// allocates nothing.
    scratch: Mutex<PathBuf>,
    /// The capture the last background save is done with, so the next
    /// one reuses its memory.
    spare: Arc<Mutex<Option<WorldCapture>>>,
    /// What the saves say about themselves.
    note: SaveNote,
    pictures: slots::Pictures,
    /// The game's save version ([`SaveMigrations`](crate::reflect::SaveMigrations)).
    pub(crate) game_version: u32,
    /// Large state saved beside the world by region saves.
    sections: regions::Sections,
    /// What the saves hold beside the world.
    pub(crate) beside: Beside,
}

/// A slot save's simulation tick, beside the world's `"entities"`.
const SIM_TICK: &str = "sim_tick";
/// How long the game was played, in seconds.
const PLAYTIME: &str = "playtime";
/// Whose each thing is, in a game that is played together.
pub(crate) const MULTIPLAYER: &str = "multiplayer";

/// What a slot save holds beside the world.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Beside {
    /// The game's simulation tick; None outside a game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) sim_tick: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) playtime: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    multiplayer: Option<serde_json::Value>,
}

impl Beside {
    /// Notes it in a world save.
    fn put(self, save: &mut serde_json::Value) {
        if let Some(tick) = self.sim_tick {
            save[SIM_TICK] = tick.into();
        }
        if let Some(seconds) = self.playtime {
            save[PLAYTIME] = seconds.into();
        }
        if let Some(players) = self.multiplayer {
            save[MULTIPLAYER] = players;
        }
    }
}

#[derive(Debug, Default, Clone)]
enum Backend {
    /// No app id and no folder: every call fails with `Unsupported`.
    #[default]
    Off,
    /// A folder on the disk.
    Folder(PathBuf),
    /// The browser's storage, preloaded into memory.
    #[cfg(target_arch = "wasm32")]
    Browser,
}

/// Whether `app_id` can name a game's folder ([`Game::app_id`](crate::game::Game::app_id)):
/// 1 to 128 letters, digits, `-`, `_` and `.`, not starting with `.`.
///
/// ```
/// assert!(ponko::storage::is_app_id("com.example.crabs"));
/// assert!(!ponko::storage::is_app_id("../crabs"));
/// ```
#[must_use]
pub fn is_app_id(app_id: &str) -> bool {
    !app_id.is_empty()
        && !app_id.starts_with('.')
        && app_id.len() <= 128
        && app_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Where a write stops in tests that simulate a crash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Crash {
    Never,
    /// The new bytes are in `<name>.tmp`; nothing else changed.
    AfterTemp,
    /// The old file is also `<name>.bak`; the rename hasn't happened.
    AfterBackup,
}

impl Storage {
    /// The storage a game gets: `dir` if given ([`Game::data_dir`](crate::game::Game::data_dir)),
    /// else the system's data folder (or `PONKO_DATA_DIR`) with `app_id`
    /// below it, else off.
    pub(crate) fn for_game(app_id: Option<&str>, dir: Option<PathBuf>) -> Self {
        if let Some(dir) = dir {
            return Self::in_folder(dir);
        }
        let Some(app_id) = app_id else {
            return Self::default();
        };
        #[cfg(target_arch = "wasm32")]
        {
            web::open(app_id);
            Self::with_backend(Backend::Browser)
        }
        #[cfg(not(target_arch = "wasm32"))]
        match base_dir(&|name| std::env::var_os(name)) {
            Some(base) => Self::in_folder(base.join(app_id)),
            None => Self::default(),
        }
    }

    /// Storage in the folder `dir`, created at the first write. For tools and
    /// tests that look at a game's files from outside it; a game gets its
    /// own as `ctx.storage`.
    ///
    /// ```
    /// # let dir = std::env::temp_dir().join(format!("ponko-doc-in-folder-{}", std::process::id()));
    /// let mut files = ponko::storage::Storage::in_folder(&dir);
    /// files.write("a.txt", b"hello").unwrap();
    /// assert_eq!(std::fs::read(dir.join("a.txt")).unwrap(), b"hello");
    /// # let _ = std::fs::remove_dir_all(dir);
    /// ```
    pub fn in_folder(dir: impl Into<PathBuf>) -> Self {
        Self::with_backend(Backend::Folder(dir.into()))
    }

    /// Another handle to the same files, with its own background-save
    /// queue (crash reports write through one).
    pub(crate) fn reopen(&self) -> Self {
        Self::with_backend(self.backend.clone())
    }

    fn with_backend(backend: Backend) -> Self {
        Self {
            backend,
            format: SaveFormat::default(),
            queue: SaveQueue::default(),
            scratch: Mutex::default(),
            spare: Arc::default(),
            sections: regions::Sections::default(),
            note: SaveNote::default(),
            pictures: Default::default(),
            game_version: 0,
            beside: Beside::default(),
        }
    }

    /// The folder the files are in: `None` on the web, and when the game has
    /// no app id.
    ///
    /// ```
    /// use ponko::storage::Storage;
    /// let dir = std::env::temp_dir().join(format!("ponko-doc-dir-{}", std::process::id()));
    /// let mut files = Storage::in_folder(&dir);
    /// assert_eq!(files.dir(), Some(dir.as_path()));
    /// # let _ = &mut files;
    /// # let _ = std::fs::remove_dir_all(dir);
    /// ```
    #[must_use]
    pub fn dir(&self) -> Option<&Path> {
        match &self.backend {
            Backend::Folder(dir) => Some(dir),
            _ => None,
        }
    }

    /// Whether the game can keep files at all: `false` without an app id
    /// ([`Game::app_id`](crate::game::Game::app_id)), or on a desktop with no
    /// home folder. Every call fails with
    /// [`ErrorKind::Unsupported`] then.
    ///
    /// ```
    /// use ponko::storage::Storage;
    /// let dir = std::env::temp_dir().join(format!("ponko-doc-avail-{}", std::process::id()));
    /// let mut files = Storage::in_folder(&dir);
    /// assert!(files.is_available());
    /// # let _ = &mut files;
    /// # let _ = std::fs::remove_dir_all(dir);
    /// ```
    #[must_use]
    pub fn is_available(&self) -> bool {
        !matches!(self.backend, Backend::Off)
    }

    /// Whether files outlive the run: `true` for a folder, and on the web
    /// when the page's database opened (some private windows refuse it;
    /// files then last only until the page closes).
    ///
    /// ```
    /// use ponko::storage::Storage;
    /// let dir = std::env::temp_dir().join(format!("ponko-doc-persist-{}", std::process::id()));
    /// let mut files = Storage::in_folder(&dir);
    /// assert!(files.is_persistent()); // a folder outlives the run
    /// # let _ = &mut files;
    /// # let _ = std::fs::remove_dir_all(dir);
    /// ```
    #[must_use]
    pub fn is_persistent(&self) -> bool {
        match self.backend {
            Backend::Off => false,
            Backend::Folder(_) => true,
            #[cfg(target_arch = "wasm32")]
            Backend::Browser => web::is_persistent(),
        }
    }

    /// Whether writes are still on their way to the disk: while a
    /// [`save_world_in_background`](crate::ctx::Ctx::save_world_in_background) hasn't
    /// written its file yet, and on the web while the browser hasn't
    /// confirmed every stored change (a tab closed then may lose the last
    /// one, never half of it). [`write`](Self::write) itself returns once the
    /// file is there on the desktop. A game can show "saving..." while it is
    /// `true`. `false` says that nothing is on its way any more, not that it
    /// was kept: [`take_write_errors`](Self::take_write_errors) has what
    /// failed.
    ///
    /// ```
    /// use ponko::storage::Storage;
    /// let dir = std::env::temp_dir().join(format!("ponko-doc-saving-{}", std::process::id()));
    /// let mut files = Storage::in_folder(&dir);
    /// assert!(!files.is_saving()); // nothing is queued
    /// files.write("a.txt", b"x").unwrap();
    /// assert!(!files.is_saving()); // `write` returns once the file is there
    /// # let _ = std::fs::remove_dir_all(dir);
    /// ```
    #[must_use]
    pub fn is_saving(&self) -> bool {
        if self.queue.is_busy() {
            return true;
        }
        match self.backend {
            #[cfg(target_arch = "wasm32")]
            Backend::Browser => web::is_saving(),
            _ => false,
        }
    }

    /// The writes that failed after their call returned, since the last time
    /// this was asked: a
    /// [`save_world_in_background`](crate::ctx::Ctx::save_world_in_background) or
    /// [`save_world_by_region`](crate::ctx::Ctx::save_world_by_region) whose job
    /// failed, and on the web any write, delete or save the browser rejected
    /// later (usually because the site's storage is full). Each error's
    /// [`path`](Error::path) names the file (`saves/<slot>.` and more for a
    /// save slot), which holds what it held before. A file that failed
    /// several times is there once, with its latest error. Ask once a frame
    /// and tell the player; what [`write`](Self::write) itself returns isn't
    /// repeated here.
    ///
    /// When [`is_saving`](Self::is_saving) is `false` and this is empty,
    /// everything written so far is kept.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// # let dir = std::env::temp_dir().join(format!("ponko-doc-write-errors-{}", std::process::id()));
    /// fn tell_the_player(ctx: &mut Ctx) {
    ///     for e in ctx.storage.take_write_errors() {
    ///         println!("{} was not saved: {e}", e.path().unwrap_or("a file"));
    ///     }
    /// }
    /// Game::new("Crabs", 800, 600).data_dir(&dir).system(tell_the_player).run_headless(1);
    /// # let _ = std::fs::remove_dir_all(dir);
    /// ```
    pub fn take_write_errors(&mut self) -> Vec<Error> {
        self.take_write_errors_if(|_| true)
    }

    /// [`take_write_errors`](Self::take_write_errors), which keeps them for
    /// the next call unless `take` says so (for the C library, whose caller
    /// may come back with a larger buffer).
    #[doc(hidden)]
    pub fn take_write_errors_if(&mut self, take: impl FnOnce(&[Error]) -> bool) -> Vec<Error> {
        let mut queue = self.queue.lock();
        #[cfg(target_arch = "wasm32")]
        for (file, e) in web::rejected() {
            keep_latest(&mut queue.errors, &file, e);
        }
        if queue.errors.is_empty() {
            return Vec::new();
        }
        let errors: Vec<Error> = queue.errors.iter().map(|(_, e)| e.clone()).collect();
        if take(&errors) {
            queue.errors.clear();
        }
        errors
    }

    /// Writes `bytes` as the file `name`, creating its folders. Safe against
    /// crashes: the old file stays whole until the new one is complete, and
    /// is then kept as the backup ([`read_backup`](Self::read_backup)).
    ///
    /// ```
    /// use ponko::storage::Storage;
    /// let dir = std::env::temp_dir().join(format!("ponko-doc-write-{}", std::process::id()));
    /// let mut files = Storage::in_folder(&dir);
    /// files.write("saves/slot1.bin", b"hello").unwrap();
    /// assert_eq!(std::fs::read(dir.join("saves/slot1.bin")).unwrap(), b"hello");
    /// assert!(files.write("../outside", b"no").is_err()); // names stay inside the folder
    /// # let _ = std::fs::remove_dir_all(dir);
    /// ```
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Invalid`] for a bad name, [`ErrorKind::Unsupported`]
    /// when storage is off, [`ErrorKind::Io`] when the disk refuses (read-only,
    /// full). The file named `name` is unchanged after an error.
    pub fn write(&mut self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        self.write_until(name, bytes, Crash::Never)
    }

    fn write_until(&mut self, name: &str, bytes: &[u8], crash: Crash) -> Result<(), Error> {
        check_name(name)?;
        self.queue.wait_for(|n| n == name);
        self.backend.write(name, bytes, crash)
    }

    /// The bytes of the file `name`.
    ///
    /// ```
    /// use ponko::storage::Storage;
    /// let dir = std::env::temp_dir().join(format!("ponko-doc-read-{}", std::process::id()));
    /// let mut files = Storage::in_folder(&dir);
    /// files.write("a.txt", b"hello").unwrap();
    /// assert_eq!(files.read("a.txt").unwrap(), b"hello");
    /// assert_eq!(files.read("missing.txt").unwrap_err().kind(), ponko::error::ErrorKind::NotFound);
    /// # let _ = std::fs::remove_dir_all(dir);
    /// ```
    ///
    /// # Errors
    ///
    /// [`ErrorKind::NotFound`] if there is no such file, [`ErrorKind::Io`] if
    /// it can't be read, [`ErrorKind::Invalid`] for a bad name,
    /// [`ErrorKind::Unsupported`] when storage is off.
    pub fn read(&self, name: &str) -> Result<Vec<u8>, Error> {
        check_name(name)?;
        self.queue.wait_for(|n| n == name);
        self.read_raw(name)
    }

    /// The file `name` as it was before its last [`write`](Self::write): for
    /// a game that finds its save damaged (by hand, by another program) and
    /// wants the one before.
    ///
    /// # Errors
    ///
    /// As [`read`](Self::read); [`ErrorKind::NotFound`] if `name` was never
    /// written over.
    pub fn read_backup(&self, name: &str) -> Result<Vec<u8>, Error> {
        check_name(name)?;
        self.queue.wait_for(|n| n == name);
        self.read_raw(&format!("{name}{BACKUP}"))
    }

    fn read_raw(&self, name: &str) -> Result<Vec<u8>, Error> {
        self.backend.read(name)
    }

    /// Whether the file `name` exists (`false` for a bad name or when
    /// storage is off).
    ///
    /// ```
    /// use ponko::storage::Storage;
    /// let dir = std::env::temp_dir().join(format!("ponko-doc-exists-{}", std::process::id()));
    /// let mut files = Storage::in_folder(&dir);
    /// assert!(!files.exists("a.txt"));
    /// files.write("a.txt", b"x").unwrap();
    /// assert!(files.exists("a.txt"));
    /// # let _ = std::fs::remove_dir_all(dir);
    /// ```
    #[must_use]
    pub fn exists(&self, name: &str) -> bool {
        if check_name(name).is_err() {
            return false;
        }
        self.queue.wait_for(|n| n == name);
        match &self.backend {
            Backend::Off => false,
            Backend::Folder(dir) => {
                let mut path = self.scratch.lock().unwrap_or_else(PoisonError::into_inner);
                path.as_mut_os_string().clear();
                path.push(dir);
                path.push(name);
                path.is_file()
            }
            #[cfg(target_arch = "wasm32")]
            Backend::Browser => web::read(name).is_some(),
        }
    }

    /// When the file `name` was last written: `None` when it isn't there,
    /// and on the web (the browser keeps no times). For syncing with a
    /// cloud copy ([`Steam::sync_cloud`](crate::steam::Steam::sync_cloud)).
    #[cfg_attr(not(feature = "steam"), allow(dead_code))]
    pub(crate) fn modified(&self, name: &str) -> Option<std::time::SystemTime> {
        check_name(name).ok()?;
        self.queue.wait_for(|n| n == name);
        match &self.backend {
            Backend::Folder(dir) => std::fs::metadata(dir.join(name)).and_then(|m| m.modified()).ok(),
            _ => None,
        }
    }

    /// Every file's name, in sorted order, including those in folders
    /// (`"saves/slot1.json"`). Backups and unfinished writes aren't listed.
    ///
    /// ```
    /// use ponko::storage::Storage;
    /// let dir = std::env::temp_dir().join(format!("ponko-doc-list-{}", std::process::id()));
    /// let mut files = Storage::in_folder(&dir);
    /// files.write("b.txt", b"x").unwrap();
    /// files.write("saves/a.txt", b"x").unwrap();
    /// assert_eq!(files.list().unwrap(), ["b.txt", "saves/a.txt"]);
    /// # let _ = std::fs::remove_dir_all(dir);
    /// ```
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Io`] if the folder can't be read,
    /// [`ErrorKind::Unsupported`] when storage is off. A folder that doesn't
    /// exist yet has no files.
    pub fn list(&self) -> Result<Vec<String>, Error> {
        self.queue.wait_for(|_| true);
        let mut names = match &self.backend {
            Backend::Off => return Err(off("")),
            Backend::Folder(dir) => {
                let mut names = Vec::new();
                list_folder(dir, "", &mut names).map_err(|e| io("", &e))?;
                names
            }
            #[cfg(target_arch = "wasm32")]
            Backend::Browser => web::names(),
        };
        names.retain(|n| is_listed(n));
        names.sort();
        Ok(names)
    }

    /// Deletes the file `name` and its backup. A file that isn't there is
    /// already deleted.
    ///
    /// ```
    /// use ponko::storage::Storage;
    /// let dir = std::env::temp_dir().join(format!("ponko-doc-delete-{}", std::process::id()));
    /// let mut files = Storage::in_folder(&dir);
    /// files.write("a.txt", b"x").unwrap();
    /// files.delete("a.txt").unwrap();
    /// assert!(!files.exists("a.txt"));
    /// files.delete("a.txt").unwrap(); // already gone is fine
    /// # let _ = std::fs::remove_dir_all(dir);
    /// ```
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Io`] if the disk refuses, [`ErrorKind::Invalid`] for a bad
    /// name, [`ErrorKind::Unsupported`] when storage is off.
    pub fn delete(&mut self, name: &str) -> Result<(), Error> {
        check_name(name)?;
        self.queue.wait_for(|n| n == name);
        self.backend.delete(name)
    }

    /// Writes `value` as pretty-printed JSON, safely as [`write`](Self::write).
    ///
    /// ```
    /// use ponko::storage::Storage;
    /// let dir = std::env::temp_dir().join(format!("ponko-doc-wjson-{}", std::process::id()));
    /// let mut files = Storage::in_folder(&dir);
    /// files.write_json("settings.json", &[1, 2, 3]).unwrap();
    /// let text = std::fs::read_to_string(dir.join("settings.json")).unwrap();
    /// assert!(text.contains('2'));
    /// # let _ = std::fs::remove_dir_all(dir);
    /// ```
    ///
    /// # Errors
    ///
    /// As `write`, and [`ErrorKind::Json`] if `value` can't be written as JSON.
    pub fn write_json<T: serde::Serialize + ?Sized>(&mut self, name: &str, value: &T) -> Result<(), Error> {
        let bytes = serde_json::to_vec_pretty(value).map_err(|e| Error::from(e).with_path(name))?;
        self.write(name, &bytes)
    }

    /// Reads the JSON file `name` as a `T`.
    ///
    /// ```
    /// use ponko::storage::Storage;
    /// let dir = std::env::temp_dir().join(format!("ponko-doc-rjson-{}", std::process::id()));
    /// let mut files = Storage::in_folder(&dir);
    /// files.write_json("settings.json", &vec![1, 2, 3]).unwrap();
    /// let numbers: Vec<i32> = files.read_json("settings.json").unwrap();
    /// assert_eq!(numbers, [1, 2, 3]);
    /// assert!(files.read_json::<String>("settings.json").is_err()); // not a string
    /// # let _ = std::fs::remove_dir_all(dir);
    /// ```
    ///
    /// # Errors
    ///
    /// As [`read`](Self::read), and [`ErrorKind::Json`] if the file isn't JSON
    /// for a `T`.
    pub fn read_json<T: serde::de::DeserializeOwned>(&self, name: &str) -> Result<T, Error> {
        let bytes = self.read(name)?;
        serde_json::from_slice(&bytes).map_err(|e| {
            Error::from(e)
                .context(format!("the file doesn't fit `{}`", std::any::type_name::<T>()))
                .context(name)
                .with_path(name)
        })
    }

    /// The work of [`Ctx::save_world`](crate::ctx::Ctx::save_world).
    pub(crate) fn save_world(&mut self, world: &ponko_ecs::World, slot: &str) -> Result<(), Error> {
        let (file, other) = self.slot_files(slot)?;
        let mut save = crate::reflect::WorldReflect::save(world)?;
        self.beside.clone().put(&mut save);
        let about = self.about(slot).of(&save);
        let files = self.files_of(slot)?;
        self.queue.wait_for(|n| files.iter().any(|file| n == file));
        self.backend
            .write_slot(slot, [&file, &other], &self.format.encode(&save), about)
    }

    /// The work of [`Ctx::save_world_in_background`](crate::ctx::Ctx::save_world_in_background).
    pub(crate) fn save_world_in_background(
        &mut self,
        world: &ponko_ecs::World,
        slot: &str,
    ) -> Result<Job<Result<(), Error>>, Error> {
        let (file, other) = self.slot_files(slot)?;
        if !self.is_available() {
            return Err(off(&file));
        }
        let mut capture = lock_spare(&self.spare).take().unwrap_or_default();
        capture.capture(world);
        let (format, backend, beside) = (self.format, self.backend.clone(), self.beside.clone());
        let (about, slot) = (self.about(slot), slot.to_string());
        let ticket = self.queue.ticket(self.files_of(&slot)?);
        let spare = Arc::clone(&self.spare);
        // In a browser the database belongs to the page's thread, so the
        // save runs there, at once, even when the game has threads.
        Ok(Job::spawn_on_web_page(move || {
            let mut save = capture.save();
            if let Ok(save) = &mut save {
                beside.put(save);
            }
            *lock_spare(&spare) = Some(capture);
            // The save is freed here too, not on the game's thread.
            let saved = save.map(|save| (format.encode(&save), about.of(&save)));
            ticket.wait_turn();
            ticket.report(match saved {
                Ok((bytes, about)) => backend.write_slot(&slot, [&file, &other], &bytes, about),
                Err(e) => Err(e.into()),
            })
        }))
    }

    /// Waits until every [`save_world_in_background`](crate::ctx::Ctx::save_world_in_background)
    /// and [`save_world_by_region`](crate::ctx::Ctx::save_world_by_region) is written:
    /// before quitting to the desktop, or in tests. Returns at once when
    /// none is on its way.
    pub fn finish_saves(&self) {
        self.queue.wait_for(|_| true);
    }

    /// The work of [`Ctx::save_world_by_region`](crate::ctx::Ctx::save_world_by_region).
    pub(crate) fn save_world_by_region(
        &mut self,
        world: &ponko_ecs::World,
        slot: &str,
    ) -> Result<Job<Result<RegionSaveStats, Error>>, Error> {
        regions::start(self, world, slot, None)
    }

    /// Saves `section` beside the world in every
    /// [`save_world_by_region`](crate::ctx::Ctx::save_world_by_region) from now on,
    /// under `name`, and restores it when such a slot is loaded: for large
    /// state the game keeps outside the ECS ([`SaveSection`] has an
    /// example). A section of the same name is replaced.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Invalid`] if `name` isn't 1 to 64 letters, digits, `_`
    /// and `-` (it becomes part of a file name).
    pub fn add_save_section(&mut self, name: &str, section: impl SaveSection) -> Result<(), Error> {
        regions::check_section_name(name)?;
        let section: Arc<dyn SaveSection> = Arc::new(section);
        match self.sections.0.iter_mut().find(|(n, _)| n == name) {
            Some(entry) => entry.1 = section,
            None => self.sections.0.push((name.to_string(), section)),
        }
        Ok(())
    }

    /// Writes save slots in `format` from now on: [`SaveFormat::Json`] (the
    /// default) as `saves/<slot>.json`, [`SaveFormat::Binary`] as
    /// `saves/<slot>.save`, much smaller and quicker for large worlds.
    /// Saving a slot removes its file in the other format, so each slot has
    /// one file; [`Ctx::load_world`](crate::ctx::Ctx::load_world) reads
    /// either, so slots saved before the change still load.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::reflect::SaveFormat;
    /// # let dir = std::env::temp_dir().join(format!("ponko-doc-save-format-{}", std::process::id()));
    /// Game::new("Crabs", 800, 600).data_dir(&dir).run_headless_with(0, |ctx| {
    ///     ctx.storage.set_save_format(SaveFormat::Binary);
    ///     ctx.world.spawn((ponko::d2::Transform::at(vec2(1.0, 2.0)),));
    ///     ctx.save_world("slot1").unwrap();
    ///     assert!(ctx.storage.exists("saves/slot1.save"));
    ///     ctx.load_world("slot1").unwrap();
    /// });
    /// # let _ = std::fs::remove_dir_all(dir);
    /// ```
    pub fn set_save_format(&mut self, format: SaveFormat) {
        self.format = format;
    }

    /// The format save slots are written in ([`set_save_format`](Self::set_save_format)).
    #[must_use]
    pub fn save_format(&self) -> SaveFormat {
        self.format
    }

    /// Slot `slot`'s file in the current format, and in the other one.
    fn slot_files(&self, slot: &str) -> Result<(String, String), Error> {
        let other = match self.format {
            SaveFormat::Binary => SaveFormat::Json,
            _ => SaveFormat::Binary,
        };
        Ok((slot_file(slot, self.format)?, slot_file(slot, other)?))
    }

    /// Every file of slot `slot`, the region folder as one; the one that is
    /// written now first.
    fn files_of(&self, slot: &str) -> Result<Vec<String>, Error> {
        let (file, other) = self.slot_files(slot)?;
        let [about, picture] = slots::beside(slot);
        Ok(vec![file, other, regions::folder(slot), about, picture])
    }

    /// What a save of `slot` made now says about itself.
    fn about(&mut self, slot: &str) -> slots::About {
        let about = slots::About::new(&self.note, self.beside.playtime);
        self.pictures.slot_changed(slot, self.note.picture.then_some(&about));
        about
    }

    /// The names of the save slots [`save_world`](crate::ctx::Ctx::save_world) wrote (in either
    /// format), sorted. [`slots`](Self::slots) says what is in them.
    ///
    /// # Errors
    ///
    /// As [`list`](Self::list).
    pub fn world_slots(&self) -> Result<Vec<String>, Error> {
        let mut slots: Vec<String> = self
            .list()?
            .into_iter()
            .filter_map(|n| {
                if let Some(slot) = regions::slot_of(&n) {
                    return Some(slot.to_string());
                }
                let n = n.strip_prefix(SLOTS)?;
                [SaveFormat::Json, SaveFormat::Binary]
                    .into_iter()
                    .find_map(|f| n.strip_suffix(f.extension())?.strip_suffix('.'))
                    .filter(|n| !n.contains('/'))
                    .map(str::to_string)
            })
            .collect();
        // A slot in both formats (a save cut off between writing one and
        // removing the other) is one slot.
        slots.sort();
        slots.dedup();
        Ok(slots)
    }

    /// Deletes the save slot `slot` (in either format, or a
    /// [region save](crate::ctx::Ctx::save_world_by_region)), its backup and
    /// what [`slots`](Self::slots) tells about it.
    ///
    /// # Errors
    ///
    /// As [`delete`](Self::delete).
    pub fn delete_world(&mut self, slot: &str) -> Result<(), Error> {
        let files = self.files_of(slot)?;
        self.queue.wait_for(|n| files.iter().any(|file| n == file));
        self.pictures.slot_changed(slot, None);
        self.backend.batch(&files[0], || {
            self.backend.delete_regions(&regions::folder(slot))?;
            let singles = files.iter().filter(|file| !file.ends_with('/'));
            singles.into_iter().try_for_each(|file| self.backend.delete(file))
        })
    }
}

/// # Saving and loading
impl crate::ctx::Ctx {
    /// Saves the world's reflected components and resources (as
    /// [`WorldReflect::save`](crate::reflect::WorldReflect::save) and
    /// [`save_scene`](Self::save_scene) do) in the save slot
    /// `slot`, the file `saves/<slot>.json`; [`Ctx::load_world`](Self::load_world)
    /// reads it back. Safe against crashes, like [`write`](Storage::write).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// # let dir = std::env::temp_dir().join(format!("ponko-doc-slots-{}", std::process::id()));
    /// Game::new("Crabs", 800, 600).data_dir(&dir).run_headless_with(0, |ctx| {
    ///     ctx.world.spawn((ponko::d2::Transform::at(vec2(1.0, 2.0)),));
    ///     ctx.save_world("slot1").unwrap();
    ///     assert_eq!(ctx.storage.world_slots().unwrap(), ["slot1"]);
    ///     ctx.load_world("slot1").unwrap();
    /// });
    /// # let _ = std::fs::remove_dir_all(dir);
    /// ```
    ///
    /// # Errors
    ///
    /// As `write`, and [`ErrorKind::Invalid`] for a slot name that isn't one
    /// part of a file name (no `/`). [`ErrorKind::Json`], naming the
    /// component and its entity (or the resource), if a value can't be
    /// saved ([`ReflectError::NotSaveable`](crate::reflect::ReflectError::NotSaveable)):
    /// a save is never missing something silently. The slot keeps what it
    /// had on any error.
    pub fn save_world(&mut self, slot: &str) -> Result<(), Error> {
        let _loading = crate::slow_frames::loading("save_world", slot);
        self.note_beside_world();
        self.with_levels_noted(|ctx| ctx.storage.save_world(&ctx.world, slot))
    }

    /// What a save made now holds beside the world.
    fn note_beside_world(&mut self) {
        self.storage.beside.multiplayer = self.multiplayer_save();
        self.storage.beside.playtime = Some(self.time.playtime().as_secs_f64());
    }

    /// [`save_world`](Self::save_world) with a line of text for the load menu,
    /// and a picture if the note asks for one: [`Storage::slots`] has an
    /// example of the menu. [`Storage::set_save_note`] does it for saves made
    /// in the background and by region.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::storage::SaveNote;
    /// # let dir = std::env::temp_dir().join(format!("ponko-doc-save-slot-{}", std::process::id()));
    /// Game::new("Crabs", 800, 600).data_dir(&dir).run_headless_with(0, |ctx| {
    ///     ctx.save_slot("slot1", SaveNote::text("Forest, level 7").with_picture()).unwrap();
    ///     let last = ctx.storage.latest_slot().unwrap().unwrap();
    ///     assert_eq!((&*last.name, &*last.text), ("slot1", "Forest, level 7"));
    /// });
    /// # let _ = std::fs::remove_dir_all(dir);
    /// ```
    ///
    /// # Errors
    ///
    /// As [`save_world`](Self::save_world).
    pub fn save_slot(&mut self, slot: &str, note: impl Into<SaveNote>) -> Result<(), Error> {
        let _loading = crate::slow_frames::loading("save_slot", slot);
        let usual = std::mem::replace(&mut self.storage.note, note.into());
        let saved = self.save_world(slot);
        self.storage.note = usual;
        saved
    }

    /// [`save_world`](Self::save_world), with only a copy of the world's
    /// reflected components taken on this thread (a [`WorldCapture`]):
    /// making the save from it, encoding it and writing the file happen on
    /// a [`Job`] thread, so a large world stops the game for a copy of its
    /// values, not for the save. The save holds the world as it is at the
    /// call; the game can change it right away.
    ///
    /// The copy's memory (about the size of the reflected components'
    /// values) is kept for the next background save, which reuses it.
    /// Reflected components that aren't `Clone` can't be copied: with one
    /// of those, the save itself is made on this thread, as
    /// [`WorldCapture::uncopied`] explains.
    ///
    /// Storage behaves as if the save were written at the call: background
    /// saves are written in the order they were made, and a call that touches
    /// a slot still being written ([`read`](Storage::read), [`write`](Storage::write),
    /// [`Ctx::load_world`](Self::load_world), [`list`](Storage::list),
    /// ...) waits for it first. [`is_saving`](Storage::is_saving) is `true`
    /// until the file is written, [`finish_saves`](Storage::finish_saves) waits
    /// for every one, and so does dropping the storage when the game ends.
    /// The returned job says how the write went (keep it to find out; the
    /// save is written either way), or ask
    /// [`take_write_errors`](Storage::take_write_errors) for every save that
    /// failed. On the web the save is handed to the browser before this
    /// returns, on the page's thread, which the browser's storage belongs to
    /// (in a build with threads too): the job is done then, and only
    /// `take_write_errors` tells whether the browser kept it.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// # let dir = std::env::temp_dir().join(format!("ponko-doc-bg-save-{}", std::process::id()));
    /// Game::new("Crabs", 800, 600).data_dir(&dir).run_headless_with(0, |ctx| {
    ///     ctx.world.spawn((ponko::d2::Transform::at(vec2(1.0, 2.0)),));
    ///     let mut job = ctx.save_world_in_background("slot1").unwrap();
    ///     // Each frame, until it's written:
    ///     while !job.is_done() {}
    ///     job.take().unwrap().expect("written");
    ///     ctx.load_world("slot1").unwrap();
    /// });
    /// # let _ = std::fs::remove_dir_all(dir);
    /// ```
    ///
    /// # Errors
    ///
    /// Before anything is saved: [`ErrorKind::Invalid`] for a bad slot
    /// name, [`ErrorKind::Unsupported`] when storage is off. The job's result
    /// has the other errors of [`save_world`](Self::save_world).
    pub fn save_world_in_background(&mut self, slot: &str) -> Result<Job<Result<(), Error>>, Error> {
        self.note_beside_world();
        self.with_levels_noted(|ctx| ctx.storage.save_world_in_background(&ctx.world, slot))
    }

    /// Saves the world in the save slot `slot` region by region, in the
    /// background: for a large world of which little changes between
    /// autosaves. Like [`save_world_in_background`](Self::save_world_in_background),
    /// only a copy of the world's reflected components is taken on this
    /// thread; a job makes the save from it and writes it.
    ///
    /// The slot is a folder, `saves/<slot>.regions/`, with one file per
    /// region: the entities with the same [`SaveRegion`] key together, and
    /// those without one with the world's resources. A region whose content
    /// is the same as at the slot's last save isn't written again, nor is a
    /// [section](Storage::add_save_section) whose bytes are; a manifest names
    /// the files. The manifest is written last, safely, so a crash part way
    /// leaves the slot as it was saved before. [`Ctx::load_world`](Self::load_world)
    /// reads the slot back, sections included; [`world_slots`](Storage::world_slots)
    /// lists it and [`delete_world`](Storage::delete_world) deletes it. The
    /// regions are written in the [save format](Storage::set_save_format).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::reflect::SaveFormat;
    /// use ponko::storage::SaveRegion;
    /// # let dir = std::env::temp_dir().join(format!("ponko-doc-regions-{}", std::process::id()));
    /// Game::new("Crabs", 800, 600).data_dir(&dir).run_headless_with(0, |ctx| {
    ///     ctx.storage.set_save_format(SaveFormat::Binary);
    ///     for chunk in 0..4 {
    ///         ctx.world.spawn((ponko::d2::Transform::default(), SaveRegion(chunk)));
    ///     }
    ///     let first = ctx.save_world_by_region("world").unwrap().wait().unwrap();
    ///     assert_eq!((first.regions, first.regions_written), (5, 5)); // 4 chunks, and the rest
    ///
    ///     // One chunk changes; the next autosave writes only that one.
    ///     let mut q = ctx.world.query::<(&mut ponko::d2::Transform, &SaveRegion)>();
    ///     q.for_each(|(t, r)| if r.0 == 2 { t.position.x += 1.0 });
    ///     let next = ctx.save_world_by_region("world").unwrap().wait().unwrap();
    ///     assert_eq!(next.regions_written, 1);
    ///     ctx.load_world("world").unwrap();
    /// });
    /// # let _ = std::fs::remove_dir_all(dir);
    /// ```
    ///
    /// # Errors
    ///
    /// Before anything is saved: [`ErrorKind::Invalid`] for a bad slot
    /// name, [`ErrorKind::Unsupported`] when storage is off. The job's
    /// result has the other errors of [`save_world`](Self::save_world).
    pub fn save_world_by_region(&mut self, slot: &str) -> Result<Job<Result<RegionSaveStats, Error>>, Error> {
        self.note_beside_world();
        self.with_levels_noted(|ctx| ctx.storage.save_world_by_region(&ctx.world, slot))
    }

    /// Replaces the world with the save slot `slot` written by
    /// [`Ctx::save_world`](crate::ctx::Ctx::save_world): the same load as
    /// [`load_scene`](Self::load_scene) (its table says what is replaced and
    /// what is kept), from the player's storage instead of the assets. The
    /// simulation clock goes on from where it was at the save
    /// ([`Time::sim_tick`](crate::time::Time::sim_tick), `sim_time`), so a moment a
    /// component stores means the same as before; with a replication session
    /// running the clock is the session's and stays.
    ///
    /// A save is this player's own, so loading one is refused while a
    /// lockstep session is connecting or running: the other peers don't have
    /// the file.
    ///
    /// In a game with [replication](crate::net::Replication) the server loads
    /// it and takes the others along: to the shared level it was made in,
    /// with its shared things as they were, and each player who is in the
    /// save by name has the character they had. A character whose player
    /// isn't in the game is [`Disabled`](crate::hierarchy::Disabled) until they
    /// join. [`SpawnPlayer`](crate::net::SpawnPlayer) comes for everyone who has
    /// none. The guide's "Go on from a save" has more.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::NotFound`] if there is no such slot, [`ErrorKind::Json`]
    /// if it isn't a world save, the error of an asset it names,
    /// [`ErrorKind::Unsupported`] when storage is off or a lockstep session
    /// runs, [`ErrorKind::Invalid`] on a machine that isn't the server. The
    /// world is unchanged then.
    pub fn load_world(&mut self, slot: &str) -> Result<(), Error> {
        let _loading = crate::slow_frames::loading("load_world", slot);
        let (file, other) = self.storage.slot_files(slot)?;
        let regions = regions::is_region_slot(&self.storage, slot);
        let (has_file, has_other) = (self.storage.exists(&file), self.storage.exists(&other));
        // The current format's file, else one saved before a format change.
        let name = if !has_file && has_other { other } else { file };
        if !regions {
            let save = self.storage.read_slot_file(slot, &name)?;
            return self.load_single_world(slot, &name, &save);
        }
        if !has_file && !has_other {
            let loaded = regions::read(&self.storage, slot)?;
            return self.load_region_world(slot, &loaded);
        }
        // Both kinds: a save was cut off after writing one and before
        // removing the other. The newer one, or the other if it is damaged.
        let single = self.storage.read_slot_file(slot, &name);
        let region = regions::read(&self.storage, slot);
        let newer = regions::is_newer(&self.storage, slot, &name);
        let (which, why) = match (&region, &single) {
            (Ok(_), Ok(_)) | (Err(_), Err(_)) => (newer, None),
            (Ok(_), Err(e)) => (true, (!newer).then_some(e)),
            (Err(e), Ok(_)) => (false, newer.then_some(e)),
        };
        if let Some(e) = why {
            ponko_base::say!(
                Warn,
                "the newest save in slot {slot:?} can't be read, loading the one before it: {e}"
            );
        }
        if which {
            self.load_region_world(slot, &region?)
        } else {
            self.load_single_world(slot, &name, &single?)
        }
    }

    /// Replaces the world with `save`, read from slot `slot`'s file `name`.
    fn load_single_world(&mut self, slot: &str, name: &str, save: &serde_json::Value) -> Result<(), Error> {
        let which = format!("save slot {slot:?} ({name})");
        self.go_on_from(save).map_err(|e| {
            if e.kind() == ErrorKind::Unsupported {
                Error::new(
                    ErrorKind::Unsupported,
                    "a lockstep session is running: a save slot is this player's own, the other peers can't load it",
                )
                .with_path(name)
            } else {
                e.context(&which).with_path(name)
            }
        })?;
        self.resume_clock(save);
        Ok(())
    }

    /// The world as a save has it, for a problem report.
    pub(crate) fn world_now(&mut self) -> Result<serde_json::Value, Error> {
        self.note_beside_world();
        self.with_levels_noted(|ctx| {
            let mut save = crate::reflect::WorldReflect::save(&ctx.world)?;
            ctx.storage.beside.clone().put(&mut save);
            Ok(save)
        })
    }

    /// The game goes on where [`world_now`](Self::world_now) was made.
    pub(crate) fn go_to(&mut self, save: &serde_json::Value) -> Result<(), Error> {
        self.go_on_from(save)?;
        self.resume_clock(save);
        Ok(())
    }

    /// The simulation clock goes on from `save`'s tick. Saves from before
    /// they had one leave it alone.
    fn resume_clock(&mut self, save: &serde_json::Value) {
        crate::timers::clock_loaded(&mut self.world, save);
        if let Some(played) = save[PLAYTIME]
            .as_f64()
            .and_then(|s| Duration::try_from_secs_f64(s).ok())
        {
            self.time.set_playtime(played);
        }
        // They were about the world before.
        self.sequences.stop_all();
        // More than `sim_time` can count (2^53) is a damaged file's.
        if let Some(tick) = save[SIM_TICK].as_u64().filter(|&tick| tick <= 1 << 53) {
            self.resume_sim_tick(tick);
        }
    }
}

impl crate::ctx::Ctx {
    /// [`load_world`](Self::load_world) of a region slot
    /// ([`Ctx::save_world_by_region`](crate::ctx::Ctx::save_world_by_region)): its regions as one world, then
    /// its sections.
    fn load_region_world(&mut self, slot: &str, loaded: &regions::Loaded) -> Result<(), Error> {
        let which = regions::describe(slot);
        // Every section is one the game knows, before anything changes.
        for (name, _) in &loaded.sections {
            if !self.storage.sections.0.iter().any(|(n, _)| n == name) {
                return Err(Error::new(
                    ErrorKind::Invalid,
                    format!(
                        "{which} has a save section {name:?} this game doesn't have: add it with \
                         `Storage::add_save_section` before loading"
                    ),
                ));
            }
        }
        self.go_on_from(&loaded.save).map_err(|e| e.context(&which))?;
        self.resume_clock(&loaded.save);
        let sections = self.storage.sections.clone();
        for (name, bytes) in &loaded.sections {
            let Some((_, section)) = sections.0.iter().find(|(n, _)| n == name) else {
                continue;
            };
            section.restore(&mut self.world, bytes).map_err(|e| {
                Error::new(
                    ErrorKind::Decode,
                    format!("{which}: save section {name:?} didn't load: {}", e.message()),
                )
            })?;
        }
        Ok(())
    }
}

impl Storage {
    /// The world save in slot `slot`'s single file `name`.
    fn read_slot_file(&self, slot: &str, name: &str) -> Result<serde_json::Value, Error> {
        let bytes = self.read(name).map_err(|e| {
            if e.kind() == ErrorKind::NotFound {
                no_such_slot(slot, name, self)
            } else {
                e
            }
        })?;
        let which = format!("save slot {slot:?} ({name})");
        SaveFormat::decode(&bytes).map_err(|e| damaged_slot(&which, name, &bytes, &e))
    }
}

/// The spare capture, also after a panic while it was held.
fn lock_spare(spare: &Mutex<Option<WorldCapture>>) -> std::sync::MutexGuard<'_, Option<WorldCapture>> {
    spare.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The error of loading a slot nobody saved: the slots there are, and the
/// call that makes one.
fn no_such_slot(slot: &str, file: &str, storage: &Storage) -> Error {
    let slots = storage.world_slots().unwrap_or_default();
    let there = if slots.is_empty() {
        "no slot has been saved yet; save one with `Ctx::save_world`".to_string()
    } else {
        format!("saved slots: {}", slots.join(", "))
    };
    Error::new(
        ErrorKind::NotFound,
        format!("there is no save in slot {slot:?} (looked for {file}); {there}"),
    )
    .with_path(file)
}

/// The error of a slot file that doesn't read as a save: what is wrong with
/// it (`why` is the decoder's) and how to get on.
fn damaged_slot(which: &str, file: &str, bytes: &[u8], why: &Error) -> Error {
    let problem = if bytes.is_empty() {
        "is empty (0 bytes)".to_string()
    } else {
        format!("is damaged or isn't a ponko save: {}", why.message())
    };
    Error::new(
        why.kind(),
        format!(
            "{which} {problem}; restore its previous copy if there is one (`Storage::read_backup({file:?})`) \
             or delete the slot with `Storage::delete_world`"
        ),
    )
    .with_path(file)
}

/// The name of slot `slot`'s file in `format`.
fn slot_file(slot: &str, format: SaveFormat) -> Result<String, Error> {
    if slot.contains('/') {
        return Err(Error::new(ErrorKind::Invalid, format!("save slot {slot:?} has a '/'")).with_path(slot));
    }
    let name = format!("{SLOTS}{slot}.{}", format.extension());
    check_name(&name)?;
    Ok(name)
}

impl Backend {
    fn read(&self, name: &str) -> Result<Vec<u8>, Error> {
        match self {
            Backend::Off => Err(off(name)),
            Backend::Folder(dir) => std::fs::read(dir.join(name)).map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    // Where it looked, so a wrong app id or folder shows.
                    Error::new(
                        ErrorKind::NotFound,
                        format!("no stored file {name:?} in {}", dir.display()),
                    )
                    .with_path(name)
                } else {
                    io(name, &e)
                }
            }),
            #[cfg(target_arch = "wasm32")]
            Backend::Browser => web::read(name).ok_or_else(|| missing(name)),
        }
    }

    fn write(&self, name: &str, bytes: &[u8], crash: Crash) -> Result<(), Error> {
        match self {
            Backend::Off => Err(off(name)),
            Backend::Folder(dir) => write_file(&dir.join(name), bytes, crash).map_err(|e| io(name, &e)),
            #[cfg(target_arch = "wasm32")]
            Backend::Browser => {
                let _ = crash;
                web::write(name, bytes)
            }
        }
    }

    fn delete(&self, name: &str) -> Result<(), Error> {
        match self {
            Backend::Off => Err(off(name)),
            Backend::Folder(dir) => {
                // The unfinished writes of a crash too.
                for suffix in ["", BACKUP, TEMP, BACKUP_TEMP] {
                    let file = format!("{name}{suffix}");
                    match std::fs::remove_file(dir.join(&file)) {
                        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(io(name, &e)),
                        _ => {}
                    }
                }
                Ok(())
            }
            #[cfg(target_arch = "wasm32")]
            Backend::Browser => web::delete(name),
        }
    }

    /// Whether the file `name` exists.
    fn exists(&self, name: &str) -> bool {
        match self {
            Backend::Off => false,
            Backend::Folder(dir) => dir.join(name).is_file(),
            #[cfg(target_arch = "wasm32")]
            Backend::Browser => web::read(name).is_some(),
        }
    }

    /// How many bytes the file `name` has, if it is there.
    fn length(&self, name: &str) -> Option<u64> {
        match self {
            Backend::Off => None,
            Backend::Folder(dir) => std::fs::metadata(dir.join(name)).ok().map(|file| file.len()),
            #[cfg(target_arch = "wasm32")]
            Backend::Browser => web::read(name).map(|bytes| bytes.len() as u64),
        }
    }

    /// The names of the files in the folder `folder` (ending in `/`), as
    /// written there (unfinished writes and backups too), without the
    /// folder. None when the folder doesn't exist.
    fn names_in(&self, folder: &str) -> Result<Vec<String>, Error> {
        let mut names = Vec::new();
        match self {
            Backend::Off => return Err(off(folder)),
            Backend::Folder(dir) => match list_folder(&dir.join(folder), "", &mut names) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                other => other.map_err(|e| io(folder, &e))?,
            },
            #[cfg(target_arch = "wasm32")]
            Backend::Browser => names.extend(
                web::names()
                    .into_iter()
                    .filter_map(|n| n.strip_prefix(folder).map(str::to_string)),
            ),
        }
        names.retain(|n| !n.contains('/'));
        Ok(names)
    }

    /// Writes a save slot's `file`, then removes the slot's file in the
    /// other format (`other`), which is older now: each slot has one file.
    /// `about` goes with it.
    fn write_slot(&self, slot: &str, [file, other]: [&str; 2], bytes: &[u8], about: slots::About) -> Result<(), Error> {
        self.batch(file, || {
            self.write(file, bytes, Crash::Never)?;
            self.delete(other)?;
            // A region save of the slot is older now too.
            self.delete_regions(&regions::folder(slot))?;
            about.write(self, slot, bytes)
        })
    }

    /// Deletes every file of a region slot's `folder`, leftovers of
    /// interrupted writes included. The manifest goes first: without it the
    /// slot isn't a region slot, so a delete cut off never leaves one that
    /// lists files which are gone.
    fn delete_regions(&self, folder: &str) -> Result<(), Error> {
        let names = self.names_in(folder)?;
        if !names.is_empty() {
            self.delete(&format!("{folder}{}", regions::MANIFEST))?;
        }
        for name in names {
            self.delete(&format!("{folder}{name}"))?;
        }
        Ok(())
    }

    /// Runs `f`, whose writes and deletes the browser keeps all or none of,
    /// reported under `name`. A folder makes them one by one.
    fn batch<R>(&self, name: &str, f: impl FnOnce() -> Result<R, Error>) -> Result<R, Error> {
        match self {
            #[cfg(target_arch = "wasm32")]
            Backend::Browser => web::batch(name, f),
            _ => {
                let _ = name;
                f()
            }
        }
    }
}

/// The background saves of one storage that aren't written yet. Each takes
/// a [`Ticket`] when it is made, and they are written in ticket order, so a
/// later save of a slot never ends up under an earlier one.
#[derive(Debug, Default)]
struct SaveQueue(Arc<Shared>);

/// The queue's state, shared with its tickets' jobs.
type Shared = (Mutex<Queued>, Condvar);

/// Waits for the background saves still being written when the storage
/// goes (the game ends), so none is cut off.
impl Drop for SaveQueue {
    fn drop(&mut self) {
        self.wait_for(|_| true);
    }
}

#[derive(Debug, Default)]
struct Queued {
    /// Tickets handed out.
    issued: u64,
    /// Tickets finished, written or not: the next one to write.
    finished: u64,
    /// The files each unfinished ticket writes or removes.
    files: Vec<(u64, Vec<String>)>,
    /// Saves that failed, by the file they were to write.
    errors: Vec<(String, Error)>,
}

/// Adds the failed write of `file` to `errors`, in place of an earlier one,
/// so a game that never asks keeps one per file.
fn keep_latest(errors: &mut Vec<(String, Error)>, file: &str, error: Error) {
    errors.retain(|(f, _)| f != file);
    errors.push((file.to_string(), error));
}

fn lock(shared: &Shared) -> std::sync::MutexGuard<'_, Queued> {
    shared.0.lock().unwrap_or_else(PoisonError::into_inner)
}

impl SaveQueue {
    fn lock(&self) -> std::sync::MutexGuard<'_, Queued> {
        lock(&self.0)
    }

    /// A ticket for a save that writes or removes `files`.
    fn ticket(&self, files: Vec<String>) -> Ticket {
        let mut q = self.lock();
        let number = q.issued;
        q.issued += 1;
        q.files.push((number, files));
        Ticket {
            shared: Arc::clone(&self.0),
            number,
        }
    }

    fn is_busy(&self) -> bool {
        let q = self.lock();
        q.finished < q.issued
    }

    /// Blocks until no unfinished save has a file that `touches`. Returns at
    /// once when none has (always on the web, where saves finish before
    /// they return, so this never waits there).
    fn wait_for(&self, touches: impl Fn(&str) -> bool) {
        wait_for(&self.0, touches);
    }
}

fn wait_for(shared: &Shared, touches: impl Fn(&str) -> bool) {
    let mut q = lock(shared);
    while q.files.iter().any(|(_, files)| files.iter().any(|f| touches(f))) {
        q = shared.1.wait(q).unwrap_or_else(PoisonError::into_inner);
    }
}

/// One background save's place in its [`SaveQueue`]. Dropping it (after
/// the write, or when the work panics) finishes it, in order: it waits for
/// the tickets before it first.
struct Ticket {
    shared: Arc<Shared>,
    number: u64,
}

impl Ticket {
    /// Blocks until every earlier ticket is finished.
    fn wait_turn(&self) {
        let mut q = lock(&self.shared);
        while q.finished < self.number {
            q = self.shared.1.wait(q).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// The save's result; an error is kept for
    /// [`Storage::take_write_errors`] too, with the save's file as its path
    /// if it names none.
    fn report<R>(&self, result: Result<R, Error>) -> Result<R, Error> {
        result.inspect_err(|e| {
            let mut q = lock(&self.shared);
            let files = q.files.iter().find(|(n, _)| *n == self.number);
            let Some(file) = files.and_then(|(_, files)| files.first()).cloned() else {
                return;
            };
            let e = if e.path().is_none() {
                e.clone().with_path(&file)
            } else {
                e.clone()
            };
            keep_latest(&mut q.errors, &file, e);
        })
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.wait_turn();
        let mut q = lock(&self.shared);
        q.finished = self.number + 1;
        q.files.retain(|(n, _)| *n != self.number);
        drop(q);
        self.shared.1.notify_all();
    }
}

/// Checks a file name: relative parts with safe characters, no reserved
/// suffix.
pub(crate) fn check_name(name: &str) -> Result<(), Error> {
    let bad = |why: &str| Err(Error::new(ErrorKind::Invalid, format!("file name {name:?} {why}")).with_path(name));
    if name.is_empty() {
        return bad("is empty");
    }
    if name.len() > 255 {
        return bad("is longer than 255 bytes");
    }
    for part in name.split('/') {
        if part.is_empty() {
            return bad("has an empty part (a leading, trailing or double '/')");
        }
        if part.starts_with('.') {
            return bad("has a part starting with '.'");
        }
        if part.ends_with(' ') {
            return bad("has a part ending with a space");
        }
        // Compared ignoring case, without an uppercased copy: `exists` is
        // called every frame by some games.
        let stem = part.split('.').next().unwrap_or(part).as_bytes();
        let device = [b"CON", b"PRN", b"AUX", b"NUL"]
            .iter()
            .any(|d| stem.eq_ignore_ascii_case(*d))
            || (stem.len() == 4
                && (stem[..3].eq_ignore_ascii_case(b"COM") || stem[..3].eq_ignore_ascii_case(b"LPT"))
                && stem[3].is_ascii_digit());
        if device {
            return bad("has a part Windows keeps for devices (CON, NUL, COM1, ...)");
        }
        if let Some(c) = part
            .chars()
            .find(|c| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ' ')))
        {
            return bad(&format!(
                "has {c:?}: use letters, digits, spaces, '-', '_', '.' and '/'"
            ));
        }
    }
    if name.ends_with(TEMP) || name.ends_with(BACKUP) {
        return bad("ends with .tmp or .bak, which storage keeps for itself");
    }
    Ok(())
}

/// A name `list` shows: not a backup or an unfinished write.
fn is_listed(name: &str) -> bool {
    !name.ends_with(TEMP) && !name.ends_with(BACKUP)
}

fn off(name: &str) -> Error {
    let e = Error::new(
        ErrorKind::Unsupported,
        "this game keeps no files: give it an app id with Game::app_id (or a folder with Game::data_dir)",
    );
    if name.is_empty() { e } else { e.with_path(name) }
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn missing(name: &str) -> Error {
    Error::new(ErrorKind::NotFound, format!("no stored file {name:?}")).with_path(name)
}

fn io(name: &str, e: &std::io::Error) -> Error {
    let kind = if e.kind() == std::io::ErrorKind::NotFound {
        ErrorKind::NotFound
    } else {
        ErrorKind::Io
    };
    let what = if name.is_empty() {
        "the storage folder".to_string()
    } else {
        format!("stored file {name:?}")
    };
    let e = Error::new(kind, format!("{what}: {e}"));
    if name.is_empty() { e } else { e.with_path(name) }
}

/// The system's per-user data folder (before the app id), read through `var`
/// so tests can give their own environment.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
fn base_dir(var: &dyn Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    let var = |name: &str| var(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(dir) = var(ENV_DATA_DIR) {
        return Some(dir);
    }
    if cfg!(windows) {
        var("APPDATA").or_else(|| var("USERPROFILE").map(|h| h.join("AppData").join("Roaming")))
    } else if cfg!(any(target_os = "macos", target_os = "ios")) {
        // On iOS, HOME is the app's own container.
        var("HOME").map(|h| h.join("Library").join("Application Support"))
    } else if cfg!(target_os = "android") {
        // The engine points HOME at the app's own files folder.
        var("HOME")
    } else {
        // XDG says a relative value is invalid and must be ignored.
        var("XDG_DATA_HOME")
            .filter(|d| d.is_absolute())
            .or_else(|| var("HOME").map(|h| h.join(".local").join("share")))
    }
}

/// `path` with `suffix` added to its file name.
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// The safe write: temporary file (flushed), backup of the old file, rename.
fn write_file(path: &Path, bytes: &[u8], crash: Crash) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let temp = write_temp(path, bytes)?;
    if crash == Crash::AfterTemp {
        return Err(std::io::Error::other("simulated crash after the temporary file"));
    }
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
        keep_backup(path)?;
    }
    if crash == Crash::AfterBackup {
        return Err(std::io::Error::other("simulated crash before the rename"));
    }
    put_in_place(&temp, path)
}

/// Replaces the file at `path` (or makes it, in a folder that exists) as
/// safely, without a backup: for the files a game's author saves. A failure
/// leaves the old file as it was and nothing beside it. A link's target is
/// replaced, the link stays; the old file's permissions stay, and a
/// read-only file is refused, as a plain write refuses it.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn replace_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let target = match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_symlink() => std::fs::canonicalize(path)?,
        _ => path.to_path_buf(),
    };
    let permissions = std::fs::metadata(&target).ok().map(|m| m.permissions());
    if permissions.as_ref().is_some_and(|p| p.readonly()) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "the file is read-only",
        ));
    }
    let temp = write_temp(&target, bytes)?;
    if let Some(permissions) = permissions
        && let Err(e) = std::fs::set_permissions(&temp, permissions)
    {
        let _ = std::fs::remove_file(&temp);
        return Err(e);
    }
    put_in_place(&temp, &target)
}

/// Writes `bytes` to the temporary file of `path`, flushed to the disk, and
/// gives its path. Nothing is left of one that couldn't be written whole.
fn write_temp(path: &Path, bytes: &[u8]) -> std::io::Result<PathBuf> {
    use std::io::Write;
    let temp = with_suffix(path, TEMP);
    let mut file = std::fs::File::create(&temp)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    #[cfg_attr(target_arch = "wasm32", allow(clippy::drop_non_drop))]
    drop(file);
    if let Err(e) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(e);
    }
    Ok(temp)
}

/// Renames `temp` to `path`. Atomic on every desktop system: the name is the
/// old file or the new one. (On Windows, std's rename replaces an existing
/// file.)
fn put_in_place(temp: &Path, path: &Path) -> std::io::Result<()> {
    if let Err(e) = std::fs::rename(temp, path) {
        let _ = std::fs::remove_file(temp);
        return Err(e);
    }
    sync_dir(path.parent().unwrap_or(Path::new(".")));
    Ok(())
}

/// Makes `<path>.bak` the current `path`: a second name for the same file
/// where the file system has them (the rename then only moves `path`), else a
/// copy, made whole before it gets the backup's name.
fn keep_backup(path: &Path) -> std::io::Result<()> {
    let backup = with_suffix(path, BACKUP);
    match std::fs::remove_file(&backup) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    // Android refuses apps hard links in their own folders (and logs each
    // refusal): a copy there.
    if !cfg!(target_os = "android") && std::fs::hard_link(path, &backup).is_ok() {
        return Ok(());
    }
    let temp = with_suffix(&backup, TEMP);
    std::fs::copy(path, &temp)?;
    std::fs::rename(&temp, &backup)
}

/// Flushes the folder's entries, so the rename itself survives a power cut
/// (Unix; Windows has no such call for folders). Best effort.
fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(dir) = std::fs::File::open(dir) {
        let _ = dir.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// Adds the files below `dir` to `names`, as `prefix<name>`.
fn list_folder(dir: &Path, prefix: &str, names: &mut Vec<String>) -> std::io::Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && prefix.is_empty() => return Ok(()),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let entry = entry?;
        // Names storage couldn't have written (not UTF-8) aren't its files.
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            list_folder(&entry.path(), &format!("{prefix}{name}/"), names)?;
        } else if file_type.is_file() {
            names.push(format!("{prefix}{name}"));
        }
    }
    Ok(())
}

// Built everywhere, so its tests run everywhere.
#[cfg(any(target_arch = "wasm32", test))]
mod memory;
mod regions;
mod slots;
pub use regions::{RegionSaveStats, SaveRegion, SaveSection, SectionWriter};
pub use slots::{SaveNote, SaveSlot};

#[cfg(target_arch = "wasm32")]
mod web;

/// Reads the game's browser storage into memory (web builds, before setup).
#[cfg(target_arch = "wasm32")]
pub(crate) async fn preload_web() {
    web::preload().await;
}

/// What the input keeps: the player's arrangement of the on-screen controls.
impl ponko_input::input::touch::JsonFiles for Storage {
    fn write_json(&mut self, name: &str, value: &impl serde::Serialize) -> Result<(), Error> {
        Storage::write_json(self, name, value)
    }
    fn read_json<T: serde::de::DeserializeOwned>(&self, name: &str) -> Result<T, Error> {
        Storage::read_json(self, name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh, empty folder for one test.
    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ponko-storage-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_crash_between_the_temporary_file_and_the_rename_never_leaves_a_corrupt_save() {
        for crash in [Crash::AfterTemp, Crash::AfterBackup] {
            let dir = temp_dir(&format!("crash-{crash:?}"));
            let mut storage = Storage::in_folder(&dir);
            storage.write("saves/slot.json", b"{\"level\":1}").unwrap();

            // The game dies while writing level 2.
            let err = storage
                .write_until("saves/slot.json", b"{\"level\":2}", crash)
                .unwrap_err();
            assert_eq!(err.kind(), ErrorKind::Io, "{crash:?}");

            // A new run (a new process, in effect) finds the whole old save.
            let storage = Storage::in_folder(&dir);
            assert_eq!(storage.read("saves/slot.json").unwrap(), b"{\"level\":1}", "{crash:?}");
            assert_eq!(
                storage.list().unwrap(),
                ["saves/slot.json"],
                "the leftover isn't listed"
            );

            // And the next write goes through, keeping level 1 as the backup.
            let mut storage = storage;
            storage.write("saves/slot.json", b"{\"level\":3}").unwrap();
            assert_eq!(storage.read("saves/slot.json").unwrap(), b"{\"level\":3}");
            assert_eq!(storage.read_backup("saves/slot.json").unwrap(), b"{\"level\":1}");
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn a_half_written_temporary_file_from_a_killed_process_is_ignored_and_replaced() {
        let dir = temp_dir("torn");
        let mut storage = Storage::in_folder(&dir);
        storage.write("progress.json", b"complete").unwrap();
        // What a process killed in the middle of writing the bytes leaves.
        std::fs::write(dir.join("progress.json.tmp"), b"comp").unwrap();
        assert_eq!(storage.read("progress.json").unwrap(), b"complete");
        assert_eq!(storage.list().unwrap(), ["progress.json"]);
        storage.write("progress.json", b"newer").unwrap();
        assert_eq!(storage.read("progress.json").unwrap(), b"newer");
        assert!(!dir.join("progress.json.tmp").exists(), "the rename used it up");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_background_save_that_panics_still_lets_the_saves_after_it_through() {
        let queue = SaveQueue::default();
        let first = queue.ticket(vec!["saves/a.save".into()]);
        let second = queue.ticket(vec!["saves/a.save".into()]);
        assert!(queue.is_busy());
        let later = std::thread::spawn(move || {
            second.wait_turn();
            drop(second);
        });
        let panicked = std::thread::spawn(move || {
            let _first = first;
            panic!("encoding failed");
        })
        .join();
        assert!(panicked.is_err());
        later.join().unwrap();
        assert!(!queue.is_busy());
        queue.wait_for(|_| true); // returns: nothing left
    }

    #[test]
    fn the_first_write_has_no_backup_and_each_later_one_keeps_the_previous_file() {
        let dir = temp_dir("backup");
        let mut storage = Storage::in_folder(&dir);
        storage.write("a.txt", b"1").unwrap();
        assert_eq!(storage.read_backup("a.txt").unwrap_err().kind(), ErrorKind::NotFound);
        storage.write("a.txt", b"2").unwrap();
        storage.write("a.txt", b"3").unwrap();
        assert_eq!(storage.read("a.txt").unwrap(), b"3");
        assert_eq!(storage.read_backup("a.txt").unwrap(), b"2");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn unsafe_and_reserved_names_are_refused() {
        for name in [
            "",
            "/abs",
            "a//b",
            "../up",
            "a/../b",
            ".hidden",
            "back\\slash",
            "c:drive",
            "x.tmp",
            "x.bak",
            "trailing ",
            "new\nline",
            "nul.json",
            "saves/COM1",
        ] {
            assert_eq!(check_name(name).unwrap_err().kind(), ErrorKind::Invalid, "{name:?}");
        }
        for name in ["a", "saves/slot 1.json", "x.tmp.json", "A-b_c.d"] {
            assert!(check_name(name).is_ok(), "{name:?}");
        }
        assert_eq!(
            slot_file("a/b", SaveFormat::Json).unwrap_err().kind(),
            ErrorKind::Invalid
        );
    }

    #[test]
    fn the_data_folder_follows_each_system_and_the_override() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == name)
                    .map(|(_, v)| std::ffi::OsString::from(v))
            }
        };
        let home = env(&[("HOME", "/home/p"), ("APPDATA", "C:\\Users\\p\\AppData\\Roaming")]);
        let expected = if cfg!(windows) {
            PathBuf::from("C:\\Users\\p\\AppData\\Roaming")
        } else if cfg!(any(target_os = "macos", target_os = "ios")) {
            PathBuf::from("/home/p/Library/Application Support")
        } else if cfg!(target_os = "android") {
            PathBuf::from("/home/p")
        } else {
            PathBuf::from("/home/p/.local/share")
        };
        assert_eq!(base_dir(&home), Some(expected));
        let over = env(&[(ENV_DATA_DIR, "/elsewhere"), ("HOME", "/home/p")]);
        assert_eq!(base_dir(&over), Some(PathBuf::from("/elsewhere")));
        assert_eq!(base_dir(&env(&[])), None, "no home: no folder");
        if !cfg!(windows) && !cfg!(any(target_os = "macos", target_os = "ios", target_os = "android")) {
            let xdg = env(&[("XDG_DATA_HOME", "/xdg"), ("HOME", "/home/p")]);
            assert_eq!(base_dir(&xdg), Some(PathBuf::from("/xdg")));
            let relative = env(&[("XDG_DATA_HOME", "rel"), ("HOME", "/home/p")]);
            assert_eq!(base_dir(&relative), Some(PathBuf::from("/home/p/.local/share")));
        }
    }
}
