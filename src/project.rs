//! The project file, `assets/project.json`: what a game is called, how big
//! its window is, which level comes first, how it falls and what is shipped.
//! One place that the game, the editor and `ponko package` read, so changing
//! the title is no change of code.
//!
//! See [The project file](https://ponko.dev/guide/project.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
//!
//! ```json
//! { "format": "ponko-project", "version": 1,
//!   "title": "Crab Cove",
//!   "start": "levels/beach.json",
//!   "window": { "size": [1280, 720], "pixel_art": [320, 180] },
//!   "physics": { "gravity": [0, 980], "layers": ["player", "enemy", "wall"] } }
//! ```
//!
//! A game starts from it with [`Game::from_project`](crate::game::Game::from_project)
//! and [`project!`](crate::project!); what code sets after that counts.

use glam::{UVec2, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::color::Color;
use crate::error::{Error, ErrorKind};
use crate::reflect::parts::Part;
use crate::reflect::{Form, schema_item};
use crate::window::WindowFit;

/// What a file says first, to be known as a project.
pub(crate) const FORMAT: &str = "ponko-project";
const VERSION: u64 = 1;

::inventory::submit! { Part::File(|| schema_item(FORMAT, None, Some(Form::of::<ProjectFile>()))) }

/// Defines parts of the file: every key an [`Option`] that is left out when
/// it is `None`.
macro_rules! part {
    ($($(#[$about:meta])* $name:ident { $($(#[$note:meta])* $field:ident: $ty:ty,)* })*) => { $(
        $(#[$about])*
        #[derive(ponko_macros::Describe, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        #[non_exhaustive]
        pub struct $name {
            $($(#[$note])* #[serde(skip_serializing_if = "Option::is_none")] pub $field: Option<$ty>,)*
        }
    )* };
}

part! {
    /// The window of a [`ProjectFile`].
    ProjectWindow {
        /// Its width and height; 1280 x 720 if nothing is said.
        #[field(unit = "px")]
        size: UVec2,
        /// The size the art is drawn for, such as 320 x 180: the picture is
        /// scaled by whole steps, so that every pixel stays square.
        #[field(unit = "px")]
        pixel_art: UVec2,
        /// Never shows more of the 2D world than the picture that `pixel_art`
        /// or `size` says, with bars of this color around it.
        bars: Color,
        /// How the 2D world fills a window of another size: a larger one shows
        /// more of it, or shows it larger. Pixel art has a way of its own.
        fit: WindowFit,
        /// Whether the player can change the window's size by its edges.
        resizable: bool,
        /// Whether the game starts in full screen.
        fullscreen: bool,
        /// Whether frames wait for the screen, so that none is torn.
        vsync: bool,
    }

    /// The physics of a [`ProjectFile`].
    ProjectPhysics {
        /// How things fall: two numbers turn on 2D physics (`[0, 980]`, in
        /// pixels, down is +y), three turn on 3D physics (`[0, -9.81, 0]`).
        gravity: Gravity,
        /// How often a second the game's rules run; 60, or 50 with 3D physics.
        #[field(range = 20.0..=240.0, unit = "Hz")]
        ticks: u32,
        /// The kinds of things that touch each other, by name.
        layers: Vec<String>,
        /// Pairs of layers that pass through each other. All others touch.
        apart: Vec<[String; 2]>,
    }

    /// The picture quality a game starts with on each kind of machine, until
    /// the player chooses.
    ProjectQuality {
        /// On Windows, macOS and Linux.
        desktop: QualityLevel,
        /// In a browser.
        web: QualityLevel,
        /// On Android and iOS.
        phone: QualityLevel,
    }

    /// What `ponko package` puts in the download. Paths are from the folder
    /// of `Cargo.toml`.
    ProjectPackage {
        /// Folders and files that are shipped, at the same place beside the
        /// program; `assets` if nothing is said.
        assets: Vec<String>,
        /// Files at the top of the download: licences, a readme.
        files: Vec<PackageFile>,
        /// How the assets are packed: `true` into one file, `false` as they
        /// are, or with what differs.
        pack: PackageAssets,
        /// Which ways a phone may be held.
        orientation: PhoneOrientation,
        /// Whether Windows downloads bring the shader compiler, which starts
        /// the game faster.
        windows_dxc: bool,
        /// A page of your own around the game on the web.
        web_page: String,
    }
}

/// How things fall ([`ProjectPhysics::gravity`]).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Gravity {
    /// In 2D, in pixels per second squared; down is +y.
    Flat(Vec2),
    /// In 3D, in metres per second squared; down is -y.
    Solid(Vec3),
}

/// A picture quality ([`ProjectQuality`]).
#[derive(ponko_macros::Describe, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityLevel {
    /// For machines without a graphics card worth the name.
    Minimal,
    /// For phones and old laptops.
    Low,
    /// For laptops.
    Medium,
    /// For desktops with a graphics card.
    High,
    /// For the newest graphics cards.
    Ultra,
}

/// Which ways a phone may be held ([`ProjectPackage::orientation`]).
#[derive(ponko_macros::Describe, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhoneOrientation {
    /// Every way.
    Any,
    /// Sideways.
    Landscape,
    /// Upright.
    Portrait,
}

/// A file at the top of a download ([`ProjectPackage::files`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PackageFile {
    /// Under its own name.
    Same(String),
    /// Under another one.
    Renamed {
        /// Where it is, from the folder of `Cargo.toml`.
        from: String,
        /// Where it goes in the download.
        to: String,
    },
}

/// How the assets of a download are packed ([`ProjectPackage::pack`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PackageAssets {
    /// Into one file, or not at all.
    All(bool),
    /// Into one file, but.
    With {
        /// Patterns of files that are left out.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        exclude: Vec<String>,
        /// Whether images are turned into the graphics card's own format.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        textures: bool,
        /// Whether files are made ready for the game (`ponko cook`).
        #[serde(default = "yes", skip_serializing_if = "Clone::clone")]
        cook: bool,
    },
}

