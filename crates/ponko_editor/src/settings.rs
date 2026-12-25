//! What the editor remembers between runs: the theme, recent projects, and
//! for each project the open tabs and where each view looks.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::dock::Tab;
use crate::document::Id;
use crate::folders::Item;
use crate::keys::Keys;
use crate::options::Options;
use crate::theme::Mode;
use crate::view::Camera;

/// A project opened before.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recent {
    pub path: PathBuf,
    pub name: String,
    /// When it was last opened, in seconds since 1970.
    #[serde(default)]
    pub opened: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: Mode,
    /// Size of the whole interface; 0 for the system's.
    pub zoom: f32,
    pub recent: Vec<Recent>,
    /// Where the last new project was put.
    pub projects_folder: Option<PathBuf>,
    /// The code editor: the name of one of `code.rs`, or a command with
    /// `{file}` and `{line}`. The first that is found, without one.
    pub code_editor: Option<String>,
    pub keys: Keys,
    pub mouse: Mouse,
    /// How often unsaved work is put aside, in seconds; 0 for the usual.
    pub keep_every: u32,
    /// The screens that menus are shown on side by side.
    pub screens: crate::menus::Screens,
    /// Whether scripts and agents on this computer may use the editor.
    pub outside: bool,
    /// Nothing is written down: a script runs, not a person's editor.
    #[serde(skip)]
    pub forgets: bool,
}

/// What the mouse does in the views.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mouse {
    /// Whether the middle button turns around things in 3D and doesn't
    /// slide; as in the set of keys that was chosen, if nobody said.
    pub middle_turns: Option<bool>,
    /// How fast flying is; 0 for the usual, which is 1.
    pub fly: f32,
    /// Turned round: the wheel, and two fingers.
    pub wheel_back: bool,
    pub fingers_back: bool,
}

impl Mouse {
    pub fn fly(&self) -> f32 {
        if self.fly > 0.0 { self.fly } else { 1.0 }
    }
}

/// What is remembered of one project.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Workspace {
    pub dock: Option<egui_dock::DockState<Tab>>,
    pub options: Options,
    /// How each level was looked at.
    pub views: BTreeMap<String, LevelView>,
    pub fields: crate::fields::Kept,
    /// The layer new things go into in 2D.
    pub layer: Option<String>,
    pub play: crate::playing::Options,
    /// How the Files panel looks.
    pub files: crate::panels::files::Looks,
}

/// How a level is looked at: the person's own, never part of the level.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LevelView {
    /// `None` when it wasn't looked at yet: a tab in the background.
    pub camera: Option<Camera>,
    /// Entities that aren't shown in the view.
    pub hidden: BTreeSet<Id>,
    /// Entities a click in the view goes through.
    pub locked: BTreeSet<Id>,
    /// What isn't unfolded in the hierarchy.
    pub closed: BTreeSet<Item>,
}

/// The folder of the editor's files: `$PONKO_CONFIG_DIR/editor`, or the
/// platform's place for them.
pub fn folder() -> Option<PathBuf> {
    if cfg!(test) {
        // Tests leave the person's own files alone.
        let files = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        return Some(files.join(format!("ponko_editor_tests_{}", std::process::id())));
    }
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let dir = if let Some(dir) = var("PONKO_CONFIG_DIR") {
        dir
    } else if cfg!(windows) {
        var("APPDATA")?.join("ponko")
    } else if cfg!(target_os = "macos") {
        var("HOME")?.join("Library/Application Support/ponko")
    } else {
        var("XDG_CONFIG_HOME")
            .or_else(|| var("HOME").map(|h| h.join(".config")))?
            .join("ponko")
    };
    Some(dir.join("editor"))
}

fn read<T: DeserializeOwned + Default>(path: Option<PathBuf>) -> T {
    // A file from another version, or a damaged one, means the defaults.
    path.and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write(path: Option<PathBuf>, value: &impl Serialize) {
    if let (Some(path), Ok(text)) = (path, serde_json::to_string_pretty(value)) {
        // Remembering is a comfort: failing at it is not worth a message.
        let _ = write_file(&path, &text);
    }
}

/// Writes a file through a temporary one beside it, so a crash leaves the
/// old file or the new one, never half of one. Makes its folder.
pub fn write_file(path: &Path, text: &str) -> std::io::Result<()> {
    write_bytes(path, text.as_bytes())
}

/// As [`write_file`], of any contents. A link stays a link, and the file
/// keeps who may read it.
pub fn write_bytes(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let real = path.canonicalize();
    let path = real.as_deref().unwrap_or(path);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // Hidden, so that nobody takes it for a new file of the project.
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(format!(".{}.tmp", std::process::id()));
    let temporary = path.with_file_name(name);
    let written = std::fs::write(&temporary, bytes).and_then(|()| {
        if let Ok(about) = path.metadata() {
            std::fs::set_permissions(&temporary, about.permissions())?;
        }
        std::fs::rename(&temporary, path)
    });
    written.inspect_err(|_| {
        let _ = std::fs::remove_file(&temporary);
    })
}

/// A short name for a path, the same in every run.
pub fn key(path: &Path) -> String {
    format!("{:016x}", hash(path.as_os_str().as_encoded_bytes()))
}

/// A number for some bytes, the same in every run.
pub fn hash(bytes: &[u8]) -> u64 {
    // FNV-1a: the standard hasher's values may change between versions.
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Settings {
    pub fn load() -> Self {
        read(folder().map(|f| f.join("settings.json")))
    }

    pub fn save(&self) {
        if self.forgets {
            return;
        }
        write(folder().map(|f| f.join("settings.json")), self);
    }

    /// How often unsaved work is put aside, in seconds.
    pub fn keep_every(&self) -> u32 {
        if self.keep_every > 0 { self.keep_every } else { 15 }
    }

    /// The mouse with what the chosen set of keys says about it.
    pub fn mouse(&self) -> Mouse {
        let turns = self.mouse.middle_turns.unwrap_or(self.keys.like.middle_turns());
        Mouse {
            middle_turns: Some(turns),
            ..self.mouse
        }
    }

    /// Puts a project first in the list of recent ones.
    pub fn remember(&mut self, path: &Path, name: &str) {
        self.recent.retain(|r| r.path != path);
        let recent = Recent {
            path: path.to_path_buf(),
            name: name.to_string(),
            opened: now(),
        };
        self.recent.insert(0, recent);
        self.recent.truncate(20);
        self.save();
    }
}

impl Workspace {
    fn path(project: &Path) -> Option<PathBuf> {
        Some(folder()?.join("projects").join(key(project) + ".json"))
    }

    pub fn load(project: &Path) -> Self {
        read(Self::path(project))
    }

    pub fn save(&self, project: &Path) {
        write(Self::path(project), self);
    }
}

/// "3 hours ago", for a moment in seconds since 1970.
pub fn ago(then: u64) -> String {
    let seconds = now().saturating_sub(then);
    let say = |n: u64, unit: &str| format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" });
    match seconds {
        0..60 => "just now".into(),
        60..3600 => say(seconds / 60, "minute"),
        3600..86_400 => say(seconds / 3600, "hour"),
        86_400..2_592_000 => say(seconds / 86_400, "day"),
        _ => say(seconds / 2_592_000, "month"),
    }
}
