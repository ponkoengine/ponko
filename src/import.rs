//! `import.json`: how the files of a folder are meant to be used, kept beside
//! them. An image is a sheet of frames with these clips, say. The game reads
//! it when it loads a file by name; a file it says nothing about is used as
//! it is.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use serde::Deserialize;
use serde_json::Value;

use crate::assets::SharedSources;
use crate::error::{Error, ErrorKind};
use crate::hot_reload::{Asset, SharedWatcher};
use crate::sheet::{Clip, ClipSet, Images, SpriteClips, SpriteSheet, Step, time_at};
use crate::texture::Texture;

/// The file of every folder.
const FILE: &str = "import.json";
const FORMAT: &str = "ponko-import";
const VERSION: u32 = 1;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Folder {
    format: String,
    version: u32,
    /// By the names of the files. Each is read when its file is loaded, so
    /// that a mistake in one leaves the others.
    #[serde(default)]
    files: BTreeMap<String, Value>,
}

/// What is said of one file.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Settings {
    sheet: Option<Sheet>,
}

/// How an image is cut into frames, and which of them are clips. An Aseprite
/// file has both itself: only the events of its tags are said here.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct Sheet {
    /// The size of a frame.
    frame: Option<[u32; 2]>,
    #[serde(default, deserialize_with = "in_order")]
    clips: Vec<(String, ClipSettings)>,
}

#[derive(Deserialize)]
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

/// The speed of a clip that says none.
const FPS: f32 = 10.0;

/// An object as a list, in the order of the file.
fn in_order<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(from: D) -> Result<Vec<(String, T)>, D::Error> {
    struct Visit<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Visit<T> {
        type Value = Vec<(String, T)>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an object")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while let Some(entry) = map.next_entry()? {
                out.push(entry);
            }
            Ok(out)
        }
    }
    from.deserialize_map(Visit(std::marker::PhantomData))
}

/// The settings of the folders that were looked at so far.
#[derive(Clone, Default)]
pub(crate) struct Imports(Rc<RefCell<HashMap<String, Option<Rc<Folder>>>>>);

/// The name of the settings file that says how asset `name` is used.
pub(crate) fn file_of(name: &str) -> String {
    let folder = name.rfind('/').map_or("", |at| &name[..=at]);
    format!("{folder}{FILE}")
}

impl Imports {
    /// What is said of asset `name`; nothing if there is no such file.
    fn settings(&self, sources: &SharedSources, watcher: &SharedWatcher, name: &str) -> Result<Settings, Error> {
        let file = file_of(name);
        let known = self.0.borrow().get(&file).cloned();
        let folder = match known {
            Some(folder) => folder,
            None => {
                let folder = read(sources, &file)?.map(Rc::new);
                if let Some(place) = crate::assets::place_of(sources, &file) {
                    watcher.watch(&file, place, Asset::Import);
                }
                self.0.borrow_mut().insert(file.clone(), folder.clone());
                folder
            }
        };
        let of = name.rsplit('/').next().unwrap_or(name);
        let Some(said) = folder.as_ref().and_then(|f| f.files.get(of)) else {
            return Ok(Settings::default());
        };
        Settings::deserialize(said).map_err(|e| Error::new(ErrorKind::Json, format!("\"{of}\": {e}")).with_path(file))
    }

    /// Has `file` read again when it is needed next.
    pub(crate) fn forget(&self, file: &str) {
        self.0.borrow_mut().remove(file);
    }
}

