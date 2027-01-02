//! What the game's assets are meant to be: `import.json`, a file beside them.
//!
//! ```
//! use ponko::prelude::*;
//!
//! fn setup(ctx: &mut Ctx) {
//!     // Sharp and standing on its feet, because `import.json` says so.
//!     let hero = ctx.gfx.load_texture("hero.png");
//!     ctx.world.spawn((d2::Transform::default(), Sprite::new(hero)));
//! }
//! ```
//!
//! See [Import settings](https://ponko.dev/guide/import.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
//!
//! An image is sharp and stands on its feet, a model is too big by a
//! hundred, a song loops from its second bar. All of that is said once, in a
//! file `import.json` in the folder of the asset, and holds wherever the
//! game loads the asset by name: with
//! [`load_texture`](crate::gfx::Graphics::load_texture),
//! [`load_sound`](crate::audio::Audio::load_sound) and `load_mesh`, from a
//! level, in an [asset group](crate::assets::AssetGroup) and in the packaged
//! game. The asset itself is never changed, so exporting it again keeps what
//! was said. An asset nothing is said of is used as it is.
//!
//! ```json
//! {
//!   "format": "ponko-import",
//!   "version": 1,
//!   "files": {
//!     "*.png": { "filter": "nearest" },
//!     "hero.png": { "pivot": [0.5, 1.0], "scale": 0.5 },
//!     "crate.glb": { "scale": 0.01, "up": "z", "collider": "box" },
//!     "theme.ogg": { "loop": [1.5, 32.0], "volume": 0.6, "stream": true }
//!   }
//! }
//! ```
//!
//! The names are the files of the folder. One with a `*` is a rule for all
//! that match: `*` stands for any part of a name and `**` for folders too,
//! so `**/*.png` is every image in the folder and those below it. A rule of
//! a nearer folder counts more than one from further up, a longer pattern
//! more than a shorter one, and the file's own name most. What they say is
//! put together: a file can take its filter from a rule and its point from
//! its name.

#![deny(missing_docs)]

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::assets::SharedSources;
use crate::error::{Error, ErrorKind};
use crate::hot_reload::{Asset, SharedWatcher};

mod clips;
mod images;
mod reload;

pub(crate) use clips::ClipFiles;

/// The file of every folder.
pub const FILE: &str = "import.json";
/// Its `"format"`.
pub const FORMAT: &str = "ponko-import";
/// Its `"version"`.
pub const VERSION: u32 = 1;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Folder {
    format: String,
    version: u32,
    /// By the names of the files, and patterns. Each is read when a file it
    /// is for is loaded, so that a mistake in one leaves the others.
    #[serde(default)]
    files: BTreeMap<String, Value>,
}

/// What can be said of an image.
#[derive(Deserialize, Default, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct ImageSettings {
    filter: Option<Filter>,
    /// What is past its edge is its other side, for a material that moves it.
    repeat: Option<bool>,
    /// The point it hangs from, in shares of its size (or of a frame's).
    pivot: Option<[f32; 2]>,
    /// How large one of its pixels is, in world units.
    scale: Option<f32>,
    /// How much of each side stays as it is when it is stretched, in pixels.
    corners: Option<f32>,
    /// The longest side it is kept at on the GPU.
    limit: Option<u32>,
    sheet: Option<Sheet>,
}

#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Filter {
    /// Sharp pixels.
    Nearest,
    Linear,
}

/// How an image is cut into frames, and which of them are clips. An Aseprite
/// file has both itself: only the events of its tags are said here.
#[derive(Deserialize, Default, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct Sheet {
    /// The size of a frame.
    frame: Option<[u32; 2]>,
    /// The pixels between two frames.
    gap: Option<u32>,
    /// The pixels around all of them.
    edge: Option<u32>,
    #[serde(default)]
    clips: BTreeMap<String, ClipSettings>,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct ClipSettings {
    /// Counted from 0, row by row.
    #[serde(default)]
    frames: Vec<u32>,
    #[serde(default)]
    fps: Option<f32>,
    /// Holds its last frame instead of starting over.
    #[serde(default)]
    once: bool,
    /// By the frame of the clip, counted from 0, at which each happens.
    #[serde(default)]
    events: BTreeMap<u32, String>,
}

/// What can be said of a sound. Times are in seconds of the file.
#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct SoundSettings {
    /// Times the volume it is played at.
    pub volume: Option<f32>,
    /// How far its speed differs each time it is played: 0.1 is up to a
    /// tenth slower or faster.
    pub vary: Option<f32>,
    /// Where it goes back to when it loops, and where from.
    #[serde(rename = "loop")]
    pub loops: Option<[f64; 2]>,
    /// The part of the file that is used.
    pub trim: Option<[f64; 2]>,
    /// Read while it plays instead of all at once.
    pub stream: Option<bool>,
}