fn yes() -> bool {
    true
}

/// `assets/project.json`: see [the module](self). What is left out
/// ([`None`]) is as if there were no file.
#[derive(ponko_macros::Describe, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct ProjectFile {
    /// The name players see: on the window, the app and the web page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// A name of its own for the game, such as `com.example.crab-cove`: the
    /// folder of the saves and the id of the app. Keep it once the game is out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// A square image, 512 or 1024 pixels wide. All other sizes are made from it.
    #[field(asset = "image")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The level the game begins with.
    #[field(asset = "level")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    /// The level the editor shows first, where the game begins with a title
    /// or a menu. The game itself doesn't read it.
    #[field(asset = "level")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit_first: Option<String>,
    /// The window.
    #[serde(skip_serializing_if = "unsaid")]
    pub window: ProjectWindow,
    /// How things fall and which touch each other.
    #[serde(skip_serializing_if = "unsaid")]
    pub physics: ProjectPhysics,
    /// The keys and buttons: a file with an action map.
    #[field(asset = "text")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    /// The languages, by code. `"de"` reads `lang/de.json`, or its column of
    /// `lang/texts.csv` where all are in one table; the first is the one the
    /// game starts in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub languages: Option<Vec<String>>,
    /// The sound mixer: a file with buses and effects.
    #[field(asset = "text")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound: Option<String>,
    /// The look of the menus: a theme file.
    #[field(asset = "theme")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    /// The picture quality the game starts with.
    #[serde(skip_serializing_if = "unsaid")]
    pub quality: ProjectQuality,
    /// Names for ranges of `z` in 2D, such as `{"Background": -200,
    /// "Things": 0}`: a sprite is in the layer whose number is nearest to its
    /// `z`. The editor lists what is in front of what under them; the game
    /// draws by `z` alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z_layers: Option<std::collections::BTreeMap<String, f32>>,
    /// Commands of the game's own for the editor's Project menu, by name:
    /// the program each runs in the project's folder, and what it is given,
    /// such as `{"Put Lamps beside Doors": ["python3", "tools/lamps.py"]}`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commands: Option<std::collections::BTreeMap<String, Vec<String>>>,
    /// The game's own settings, which its code asks for with
    /// [`Game::project_settings`](crate::game::Game::project_settings).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game: Option<Map<String, Value>>,
    /// What `ponko package` puts in the download.
    #[serde(skip_serializing_if = "unsaid")]
    pub package: ProjectPackage,
    /// Keys this ponko doesn't know, by where they are
    /// (`["window", "shape"]`): from a newer version, or misspelled. They
    /// stay in the file.
    #[serde(skip)]
    pub unknown: Vec<(Vec<String>, Value)>,
}