/// The settings in `file`, if it is there.
fn read(sources: &SharedSources, file: &str) -> Result<Option<Folder>, Error> {
    let text = match sources.find(file) {
        Ok(found) => found.into_text(file)?,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let wrong = |why: String| Error::new(ErrorKind::Json, why).with_path(file);
    let folder: Folder = serde_json::from_str(&text).map_err(|e| crate::error::json_syntax(&text, &e).with_path(file))?;
    if folder.format != FORMAT || folder.version != VERSION {
        return Err(wrong(format!(
            "its \"format\" must be \"{FORMAT}\" and its \"version\" {VERSION}"
        )));
    }
    Ok(Some(folder))
}

impl Sheet {
    /// The clips of an image of this sheet.
    fn of_image(self, texture: Texture, name: &str) -> Result<ClipSet, Error> {
        let wrong = |why: String| Error::new(ErrorKind::Decode, format!("{name}: {why}")).with_path(file_of(name));
        let Some([width, height]) = self.frame else {
            return Err(wrong(
                "the \"sheet\" needs the size of a \"frame\", as in [16, 16]".into(),
            ));
        };
        if width == 0 || height == 0 || width > texture.width() || height > texture.height() {
            return Err(wrong(format!(
                "frames of {width} x {height} don't fit an image of {} x {}",
                texture.width(),
                texture.height()
            )));
        }
        let mut set = ClipSet {
            file: Some(name.into()),
            ..ClipSet::new(Images::Sheet(SpriteSheet::new(texture, width, height)))
        };
        for (clip, said) in self.clips {
            let time = time_at(said.fps.unwrap_or(FPS));
            let steps = said.frames.into_iter().map(|frame| Step { frame, time });
            let mut made = Clip::new(&clip, steps, None);
            if said.once {
                made.stops = Some(made.steps.len() as u32);
            }
            set.clips.push(made);
            for (step, event) in said.events {
                set.add_event(&clip, step, &event);
            }
        }
        Ok(set)
    }
}

/// Whether file `name` has its own frames and tags.
fn is_aseprite(name: &str) -> bool {
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
    ["aseprite", "ase", "json"]
        .iter()
        .any(|e| ending.eq_ignore_ascii_case(e))
}

/// The clips loaded from files so far, by file and layer. The world has them
/// too: that is where a level finds what it names.
#[derive(Clone, Default)]
pub(crate) struct ClipFiles(std::sync::Arc<std::sync::Mutex<Known>>);

type Known = HashMap<(String, Option<String>), SpriteClips>;

impl ClipFiles {
    fn known(&self) -> std::sync::MutexGuard<'_, Known> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn get(&self, file: &str, layer: Option<&str>) -> Option<SpriteClips> {
        self.known().get(&(file.to_string(), layer.map(Into::into))).cloned()
    }
}

/// # Named clips of a sprite
impl crate::gfx::Graphics {
    /// The clips of an image or an Aseprite file, for a
    /// [`SpriteAnimator`](crate::sheet::SpriteAnimator).
    ///
    /// How an image is cut and what its clips are is said in the file
    /// `import.json` beside it:
    ///
    /// ```json
    /// {
    ///   "format": "ponko-import",
    ///   "version": 1,
    ///   "files": {
    ///     "hero.png": {
    ///       "sheet": {
    ///         "frame": [16, 16],
    ///         "clips": {
    ///           "idle": { "frames": [0, 1], "fps": 3 },
    ///           "run": { "frames": [2, 3, 4, 5], "fps": 10, "events": { "3": "step" } },
    ///           "jump": { "frames": [6, 7], "fps": 8, "once": true }
    ///         }
    ///       }
    ///     }
    ///   }
    /// }
    /// ```
    ///
    /// An Aseprite file (`hero.aseprite`, or its `.json` export) has its
    /// tags as clips; `events` can be added to them the same way. With [hot
    /// reload](crate::game::Game::hot_reload) on, edits of either file show
    /// while the game runs.
    ///
    /// # Panics
    ///
    /// If [`try_load_sprite_clips`](Self::try_load_sprite_clips) returns an
    /// error.
    #[track_caller]
    pub fn load_sprite_clips(&mut self, path: &str) -> SpriteClips {
        use crate::error::OrPanic as _;
        self.try_load_sprite_clips(path).or_panic()
    }

    /// [`load_sprite_clips`](Self::load_sprite_clips) that returns what went
    /// wrong.
    ///
    /// # Errors
    ///
    /// If a file is missing or can't be read, or nothing says how the image
    /// is cut.
    pub fn try_load_sprite_clips(&mut self, path: &str) -> Result<SpriteClips, Error> {
        self.sprite_clips(path, None)
    }