/// What can be said of a model.
#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct ModelSettings {
    /// How large one of its units is, in the world's.
    pub scale: Option<f32>,
    /// The direction that is up in the file.
    pub up: Option<Up>,
    /// What bodies touch of it.
    pub collider: Option<Shape>,
    /// How far the wind moves it (`MaterialDesc::sway` of its materials).
    pub sway: Option<f32>,
    /// How much light comes through its leaves (`MaterialDesc::light_through`
    /// of the materials that are cut out or seen from both sides).
    pub light_through: Option<f32>,
    #[serde(default)]
    pub clips: BTreeMap<String, ModelClip>,
}

/// An axis of a file.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
pub(crate) enum Up {
    #[serde(rename = "x")]
    X,
    #[serde(rename = "y")]
    Y,
    #[serde(rename = "z")]
    Z,
    #[serde(rename = "-x")]
    DownX,
    #[serde(rename = "-y")]
    DownY,
    #[serde(rename = "-z")]
    DownZ,
}

/// The collider of a whole model.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Shape {
    Box,
    Capsule,
    Cylinder,
    /// A capsule as wide as it is at the ground: a tree, to go under its
    /// leaves.
    Trunk,
    /// The smallest shape without dents around it.
    Hull,
    /// Its triangles.
    Mesh,
}

/// What can be said of a clip of a model. Times are in seconds.
#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct ModelClip {
    /// The clip of the file it is cut out of; none if it is one itself.
    pub from: Option<String>,
    /// Where it starts in that one.
    pub start: Option<f32>,
    pub end: Option<f32>,
    /// Holds its last pose instead of starting over.
    #[serde(default)]
    pub once: bool,
    /// By the time in the clip at which each happens, in seconds.
    #[serde(default)]
    pub events: BTreeMap<String, String>,
}

/// The settings of the folders that were looked at so far.
#[derive(Clone, Default)]
pub(crate) struct Imports(Rc<RefCell<HashMap<String, Option<Rc<Folder>>>>>);

/// The name of the settings file that says how asset `name` is used.
pub(crate) fn file_of(name: &str) -> String {
    let folder = name.rfind('/').map_or("", |at| &name[..=at]);
    format!("{folder}{FILE}")
}

/// Whether what `file`, an `import.json`, says can be about asset `name`.
pub(crate) fn is_about(file: &str, name: &str) -> bool {
    file.strip_suffix(FILE).is_some_and(|folder| name.starts_with(folder))
}

/// The settings files asset `name` is looked for in, the furthest first.
fn files_of(name: &str) -> Vec<String> {
    let mut files = Vec::new();
    // A path outside of the assets has only the file beside it.
    if !name.starts_with('/') && !name.contains(':') && !name.contains("..") {
        files.push(FILE.to_string());
        files.extend(name.match_indices('/').map(|(at, _)| format!("{}{FILE}", &name[..=at])));
    } else {
        files.push(file_of(name));
    }
    files
}

/// Whether `path` matches `pattern`: `*` within a folder name, `**`
/// across folders (the cooker's matching).
pub(crate) fn glob(pattern: &[u8], path: &[u8]) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        Some((b'*', rest)) => {
            let (across, rest) = match rest.split_first() {
                Some((b'*', rest)) => (true, rest),
                _ => (false, rest),
            };
            // `**/` also matches no folder: `**/*.psd` takes `art.psd` too.
            if across
                && let Some(after) = rest.strip_prefix(b"/")
                && glob(after, path)
            {
                return true;
            }
            (0..=path.len())
                .take_while(|&i| across || i == 0 || path[i - 1] != b'/')
                .any(|i| glob(rest, &path[i..]))
        }
        Some((c, rest)) => path.first() == Some(c) && glob(rest, &path[1..]),
    }
}

/// Puts what `from` says over what `into` says, inside of objects too.
fn lay_over(into: &mut Map<String, Value>, from: &Map<String, Value>) {
    for (key, value) in from {
        match (into.get_mut(key), value) {
            (Some(Value::Object(was)), Value::Object(now)) => lay_over(was, now),
            _ => {
                into.insert(key.clone(), value.clone());
            }
        }
    }
}

/// One entry that is about an asset.
struct Said {
    file: String,
    /// Its name or pattern.
    key: String,
    says: Value,
}

/// Reads a settings file, if there is one of that name.
type Open<'a> = dyn FnMut(&str) -> Result<Option<Rc<Folder>>, Error> + 'a;