fn unsaid<T: Default + PartialEq>(part: &T) -> bool {
    *part == T::default()
}

/// The keys that hold others.
const PARTS: [&str; 5] = ["window", "physics", "quality", "game", "package"];
/// The order in the file.
const ORDER: [&str; 16] = [
    "title",
    "id",
    "icon",
    "start",
    "edit_first",
    "window",
    "physics",
    "input",
    "languages",
    "sound",
    "theme",
    "quality",
    "z_layers",
    "commands",
    "game",
    "package",
];

impl ProjectFile {
    /// Reads the text of a project file. A wrong value is left out and told
    /// with its line; a key that isn't known is told too, and kept in
    /// [`unknown`](Self::unknown).
    ///
    /// # Errors
    /// [`ErrorKind::Json`] if it isn't JSON or isn't a project.
    ///
    /// ```
    /// use ponko::project::ProjectFile;
    /// let text = r#"{
    ///   "format": "ponko-project", "version": 1,
    ///   "title": "Crab Cove",
    ///   "window": { "size": "big" }
    /// }"#;
    /// let (project, problems) = ProjectFile::parse(text)?;
    /// assert_eq!(project.title.as_deref(), Some("Crab Cove"));
    /// assert!(problems[0].starts_with("line 4: \"window.size\""), "{problems:?}");
    /// # Ok::<(), ponko::error::Error>(())
    /// ```
    pub fn parse(text: &str) -> Result<(Self, Vec<String>), Error> {
        let not = |why: String| Error::new(ErrorKind::Json, why);
        let json: Value = serde_json::from_str(text).map_err(|e| crate::error::json_syntax(text, &e))?;
        let Value::Object(mut keys) = json else {
            return Err(not(format!(
                "a project is a JSON object: {{ \"format\": \"{FORMAT}\", .. }}"
            )));
        };
        let format = keys.remove("format").unwrap_or_default();
        if format != FORMAT {
            return Err(not(format!(
                "this is no project: its \"format\" is {format}, not \"{FORMAT}\""
            )));
        }
        let version = keys.remove("version").unwrap_or_default();
        if version != VERSION {
            return Err(not(format!(
                "this project is of version {version}; this ponko reads version {VERSION}"
            )));
        }
        let mut good = Map::new();
        let mut unknown = Vec::new();
        let mut problems = Vec::new();
        let mut check = |path: &[&str], value: Value| -> Option<Value> {
            let mut one = value.clone();
            for key in path.iter().rev() {
                one = Value::Object(Map::from_iter([((*key).to_string(), one)]));
            }
            let e = ponko_base::floats::read::<Self>(&one).err()?.to_string();
            let line = line_of(text, path).unwrap_or(1);
            let name = path.join(".");
            if e.starts_with("unknown field") {
                problems.push(format!(
                    "line {line}: \"{name}\": a project has no such key{}",
                    near(path)
                ));
                unknown.push((path.iter().map(ToString::to_string).collect(), value));
            } else {
                problems.push(format!("line {line}: \"{name}\": {e}"));
            }
            Some(Value::Null)
        };
        for (key, value) in keys {
            match value {
                Value::Object(inner) if PARTS.contains(&key.as_str()) => {
                    let mut kept = Map::new();
                    for (inner_key, value) in inner {
                        if check(&[&key, &inner_key], value.clone()).is_none() {
                            kept.insert(inner_key, value);
                        }
                    }
                    good.insert(key, Value::Object(kept));
                }
                value => {
                    if check(&[&key], value.clone()).is_none() {
                        good.insert(key, value);
                    }
                }
            }
        }
        let mut project: Self = ponko_base::floats::read(&Value::Object(good))?;
        project.unknown = unknown;
        let mut drop = |path: &[&str], why: &str| problems.push(at(text, path, why));
        if project.window.size.is_some_and(|s| s.min_element() == 0) {
            project.window.size = None;
            drop(&["window", "size"], "a window is at least 1 x 1");
        }
        if project.window.pixel_art.is_some_and(|s| s.min_element() == 0) {
            project.window.pixel_art = None;
            drop(&["window", "pixel_art"], "a picture is at least 1 x 1");
        }
        if project.physics.ticks == Some(0) {
            project.physics.ticks = None;
            drop(&["physics", "ticks"], "at least 1 a second");
        }
        if project.id.as_deref().is_some_and(|id| !crate::storage::is_app_id(id)) {
            project.id = None;
            drop(
                &["id"],
                "it is made of letters, digits, \"-\", \"_\" and \".\", such as com.example.my-game",
            );
        }
        Ok((project, problems))
    }