    /// The clips of `path`, or of one layer of it.
    pub(crate) fn sprite_clips(&mut self, path: &str, layer: Option<&str>) -> Result<SpriteClips, Error> {
        if let Some(clips) = self.clip_files.get(path, layer).filter(|c| !c.set().stands_in) {
            return Ok(clips);
        }
        let set = self.read_clips(path, layer)?;
        Ok(self.keep_clips(path, layer, set))
    }

    /// Has `path` mean the clips in `set`, also where they are used already.
    fn keep_clips(&mut self, path: &str, layer: Option<&str>, set: ClipSet) -> SpriteClips {
        let key = (path.to_string(), layer.map(Into::into));
        let mut known = self.clip_files.known();
        if let Some(clips) = known.get(&key) {
            clips.replace(set);
            return clips.clone();
        }
        let clips = SpriteClips::of(set);
        known.insert(key, clips.clone());
        clips
    }

    fn read_clips(&mut self, path: &str, layer: Option<&str>) -> Result<ClipSet, Error> {
        let sheet = self.imports.settings(&self.asset_sources, &self.watcher, path)?.sheet;
        if is_aseprite(path) {
            let atlas = self.try_load_aseprite(path, layer.is_some())?;
            let mut set = SpriteClips::aseprite(&atlas, layer).set().clone();
            for (clip, said) in sheet.unwrap_or_default().clips {
                for (step, event) in said.events {
                    set.add_event(&clip, step, &event);
                }
            }
            return Ok(set);
        }
        let texture = self.try_load_texture(path)?;
        let Some(sheet) = sheet else {
            let why = format!(
                "{path} isn't cut into clips: {} says nothing of it. Say it there, or in the editor",
                file_of(path)
            );
            return Err(Error::new(ErrorKind::NotFound, why).with_path(path));
        };
        sheet.of_image(texture, path)
    }

    /// Reads the clips again that `file`, an `import.json`, says.
    pub(crate) fn reload_import(&mut self, file: &str) -> Result<(), Error> {
        self.imports.forget(file);
        self.reload_clips(|path| file_of(path) == file)
    }

    /// Reads the clips of the files again that are `these`. What can't be
    /// read stays as it was.
    pub(crate) fn reload_clips(&mut self, these: impl Fn(&str) -> bool) -> Result<(), Error> {
        let known: Vec<_> = self
            .clip_files
            .known()
            .keys()
            .filter(|(path, _)| these(path))
            .cloned()
            .collect();
        let mut wrong = None;
        for (path, layer) in known {
            match self.read_clips(&path, layer.as_deref()) {
                Ok(set) => drop(self.keep_clips(&path, layer.as_deref(), set)),
                Err(e) => wrong = Some(e),
            }
        }
        wrong.map_or(Ok(()), Err)
    }

    /// Has something stand for the clips of `path`: the whole image, or
    /// squares if it is missing too. Whether that is new.
    pub(crate) fn stand_in_clips(&mut self, path: &str, layer: Option<&str>) -> bool {
        if self.clip_files.get(path, layer).is_some() {
            return false;
        }
        let texture = if is_aseprite(path) {
            let squares = crate::material_load::squares_of(crate::material_load::COLOR);
            if let Some(place) = self.place_of(path) {
                self.watcher.watch(path, place, Asset::Clips);
            }
            self.create_texture(squares.width, squares.height, &squares.rgba)
        } else if let Ok(texture) = self.try_load_texture(path) {
            texture
        } else {
            self.stand_in_texture(path);
            match self.stand_ins.textures.get(path) {
                Some(texture) => *texture,
                None => return false,
            }
        };
        let whole = SpriteSheet::new(texture, texture.width(), texture.height());
        let set = ClipSet {
            file: Some(path.into()),
            layer: layer.map(Into::into),
            stands_in: true,
            ..ClipSet::new(Images::Sheet(whole))
        };
        self.keep_clips(path, layer, set);
        true
    }
}