/// The entries about asset `name`, what counts most last, given what `open`
/// finds in each settings file.
fn entries(name: &str, open: &mut Open) -> Result<Vec<Said>, Error> {
    // What is said of a model is said of each object in it.
    let name = crate::assets::parts::file(name);
    let mut rules = Vec::new();
    let mut own = Vec::new();
    for file in files_of(name) {
        let Some(folder) = open(&file)? else {
            continue;
        };
        let below = &name[file.len() - FILE.len()..];
        let said = |key: &String, says: &Value| Said {
            file: file.clone(),
            key: key.clone(),
            says: says.clone(),
        };
        let mut found: Vec<_> = folder
            .files
            .iter()
            .filter(|(key, _)| key.contains('*') && glob(key.as_bytes(), below.as_bytes()))
            .map(|(key, says)| said(key, says))
            .collect();
        found.sort_by_key(|s| s.key.len());
        rules.append(&mut found);
        own.extend(folder.files.get_key_value(below).map(|(key, says)| said(key, says)));
    }
    rules.append(&mut own);
    Ok(rules)
}

fn together(said: &[Said]) -> Result<Map<String, Value>, Error> {
    let mut all = Map::new();
    for s in said {
        match &s.says {
            Value::Object(says) => lay_over(&mut all, says),
            _ => return Err(s.wrong("it must be an object, as in { \"scale\": 0.5 }")),
        }
    }
    Ok(all)
}

impl Said {
    fn wrong(&self, why: impl std::fmt::Display) -> Error {
        Error::new(ErrorKind::Json, format!("{}: \"{}\": {why}", self.file, self.key)).with_path(self.file.clone())
    }
}

/// What the settings files say of asset `name`, all of it together, as JSON:
/// for tools. `read` gives the text of a settings file, by its name in the
/// assets, or `None` if there is none.
///
/// ```
/// let read = |file: &str| {
///     (file == "import.json").then(|| {
///         r#"{ "format": "ponko-import", "version": 1, "files": {
///             "**/*.png": { "filter": "nearest", "scale": 2.0 },
///             "art/hero.png": { "scale": 0.5 }
///         } }"#
///         .to_string()
///     })
/// };
/// let said = ponko::import::settings_of("art/hero.png", read).unwrap();
/// assert_eq!(said["filter"], "nearest");
/// assert_eq!(said["scale"], 0.5);
/// ```
///
/// # Errors
///
/// [`ErrorKind::Json`] for a settings file that isn't one.
pub fn settings_of(name: &str, mut read: impl FnMut(&str) -> Option<String>) -> Result<Map<String, Value>, Error> {
    let said = entries(name, &mut |file| {
        read(file).map(|text| parse(&text, file).map(Rc::new)).transpose()
    })?;
    together(&said)
}

/// Checks what is said of asset `name`, as loading it does: that every
/// setting is one its kind of file has, with a value it can take.
///
/// ```
/// let said = serde_json::json!({ "filter": "nearest", "volume": 1.0 });
/// let e = ponko::import::check("hero.png", &said).unwrap_err();
/// assert!(e.contains("volume"), "{e}");
/// ```
///
/// # Errors
///
/// What is wrong, for people.
pub fn check(name: &str, said: &Value) -> Result<(), String> {
    let ending = name.rsplit_once('.').map_or("", |(_, e)| e).to_ascii_lowercase();
    let wrong = |e: serde_json::Error| e.to_string();
    match ending.as_str() {
        "glb" | "gltf" => ponko_base::floats::read::<ModelSettings>(said).map_err(wrong)?.check(),
        "ogg" | "wav" | "mp3" | "flac" => ponko_base::floats::read::<SoundSettings>(said).map_err(wrong)?.check(),
        _ => ponko_base::floats::read::<ImageSettings>(said).map_err(wrong)?.check(),
    }
}

/// Settings of one kind of file.
trait Settings: DeserializeOwned + Default {
    /// What is wrong with the values, which each have the right type.
    fn check(&self) -> Result<(), String>;
}

/// Whether `value` is a number above 0 that a size can be times.
fn is_size(what: &str, value: Option<f32>) -> Result<(), String> {
    match value {
        Some(v) if !(v.is_finite() && v > 0.0) => Err(format!("\"{what}\" is {v}: it must be above 0")),
        _ => Ok(()),
    }
}

impl Settings for ImageSettings {
    fn check(&self) -> Result<(), String> {
        is_size("scale", self.scale)?;
        if self.limit == Some(0) {
            return Err("\"limit\" is 0: it must be at least 1".into());
        }
        if self.corners.is_some_and(|c| !(c.is_finite() && c >= 0.0)) {
            return Err("\"corners\" can't be below 0".into());
        }
        Ok(())
    }
}