    /// The settings as JSON, without the unknown ones.
    pub(crate) fn to_json(&self) -> Value {
        crate::reflect::with_short_floats(|| crate::reflect::to_json(self)).unwrap_or_default()
    }

    /// The text of the file: one setting per line and always in the same
    /// order, so that two people's changes merge.
    ///
    /// ```
    /// use ponko::project::ProjectFile;
    /// let mut project = ProjectFile::default();
    /// project.title = Some("Crab Cove".into());
    /// project.window.fullscreen = Some(true);
    /// assert_eq!(project.to_text(), r#"{
    ///   "format": "ponko-project",
    ///   "version": 1,
    ///   "title": "Crab Cove",
    ///   "window": {
    ///     "fullscreen": true
    ///   }
    /// }
    /// "#);
    /// ```
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut keys = match self.to_json() {
            Value::Object(keys) => keys,
            _ => Map::new(),
        };
        for (path, value) in &self.unknown {
            match path.as_slice() {
                [key] => {
                    keys.insert(key.clone(), value.clone());
                }
                [part, key] => {
                    let part = keys.entry(part.clone()).or_insert_with(|| Value::Object(Map::new()));
                    if let Value::Object(part) = part {
                        part.insert(key.clone(), value.clone());
                    }
                }
                _ => {}
            }
        }
        file_text(&keys)
    }
}

/// The text of a project file with these keys, in the usual order and with a
/// setting on each line; `format` and `version` are written by themselves.
/// For tools that change a file and keep what they don't know:
/// [`ProjectFile::to_text`] is for a whole [`ProjectFile`].
#[must_use]
pub fn file_text(keys: &Map<String, Value>) -> String {
    let rank = |key: &str| ORDER.iter().position(|k| *k == key).unwrap_or(ORDER.len());
    let mut list: Vec<(&String, &Value)> = keys
        .iter()
        .filter(|(key, _)| *key != "format" && *key != "version")
        .collect();
    list.sort_by_key(|(key, _)| (rank(key), *key));
    let mut lines = vec![
        format!("  \"format\": \"{FORMAT}\""),
        format!("  \"version\": {VERSION}"),
    ];
    for (key, value) in list {
        let text = match value {
            Value::Object(inner) if PARTS.contains(&key.as_str()) && !inner.is_empty() => {
                let inner: Vec<String> = inner
                    .iter()
                    .map(|(k, v)| format!("    {}: {}", Value::from(k.as_str()), spaced(v)))
                    .collect();
                format!("{{\n{}\n  }}", inner.join(",\n"))
            }
            value => spaced(value),
        };
        lines.push(format!("  {}: {text}", Value::from(key.as_str())));
    }
    format!("{{\n{}\n}}\n", lines.join(",\n"))
}

/// `value` on one line, with spaces, and whole numbers as a person writes them.
fn spaced(value: &Value) -> String {
    match value {
        Value::Array(list) => format!("[{}]", list.iter().map(spaced).collect::<Vec<_>>().join(", ")),
        Value::Object(map) if map.is_empty() => "{}".into(),
        Value::Object(map) => {
            let inner = map
                .iter()
                .map(|(k, v)| format!("{}: {}", Value::from(k.as_str()), spaced(v)));
            format!("{{ {} }}", inner.collect::<Vec<_>>().join(", "))
        }
        Value::Number(n) => match n.as_f64() {
            Some(whole) if whole.fract() == 0.0 && whole.abs() < 1e15 => (whole as i64).to_string(),
            _ => n.to_string(),
        },
        value => value.to_string(),
    }
}

/// What was meant by the key at `path`.
fn near(path: &[&str]) -> String {
    let known: Vec<String> = match path {
        [_] => ORDER.map(String::from).to_vec(),
        [part, _] => known_in(part),
        _ => Vec::new(),
    };
    let known: Vec<&str> = known.iter().map(String::as_str).collect();
    let near = crate::suggest::suggestions(path[path.len() - 1], &known);
    near.first()
        .map_or_else(String::new, |k| format!("; did you mean \"{k}\"?"))
}

/// The keys of `part`, from what an unknown one is told.
fn known_in(part: &str) -> Vec<String> {
    let wrong = serde_json::json!({ part: { "?": 0 } });
    let e = ponko_base::floats::read::<ProjectFile>(&wrong)
        .err()
        .map(|e| e.to_string());
    let e = e.unwrap_or_default();
    e.split('`').skip(3).step_by(2).map(String::from).collect()
}

/// What is wrong with the setting at `path`, with its line.
pub(crate) fn at(text: &str, path: &[&str], why: &str) -> String {
    format!(
        "line {}: \"{}\": {why}",
        line_of(text, path).unwrap_or(1),
        path.join(".")
    )
}