impl Settings for SoundSettings {
    fn check(&self) -> Result<(), String> {
        if self.volume.is_some_and(|v| !(v.is_finite() && v >= 0.0)) {
            return Err("\"volume\" can't be below 0".into());
        }
        if self.vary.is_some_and(|v| !(0.0..1.0).contains(&v)) {
            return Err("\"vary\" must be from 0 to below 1".into());
        }
        for (what, part) in [("loop", self.loops), ("trim", self.trim)] {
            if part.is_some_and(|[start, end]| !(start >= 0.0 && end > start && end.is_finite())) {
                return Err(format!(
                    "\"{what}\" must be where it starts and, after that, where it ends"
                ));
            }
        }
        Ok(())
    }
}

impl Settings for ModelSettings {
    fn check(&self) -> Result<(), String> {
        is_size("scale", self.scale)?;
        for (what, value, most) in [("sway", self.sway, 4.0), ("light_through", self.light_through, 1.0)] {
            if let Some(v) = value.filter(|v| !(0.0..=most).contains(v)) {
                return Err(format!("\"{what}\" is {v}: it must be from 0 to {most}"));
            }
        }
        for (name, clip) in &self.clips {
            let start = clip.start.unwrap_or(0.0);
            if !start.is_finite() || start < 0.0 || clip.end.is_some_and(|end| !(end > start && end.is_finite())) {
                return Err(format!("the clip \"{name}\" must end after it starts"));
            }
            if clip.from.is_none() && (clip.start.is_some() || clip.end.is_some()) {
                return Err(format!(
                    "the clip \"{name}\" has a start or an end, and doesn't say \"from\" which clip it is cut"
                ));
            }
            for at in clip.events.keys() {
                if !at.parse::<f32>().is_ok_and(|at| at.is_finite() && at >= 0.0) {
                    return Err(format!(
                        "the clip \"{name}\" has an event at \"{at}\", which is no time in seconds"
                    ));
                }
            }
        }
        Ok(())
    }
}

impl Imports {
    /// What is said of asset `name`, if anything is.
    fn said<T: Settings>(&self, sources: &SharedSources, watcher: &SharedWatcher, name: &str) -> Result<T, Error> {
        let said = entries(name, &mut |file| self.folder(sources, watcher, file))?;
        if said.is_empty() {
            return Ok(T::default());
        }
        let all = Value::Object(together(&said)?);
        let read = |value: &Value| -> Result<T, String> {
            let settings = ponko_base::floats::read::<T>(value).map_err(|e| e.to_string())?;
            settings.check()?;
            Ok(settings)
        };
        read(&all).map_err(|why| {
            // Where the mistake is: in the last entry that is wrong itself.
            let by = said.iter().rev().find(|s| read(&s.says).is_err());
            by.or(said.last()).expect("something is said").wrong(why)
        })
    }

    pub(crate) fn image(
        &self,
        sources: &SharedSources,
        watcher: &SharedWatcher,
        name: &str,
    ) -> Result<ImageSettings, Error> {
        self.said(sources, watcher, name)
    }

    pub(crate) fn sound(
        &self,
        sources: &SharedSources,
        watcher: &SharedWatcher,
        name: &str,
    ) -> Result<SoundSettings, Error> {
        self.said(sources, watcher, name)
    }

    /// Shared, as models are read on other threads.
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    pub(crate) fn model(
        &self,
        sources: &SharedSources,
        watcher: &SharedWatcher,
        name: &str,
    ) -> Result<Arc<ModelSettings>, Error> {
        self.said(sources, watcher, name).map(Arc::new)
    }

    fn folder(
        &self,
        sources: &SharedSources,
        watcher: &SharedWatcher,
        file: &str,
    ) -> Result<Option<Rc<Folder>>, Error> {
        if let Some(known) = self.0.borrow().get(file) {
            return Ok(known.clone());
        }
        // Watched before it is read: once it is mended it is read again.
        if let Some(place) = crate::assets::place_of(sources, file) {
            watcher.watch(file, place, Asset::Import);
        }
        let folder = read(sources, file)?.map(Rc::new);
        self.0.borrow_mut().insert(file.to_string(), folder.clone());
        Ok(folder)
    }
}

/// The settings in `file`, if it is there.
fn read(sources: &SharedSources, file: &str) -> Result<Option<Folder>, Error> {
    match sources.find(file) {
        Ok(found) => parse(&found.into_text(file)?, file).map(Some),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn parse(text: &str, file: &str) -> Result<Folder, Error> {
    let folder: Folder =
        serde_json::from_str(text).map_err(|e| crate::error::json_syntax(text, &e).context(file).with_path(file))?;
    if folder.format != FORMAT || folder.version != VERSION {
        return Err(Error::new(
            ErrorKind::Json,
            format!("{file}: its \"format\" must be \"{FORMAT}\" and its \"version\" {VERSION}"),
        )
        .with_path(file));
    }
    Ok(folder)
}