/// The line, from 1, that the key at `path` is on.
fn line_of(text: &str, path: &[&str]) -> Option<usize> {
    let bytes = text.as_bytes();
    // The key each open object is at; nothing for a list.
    let mut open: Vec<Option<&str>> = Vec::new();
    let (mut at, mut line) = (0, 1);
    while at < bytes.len() {
        match bytes[at] {
            b'\n' => line += 1,
            b'{' | b'[' => open.push(None),
            b'}' | b']' => drop(open.pop()),
            b'"' => {
                let start = at + 1;
                at = start;
                while at < bytes.len() && bytes[at] != b'"' {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
                let key = text.get(start..at)?;
                if text.get(at + 1..)?.trim_start().starts_with(':') {
                    *open.last_mut()? = Some(key);
                    if open.len() == path.len() && open.iter().zip(path).all(|(a, b)| *a == Some(b)) {
                        return Some(line);
                    }
                }
            }
            _ => {}
        }
        at += 1;
    }
    None
}

impl ProjectQuality {
    /// The one for the machine the game runs on.
    #[cfg(feature = "3d")]
    pub(crate) fn here(&self) -> Option<QualityLevel> {
        if cfg!(target_arch = "wasm32") {
            self.web
        } else if cfg!(any(target_os = "android", target_os = "ios")) {
            self.phone
        } else {
            self.desktop
        }
    }
}

#[cfg(feature = "3d")]
impl From<QualityLevel> for crate::three::GraphicsQuality {
    fn from(level: QualityLevel) -> Self {
        match level {
            QualityLevel::Minimal => Self::Minimal,
            QualityLevel::Low => Self::Low,
            QualityLevel::Medium => Self::Medium,
            QualityLevel::High => Self::High,
            QualityLevel::Ultra => Self::Ultra,
        }
    }
}

/// The project of a running game ([`Ctx::project`](crate::ctx::Ctx::project)).
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct RunningProject {
    /// What the file says.
    pub file: ProjectFile,
    /// The file's name among the assets, `project.json`.
    pub name: String,
    /// What is wrong in the file or in one it names. Those settings are as if
    /// they weren't there.
    pub problems: Vec<String>,
    /// Settings that code gave another value after
    /// [`Game::from_project`](crate::game::Game::from_project), such as
    /// `("physics.gravity", [0.0, 100.0])`.
    pub set_in_code: Vec<(String, Value)>,
}

/// A game's project file, for [`Game::from_project`](crate::game::Game::from_project):
/// made by [`project!`](crate::project!), or read when the game starts with
/// [`Project::read`].
#[derive(Debug, Clone)]
pub struct Project {
    /// The file as it was when the game was built.
    built_in: Option<&'static str>,
    /// Its name among the assets.
    name: String,
    /// The crate's, for a game without a title.
    game: String,
    version: Option<String>,
}

impl Project {
    /// What [`project!`](crate::project!) makes.
    #[doc(hidden)]
    #[must_use]
    pub fn built_in(text: &'static str, path: &str, game: &str, version: &str) -> Self {
        Self {
            built_in: Some(text),
            name: path.strip_prefix("assets/").unwrap_or(path).to_string(),
            game: game.to_string(),
            version: Some(version.to_string()),
        }
    }

    /// The project file `name` among the assets, usually `project.json`, that
    /// isn't in the program. Most games use [`project!`](crate::project!):
    /// it also works on the web, where a file can't be read before the window
    /// is there.
    ///
    /// # Errors
    /// [`ErrorKind::NotFound`] if there is none.
    ///
    /// ```
    /// use ponko::project::Project;
    /// assert!(Project::read("no/project.json").is_err());
    /// ```
    pub fn read(name: &str) -> Result<Self, Error> {
        if on_disk(name).is_none() {
            return Err(Error::new(ErrorKind::NotFound, format!("no {name} in assets/")).with_path(name));
        }
        Ok(Self {
            built_in: None,
            name: name.to_string(),
            game: "Ponko".into(),
            version: None,
        })
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn game(&self) -> &str {
        &self.game
    }

    pub(crate) fn version(&self) -> Option<&str> {
        self.version.as_deref()
    }

    /// What the file says, its text, and what is wrong with it. One among the
    /// assets counts more than the one in the program, unless it can't be read.
    pub(crate) fn load(&self) -> (ProjectFile, String, Vec<String>) {
        let mut wrong = Vec::new();
        let texts = [on_disk(&self.name), self.built_in.map(String::from)];
        for text in texts.into_iter().flatten() {
            match ProjectFile::parse(&text) {
                Ok((file, problems)) => {
                    wrong.extend(problems);
                    return (file, text, wrong);
                }
                Err(e) => {
                    let why = e.to_string();
                    if !wrong.contains(&why) {
                        wrong.push(why);
                    }
                }
            }
        }
        (ProjectFile::default(), String::new(), wrong)
    }
}

/// The text of the file `name` in an asset folder or the game's pack. The
/// packs are opened just for this: `Game::pack_limits` comes later.
#[cfg(not(target_arch = "wasm32"))]
fn on_disk(name: &str) -> Option<String> {
    if let Ok(path) = crate::assets::resolve(name) {
        return crate::assets::read_to_string(&path).ok();
    }
    use crate::assets::AssetSource;
    let packs = crate::assets::pack::discover(&crate::assets::asset_roots());
    let bytes = packs.iter().find_map(|pack| pack.read(name).ok())?;
    String::from_utf8(bytes).ok()
}

#[cfg(target_arch = "wasm32")]
fn on_disk(_: &str) -> Option<String> {
    None
}

/// The game's project file, `assets/project.json`, for
/// [`Game::from_project`](crate::game::Game::from_project). Another one goes by its
/// path from `Cargo.toml`: `project!("assets/demo/project.json")`.
///
/// The program has the file inside, for the web and in case it is lost. One
/// beside the program, or in its asset pack, counts more: changing that needs
/// no build.
///
/// ```no_run
/// use ponko::prelude::*;
/// Game::from_project(ponko::project!("assets/coin_dash/project.json")).run();
/// ```
#[macro_export]
macro_rules! project {
    () => {
        $crate::project!("assets/project.json")
    };
    ($path:literal) => {
        $crate::project::Project::built_in(
            include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/", $path)),
            $path,
            env!("CARGO_PKG_NAME"),
            env!("CARGO_PKG_VERSION"),
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: &str = r#"{
  "format": "ponko-project",
  "version": 1,
  "title": "Crab Cove",
  "id": "com.example.crab-cove",
  "icon": "icon.png",
  "start": "levels/beach.json",
  "window": {
    "pixel_art": [320, 180],
    "size": [1280, 720]
  },
  "physics": {
    "apart": [["enemy", "enemy"]],
    "gravity": [0, 980],
    "layers": ["player", "enemy", "wall"]
  },
  "languages": ["en", "de"],
  "package": {
    "files": ["LICENSE", { "from": "docs/a.txt", "to": "README.txt" }],
    "pack": { "exclude": ["**/*.psd"] }
  }
}
"#;

    #[test]
    fn a_file_is_written_as_it_was_read() {
        let (project, problems) = ProjectFile::parse(WHOLE).unwrap();
        assert_eq!(problems, Vec::<String>::new());
        assert_eq!(project.physics.gravity, Some(Gravity::Flat(Vec2::new(0.0, 980.0))));
        assert_eq!(project.to_text(), WHOLE);
    }

    #[test]
    fn wrong_values_name_their_line_and_unknown_keys_stay() {
        let text = r#"{ "format": "ponko-project", "version": 1,
            "titel": "Crab \"Cove\"",
            "window": { "size": [1280, 720],
                "fullscren": true,
                "vsync": "no" },
            "start": 5 }"#;
        let (project, problems) = ProjectFile::parse(text).unwrap();
        assert_eq!(project.window.size, Some(UVec2::new(1280, 720)), "the rest counts");
        assert_eq!(problems.len(), 4, "{problems:?}");
        let says = |a: &str, b: &str| {
            let found = problems.iter().any(|p| p.starts_with(a) && p.contains(b));
            assert!(found, "{a} {b}: {problems:?}");
        };
        says("line 2: \"titel\"", "did you mean \"title\"?");
        says("line 4: \"window.fullscren\"", "did you mean \"fullscreen\"?");
        says("line 5: \"window.vsync\"", "expected a boolean");
        says("line 6: \"start\"", "expected a string");
        let again = project.to_text();
        assert!(
            again.contains("\"fullscren\": true") && again.contains("\"titel\": "),
            "{again}"
        );
    }

    #[test]
    fn what_isnt_a_project_says_so() {
        let kind = |text: &str| ProjectFile::parse(text).unwrap_err().to_string();
        assert!(kind(r#"{ "format": "ponko-world" }"#).contains("ponko-world"));
        assert!(kind(r#"{ "format": "ponko-project", "version": 9 }"#).contains("version 9"));
    }

    #[test]
    fn the_order_lists_every_key() {
        let error = serde_json::from_value::<ProjectFile>(serde_json::json!({ "?": 0 })).unwrap_err();
        let error = error.to_string();
        let known: Vec<&str> = error.split('`').skip(3).step_by(2).collect();
        assert_eq!(known, ORDER);
    }
}
