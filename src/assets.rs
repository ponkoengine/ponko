//! [`Assets`]: asset files, as `ctx.assets`.
//!
//! ```
//! use ponko::assets::MemorySource;
//! use ponko::prelude::*;
//!
//! #[derive(serde::Deserialize)]
//! struct Rules {
//!     speed: f32,
//! }
//!
//! Game::new("assets", 1, 1).run_headless_with(0, |ctx| {
//!     ctx.assets
//!         .add_source(MemorySource::new("built-in").with("rules.json", r#"{"speed": 30}"#));
//!     ctx.assets.load_resource::<Rules>(&mut ctx.world, "rules.json");
//!     assert_eq!(ctx.world.resource::<Rules>().speed, 30.0);
//! });
//! ```
//!
//! See [Asset sources](https://ponko.dev/guide/asset-sources.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
//!
//! **What lives here.** Where named assets are read from
//! ([`Assets::add_source`], [`AssetSource`], [`MemorySource`]), your own
//! asset types ([`Assets::load_with`]), data files that fill resources and
//! components and follow their files ([`Assets::load_resource`] and the
//! `load_*_json` calls), saving scenes and prefabs
//! ([`Ctx::save_scene`](crate::ctx::Ctx::save_scene), [`Ctx::save_prefab`](crate::ctx::Ctx::save_prefab)), and what hot reload
//! changed this frame ([`Assets::reloaded_files`],
//! [`Assets::reloaded_textures`]). Textures, fonts, meshes and shaders load
//! through `ctx.gfx` and sounds through `ctx.audio`; they read the same
//! sources and are watched by the same hot reload.
//! [`Ctx::load_scene`](crate::ctx::Ctx::load_scene) and
//! [`Ctx::spawn_prefab`](crate::ctx::Ctx::spawn_prefab) stay on `Ctx`: they
//! replace or extend the world, load through every service and reset
//! commands and physics.
//!
//! **When to call it.** Add sources first, in setup, before loading what
//! they hold. Load data files in setup too; with hot reload on they are
//! applied again when their files change, at the start of a frame. Ask for
//! the reloaded files from a frame or simulation system. Save from any
//! system.
//!
//! **What it needs.** No window, no GPU and no audio device. Files come
//! from the added sources, then the `assets/` folders on desktop (the
//! files fetched from `assets/index.json` in a browser); saving writes to
//! `assets/`, and in web builds only with the `editor` feature, which keeps
//! saved files in the browser's storage. The calls that read or
//! write entities and resources take the world (`&mut ctx.world`), so
//! `ctx.assets` borrows apart from it.
//!
//! # Finding and decoding
//!
//! Loading a named asset has three steps, kept apart here and in the
//! services that load:
//! 1. **Acquire** its bytes by name: from the [`AssetSource`]s a game added,
//!    in order, then from the default source (the `assets/` folders on
//!    desktop, the files fetched from `assets/index.json` in a browser).
//! 2. **Decode** them on the CPU (`decode_image`): no GPU, any thread.
//! 3. **Create** the GPU resource on the game thread (`Graphics::create_texture`).
#![deny(missing_docs)]

use crate::error::OrPanic as _;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ponko_ecs::{Entity, World};
use serde_json::{Value, json};

use crate::hot_reload::Asset;
use crate::reflect::WorldReflect;

pub(crate) mod group;
pub(crate) mod named;
pub(crate) mod pack;
pub(crate) mod parts;
mod shapes;
pub(crate) use ponko_base::sniff;

pub use crate::material_file::{MaterialBlend, MaterialFile, MaterialParam, ParamValue};
pub use group::{
    AssetGroup, DEFAULT_GROUP_FRAME_BUDGET_MS, GroupId, GroupProgress, GroupState, GroupStats, SliceLoader,
};
pub use pack::{PackLimits, PackSource};
#[cfg(all(target_arch = "wasm32", feature = "window"))]
pub(crate) use pack::{parse_header as parse_pack_header, set_web_pack};
pub use shapes::{BUILT_IN_MESHES, BUILT_IN_TEXTURES};

/// A place named assets can be read from, other than the `assets/` folder:
/// bytes embedded in the game, a pack file, a test fixture in memory.
///
/// Add one with [`Assets::add_source`].
/// Sources are asked in the order they were added, before the default
/// `assets/` search; a source that doesn't have a name says so with an
/// error of kind [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound), and the next one is
/// asked. Any other error stops the search and is reported.
///
/// [`MemorySource`] is a ready-made one.
///
/// # Names, caching and hot reload
///
/// Names are the same logical names the default source uses
/// (`"sprites/crab.png"`, `/`-separated), and scenes and prefabs refer to
/// assets by them. A loaded asset is cached by its source's
/// [`id`](Self::id) and its name, so the same name in two sources is two
/// assets, and loading a name again returns the first handle without
/// reading the source again. This holds for every kind of asset: textures,
/// fonts, data, scenes, prefabs, sounds, streamed music and (with the `3d`
/// feature) meshes, skeletons, animation clips, shaders, screen effects and
/// compute passes. Images a glTF file refers to are shared between models
/// by the source they were found in, so two sources with the same image
/// name give two images. Texture arrays, reflection probe images and
/// [`load_asset_with`](crate::assets::Assets::load_with) read their source on
/// every call (they aren't cached).
///
/// # In a browser
///
/// Added sources work the same in web builds: they are asked first, and
/// what they have is never fetched. The default source there is the files
/// listed in `assets/index.json`, fetched before setup.
///
/// # Hot reload
///
/// Only files found in the default source on desktop are watched and
/// reloaded when they change (textures, fonts, sounds, data, shaders,
/// effects, compute). Assets that came from an added source are loaded once
/// and never reloaded, whatever the source does later, so a source can keep
/// its bytes in memory without being polled. The same name found in `assets/`
/// before a source was added keeps being watched.
///
/// `read` runs on the game thread, inside the load call that needs it.
pub trait AssetSource: 'static {
    /// A short name for this source, unique among the sources added to a
    /// game: part of every cache key and error message.
    fn id(&self) -> &str;

    /// The bytes of asset `name`, or an error of kind
    /// [`NotFound`](crate::error::ErrorKind::NotFound) if this source doesn't
    /// have it.
    ///
    /// # Errors
    ///
    /// `NotFound` lets the next source try; any other error is reported to
    /// the caller of the load.
    fn read(&self, name: &str) -> Result<Vec<u8>, crate::error::Error>;

    /// Whether this source has asset `name`, without handing over its
    /// bytes. Used to tell which source a file a model refers to comes
    /// from, so it is shared with what was loaded from that source before
    /// instead of read again.
    ///
    /// The default reads it and checks the error is not
    /// [`NotFound`](crate::error::ErrorKind::NotFound); override it when that is
    /// cheaper to answer (an index lookup).
    fn contains(&self, name: &str) -> bool {
        !matches!(self.read(name), Err(e) if e.kind() == crate::error::ErrorKind::NotFound)
    }

    /// The size of asset `name` in bytes, if this source can tell without
    /// reading it; `None` if it can't (the default) or doesn't have it.
    /// [Asset groups](crate::assets::AssetGroup) use it to show progress in
    /// bytes before the files are read.
    ///
    /// ```
    /// use ponko::assets::{AssetSource, MemorySource};
    /// let source = MemorySource::new("embedded").with("a.txt", "hello");
    /// assert_eq!(source.size("a.txt"), Some(5));
    /// assert_eq!(source.size("b.txt"), None);
    /// ```
    fn size(&self, name: &str) -> Option<u64> {
        let _ = name;
        None
    }

    /// The names of all its assets, for
    /// [`Assets::files_under`](crate::assets::Assets::files_under). The
    /// default, none, is for sources that can't tell what they have (a
    /// server asked by name).
    ///
    /// ```
    /// use ponko::assets::{AssetSource, MemorySource};
    /// let source = MemorySource::new("embedded").with("a.txt", "hello");
    /// assert_eq!(source.names(), ["a.txt"]);
    /// ```
    fn names(&self) -> Vec<String> {
        Vec::new()
    }
}

/// An [`AssetSource`] holding its files in memory: assets embedded with
/// `include_bytes!`, generated at startup, or made up in a test.
///
/// ```
/// use ponko::assets::MemorySource;
/// # use ponko::prelude::*;
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let mut pixel = Vec::new();
///     image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 0, 0, 255]))
///         .write_to(&mut std::io::Cursor::new(&mut pixel), image::ImageFormat::Png)
///         .unwrap();
///     ctx.assets.add_source(MemorySource::new("embedded").with("red.png", pixel));
///     let red = ctx.gfx.load_texture("red.png");
///     assert_eq!((red.width(), red.height()), (1, 1));
/// });
/// ```
#[derive(Clone, Default)]
pub struct MemorySource {
    id: String,
    files: HashMap<String, Arc<[u8]>>,
}

impl MemorySource {
    /// An empty source called `id`.
    ///
    /// ```
    /// use ponko::assets::{AssetSource, MemorySource};
    /// let source = MemorySource::new("embedded");
    /// assert_eq!(source.id(), "embedded");
    /// assert!(!source.contains("a.txt")); // empty to begin with
    /// ```
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            files: HashMap::new(),
        }
    }

    /// Adds (or replaces) file `name`, builder style.
    ///
    /// ```
    /// use ponko::assets::{AssetSource, MemorySource};
    /// let source = MemorySource::new("embedded").with("a.txt", "hello").with("b.bin", vec![1, 2, 3]);
    /// assert_eq!(source.read("a.txt").unwrap(), b"hello");
    /// assert!(source.contains("b.bin"));
    /// ```
    #[must_use]
    pub fn with(mut self, name: impl Into<String>, bytes: impl Into<Vec<u8>>) -> Self {
        self.insert(name, bytes);
        self
    }

    /// Adds (or replaces) file `name`.
    ///
    /// ```
    /// use ponko::assets::{AssetSource, MemorySource};
    /// let mut source = MemorySource::new("embedded");
    /// source.insert("a.txt", "one");
    /// source.insert("a.txt", "two"); // replaces
    /// assert_eq!(source.read("a.txt").unwrap(), b"two");
    /// ```
    pub fn insert(&mut self, name: impl Into<String>, bytes: impl Into<Vec<u8>>) {
        self.files.insert(name.into(), bytes.into().into());
    }
}

impl AssetSource for MemorySource {
    fn id(&self) -> &str {
        &self.id
    }

    fn contains(&self, name: &str) -> bool {
        self.files.contains_key(name)
    }

    fn size(&self, name: &str) -> Option<u64> {
        self.files.get(name).map(|b| b.len() as u64)
    }

    fn names(&self) -> Vec<String> {
        self.files.keys().cloned().collect()
    }

    fn read(&self, name: &str) -> Result<Vec<u8>, crate::error::Error> {
        self.files.get(name).map(|b| b.to_vec()).ok_or_else(|| {
            crate::error::Error::new(
                crate::error::ErrorKind::NotFound,
                format!("\"{name}\" is not in memory source \"{}\"", self.id),
            )
        })
    }
}

/// Where a loaded asset came from; with its kind, the cache key.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Origin {
    /// The default source: the file [`resolve`] found (on the web, the
    /// fetched copy's name). The only kind hot reload watches.
    File(PathBuf),
    /// An added [`AssetSource`], by its id, and the logical name.
    Source { source: String, name: String },
}

impl Origin {
    /// `name` for error messages, with where it came from.
    pub(crate) fn describe(&self, name: &str) -> String {
        match self {
            Origin::File(_) => format!("\"{name}\""),
            Origin::Source { source, .. } => format!("\"{name}\" (from asset source \"{source}\")"),
        }
    }

    /// Replaces a listing name, retaining its capacity.
    #[cfg(feature = "3d")]
    pub(crate) fn display_into(&self, out: &mut String) {
        use std::fmt::Write;
        out.clear();
        match self {
            Origin::File(path) => {
                let _ = write!(out, "{}", path.display());
            }
            Origin::Source { source, name } => {
                let _ = write!(out, "{source}:{name}");
            }
        }
    }
}

/// What [`Sources::lookup`] found for a name.
pub(crate) enum Lookup<T> {
    /// The asset was loaded before: where it came from (3D files need it to
    /// find their skeleton and clips), and what it became.
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    Cached(Origin, T),
    /// Not loaded yet.
    Found(Found),
}

/// A named asset that was found: where, and its bytes if reading it was
/// how it was found (added sources).
pub(crate) struct Found {
    pub origin: Origin,
    bytes: Option<Vec<u8>>,
}

impl Found {
    /// The asset's bytes, reading the file now if it came from the default source.
    /// A failed read is [`ErrorKind::Io`](crate::error::ErrorKind::Io).
    pub(crate) fn into_bytes(self) -> Result<Vec<u8>, crate::error::Error> {
        match (self.bytes, &self.origin) {
            (Some(bytes), _) => Ok(bytes),
            (None, Origin::File(path)) => read(path).map_err(|e| {
                crate::error::Error::new(
                    crate::error::ErrorKind::Io,
                    format!("could not read {}: {e}", path.display()),
                )
            }),
            (None, Origin::Source { .. }) => unreachable!("sources hand over their bytes when found"),
        }
    }

    /// The asset as UTF-8 text; `name` is for messages and the error's path.
    /// Bytes that aren't UTF-8 are [`ErrorKind::Decode`](crate::error::ErrorKind::Decode).
    pub(crate) fn into_text(self, name: &str) -> Result<String, crate::error::Error> {
        let origin = self.origin.clone();
        let bytes = self.into_bytes().map_err(|e| e.with_path(name))?;
        String::from_utf8(bytes).map_err(|e| {
            let message = match &origin {
                Origin::File(path) => format!("{} is not UTF-8 text: {e}", path.display()),
                Origin::Source { .. } => format!("{} is not UTF-8 text: {e}", origin.describe(name)),
            };
            crate::error::Error::decode(name, message)
        })
    }
}

/// An added source: read on the game thread only, or (added with
/// [`Assets::add_background_source`]) by worker threads too.
pub(crate) enum Slot {
    Game(Box<dyn AssetSource>),
    Background(Arc<dyn AssetSource + Send + Sync>),
}

impl Slot {
    fn get(&self) -> &dyn AssetSource {
        match self {
            Slot::Game(source) => source.as_ref(),
            Slot::Background(source) => source.as_ref(),
        }
    }
}

/// The packs read after the loose files, as a worker can hold them.
#[derive(Clone)]
pub(crate) enum Packs {
    /// `assets.pack` beside the asset folders (the page's pack on the web).
    Default(&'static [PackSource]),
    /// Packs a test put in place of the default ones.
    #[cfg(test)]
    Owned(Arc<Vec<PackSource>>),
}

impl std::ops::Deref for Packs {
    type Target = [PackSource];
    fn deref(&self) -> &[PackSource] {
        match self {
            Packs::Default(packs) => packs,
            #[cfg(test)]
            Packs::Owned(packs) => packs,
        }
    }
}

/// The asset sources a game added, asked before the default one.
#[derive(Default)]
pub(crate) struct Sources {
    list: Vec<Slot>,
    /// The image limits sources have of their own, by source id (also for
    /// the packs, and for sources not added yet).
    limits: SourceLimits,
    /// The packs read after the loose files, in place of the default ones
    /// (`assets.pack` beside the asset folders): for tests.
    #[cfg(test)]
    packs: Option<Arc<Vec<PackSource>>>,
}

impl Sources {
    /// The packs read after the loose files: `assets.pack` beside the
    /// asset folders (the page's pack on the web).
    fn packs(&self) -> &[PackSource] {
        #[cfg(test)]
        if let Some(packs) = &self.packs {
            return packs;
        }
        pack::default_packs()
    }

    /// [`packs`](Self::packs), to hand to a worker.
    fn worker_packs(&self) -> Packs {
        #[cfg(test)]
        if let Some(packs) = &self.packs {
            return Packs::Owned(Arc::clone(packs));
        }
        Packs::Default(pack::default_packs())
    }

    /// Reads `packs` instead of the default packs (tests).
    #[cfg(test)]
    pub(crate) fn with_packs(packs: Vec<PackSource>) -> Sources {
        Sources {
            list: Vec::new(),
            limits: SourceLimits::default(),
            packs: Some(Arc::new(packs)),
        }
    }

    /// Whether a source with this id was added.
    pub(crate) fn has(&self, id: &str) -> bool {
        self.list.iter().any(|s| s.get().id() == id)
    }

    /// The sources' own image limits, to hand to a decode job.
    pub(crate) fn image_limits(&self) -> SourceLimits {
        self.limits.clone()
    }

    /// Sets (or with `None` clears) the image limits of source `id`.
    pub(crate) fn set_image_limits(&mut self, id: &str, limits: Option<ImageLimits>) {
        self.limits.set(id, limits);
    }

    /// Whether no source was added (only the default one is searched).
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    pub(crate) fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Adds `source` after the others.
    ///
    /// # Panics
    /// If its id is empty or another source already has it.
    pub(crate) fn add(&mut self, source: Slot) {
        let id = source.get().id();
        assert!(!id.is_empty(), "ponko: an asset source needs a non-empty id");
        assert!(
            self.list.iter().all(|s| s.get().id() != id),
            "ponko: an asset source called \"{id}\" was already added; choose a unique AssetSource::id()"
        );
        self.list.push(source);
    }

    /// The cache keys `name` would have in each added source, in order.
    pub(crate) fn origins<'a>(&'a self, name: &'a str) -> impl Iterator<Item = Origin> + 'a {
        self.list.iter().map(move |s| Origin::Source {
            source: s.get().id().to_string(),
            name: name.to_string(),
        })
    }

    /// Finds asset `name` unless `cached` already has it from where it
    /// would be found. Sources are only read for what isn't cached, so
    /// loading a name again never reads a source again.
    ///
    /// # Errors
    /// As [`find`](Self::find).
    pub(crate) fn lookup<T>(
        &self,
        name: &str,
        cached: impl Fn(&Origin) -> Option<T>,
    ) -> Result<Lookup<T>, crate::error::Error> {
        for origin in self.origins(name) {
            if let Some(value) = cached(&origin) {
                return Ok(Lookup::Cached(origin, value));
            }
        }
        let made = if shapes::is(name) {
            Some(shape_origin(name))
        } else {
            parts::split(name).map(|_| part_origin(name))
        };
        if let Some(origin) = made
            && let Some(value) = cached(&origin)
        {
            return Ok(Lookup::Cached(origin, value));
        }
        // A name from a pack (no loose file): cached without unpacking it again.
        let packs = self.packs();
        if !packs.is_empty()
            && find_file(name).is_err()
            && let Some(pack) = packs.iter().find(|p| p.contains(name))
        {
            let origin = Origin::Source {
                source: pack.id().to_string(),
                name: name.to_string(),
            };
            if let Some(value) = cached(&origin) {
                return Ok(Lookup::Cached(origin, value));
            }
        }
        let found = self.find(name)?;
        Ok(match cached(&found.origin) {
            Some(value) => Lookup::Cached(found.origin, value),
            None => Lookup::Found(found),
        })
    }

    /// The bytes of `name` from the first place that has it, for files an
    /// asset refers to (a glTF's images, say).
    ///
    /// # Errors
    /// As [`find`](Self::find), or if reading fails.
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    pub(crate) fn read(&self, name: &str) -> Result<Vec<u8>, String> {
        Ok(self.find(name)?.into_bytes()?)
    }

    /// The size of asset `name` in bytes, if whoever has it can tell without
    /// reading it.
    #[cfg(feature = "3d")]
    pub(crate) fn size(&self, name: &str) -> Option<u64> {
        match self.list.iter().map(Slot::get).find(|s| s.contains(name)) {
            Some(source) => source.size(name),
            None => find_file(name).ok().and_then(|path| file_size(&path)),
        }
    }

    /// Where asset `name` would be found, without reading it: the first
    /// added source that [has](AssetSource::contains) it, else the default
    /// source's file. `None` if nothing has it.
    pub(crate) fn locate(&self, name: &str) -> Option<Origin> {
        match self.list.iter().map(Slot::get).find(|s| s.contains(name)) {
            Some(source) => Some(Origin::Source {
                source: source.id().to_string(),
                name: name.to_string(),
            }),
            None if shapes::is(name) => Some(shape_origin(name)),
            None if let Some((file, _)) = parts::split(name) => self.locate(file).map(|_| part_origin(name)),
            None => find_file(name).ok().map(Origin::File).or_else(|| {
                self.packs()
                    .iter()
                    .find(|p| p.contains(name))
                    .map(|pack| Origin::Source {
                        source: pack.id().to_string(),
                        name: name.to_string(),
                    })
            }),
        }
    }

    /// Finds asset `name`: in the added sources in order, then the default one.
    ///
    /// # Errors
    /// If no source has it (naming every place searched), or a source
    /// failed to read it.
    /// Not finding it is [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound);
    /// a source that has it but fails to read it is
    /// [`Io`](crate::error::ErrorKind::Io). The error names `name` as its path.
    pub(crate) fn find(&self, name: &str) -> Result<Found, crate::error::Error> {
        search(name, self.list.iter().map(Slot::get), self.packs(), &|| self.ids())
    }

    /// The names that start with `prefix` in every place an asset is looked
    /// for, sorted, each once.
    pub(crate) fn files_under(&self, prefix: &str) -> Vec<String> {
        let prefix = &*composed(prefix);
        let mut names = loose_files_under(prefix);
        names.extend(self.list.iter().flat_map(|s| s.get().names()));
        names.extend(self.packs().iter().flat_map(|p| p.names().map(str::to_string)));
        names.retain(|n| n.starts_with(prefix));
        names.sort_unstable();
        names.dedup();
        names
    }

    /// The ids of the added sources, quoted, for messages.
    fn ids(&self) -> Vec<String> {
        self.list.iter().map(|s| format!("\"{}\"", s.get().id())).collect()
    }

    /// How to read asset `name` without blocking the game thread where it
    /// can be helped: the sources only the game thread may read, before the
    /// first background one, are read now; the rest of the search (the
    /// background sources, `assets/`, the packs) is handed back to run on a
    /// worker. With a game-thread source after a background one the whole
    /// search runs now, so the order sources are asked in never changes.
    pub(crate) fn plan(&self, name: &str) -> ReadPlan {
        let first = self
            .list
            .iter()
            .position(|s| matches!(s, Slot::Background(_)))
            .unwrap_or(self.list.len());
        if self.list[first..].iter().any(|s| matches!(s, Slot::Game(_))) {
            return ReadPlan::Now(self.find(name).and_then(|found| {
                let origin = found.origin.clone();
                Ok((origin, found.into_bytes().map_err(|e| e.with_path(name))?))
            }));
        }
        for source in self.list[..first].iter().map(Slot::get) {
            match source.read(name) {
                Ok(bytes) => {
                    let origin = Origin::Source {
                        source: source.id().to_string(),
                        name: name.to_string(),
                    };
                    return ReadPlan::Now(Ok((origin, bytes)));
                }
                Err(e) if e.kind() == crate::error::ErrorKind::NotFound => {}
                Err(e) => {
                    let message = format!(
                        "asset source \"{}\" could not read \"{name}\": {}",
                        source.id(),
                        e.message()
                    );
                    return ReadPlan::Now(Err(
                        crate::error::Error::new(crate::error::ErrorKind::Io, message).with_path(name)
                    ));
                }
            }
        }
        ReadPlan::Later(BackgroundRead {
            name: name.to_string(),
            sources: self.list[first..]
                .iter()
                .filter_map(|s| match s {
                    Slot::Background(source) => Some(Arc::clone(source)),
                    Slot::Game(_) => None,
                })
                .collect(),
            packs: self.worker_packs(),
            ids: self.ids(),
        })
    }

    /// Whether every added source may be read by a worker.
    pub(crate) fn all_background(&self) -> bool {
        self.list.iter().all(|s| matches!(s, Slot::Background(_)))
    }
}

/// Where built-in shape `name` is said to come from.
fn shape_origin(name: &str) -> Origin {
    Origin::Source {
        source: shapes::SOURCE.to_string(),
        name: name.to_string(),
    }
}

/// Where `name`, an object of a model, is said to come from.
fn part_origin(name: &str) -> Origin {
    Origin::Source {
        source: parts::SOURCE.to_string(),
        name: name.to_string(),
    }
}

/// Finds asset `name`: in `sources` in order, then the default source,
/// then `packs`; `ids` lists the added sources for the message.
fn search<'a>(
    name: &str,
    sources: impl Iterator<Item = &'a dyn AssetSource>,
    packs: &[PackSource],
    ids: &dyn Fn() -> Vec<String>,
) -> Result<Found, crate::error::Error> {
    if named::refused(name) {
        let message = format!(
            "\"{name}\" lies outside of the game: a world, a level or a prefab names files in assets/, and only the \
             game's code opens others"
        );
        return Err(crate::error::Error::not_found(name, message));
    }
    if let Some((file, _)) = parts::split(name) {
        // What is read of it is picked from the whole file.
        let found = search(file, sources, packs, ids)?;
        return Ok(Found {
            origin: part_origin(name),
            bytes: Some(found.into_bytes()?),
        });
    }
    for source in sources {
        match source.read(name) {
            Ok(bytes) => {
                return Ok(Found {
                    origin: Origin::Source {
                        source: source.id().to_string(),
                        name: name.to_string(),
                    },
                    bytes: Some(bytes),
                });
            }
            Err(e) if e.kind() == crate::error::ErrorKind::NotFound => {}
            Err(e) => {
                let message = format!(
                    "asset source \"{}\" could not read \"{name}\": {}",
                    source.id(),
                    e.message()
                );
                return Err(crate::error::Error::new(crate::error::ErrorKind::Io, message).with_path(name));
            }
        }
    }
    if let Some(bytes) = shapes::read(name) {
        return Ok(Found {
            origin: shape_origin(name),
            bytes: Some(bytes),
        });
    }
    let wrong = match find_file(name) {
        Ok(path) => {
            return Ok(Found {
                origin: Origin::File(path),
                bytes: None,
            });
        }
        Err(wrong) => wrong,
    };
    // Loose files win over the packs, so a file can be patched (and
    // hot reloaded) beside a pack.
    for pack in packs {
        if pack.contains(name) {
            return match pack.read(name) {
                Ok(bytes) => Ok(Found {
                    origin: Origin::Source {
                        source: pack.id().to_string(),
                        name: name.to_string(),
                    },
                    bytes: Some(bytes),
                }),
                Err(err) => {
                    let message = format!("asset pack {} could not read \"{name}\": {}", pack.id(), err.message());
                    Err(crate::error::Error::new(crate::error::ErrorKind::Io, message).with_path(name))
                }
            };
        }
    }
    let ids = ids();
    let mut message = missing_message(name, wrong.as_deref(), packs, !ids.is_empty());
    if !packs.is_empty() {
        let ids: Vec<&str> = packs.iter().map(|p| p.id()).collect();
        message.push_str(&format!("\nAsset packs searched after them: {}", ids.join(", ")));
    }
    if !ids.is_empty() {
        message.push_str(&format!("\nAsset sources searched first: {}", ids.join(", ")));
    }
    Err(crate::error::Error::not_found(name, message))
}

/// What [`Sources::plan`] found: an asset read now, on the game thread, or
/// the rest of its search, for a worker.
pub(crate) enum ReadPlan {
    /// Read (or failed) on the game thread: where it came from, its bytes.
    Now(Result<(Origin, Vec<u8>), crate::error::Error>),
    /// To read on a worker.
    Later(BackgroundRead),
}

/// The rest of an asset's search, which any thread may run: the background
/// sources, the default source and the packs.
#[derive(Clone)]
pub(crate) struct BackgroundRead {
    name: String,
    sources: Vec<Arc<dyn AssetSource + Send + Sync>>,
    packs: Packs,
    /// Every added source's id, for the message when nothing has it.
    ids: Vec<String>,
}

impl BackgroundRead {
    /// Reads the asset: where it came from and its bytes. Errors name it as
    /// their path, as [`Sources::find`]'s do.
    pub(crate) fn read(&self) -> Result<(Origin, Vec<u8>), crate::error::Error> {
        let found = search(
            &self.name,
            self.sources.iter().map(|s| s.as_ref() as &dyn AssetSource),
            &self.packs,
            &|| self.ids.clone(),
        )?;
        let origin = found.origin.clone();
        Ok((origin, found.into_bytes().map_err(|e| e.with_path(&self.name))?))
    }

    /// Reads another asset the same way: a file this one refers to.
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    pub(crate) fn read_other(&self, name: &str) -> Result<Vec<u8>, String> {
        let found = search(
            name,
            self.sources.iter().map(|s| s.as_ref() as &dyn AssetSource),
            &self.packs,
            &|| self.ids.clone(),
        )?;
        Ok(found.into_bytes()?)
    }

    /// The asset's size in bytes, where the place that has it can tell
    /// without reading it: [`AssetSource::size`], the file's length, the
    /// pack's index.
    pub(crate) fn size(&self) -> Option<u64> {
        let name = self.name.as_str();
        if let Some(source) = self.sources.iter().find(|s| s.contains(name)) {
            return source.size(name);
        }
        if let Ok(path) = find_file(name) {
            return file_size(&path);
        }
        self.packs.iter().find(|p| p.contains(name)).and_then(|p| p.size(name))
    }
}

/// The length of an asset file found by [`resolve`].
#[cfg(not(target_arch = "wasm32"))]
fn file_size(path: &Path) -> Option<u64> {
    std::fs::metadata(path).ok().map(|m| m.len())
}

/// The length of a fetched asset file (web builds).
#[cfg(target_arch = "wasm32")]
fn file_size(path: &Path) -> Option<u64> {
    let name = path.to_string_lossy();
    web_files::with(|files| files.get(name.as_ref()).map(|b| b.len() as u64))
}

/// The asset [`Sources`] of a game, shared by every service that loads
/// files (`ctx.assets` adds to them; `ctx.gfx` and `ctx.audio` read through
/// them). One game thread uses them, so a `RefCell` is enough.
#[derive(Clone, Default)]
pub(crate) struct SharedSources(std::rc::Rc<std::cell::RefCell<Sources>>);

impl SharedSources {
    /// As [`Sources::add`].
    pub(crate) fn add(&self, source: Slot) {
        self.0.borrow_mut().add(source);
    }

    /// As [`Sources::plan`].
    pub(crate) fn plan(&self, name: &str) -> ReadPlan {
        self.0.borrow().plan(name)
    }

    /// As [`Sources::all_background`].
    pub(crate) fn all_background(&self) -> bool {
        self.0.borrow().all_background()
    }

    /// As [`Sources::lookup`].
    pub(crate) fn lookup<T>(
        &self,
        name: &str,
        cached: impl Fn(&Origin) -> Option<T>,
    ) -> Result<Lookup<T>, crate::error::Error> {
        self.0.borrow().lookup(name, cached)
    }

    /// As [`Sources::read`].
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    pub(crate) fn read(&self, name: &str) -> Result<Vec<u8>, String> {
        self.0.borrow().read(name)
    }

    /// As [`Sources::find`].
    pub(crate) fn find(&self, name: &str) -> Result<Found, crate::error::Error> {
        self.0.borrow().find(name)
    }

    /// As [`Sources::locate`].
    pub(crate) fn locate(&self, name: &str) -> Option<Origin> {
        self.0.borrow().locate(name)
    }

    /// As [`Sources::size`].
    #[cfg(feature = "3d")]
    pub(crate) fn size(&self, name: &str) -> Option<u64> {
        self.0.borrow().size(name)
    }

    /// As [`Sources::files_under`].
    pub(crate) fn files_under(&self, prefix: &str) -> Vec<String> {
        self.0.borrow().files_under(prefix)
    }

    /// As [`Sources::has`].
    pub(crate) fn has(&self, id: &str) -> bool {
        self.0.borrow().has(id)
    }

    /// As [`Sources::image_limits`].
    pub(crate) fn image_limits(&self) -> SourceLimits {
        self.0.borrow().image_limits()
    }

    /// As [`Sources::set_image_limits`].
    pub(crate) fn set_image_limits(&self, id: &str, limits: Option<ImageLimits>) {
        self.0.borrow_mut().set_image_limits(id, limits);
    }

    /// As [`Sources::is_empty`].
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    pub(crate) fn is_empty(&self) -> bool {
        self.0.borrow().is_empty()
    }
}

/// Folders we look in for `assets/`, in order:
/// 0. the editor's levels that aren't saved (`played.rs`)
/// 1. next to `Cargo.toml` when started with `cargo run` (`CARGO_MANIFEST_DIR`)
/// 2. next to the executable (shipped games)
/// 3. the bundle's `Contents/Resources` when the executable is in a macOS
///    app bundle (`Name.app/Contents/MacOS/`), where `ponko package` puts them
/// 4. the current working directory
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn asset_roots() -> Vec<PathBuf> {
    labelled_asset_roots().into_iter().map(|root| root.path).collect()
}

/// One folder of [`asset_roots`], with why it is searched.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct AssetRoot {
    pub(crate) path: PathBuf,
    /// Where it is, for messages: "next to Cargo.toml", "the working
    /// directory", ... (several when they are the same folder).
    pub(crate) reasons: Vec<&'static str>,
}

/// [`asset_roots`] with the reason each is searched, each folder once.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn labelled_asset_roots() -> Vec<AssetRoot> {
    let mut found: Vec<(PathBuf, &'static str)> = Vec::new();
    if let Some(dir) = crate::played::asked(crate::played::EDITS) {
        found.push((PathBuf::from(dir), "not saved yet in the editor"));
    }
    if let Some(dir) = std::env::var_os("CARGO_MANIFEST_DIR") {
        found.push((PathBuf::from(dir).join("assets"), "next to Cargo.toml"));
    }
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        found.push((dir.join("assets"), "next to the program"));
        if let Some(resources) = bundle_resources(&dir) {
            found.push((resources.join("assets"), "in the app bundle"));
        }
    }
    if let Ok(dir) = std::env::current_dir() {
        found.push((dir.join("assets"), "in the working directory"));
    }
    // The working directory is often the manifest directory too: list each
    // folder once, in search order.
    let mut roots: Vec<AssetRoot> = Vec::new();
    for (path, reason) in found {
        match roots.iter_mut().find(|root| root.path == path) {
            Some(root) => root.reasons.push(reason),
            None => roots.push(AssetRoot {
                path,
                reasons: vec![reason],
            }),
        }
    }
    roots
}

/// The folder of the game being developed: the closest one with an
/// `assets` folder and a `Cargo.toml` or `CMakeLists.txt`, from Cargo's
/// package folder, the program or the working directory upwards. `None` for
/// a game that was shipped. The Blender add-on finds the same folder from a
/// `.blend` in it.
#[cfg(all(feature = "3d", feature = "window", not(target_arch = "wasm32")))]
pub(crate) fn project_folder() -> Option<PathBuf> {
    let package = std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from);
    let starts = [package, std::env::current_exe().ok(), std::env::current_dir().ok()];
    starts.iter().flatten().find_map(|start| project_above(start))
}

/// [`project_folder`], from `start` upwards.
#[cfg(all(feature = "3d", feature = "window", not(target_arch = "wasm32")))]
fn project_above(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|folder| {
            folder.join("assets").is_dir()
                && ["Cargo.toml", "CMakeLists.txt"]
                    .iter()
                    .any(|file| folder.join(file).is_file())
        })
        .map(Path::to_path_buf)
}

/// The `Contents/Resources` folder of the macOS app bundle whose
/// `Contents/MacOS` folder is `exe_dir`, if it is one.
#[cfg(not(target_arch = "wasm32"))]
fn bundle_resources(exe_dir: &Path) -> Option<PathBuf> {
    let contents = exe_dir.parent()?;
    let bundle = contents.parent()?;
    let is_bundle =
        exe_dir.file_name()? == "MacOS" && contents.file_name()? == "Contents" && bundle.extension()? == "app";
    is_bundle.then(|| contents.join("Resources"))
}

/// Resolves `name` (relative to `assets/`) to an existing file.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn resolve(name: &str) -> Result<PathBuf, String> {
    find_file(name).map_err(|wrong| missing_message(name, wrong.as_deref(), &[], false))
}

/// `name` with its accents composed: `é`, not `e` and a mark. The two look the
/// same and are other bytes: keyboards type the first, macOS programs give
/// files the second. Packs, packages and the web's file list have the first.
pub(crate) fn composed(name: &str) -> std::borrow::Cow<'_, str> {
    use unicode_normalization::UnicodeNormalization;
    if name.is_ascii() {
        return name.into();
    }
    name.nfc().collect::<String>().into()
}

/// The file `name` (relative to `assets/`) in the first folder that has it.
///
/// # Errors
/// If none has it, with the name to write instead when one has it under a
/// name that only this system takes for the same: in another case (macOS and
/// Windows), with `\\` (Windows), or with `./` or `//` in it. A pack, a web
/// server and most Linux disks compare names byte for byte, so a game must
/// not get used to such a name. How its accents are written is no such
/// slip, as nobody sees it: any way finds the file, here and there.
#[cfg(not(target_arch = "wasm32"))]
fn find_file(name: &str) -> Result<PathBuf, Option<String>> {
    if named::refused(name) {
        return Err(None);
    }
    let mut wrong = None;
    for root in labelled_asset_roots() {
        let candidate = root.path.join(name);
        if candidate.is_file() {
            match real_name(&root.path, name) {
                None => {
                    named::opened(name);
                    return Ok(candidate);
                }
                Some(real) => wrong = wrong.or(Some(real)),
            }
        } else if !name.is_ascii()
            && let Some(candidate) = other_accents(&root.path, name)
        {
            return Ok(candidate);
        }
    }
    Err(wrong)
}

/// The files under every asset folder whose names may start with `prefix`:
/// those of the folder it names, and of the folders in it. Files that begin
/// with a dot are the system's.
#[cfg(not(target_arch = "wasm32"))]
fn loose_files_under(prefix: &str) -> Vec<String> {
    /// Deeper than any game's folders: a link to a folder above ends here.
    const DEEPEST: usize = 32;
    let folder = prefix.rsplit_once('/').map_or("", |(folder, _)| folder);
    let mut names = Vec::new();
    // Only what lies in assets/, as in a pack.
    if Path::new(folder).is_absolute() || folder.split('/').any(|part| part == "..") {
        return names;
    }
    for root in labelled_asset_roots() {
        let mut folders = vec![(root.path.join(folder), folder.to_string(), 0)];
        while let Some((path, name, depth)) = folders.pop() {
            for entry in std::fs::read_dir(&path).into_iter().flatten().flatten() {
                let file = entry.file_name();
                let Some(file) = file.to_str().filter(|f| !f.starts_with('.')) else {
                    continue;
                };
                let full = if name.is_empty() {
                    composed(file).into_owned()
                } else {
                    format!("{name}/{}", composed(file))
                };
                let path = entry.path();
                if !path.is_dir() {
                    names.push(full);
                } else if depth < DEEPEST {
                    folders.push((path, full, depth + 1));
                }
            }
        }
    }
    names
}

/// Web builds: the names of the fetched files.
#[cfg(target_arch = "wasm32")]
fn loose_files_under(prefix: &str) -> Vec<String> {
    web_files::with(|files| files.keys().filter(|name| name.starts_with(prefix)).cloned().collect())
}

/// The file `name` under `root` whose accents are written another way, on a
/// disk that takes the two for different names (Linux).
#[cfg(not(target_arch = "wasm32"))]
fn other_accents(root: &Path, name: &str) -> Option<PathBuf> {
    let mut path = root.to_path_buf();
    for part in name.split('/') {
        let real = spelled(&path, part);
        if composed(&real) != composed(part) {
            return None;
        }
        path.push(real);
    }
    path.is_file().then_some(path)
}

/// The name of the file at `root.join(name)` as it is spelled on the disk, if
/// that isn't `name`. Names that leave the folder (absolute ones, `../x`)
/// can't be packed at all and are left alone.
#[cfg(not(target_arch = "wasm32"))]
fn real_name(root: &Path, name: &str) -> Option<String> {
    if Path::new(name).is_absolute() || climbs_out(name) {
        return None;
    }
    let clean = if cfg!(windows) || !name.contains('\\') {
        beside("", name)
    } else {
        name.to_string() // a plain character of the name here
    };
    let mut folder = root.to_path_buf();
    let mut real = String::with_capacity(clean.len());
    for part in clean.split('/') {
        let part = spelled(&folder, part);
        folder.push(&part);
        if !real.is_empty() {
            real.push('/');
        }
        real.push_str(&part);
    }
    (composed(&real) != composed(name)).then_some(real)
}

/// Whether `name` climbs out of the folder it is in.
#[cfg(not(target_arch = "wasm32"))]
fn climbs_out(name: &str) -> bool {
    let mut deep = 0_i32;
    name.split(['/', '\\']).any(|part| {
        deep += match part {
            "" | "." => 0,
            ".." => -1,
            _ => 1,
        };
        deep < 0
    })
}

/// How `name` in `folder` is spelled there. Folders are listed once and
/// remembered, and listed again for a name that isn't in the list.
#[cfg(not(target_arch = "wasm32"))]
fn spelled(folder: &Path, name: &str) -> String {
    use std::collections::HashSet;
    use std::sync::{Mutex, PoisonError};
    static LISTED: Mutex<Option<HashMap<PathBuf, HashSet<String>>>> = Mutex::new(None);

    let mut listed = LISTED.lock().unwrap_or_else(PoisonError::into_inner);
    let listed = listed.get_or_insert_default();
    if listed.get(folder).is_some_and(|names| names.contains(name)) {
        return name.to_string();
    }
    let Ok(entries) = std::fs::read_dir(folder) else {
        return name.to_string();
    };
    let names: HashSet<String> = entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    let real = if names.contains(name) {
        None
    } else {
        let plain = |n: &str| composed(n).to_lowercase();
        let alike = names.iter().filter(|n| plain(n) == plain(name));
        // The same but for how the accents are written, else for the case.
        alike.min_by_key(|n| (composed(n) != composed(name), *n)).cloned()
    };
    listed.insert(folder.to_path_buf(), names);
    real.unwrap_or_else(|| name.to_string())
}

/// The error for `name`, which no loose file and none of `packs` has;
/// `wrong`: the name a file has that [`find_file`] found under `name`;
/// `sourced`: whether the game added sources of its own.
#[cfg(not(target_arch = "wasm32"))]
fn missing_message(name: &str, wrong: Option<&str>, packs: &[PackSource], sourced: bool) -> String {
    if let Some(real) = wrong {
        return format!(
            "\"{name}\" not found in assets/: the file there is called \"{real}\", so write that name. \
             This system's disk takes both for the same file; a packaged game, a web page and Linux don't."
        );
    }
    let labelled = labelled_asset_roots();
    let existing: Vec<bool> = labelled.iter().map(|root| root.path.is_dir()).collect();
    // Everything comes from the sources, as in the editor: no folder is
    // meant, so none is missing.
    if sourced && packs.is_empty() && !existing.contains(&true) {
        return format!("\"{name}\" not found.");
    }
    let working_dir = std::env::current_dir().ok();
    not_found_message(name, &labelled, &existing, working_dir.as_deref(), packs)
}

/// The error for `name`, which neither the fetched files nor `packs` have.
#[cfg(target_arch = "wasm32")]
fn missing_message(name: &str, _wrong: Option<&str>, packs: &[PackSource], _sourced: bool) -> String {
    let mut known: Vec<String> = web_files::with(|files| files.keys().cloned().collect());
    known.extend(packs.iter().flat_map(PackSource::names).map(str::to_string));
    let known: Vec<&str> = known.iter().map(String::as_str).collect();
    format!(
        "\"{name}\" not found in assets/. Web builds load the files listed in assets/index.json; \
         is it listed there?{}",
        nearby_assets(name, &[], &known)
    )
}

pub(crate) use ponko_base::path::beside;

/// The message of [`resolve`] for `name`, found in none of `roots`
/// (`exists[i]`: whether `roots[i]` is a folder).
#[cfg(not(target_arch = "wasm32"))]
fn not_found_message(
    name: &str,
    roots: &[AssetRoot],
    exists: &[bool],
    working_dir: Option<&Path>,
    packs: &[PackSource],
) -> String {
    let searched: Vec<String> = roots
        .iter()
        .zip(exists)
        .map(|(root, &exists)| {
            let missing = if exists { "" } else { "; no such folder" };
            format!("  {} ({}{missing})", root.path.display(), root.reasons.join(", "))
        })
        .collect();
    let paths: Vec<PathBuf> = roots.iter().map(|root| root.path.clone()).collect();
    let packed: Vec<&str> = packs.iter().flat_map(PackSource::names).collect();
    // A packaged game has a pack instead of the folder.
    let no_folder = if packs.is_empty() {
        no_folder_hint(roots, exists, working_dir)
    } else {
        String::new()
    };
    format!(
        "\"{name}\" not found in assets/. Looked in:\n{}",
        searched.join("\n") + &nearby_assets(name, &paths, &packed) + &path_hint(name, &paths, &packed) + &no_folder
    )
}

/// A line for the first-hour slip of starting the game from the wrong
/// folder: no `assets/` folder in any place searched, so the name is not
/// the problem.
#[cfg(not(target_arch = "wasm32"))]
fn no_folder_hint(roots: &[AssetRoot], exists: &[bool], working_dir: Option<&Path>) -> String {
    if exists.iter().any(|&e| e) {
        return String::new();
    }
    let by_cargo = roots.iter().any(|root| root.reasons.contains(&"next to Cargo.toml"));
    let started_in = working_dir.map_or(String::new(), |dir| format!(" (here {})", dir.display()));
    let fix = if by_cargo {
        "make an assets/ folder next to Cargo.toml (where `cargo run` looks) and put the file in it".to_string()
    } else {
        format!(
            "the game was likely started from another folder. Start it from the folder that holds \
             assets/{started_in}, or put assets/ next to the program (`ponko package` does); with `cargo run` it \
             is found next to Cargo.toml"
        )
    };
    format!("\nHint: none of these assets/ folders exists: {fix}.")
}

/// A line for the two slips that spelling and case checks can't see: a name
/// that starts with the `assets/` folder itself (names are relative to it)
/// and one written with Windows separators (names use `/` everywhere).
#[cfg(not(target_arch = "wasm32"))]
fn path_hint(name: &str, roots: &[PathBuf], packed: &[&str]) -> String {
    let fixed = name.replace('\\', "/");
    let relative = fixed.strip_prefix("assets/").unwrap_or(&fixed);
    let exists = |n: &str| packed.contains(&n) || roots.iter().any(|r| r.join(n).is_file());
    if relative == name {
        return String::new();
    }
    let found = if exists(relative) {
        "it exists there"
    } else {
        "check it exists"
    };
    let why = if fixed.starts_with("assets/") {
        "names are relative to the assets/ folder, so drop the leading `assets/`"
    } else {
        "names use `/` as the separator on every platform"
    };
    format!("\nHint: {why}: try \"{relative}\" ({found})")
}

/// The names like `name`: files in its folder on the disk, and of `packed`
/// (full names) also those that differ in case or are in another folder.
/// Only looked for when a lookup failed.
fn nearby_assets(name: &str, roots: &[PathBuf], packed: &[&str]) -> String {
    let (folder, filename) = name.rsplit_once('/').unwrap_or(("", name));
    let filename = filename.to_lowercase();
    let stem = |file: &str| Path::new(file).file_stem().map(|s| s.to_string_lossy().to_lowercase());
    let full = |file: &str| {
        if folder.is_empty() {
            file.to_string()
        } else {
            format!("{folder}/{file}")
        }
    };
    // What to show, and the whole name.
    let mut nearby: Vec<String> = Vec::new();
    let mut every: Vec<(String, String)> = Vec::new();
    for root in roots {
        if let Ok(entries) = std::fs::read_dir(root.join(folder)) {
            for entry in entries.take(256).flatten() {
                let file = entry.file_name().to_string_lossy().into_owned();
                every.push((file.clone(), full(&file)));
            }
        }
    }
    let mut elsewhere = None;
    for &packed in packed {
        let (its_folder, file) = packed.rsplit_once('/').unwrap_or(("", packed));
        if its_folder == folder {
            every.push((file.to_string(), packed.to_string()));
        } else if its_folder.to_lowercase() == folder.to_lowercase() {
            every.push((packed.to_string(), packed.to_string()));
        } else if file.to_lowercase() == filename {
            nearby.push(packed.to_string());
            elsewhere.get_or_insert(packed.to_string());
        }
    }
    let file_of = |full: &str| full.rsplit('/').next().unwrap_or_default().to_lowercase();
    for (shown, whole) in &every {
        let lower = file_of(whole);
        let common = lower.chars().zip(filename.chars()).take_while(|(a, b)| a == b).count();
        if lower == filename || common >= 2 || stem(&lower) == stem(&filename) {
            nearby.push(shown.clone());
        }
    }
    // The closest name by edits (a swapped pair of letters, one missing or
    // extra, another case), whatever it starts with.
    let known: Vec<String> = every.iter().map(|(_, whole)| file_of(whole)).collect();
    let names: Vec<&str> = known.iter().map(String::as_str).collect();
    let closest = crate::suggest::suggestions(&filename, &names)
        .first()
        .and_then(|&closest| known.iter().position(|k| k == closest))
        .map(|i| every[i].clone());
    nearby.extend(closest.iter().map(|(shown, _)| shown.clone()));
    nearby.sort();
    nearby.dedup();
    nearby.truncate(8);
    let did_you_mean = closest
        .map(|(_, whole)| whole)
        .or(elsewhere)
        .map_or(String::new(), |whole| format!("\nDid you mean \"{whole}\"?"));
    let place = if roots.is_empty() {
        ""
    } else {
        ", or place the file under one of these assets/ folders"
    };
    format!(
        "\nCheck spelling and case{place}. Nearby names: {}{did_you_mean}",
        if nearby.is_empty() {
            "(none)".into()
        } else {
            nearby.join(", ")
        }
    )
}

/// Reads an asset file found by [`resolve`].
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    std::fs::read(path)
}

/// Where asset `name` is on the disk, or would be if it were there; `None`
/// for one in a pack.
pub(crate) fn place_of(sources: &SharedSources, name: &str) -> Option<PathBuf> {
    if named::refused(name) {
        return None;
    }
    match sources.locate(name) {
        Some(Origin::File(file)) => Some(file),
        Some(_) => None,
        #[cfg(target_arch = "wasm32")]
        None => None,
        #[cfg(not(target_arch = "wasm32"))]
        None if Path::new(name).is_absolute() => Some(name.into()),
        #[cfg(not(target_arch = "wasm32"))]
        None => write_path(&asset_roots(), name).ok(),
    }
}

/// Where [`write`] puts `name` given asset folders `roots`: over the first
/// existing file, else into the first folder that exists (or the first one).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn write_path(roots: &[PathBuf], name: &str) -> Result<PathBuf, String> {
    if let Some(existing) = roots.iter().map(|r| r.join(name)).find(|p| p.is_file()) {
        return Ok(existing);
    }
    let root = roots
        .iter()
        .find(|r| r.is_dir())
        .or(roots.first())
        .ok_or("no assets/ folder")?;
    Ok(root.join(name))
}

/// Writes `name` (relative to `assets/`): over the file where [`resolve`]
/// finds it, else into the first `assets/` folder that exists (or the first
/// one, created). Returns where it went. The file is replaced whole: a
/// failure or a crash leaves the old one, and a hot reload never reads half
/// of the new one.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn write(name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    // The editor's copies of what isn't saved go with this run.
    let edits = crate::played::asked(crate::played::EDITS).map(PathBuf::from);
    let mut roots = asset_roots();
    roots.retain(|root| Some(root) != edits.as_ref());
    let path = write_path(&roots, name)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    }
    // A file a screenshot or trace has claimed (it would remove it, and
    // what is written here, if it's given up).
    if crate::control::is_claimed_path(&path) {
        return Err(format!(
            "could not write {}: a screenshot or trace will be written there; name another file",
            path.display()
        ));
    }
    crate::storage::replace_file(&path, bytes).map_err(|e| format!("could not write {}: {e}", path.display()))?;
    Ok(path)
}

/// The web build's file manifest: the files fetched from the names in
/// `assets/index.json` (with the files the editor saved in the browser),
/// and the files in the page's asset pack. Sorted, each once.
#[cfg(target_arch = "wasm32")]
pub(crate) fn web_manifest() -> Vec<String> {
    let mut names: Vec<String> = web_files::with(|files| files.keys().cloned().collect());
    for pack in pack::default_packs() {
        names.extend(pack.names().map(str::to_string));
    }
    names.sort();
    names.dedup();
    names
}

/// The bytes of `name` in the web build's file manifest (a fetched or
/// saved file, else the page's asset pack).
#[cfg(target_arch = "wasm32")]
pub(crate) fn read_web_asset(name: &str) -> Option<Vec<u8>> {
    if let Some(bytes) = web_files::with(|files| files.get(&*composed(name)).map(|b| b.to_vec())) {
        return Some(bytes);
    }
    let pack = pack::default_packs().iter().find(|p| p.contains(name))?;
    pack.read(name).ok()
}

/// Web builds can't write files.
#[cfg(target_arch = "wasm32")]
pub(crate) fn write(name: &str, _: &[u8]) -> Result<PathBuf, String> {
    Err(format!("can't save \"{name}\": web builds have no files"))
}

/// [`write`] for the public save calls: a failure is
/// [`ErrorKind::Io`](crate::error::ErrorKind::Io) naming `name`, or
/// [`Unsupported`](crate::error::ErrorKind::Unsupported) in web builds, which
/// have no files.
pub(crate) fn write_asset(name: &str, bytes: &[u8]) -> Result<(), crate::error::Error> {
    let kind = if cfg!(target_arch = "wasm32") {
        crate::error::ErrorKind::Unsupported
    } else {
        crate::error::ErrorKind::Io
    };
    write(name, bytes)
        .map(|_| ())
        .map_err(|e| crate::error::Error::new(kind, e).with_path(name))
}

/// Reads an asset file found by [`resolve`] as UTF-8 text.
pub(crate) fn read_to_string(path: &Path) -> Result<String, String> {
    let bytes = read(path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
    String::from_utf8(bytes).map_err(|e| format!("{} is not UTF-8 text: {e}", path.display()))
}

// In a browser there are no files: the web build fetches everything listed
// in `assets/index.json` before setup runs (see `crate::web`), and asset
// loading reads those copies.
#[cfg(target_arch = "wasm32")]
mod web_files {
    use std::collections::HashMap;

    #[cfg(not(target_feature = "atomics"))]
    pub(super) type Bytes = std::rc::Rc<[u8]>;
    #[cfg(target_feature = "atomics")]
    pub(super) type Bytes = std::sync::Arc<[u8]>;

    #[cfg(not(target_feature = "atomics"))]
    thread_local! {
        static FILES: std::cell::RefCell<HashMap<String, Bytes>> = Default::default();
    }

    /// With threads, jobs read the files on workers too (asset groups,
    /// streaming). The page's thread writes them all before setup and
    /// never waits for the lock (it may not block): see [`insert`].
    #[cfg(target_feature = "atomics")]
    static FILES: std::sync::RwLock<Option<HashMap<String, Bytes>>> = std::sync::RwLock::new(None);

    /// Runs `f` on the fetched files.
    pub(super) fn with<R>(f: impl FnOnce(&HashMap<String, Bytes>) -> R) -> R {
        #[cfg(not(target_feature = "atomics"))]
        return FILES.with(|files| f(&files.borrow()));
        #[cfg(target_feature = "atomics")]
        {
            let files = FILES.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            match files.as_ref() {
                Some(files) => f(files),
                None => f(&HashMap::new()),
            }
        }
    }

    thread_local! {
        /// How often each file came again, on the page's thread.
        static GIVEN: std::cell::RefCell<HashMap<String, u32>> = Default::default();
    }

    /// How often `name` was put in after its first time.
    pub(super) fn given(name: &str) -> u32 {
        GIVEN.with_borrow(|given| given.get(name).copied().unwrap_or(0))
    }

    pub(super) fn insert(name: String, bytes: Vec<u8>) {
        if with(|files| files.contains_key(&name)) {
            GIVEN.with_borrow_mut(|given| *given.entry(name.clone()).or_default() += 1);
        }
        #[cfg(not(target_feature = "atomics"))]
        FILES.with(|files| files.borrow_mut().insert(name, bytes.into()));
        #[cfg(target_feature = "atomics")]
        {
            use std::sync::TryLockError;
            // Spins instead of waiting; a worker holds the lock only to
            // copy a file.
            let mut files = loop {
                match FILES.try_write() {
                    Ok(files) => break files,
                    Err(TryLockError::Poisoned(files)) => break files.into_inner(),
                    Err(TryLockError::WouldBlock) => std::hint::spin_loop(),
                }
            };
            files.get_or_insert_with(HashMap::new).insert(name, bytes.into());
        }
    }
}

/// Stores a fetched asset for later loads (web builds).
#[cfg(target_arch = "wasm32")]
pub(crate) fn insert_web_file(name: String, bytes: Vec<u8>) {
    web_files::insert(composed(&name).into_owned(), bytes);
}

/// The length of a fetched file and how often it came again (web builds).
#[cfg(target_arch = "wasm32")]
pub(crate) fn web_file_given(path: &Path) -> Option<(u64, u32)> {
    let name = path.to_string_lossy();
    Some((file_size(path)?, web_files::given(&name)))
}

#[cfg(target_arch = "wasm32")]
#[allow(dead_code, reason = "some features ask for paths in a browser")]
pub(crate) fn resolve(name: &str) -> Result<PathBuf, String> {
    find_file(name).map_err(|wrong| missing_message(name, wrong.as_deref(), &[], false))
}

/// Web builds: the fetched files, whose names are compared byte for byte.
#[cfg(target_arch = "wasm32")]
fn find_file(name: &str) -> Result<PathBuf, Option<String>> {
    let name = composed(name);
    if web_files::with(|files| files.contains_key(&*name)) {
        Ok(PathBuf::from(&*name))
    } else {
        Err(None)
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    let name = path.to_string_lossy();
    web_files::with(|files| files.get(name.as_ref()).map(|b| b.to_vec()))
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, format!("{name} was not fetched")))
}

/// Decoded RGBA8 image.
pub(crate) struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Reads and decodes the image at `path`; `name` is for messages.
pub(crate) fn load_image_at(path: &Path, name: &str) -> Result<Image, String> {
    let bytes = read(path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
    decode_image(&bytes, name, &format!("\"{name}\"")).map_err(|e| e.message().to_string())
}

/// The ponko cargo feature that turns on reading `format`, and its name for
/// people; `None` for a format the engine never reads (PNG is always built in).
fn image_feature(format: image::ImageFormat) -> Option<(&'static str, &'static str)> {
    use image::ImageFormat as F;
    Some(match format {
        F::Jpeg => ("image-jpeg", "JPEG"),
        F::WebP => ("image-webp", "WebP"),
        F::Bmp => ("image-bmp", "BMP"),
        F::Tga => ("image-tga", "TGA"),
        F::Gif => ("image-gif", "GIF"),
        F::Tiff => ("image-tiff", "TIFF"),
        F::Ico => ("image-ico", "ICO"),
        F::Qoi => ("image-qoi", "QOI"),
        F::Pnm => ("image-pnm", "PNM"),
        F::Dds => ("image-dds", "DDS"),
        F::Hdr => ("image-hdr", "Radiance HDR"),
        F::OpenExr => ("image-exr", "OpenEXR"),
        _ => return None,
    })
}

/// The error for a file in `format` when the build can't read it. `by_magic`
/// says how the format was found (the file's first bytes, or its extension).
fn format_unavailable(format: image::ImageFormat, what: &str, path: &str, by_magic: bool) -> crate::error::Error {
    let found = if by_magic { "is" } else { "has the extension of" };
    let message = match image_feature(format) {
        Some((feature, name)) => format!(
            "{what} {found} a {name} image, but this build of ponko doesn't read {name}: \
             turn on its `{feature}` cargo feature (or `image-formats` for all of them)"
        ),
        None => format!(
            "{what} {found} a {format:?} image, which ponko can't read: \
             use PNG or JPEG, or any other format listed under the `image-formats` cargo feature"
        ),
    };
    crate::error::Error::new(crate::error::ErrorKind::Unsupported, message).with_path(path)
}

/// The widest or tallest image (or texture, or video picture) the
/// decoders accept by default, in pixels: what GPUs sample at most. A file
/// whose header claims more is refused before its pixels are allocated.
/// A game can change it with [`ImageLimits`].
pub(crate) const MAX_IMAGE_SIDE: u32 = 16_384;

/// The most bytes one decoded image may take as RGBA8 by default (512 MiB,
/// a 16384 x 8192 picture): a file can't make a decoder allocate more.
/// A game can change it with [`ImageLimits`].
pub(crate) const MAX_IMAGE_BYTES: u64 = 512 << 20;

/// How big a picture the decoders accept: the longest side in pixels and the
/// most bytes the decoded pixels may take (as RGBA8, four bytes a pixel).
///
/// Every image decoder (PNG, JPEG and the other `image-*` formats, KTX2 and
/// DDS, the pictures of glTF models, tilesets and sprite sheets, the frames of
/// a video) reads the same limits and refuses a picture past them with
/// [`ErrorKind::Limit`](crate::error::ErrorKind::Limit), before it allocates
/// the pixels. The message names the limits in force.
///
/// The defaults are 16 384 pixels a side (what nearly every desktop GPU takes
/// as a texture) and 512 MiB. A game that loads pictures from players or the
/// network sets lower ones; a tool that reads large source art (a height map,
/// a panorama to slice) sets higher ones. Change them for the whole game with
/// [`Game::image_limits`](crate::game::Game::image_limits) or
/// [`Assets::set_image_limits`], or for one picture with
/// [`Graphics::try_decode_texture`](crate::gfx::Graphics::try_decode_texture).
///
/// `max_bytes` is held to the picture's size exactly (width x height x 4); a
/// decoder that needs working memory beyond the pixels (TIFF, say) may
/// refuse a picture a little under it, so leave headroom for the largest
/// picture you mean to accept.
///
/// Raising a limit doesn't promise a texture: a picture wider than the
/// device's own texture limit still decodes but fails at upload, with the
/// usual error.
///
/// ```
/// use ponko::assets::ImageLimits;
/// # use ponko::prelude::*;
/// // A game that loads players' avatars: small pictures only.
/// let limits = ImageLimits::new(4_096, 64 << 20);
/// assert_eq!(limits.max_side, 4_096);
/// assert_eq!(ImageLimits::default().max_side, 16_384);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageLimits {
    /// The most pixels a picture may have along either side.
    pub max_side: u32,
    /// The most bytes a picture may take decoded, as RGBA8 (width x height x 4).
    pub max_bytes: u64,
}

impl ImageLimits {
    /// The engine's defaults: 16 384 pixels a side, 512 MiB.
    pub const DEFAULT: Self = Self {
        max_side: MAX_IMAGE_SIDE,
        max_bytes: MAX_IMAGE_BYTES,
    };

    /// Limits of `max_side` pixels and `max_bytes` decoded bytes.
    #[must_use]
    pub const fn new(max_side: u32, max_bytes: u64) -> Self {
        Self { max_side, max_bytes }
    }

    /// The limits as the messages say them: `4096 pixels a side, 64 MiB of pixels`.
    pub(crate) fn describe(self) -> String {
        if self.max_bytes.is_multiple_of(1 << 20) {
            format!(
                "{} pixels a side, {} MiB of pixels",
                self.max_side,
                self.max_bytes >> 20
            )
        } else {
            format!("{} pixels a side, {} bytes of pixels", self.max_side, self.max_bytes)
        }
    }
}

impl Default for ImageLimits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The limits for the whole process (set at startup), which the decoders
/// of every thread read: asset groups and streams decode on workers.
static GLOBAL_IMAGE_LIMITS: std::sync::RwLock<ImageLimits> = std::sync::RwLock::new(ImageLimits::DEFAULT);

/// Where the image limits in force came from, for the message of a refused picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LimitsFrom {
    /// The game's: [`Game::image_limits`](crate::game::Game::image_limits) or the defaults.
    Game,
    /// An asset source's own, by its id.
    Source(String),
    /// Limits given for one call ([`Graphics::try_decode_texture`](crate::gfx::Graphics::try_decode_texture)).
    Call,
}

impl LimitsFrom {
    /// `the game's limits`, `the limits of asset source "mods"`, ...
    fn describe(&self) -> String {
        match self {
            LimitsFrom::Game => "the game's limits".to_string(),
            LimitsFrom::Source(id) => format!("the limits of asset source \"{id}\""),
            LimitsFrom::Call => "limits given for this picture".to_string(),
        }
    }
}

thread_local! {
    /// Limits for one call on this thread (`with_image_limits`), asked before the global ones.
    static SCOPED_IMAGE_LIMITS: std::cell::RefCell<Option<(ImageLimits, LimitsFrom)>> =
        const { std::cell::RefCell::new(None) };
}

/// The limits in force on this thread: those of the enclosing
/// [`with_image_limits`] call, else the process's.
pub(crate) fn image_limits() -> ImageLimits {
    image_limits_from().0
}

/// [`image_limits`] and where they came from.
pub(crate) fn image_limits_from() -> (ImageLimits, LimitsFrom) {
    SCOPED_IMAGE_LIMITS.with_borrow(Clone::clone).unwrap_or_else(|| {
        let global = *GLOBAL_IMAGE_LIMITS
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (global, LimitsFrom::Game)
    })
}

/// Sets the limits for the whole process.
pub(crate) fn set_global_image_limits(limits: ImageLimits) {
    *GLOBAL_IMAGE_LIMITS
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = limits;
}

/// Runs `f` with `limits` in force on this thread instead of the process's,
/// whatever it decodes meanwhile; the previous ones come back afterwards,
/// even if `f` panics.
pub(crate) fn with_image_limits<T>(limits: ImageLimits, f: impl FnOnce() -> T) -> T {
    with_limits_from(limits, LimitsFrom::Call, f)
}

/// [`with_image_limits`], naming where the limits came from.
fn with_limits_from<T>(limits: ImageLimits, from: LimitsFrom, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<(ImageLimits, LimitsFrom)>);
    impl Drop for Restore {
        fn drop(&mut self) {
            SCOPED_IMAGE_LIMITS.set(self.0.take());
        }
    }
    let _restore = Restore(SCOPED_IMAGE_LIMITS.replace(Some((limits, from))));
    f()
}

/// The image limits of the asset sources that have their own, by source id.
/// A cheap handle a decode job carries to its worker thread (the game's
/// limits are a process-wide setting, but a source's belong to one picture's
/// origin, which only the job knows once it has read the file).
#[derive(Clone, Default, Debug)]
pub(crate) struct SourceLimits(Arc<HashMap<String, ImageLimits>>);

impl SourceLimits {
    /// Sets (or with `None` removes) the limits of source `id`.
    pub(crate) fn set(&mut self, id: &str, limits: Option<ImageLimits>) {
        let map = Arc::make_mut(&mut self.0);
        match limits {
            Some(limits) => {
                map.insert(id.to_string(), limits);
            }
            None => {
                map.remove(id);
            }
        }
    }

    /// The limits of source `id`, if it has its own.
    pub(crate) fn get(&self, id: &str) -> Option<ImageLimits> {
        self.0.get(id).copied()
    }

    /// Every source that has limits of its own, sorted by id.
    pub(crate) fn list(&self) -> Vec<(String, ImageLimits)> {
        let mut all: Vec<_> = self.0.iter().map(|(id, l)| (id.clone(), *l)).collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all
    }

    /// Runs `f` (a decode of a file found at `origin`) under the limits of
    /// the source it came from, if that source has its own; otherwise as it
    /// is (the game's, or those of an enclosing scope).
    pub(crate) fn scope<T>(&self, origin: &Origin, f: impl FnOnce() -> T) -> T {
        match origin {
            Origin::Source { source, .. } => self.scope_source(source, f),
            Origin::File(_) => f(),
        }
    }

    /// [`scope`](Self::scope) for a source named by its id.
    pub(crate) fn scope_source<T>(&self, id: &str, f: impl FnOnce() -> T) -> T {
        match self.get(id) {
            Some(limits) => with_limits_from(limits, LimitsFrom::Source(id.to_string()), f),
            None => f(),
        }
    }
}

/// Fails with [`ErrorKind::Limit`](crate::error::ErrorKind::Limit) when a
/// `width` x `height` picture is past the [`ImageLimits`] in force: the
/// longest side, or as RGBA8 the bytes. The decoders call it with the size a
/// file's header claims, before allocating anything for it.
pub(crate) fn check_image_size(width: u64, height: u64, path: &str, what: &str) -> Result<(), crate::error::Error> {
    let (limits, from) = image_limits_from();
    let side = u64::from(limits.max_side);
    if width > side || height > side || width.saturating_mul(height).saturating_mul(4) > limits.max_bytes {
        return Err(crate::error::Error::new(
            crate::error::ErrorKind::Limit,
            format!(
                "{what} is {width} x {height} pixels, larger than the engine loads ({}; {})",
                limits.describe(),
                from.describe()
            ),
        )
        .with_path(path));
    }
    Ok(())
}

/// Decodes an image file's bytes into RGBA8. The format comes from the first
/// bytes, so a mislabelled extension doesn't matter; the extension of `path`
/// is only used for formats with no recognizable start (TGA). `what` names the
/// file for messages. A format the build leaves out fails with
/// [`ErrorKind::Unsupported`](crate::error::ErrorKind::Unsupported), naming the
/// cargo feature to enable; bytes that aren't a readable image with
/// [`ErrorKind::Decode`](crate::error::ErrorKind::Decode).
pub(crate) fn decode_image(bytes: &[u8], path: &str, what: &str) -> Result<Image, crate::error::Error> {
    // KTX2 and DDS of GPU blocks, decoded on the CPU for loaders that need
    // pixels (textures themselves upload as blocks, see `Graphics::texture_from_file`).
    #[cfg(feature = "compressed-textures")]
    if let Some(image) = crate::compressed::decode_rgba(bytes, path, what) {
        return image;
    }
    #[cfg(not(feature = "compressed-textures"))]
    if bytes.starts_with(&[0xAB, b'K', b'T', b'X', b' ', b'2', b'0', 0xBB]) {
        return Err(crate::error::Error::new(
            crate::error::ErrorKind::Unsupported,
            format!(
                "{what} is a KTX2 texture, but this build of ponko doesn't read KTX2: \
                 turn on its `compressed-textures` cargo feature"
            ),
        )
        .with_path(path));
    }
    let rgba = decode_pixels(bytes, path, what, 4)?.into_rgba8();
    Ok(Image {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

/// Decodes a picture of light (an environment) into linear RGB floats. HDR
/// and EXR files hold that already; every other image, read as
/// [`decode_image`] reads it (so a cooked one too), holds sRGB colors.
#[cfg(feature = "3d")]
pub(crate) fn decode_light(bytes: &[u8], path: &str, what: &str) -> Result<image::Rgb32FImage, crate::error::Error> {
    use image::ImageFormat::{Hdr, OpenExr};
    if matches!(image_format(bytes, path).1, Some(Hdr | OpenExr)) {
        return Ok(decode_pixels(bytes, path, what, 16)?.into_rgb32f());
    }
    let image = decode_image(bytes, path, what)?;
    let linear: [f32; 256] = std::array::from_fn(|v| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    Ok(image::Rgb32FImage::from_fn(image.width, image.height, |x, y| {
        let at = (y as usize * image.width as usize + x as usize) * 4;
        image::Rgb(std::array::from_fn(|c| linear[usize::from(image.rgba[at + c])]))
    }))
}

/// The format of an image file: whether its first bytes say so, and it.
fn image_format(bytes: &[u8], path: &str) -> (bool, Option<image::ImageFormat>) {
    match image::guess_format(bytes) {
        Ok(format) => (true, Some(format)),
        Err(_) => (false, image::ImageFormat::from_path(path).ok()),
    }
}

/// [`decode_image`] in the file's own pixels, of up to `pixel_bytes` each:
/// the limit on decoded bytes counts 4 for each.
fn decode_pixels(
    bytes: &[u8],
    path: &str,
    what: &str,
    pixel_bytes: u64,
) -> Result<image::DynamicImage, crate::error::Error> {
    let (by_magic, format) = image_format(bytes, path);
    if let Some(format) = format.filter(|f| !f.reading_enabled()) {
        return Err(format_unavailable(format, what, path, by_magic));
    }
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes));
    match format {
        Some(format) => reader.set_format(format),
        None => {
            reader = reader.with_guessed_format().map_err(|e| {
                crate::error::Error::decode(
                    path,
                    sniff::not_a(
                        sniff::Class::Image,
                        what,
                        &sniff::Sniff::of(bytes),
                        Some(&e.to_string()),
                    ),
                )
            })?
        }
    }
    // The size in the header first: a few bytes can claim an image of
    // gigabytes, which is refused before anything is allocated.
    let (in_force, from) = image_limits_from();
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(in_force.max_side);
    limits.max_image_height = Some(in_force.max_side);
    limits.max_alloc = Some(in_force.max_bytes.saturating_mul(pixel_bytes / 4));
    reader.limits(limits);
    let decoded = reader.decode().map_err(|e| match e {
        image::ImageError::Limits(_) => crate::error::Error::new(
            crate::error::ErrorKind::Limit,
            format!(
                "{what} is larger than the engine loads ({}; {}): {e}",
                in_force.describe(),
                from.describe()
            ),
        )
        .with_path(path),
        e => crate::error::Error::decode(
            path,
            sniff::not_a(
                sniff::Class::Image,
                what,
                &sniff::Sniff::of(bytes),
                Some(&e.to_string()),
            ),
        ),
    })?;
    check_image_size(u64::from(decoded.width()), u64::from(decoded.height()), path, what)?;
    Ok(decoded)
}

/// Fuzzing entry point for texture files as a game ships them (`ponko
/// cook` writes KTX2; loose PNG, JPEG and the other image formats): the
/// bytes decoded as the loaders do, for a GPU with every block format and
/// for one with none (decoded to RGBA8 on the CPU), and as a streamed PNG
/// a slice at a time. Errors are fine; a crash, a hang or an allocation
/// past the image limits is a finding.
#[cfg(any(test, fuzzing))]
#[doc(hidden)]
pub fn fuzz_texture(bytes: &[u8]) {
    let _ = decode_image(bytes, "t.png", "t");
    // TGA has no magic bytes: found from the extension only.
    let _ = decode_image(bytes, "t.tga", "t");
    #[cfg(feature = "compressed-textures")]
    for gpu in [
        crate::compressed::GpuFormats::ALL,
        crate::compressed::GpuFormats::default(),
    ] {
        let _ = crate::compressed::decode(bytes, "t.ktx2", "t", gpu);
    }
    let shared = std::sync::Arc::new(bytes.to_vec());
    if let Some(mut slices) = group::sliced::PngSlices::new(&shared) {
        while let Ok(false) = slices.step() {}
    }
}

/// How to apply a loaded data file's text to the world (kept for reloads).
pub(crate) type DataLoader = Box<dyn Fn(&mut World, &[u8]) -> Result<(), crate::error::Error>>;

/// A [`DataLoader`] of a file that is UTF-8 text.
pub(crate) fn text_loader(apply: impl Fn(&mut World, &str) -> Result<(), crate::error::Error> + 'static) -> DataLoader {
    Box::new(move |world, bytes| {
        let text = std::str::from_utf8(bytes)
            .map_err(|e| crate::error::Error::new(crate::error::ErrorKind::Decode, format!("not UTF-8 text: {e}")))?;
        apply(world, text)
    })
}

/// Whether `path` is a table with cells rather than JSON.
fn is_table(path: &str) -> bool {
    let ending = path.rsplit('.').next().unwrap_or("");
    ending.eq_ignore_ascii_case("csv") || ending.eq_ignore_ascii_case("tsv")
}

/// Asset files: `ctx.assets`.
///
/// ```no_run
/// use ponko::prelude::*;
///
/// #[derive(serde::Deserialize)]
/// struct Rules {
///     speed: f32,
/// }
///
/// fn setup(ctx: &mut Ctx) {
///     // `assets/rules.json`, read again when it changes during development.
///     ctx.assets.load_resource::<Rules>(&mut ctx.world, "rules.json");
/// }
/// ```
///
/// - **What lives here:** where named assets are read from
///   ([`add_source`](Self::add_source)), your own asset types
///   ([`load_with`](Self::load_with)), data files that fill resources and
///   components and follow their files, saving scenes and prefabs, and
///   what hot reload changed this frame. Textures, fonts, meshes and
///   shaders load through `ctx.gfx` and sounds through `ctx.audio`, from
///   the same sources. [`Ctx::load_scene`](crate::ctx::Ctx::load_scene) and
///   [`Ctx::spawn_prefab`](crate::ctx::Ctx::spawn_prefab) stay on `Ctx`: they
///   load through every service.
/// - **When to call it:** add sources first, in setup; load data files in
///   setup too (with hot reload on they are applied again when their files
///   change, at the start of a frame). Read what was reloaded from any
///   system, and save from any system.
/// - **What it needs:** no window, GPU or audio device. Saving writes to
///   `assets/`; web builds save only with the `editor` feature (into the
///   browser's storage, see the guide's "Saving in a browser"). The calls that read or
///   write entities and resources take the world (`&mut ctx.world`), so
///   `ctx.assets` borrows apart from it.
#[derive(Default)]
pub struct Assets {
    /// Asset sources added with `add_source`, asked before `assets/`.
    /// Shared with the services that load files.
    pub(crate) asset_sources: SharedSources,
    /// Asset hot reload: which files loaded assets came from. Shared too.
    pub(crate) watcher: crate::hot_reload::SharedWatcher,
    /// Textures reloaded at the start of this frame.
    pub(crate) reloaded_textures: Vec<crate::texture::Texture>,
    /// Names of every file reloaded at the start of this frame.
    pub(crate) reloaded_files: Vec<String>,
    /// Scratch for the watcher's changes, kept so checks don't allocate.
    pub(crate) reload_pending: Vec<(Asset, PathBuf, String)>,
    /// When this frame's reloading began: what was said of a file before is
    /// settled once it loads.
    pub(crate) reload_began: Option<web_time::Instant>,
    /// How to apply each loaded data file's text (`load_resource`).
    pub(crate) data_loaders: Vec<DataLoader>,
    /// Parsed prefab files, by name (`Ctx::spawn_prefab`).
    pub(crate) prefabs: crate::scene::PrefabFiles,
    /// Levels and maps read ahead, for one load each.
    pub(crate) prepared: crate::scene::Prepared,
    /// Changes to parts a prefab doesn't have that were said already.
    pub(crate) reported_parts: std::collections::HashSet<String>,
    /// Fields of reflected components that name assets, and how to load
    /// them before a scene or prefab is spawned (`scene_asset_field`).
    pub(crate) scene_asset_fields: Vec<crate::scene::SceneAssetField>,
    /// Asset groups started with `start_group`.
    pub(crate) groups: group::Groups,
}

impl Assets {
    /// Whether files loaded from `assets/` are watched and reloaded when
    /// they change (see [`Game::hot_reload`](crate::game::Game::hot_reload)).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).hot_reload(false).run_headless_with(0, |ctx| {
    ///     assert!(!ctx.assets.hot_reload());
    /// });
    /// ```
    #[must_use]
    pub fn hot_reload(&self) -> bool {
        self.watcher.on()
    }

    /// The [`ImageLimits`] the image decoders apply now (the defaults
    /// unless [`Game::image_limits`](crate::game::Game::image_limits) or
    /// [`set_image_limits`](Self::set_image_limits) changed them).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     assert_eq!(ctx.assets.image_limits(), ponko::assets::ImageLimits::default());
    /// });
    /// ```
    #[must_use]
    pub fn image_limits(&self) -> ImageLimits {
        image_limits()
    }

    /// Changes the [`ImageLimits`] for every image decoder from now on:
    /// call it once in setup (or use
    /// [`Game::image_limits`](crate::game::Game::image_limits) before the
    /// game starts). Pictures already loaded stay as they are.
    ///
    /// The limits are for the whole process, not for this game: they stay
    /// until set again, so a test that lowers them puts the defaults
    /// ([`ImageLimits::default`]) back afterwards. To decode a single
    /// untrusted picture under tighter limits without touching these, use
    /// [`Graphics::try_decode_texture`](crate::gfx::Graphics::try_decode_texture).
    ///
    /// ```
    /// use ponko::assets::ImageLimits;
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     // Avatars from players: nothing past 2 048 pixels or 16 MiB.
    ///     ctx.assets.set_image_limits(ImageLimits::new(2_048, 16 << 20));
    ///     assert_eq!(ctx.assets.image_limits().max_side, 2_048);
    ///     ctx.assets.set_image_limits(ImageLimits::default());
    /// });
    /// ```
    pub fn set_image_limits(&mut self, limits: ImageLimits) {
        set_global_image_limits(limits);
    }

    /// Gives asset source `id` image limits of its own: pictures read from
    /// it (a mod pack, a download cache, a folder) are decoded under
    /// `limits`, and everything else under the game's
    /// ([`image_limits`](Self::image_limits)). Tighten a source you don't
    /// trust, raise one that holds large source art. A picture refused
    /// because of them says so: the message names the limits and the source
    /// they belong to.
    ///
    /// The source need not be added yet, so a mod source the engine mounts
    /// later can be limited in setup (the mounted mods' id is
    /// `"mods"`, `ponko::mods::SOURCE_ID`). The limits apply to what is loaded from now on, on
    /// worker threads too (asset groups, streamed textures); what is
    /// already loaded stays. A model's pictures are decoded under the limits
    /// of the source the model came from.
    ///
    /// ```
    /// use ponko::assets::{ImageLimits, MemorySource};
    /// use ponko::error::ErrorKind;
    /// # use ponko::prelude::*;
    /// # fn png(side: u32) -> Vec<u8> {
    /// #     let mut bytes = Vec::new();
    /// #     image::RgbaImage::new(side, side)
    /// #         .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
    /// #     bytes
    /// # }
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.assets.add_source(MemorySource::new("downloads").with("avatar.png", png(64)));
    ///     ctx.assets.add_source(MemorySource::new("built-in").with("logo.png", png(64)));
    ///     ctx.assets.set_source_image_limits("downloads", ImageLimits::new(32, 1 << 20));
    ///     let err = ctx.gfx.try_load_texture("avatar.png").unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::Limit);
    ///     assert!(ctx.gfx.try_load_texture("logo.png").is_ok()); // the game's limits
    /// });
    /// ```
    pub fn set_source_image_limits(&mut self, id: &str, limits: ImageLimits) {
        self.asset_sources.set_image_limits(id, Some(limits));
    }

    /// Takes back the image limits of source `id`: its pictures follow the
    /// game's again. Does nothing if it had none.
    pub fn clear_source_image_limits(&mut self, id: &str) {
        self.asset_sources.set_image_limits(id, None);
    }

    /// The image limits source `id` has of its own, or `None` if its
    /// pictures follow the game's ([`image_limits`](Self::image_limits)).
    ///
    /// ```
    /// use ponko::assets::{ImageLimits, MemorySource};
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     assert_eq!(ctx.assets.source_image_limits("mods"), None);
    ///     ctx.assets.set_source_image_limits("mods", ImageLimits::new(1_024, 8 << 20));
    ///     assert_eq!(ctx.assets.source_image_limits("mods"), Some(ImageLimits::new(1_024, 8 << 20)));
    /// });
    /// ```
    #[must_use]
    pub fn source_image_limits(&self, id: &str) -> Option<ImageLimits> {
        self.asset_sources.image_limits().get(id)
    }

    /// Every source that has image limits of its own, as (source id,
    /// limits), sorted by id: what the control endpoint and the inspector
    /// show next to the game's.
    #[must_use]
    pub fn image_limit_sources(&self) -> Vec<(String, ImageLimits)> {
        self.asset_sources.image_limits().list()
    }

    /// The image limits in force, as the control endpoint (`assets.image_limits`)
    /// shows them: the game's, and each source's own.
    pub(crate) fn image_limits_json(&self) -> Value {
        let limits = |l: ImageLimits| json!({ "max_side": l.max_side, "max_bytes": l.max_bytes });
        let sources: Vec<Value> = self
            .image_limit_sources()
            .into_iter()
            .map(|(id, l)| json!({ "source": id, "max_side": l.max_side, "max_bytes": l.max_bytes }))
            .collect();
        json!({ "game": limits(self.image_limits()), "sources": sources })
    }

    /// [`add_source`](Self::add_source) with image limits of its own for
    /// the pictures it provides, as
    /// [`set_source_image_limits`](Self::set_source_image_limits) does.
    ///
    /// # Panics
    /// As [`add_source`](Self::add_source).
    pub fn add_source_with_image_limits(&mut self, source: impl crate::assets::AssetSource, limits: ImageLimits) {
        let id = source.id().to_string();
        self.add_source(source);
        self.set_source_image_limits(&id, limits);
    }

    /// [`add_background_source`](Self::add_background_source) with image
    /// limits of its own for the pictures it provides.
    ///
    /// # Panics
    /// As [`add_background_source`](Self::add_background_source).
    pub fn add_background_source_with_image_limits(
        &mut self,
        source: impl crate::assets::AssetSource + Send + Sync,
        limits: ImageLimits,
    ) {
        let id = source.id().to_string();
        self.add_background_source(source);
        self.set_source_image_limits(&id, limits);
    }

    /// Adds a place to load named assets from. Added sources are asked in
    /// the order they were added, all before the `assets/` folder.
    ///
    /// Every load by name goes through it: [`load_texture`](crate::gfx::Graphics::load_texture),
    /// [`load_font`](crate::gfx::Graphics::load_font), [`load_resource`](Self::load_resource),
    /// [`load_scene`](crate::ctx::Ctx::load_scene), [`spawn_prefab`](crate::ctx::Ctx::spawn_prefab)
    /// (and the textures their scenes name), [`load_sound`](crate::audio::Audio::load_sound),
    /// [`load_with`](Self::load_with) and, with the `3d` feature,
    /// meshes, skeletons and animation clips (and the files a glTF refers to),
    /// shaders, screen effects and compute passes.
    ///
    /// Not covered yet: [`load_stream`](crate::audio::Audio::load_stream) (music streamed
    /// from a file), texture arrays and reflection probe images still come
    /// only from `assets/`.
    ///
    /// Assets from sources are never hot reloaded: only files found in
    /// `assets/` are watched. See [`AssetSource`] for
    /// names, caching and hot reload.
    ///
    /// Add sources in setup, before loading what they hold: assets loaded
    /// earlier stay cached where they were found.
    ///
    /// ```
    /// use ponko::assets::MemorySource;
    /// # use ponko::prelude::*;
    /// #[derive(serde::Deserialize)]
    /// struct Rules {
    ///     speed: f32,
    /// }
    ///
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.assets.add_source(MemorySource::new("built-in").with("rules.json", r#"{"speed": 30}"#));
    ///     ctx.assets.load_resource::<Rules>(&mut ctx.world, "rules.json");
    ///     assert_eq!(ctx.world.resource::<Rules>().speed, 30.0);
    /// });
    /// ```
    ///
    /// # Panics
    /// If the source's id is empty or a source with that id was already added.
    pub fn add_source(&mut self, source: impl crate::assets::AssetSource) {
        self.asset_sources.add(Slot::Game(Box::new(source)));
    }

    /// Adds a source worker threads may read too, as
    /// [`add_source`](Self::add_source) does otherwise (asked in the order
    /// added, all before `assets/`). [Asset groups](AssetGroup) and
    /// [`stream_texture`](crate::gfx::Graphics::stream_texture) read assets
    /// from it on a worker, so a slow source (a big pack, a network cache)
    /// never holds up a frame; [`MemorySource`] and [`PackSource`] qualify.
    /// A source from `add_source` is read on the game thread, as its trait
    /// may need; one added after a background source makes every search
    /// that reaches it run on the game thread, to keep the order sources
    /// are asked in.
    ///
    /// ```
    /// use ponko::assets::MemorySource;
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.assets
    ///         .add_background_source(MemorySource::new("level-1").with("rules.json", r#"{"speed": 30}"#));
    ///     assert!(ctx.assets.has_source("level-1"));
    /// });
    /// ```
    ///
    /// # Panics
    /// If the source's id is empty or a source with that id was already added.
    pub fn add_background_source(&mut self, source: impl crate::assets::AssetSource + Send + Sync) {
        self.asset_sources.add(Slot::Background(Arc::new(source)));
    }

    /// Whether a source with id `id` was added with
    /// [`add_source`](Self::add_source), for code that adds a source only
    /// once (`add_source` panics on a duplicate id).
    ///
    /// ```
    /// use ponko::assets::MemorySource;
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     assert!(!ctx.assets.has_source("built-in"));
    ///     ctx.assets.add_source(MemorySource::new("built-in"));
    ///     assert!(ctx.assets.has_source("built-in"));
    /// });
    /// ```
    pub fn has_source(&self, id: &str) -> bool {
        self.asset_sources.has(id)
    }

    /// The names of the assets that start with `prefix`, sorted, each once:
    /// all files of a folder and the folders in it (`"data/vehicles/"`), so
    /// that adding a vehicle is adding a file. It looks where the loads
    /// look: in the sources a game added, the mounted mods, `assets/` and
    /// the pack of a packaged game. No file is read, but the folder is, on
    /// each call: ask in setup.
    ///
    /// ```
    /// use ponko::assets::MemorySource;
    /// # use ponko::prelude::*;
    /// #[derive(serde::Deserialize)]
    /// struct Vehicle { name: String, speed: f32 }
    ///
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.assets.add_source(
    ///         MemorySource::new("built-in")
    ///             .with("data/vehicles/bus.json", r#"{"name": "Bus", "speed": 17}"#)
    ///             .with("data/vehicles/truck.json", r#"{"name": "Truck", "speed": 14}"#),
    ///     );
    ///     let mut all = Vec::new();
    ///     for file in ctx.assets.files_under("data/vehicles/") {
    ///         let vehicle: Vehicle = ctx
    ///             .assets
    ///             .load_with(&file, |bytes| {
    ///                 serde_json::from_slice(bytes).map_err(|e| Error::new(ErrorKind::Json, e.to_string()))
    ///             })
    ///             .unwrap();
    ///         all.push(vehicle);
    ///     }
    ///     assert_eq!(all[0].name, "Bus");
    ///     assert_eq!(all[1].speed, 14.0);
    /// });
    /// ```
    ///
    /// In a browser the files are those of the page's pack and of
    /// `assets/index.json`. A source that can't list its files
    /// ([`AssetSource::names`]) is left out.
    pub fn files_under(&self, prefix: &str) -> Vec<String> {
        self.asset_sources.files_under(prefix)
    }

    /// Reads asset `name` (from the added sources, then `assets/`) and
    /// decodes it with `decode` on the CPU: your own asset type, with no
    /// registration. Nothing is cached and nothing is watched: it reads and
    /// decodes each call, so keep the result.
    ///
    /// `decode` gets the bytes and returns your value, or a [`crate::error::Error`]
    /// (usually [`ErrorKind::Decode`](crate::error::ErrorKind::Decode)), which is
    /// reported with the asset's name and source in front of its message.
    ///
    /// ```
    /// use ponko::assets::MemorySource;
    /// # use ponko::prelude::*;
    /// /// A level in a tiny made-up format: one row of tiles per line.
    /// struct Tiles(Vec<Vec<u8>>);
    ///
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.assets.add_source(MemorySource::new("built-in").with("levels/one.tiles", "##.\n#..\n"));
    ///     let level = ctx
    ///         .assets
    ///         .load_with("levels/one.tiles", |bytes| {
    ///             let text = std::str::from_utf8(bytes).map_err(|e| Error::new(ErrorKind::Decode, e.to_string()))?;
    ///             Ok(Tiles(text.lines().map(|row| row.bytes().collect()).collect()))
    ///         })
    ///         .unwrap();
    ///     assert_eq!(level.0.len(), 2);
    ///     assert_eq!(level.0[0], b"##.");
    /// });
    /// ```
    ///
    /// # Errors
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound) if no source has
    /// the asset (the message says where it looked), [`Io`](crate::error::ErrorKind::Io)
    /// if reading it fails, and `decode`'s error, with its kind, if it fails.
    /// The error's path is `name`.
    pub fn load_with<T>(
        &self,
        name: &str,
        decode: impl FnOnce(&[u8]) -> Result<T, crate::error::Error>,
    ) -> Result<T, crate::error::Error> {
        let _loading = crate::slow_frames::loading("load_with", name);
        let found = self.asset_sources.find(name)?;
        let origin = found.origin.clone();
        let bytes = found.into_bytes().map_err(|e| e.with_path(name))?;
        // Pictures it decodes follow the limits of the source the file came from.
        let limits = self.asset_sources.image_limits();
        limits.scope(&origin, || decode(&bytes)).map_err(|e| {
            e.context(format!("{} could not be decoded", origin.describe(name)))
                .with_path(name)
        })
    }

    /// Reads asset `name` as UTF-8 text from the first source that has it.
    pub(crate) fn read_text(&self, name: &str) -> Result<(Origin, String), crate::error::Error> {
        let found = self.asset_sources.find(name)?;
        let origin = found.origin.clone();
        Ok((origin, found.into_text(name)?))
    }

    /// Loads resource `R` from a JSON file in `assets/`. With [hot
    /// reload](crate::game::Game::hot_reload) on, editing the file replaces the
    /// resource while the game runs: tune numbers without restarting. A file
    /// that doesn't parse keeps the old values and prints why.
    ///
    /// # Panics
    /// If the file is missing or isn't valid JSON for `R` (with the line and
    /// column).
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// #[derive(serde::Deserialize)]
    /// struct Rules {
    ///     speed: f32,
    ///     damage: f32,
    /// }
    ///
    /// Game::new("Tuning", 800, 600)
    ///     .setup(|ctx| {
    ///         ctx.assets.load_resource::<Rules>(&mut ctx.world, "rules.json"); // {"speed": 30, "damage": 2}
    ///         |ctx: &mut Ctx| {
    ///             let speed = ctx.world.resource::<Rules>().speed;
    ///             // ...
    ///         }
    ///     })
    ///     .run();
    /// ```
    #[track_caller]
    pub fn load_resource<R: Send + Sync + 'static + serde::de::DeserializeOwned>(
        &mut self,
        world: &mut World,
        path: &str,
    ) {
        self.try_load_resource::<R>(world, path).or_panic();
    }

    /// Loads and replaces a deserialized resource, with the same hot reload
    /// behavior as [`Self::load_resource`], returning errors instead of panicking.
    ///
    /// # Errors
    /// Returns a source/read/JSON error with `path`. Failed loads leave the
    /// existing resource unchanged and do not register a reload callback.
    pub fn try_load_resource<R: Send + Sync + 'static + serde::de::DeserializeOwned>(
        &mut self,
        world: &mut World,
        path: &str,
    ) -> Result<(), crate::error::Error> {
        let _loading = crate::slow_frames::loading("load_resource", path);
        crate::reflect::resource_from_file(world, std::any::type_name::<R>());
        self.load_data(
            world,
            path,
            text_loader(|world: &mut World, text: &str| {
                let value: R = serde_json::from_str(text)?;
                world.insert_resource(value);
                Ok(())
            }),
        )
    }

    /// Loads a CSV file as the [`Table<T>`](crate::table::Table) resource: a
    /// typed row for each of the file's, found by its first column. With [hot
    /// reload](crate::game::Game::hot_reload) on, saving the file in the
    /// spreadsheet changes the running game; one with a mistake keeps the old
    /// rows and says which row and column is wrong.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// #[derive(serde::Deserialize)]
    /// struct Item {
    ///     name: String,
    ///     price: u32,
    /// }
    ///
    /// ctx.assets.load_table::<Item>(&mut ctx.world, "items.csv");
    /// let price = ctx.world.resource::<Table<Item>>()["bow"].price;
    /// # }
    /// ```
    ///
    /// Two files with the same kind of row need two types:
    /// `struct Seed(Item);`.
    ///
    /// # Panics
    /// If the file is missing or a cell doesn't fit its field, with the row
    /// and the column. [`try_load_table`](Self::try_load_table) returns the
    /// error instead.
    #[track_caller]
    pub fn load_table<T: Send + Sync + 'static + serde::de::DeserializeOwned>(
        &mut self,
        world: &mut World,
        path: &str,
    ) {
        self.try_load_table::<T>(world, path).or_panic();
    }

    /// [`load_table`](Self::load_table), returning the error instead of
    /// panicking: a failed load leaves the table as it was.
    ///
    /// # Errors
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound) if no source
    /// has the file, or [`Decode`](crate::error::ErrorKind::Decode) with a line
    /// for each mistake: `items.csv: row 14, price: "4O" is not a number`.
    pub fn try_load_table<T: Send + Sync + 'static + serde::de::DeserializeOwned>(
        &mut self,
        world: &mut World,
        path: &str,
    ) -> Result<(), crate::error::Error> {
        let _loading = crate::slow_frames::loading("load_table", path);
        let name = path.to_string();
        self.load_data(
            world,
            path,
            Box::new(move |world: &mut World, bytes: &[u8]| {
                let (table, unused) = crate::table::from_file::<T>(bytes)
                    .map_err(|wrong| crate::error::Error::new(crate::error::ErrorKind::Decode, wrong.join("\n")))?;
                for column in unused {
                    ponko_base::say!(
                        Warn in &name,
                        "{name}: the game doesn't use the column \"{column}\" (name it \"#{column}\" if it is for people)"
                    );
                }
                world.insert_resource(table);
                Ok(())
            }),
        )
    }

    /// Loads a string table file (see [`crate::locale`] for the formats) into
    /// the [`Strings`](crate::locale::Strings) resource, which it adds if the
    /// world has none: a JSON file with one language, or a CSV file with a
    /// column for each. The first language loaded is the reference language and
    /// the current one. With [hot reload](crate::game::Game::hot_reload) on,
    /// editing the file replaces the table while the game runs, and UI nodes
    /// that hold a key show the new text; a file that doesn't parse keeps
    /// the old table and prints why.
    ///
    /// ```
    /// use ponko::assets::MemorySource;
    /// # use ponko::prelude::*;
    /// use ponko::locale::Strings;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.assets.add_source(MemorySource::new("built-in")
    ///         .with("lang/en.json", r#"{"language": "en", "strings": {"play": "Play"}}"#)
    ///         .with("lang/es.json", r#"{"language": "es", "strings": {"play": "Jugar"}}"#));
    ///     ctx.assets.load_strings(&mut ctx.world, "lang/en.json");
    ///     ctx.assets.load_strings(&mut ctx.world, "lang/es.json");
    ///     let strings = ctx.world.resource_mut::<Strings>();
    ///     strings.set_language("es");
    ///     assert_eq!(strings.get("play"), "Jugar");
    /// });
    /// ```
    ///
    /// # Panics
    /// If the file is missing or isn't a string table, with the engine's
    /// message (it starts with `ponko:`). [`try_load_strings`](Self::try_load_strings)
    /// returns the error instead.
    #[track_caller]
    pub fn load_strings(&mut self, world: &mut World, path: &str) {
        self.try_load_strings(world, path).or_panic();
    }

    /// [`load_strings`](Self::load_strings), returning the error instead of
    /// panicking: the format and hot reload are the same, and a failed load
    /// leaves the tables as they were.
    ///
    /// # Errors
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound) if no source
    /// has the file, [`Decode`](crate::error::ErrorKind::Decode) if it isn't a
    /// valid string table, or [`Json`](crate::error::ErrorKind::Json) for malformed
    /// JSON (see [`StringTable::from_json`](crate::locale::StringTable::from_json)
    /// and [`all_from_csv`](crate::locale::StringTable::all_from_csv)).
    pub fn try_load_strings(&mut self, world: &mut World, path: &str) -> Result<(), crate::error::Error> {
        self.load_languages(world, path, &[])
    }

    /// [`try_load_strings`](Self::try_load_strings); of a table with several
    /// languages only those `listed`, in that order, unless it is empty.
    pub(crate) fn load_languages(
        &mut self,
        world: &mut World,
        path: &str,
        listed: &[String],
    ) -> Result<(), crate::error::Error> {
        use crate::locale::{StringTable, Strings};
        let _loading = crate::slow_frames::loading("load_strings", path);
        let insert = |world: &mut World, tables: Vec<StringTable>| {
            if world.get_resource::<Strings>().is_none() {
                world.insert_resource(Strings::default());
            }
            let strings = world.resource_mut::<Strings>();
            for table in tables {
                strings.insert(table);
            }
        };
        let apply = if is_table(path) {
            let listed = listed.to_vec();
            Box::new(move |world: &mut World, bytes: &[u8]| {
                let wrong = |why: String| crate::error::Error::new(crate::error::ErrorKind::Decode, why);
                let text = ponko_base::csv::decode(bytes).map_err(wrong)?;
                let mut tables = StringTable::all_from_csv(&text)?;
                if !listed.is_empty() {
                    let mut all = tables;
                    tables = Vec::with_capacity(listed.len());
                    for language in &listed {
                        let at = all.iter().position(|t| t.language() == language);
                        let at = at.ok_or_else(|| wrong(format!("row 1: there is no column \"{language}\"")))?;
                        tables.push(all.swap_remove(at));
                    }
                }
                insert(world, tables);
                Ok(())
            }) as DataLoader
        } else {
            text_loader(move |world: &mut World, text: &str| {
                insert(world, vec![StringTable::from_json(text)?]);
                Ok(())
            })
        };
        self.load_data(world, path, apply)
    }

    /// Loads a JSON file into the reflected component `T` of `entity` (object
    /// fields merge), reloading it when the file changes. Like every
    /// reflection edit it returns its errors (a runtime operation: the
    /// entity may be gone) instead of panicking; [`load_resource`](Self::load_resource)
    /// is the typed, panicking loader that replaces a whole resource. `T` must be
    /// registered with `World::reflect`; the name the file is applied under
    /// comes from the type, so it can't drift from it.
    /// ```
    /// # use ponko::prelude::*;
    /// # #[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
    /// # struct Stats { hp: f32 }
    /// # fn f(ctx: &mut Ctx, e: Entity) -> Result<(), ponko::prelude::Error> {
    /// ctx.assets.load_reflected_component_json::<Stats>(&mut ctx.world, "stats.json", e)?;
    /// # Ok(()) }
    /// ```
    ///
    /// # Errors
    ///
    /// As [`load_reflected_resource_json`](Self::load_reflected_resource_json), and
    /// [`ErrorKind::BadHandle`](crate::error::ErrorKind::BadHandle) if `entity` is dead.
    pub fn load_reflected_component_json<T: 'static>(
        &mut self,
        world: &mut World,
        path: &str,
        entity: Entity,
    ) -> Result<(), crate::error::Error> {
        self.load_reflected_component_json_named(
            world,
            path,
            entity,
            &crate::reflect::short_name(std::any::type_name::<T>()),
        )
    }

    /// Loads a JSON file into the reflected component `component` of `entity`
    /// by name: the C and C++ way, and for components registered by name.
    /// Rust code that has the type uses
    /// [`load_reflected_component_json`](Self::load_reflected_component_json).
    #[doc(hidden)]
    pub fn load_reflected_component_json_named(
        &mut self,
        world: &mut World,
        path: &str,
        entity: Entity,
        component: &str,
    ) -> Result<(), crate::error::Error> {
        let component = component.to_string();
        self.load_data(
            world,
            path,
            text_loader(move |world: &mut World, text: &str| {
                let value: serde_json::Value = serde_json::from_str(text)?;
                Ok(world.set_json(entity, &component, value)?)
            }),
        )
    }

    /// Loads a JSON file into the reflected resource `T` (object fields
    /// merge; it's added if missing), reloading it when the file changes.
    /// `T` must be registered with `World::reflect_resource`; the name comes
    /// from the type. Unlike [`load_resource`](Self::load_resource) this
    /// merges into the existing value instead of replacing it.
    /// ```
    /// # use ponko::prelude::*;
    /// # #[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
    /// # struct Rules { speed: f32 }
    /// # fn f(ctx: &mut Ctx) -> Result<(), ponko::prelude::Error> {
    /// ctx.assets.load_reflected_resource_json::<Rules>(&mut ctx.world, "rules.json")?;
    /// # Ok(()) }
    /// ```
    ///
    /// # Errors
    ///
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound) if the file is
    /// missing or `T` isn't registered, [`Io`](crate::error::ErrorKind::Io) if it
    /// can't be read, [`Decode`](crate::error::ErrorKind::Decode) if it isn't UTF-8
    /// and [`Json`](crate::error::ErrorKind::Json) if it isn't valid JSON for `T`.
    /// The error's path is `path`.
    pub fn load_reflected_resource_json<T: 'static>(
        &mut self,
        world: &mut World,
        path: &str,
    ) -> Result<(), crate::error::Error> {
        self.load_reflected_resource_json_named(world, path, &crate::reflect::short_name(std::any::type_name::<T>()))
    }

    /// Loads a JSON file into the reflected resource `name` by name: the C
    /// and C++ way. Rust code that has the type uses
    /// [`load_reflected_resource_json`](Self::load_reflected_resource_json).
    #[doc(hidden)]
    pub fn load_reflected_resource_json_named(
        &mut self,
        world: &mut World,
        path: &str,
        name: &str,
    ) -> Result<(), crate::error::Error> {
        let name = name.to_string();
        self.load_data(
            world,
            path,
            text_loader(move |world: &mut World, text: &str| {
                let value: serde_json::Value = serde_json::from_str(text)?;
                Ok(world.set_resource_json(&name, value)?)
            }),
        )
    }

    /// The JSON file `path`, read once: for the C functions that read lists.
    #[doc(hidden)]
    pub fn read_json_value(&self, path: &str) -> Result<serde_json::Value, crate::error::Error> {
        let (_, text) = self.read_text(path)?;
        serde_json::from_str(&text).map_err(|e| crate::error::json_syntax(&text, &e).context(path).with_path(path))
    }

    /// Reads `path`, hands it to `apply`, and does so again when it changes.
    pub(crate) fn load_data(
        &mut self,
        world: &mut World,
        path: &str,
        apply: DataLoader,
    ) -> Result<(), crate::error::Error> {
        let found = self.asset_sources.find(path)?;
        let origin = found.origin.clone();
        let bytes = found.into_bytes().map_err(|e| e.with_path(path))?;
        apply(world, &bytes).map_err(|e| e.context(path).with_path(path))?;
        self.data_loaders.push(apply);
        if let Origin::File(file) = origin {
            self.watcher.watch(path, file, Asset::Data(self.data_loaders.len() - 1));
        }
        Ok(())
    }

    /// Names of the files (as you loaded them) that changed and were
    /// reloaded at the start of this frame, textures and data alike. Use it
    /// to redo work that depends on them.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// if ctx.assets.reloaded_files().iter().any(|f| f == "map.json") {
    ///     println!("map changed: rebuilding the flow fields");
    /// }
    /// # }
    /// ```
    pub fn reloaded_files(&self) -> &[String] {
        &self.reloaded_files
    }

    /// Textures whose files changed and were reloaded at the start of this
    /// frame (with [hot reload](crate::game::Game::hot_reload) on). They keep their
    /// handles, so sprites show the new image by themselves; use this to redo
    /// anything you computed from an image, such as a level read from its pixels.
    /// The handles in the list have the size the image has now.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, level: Texture) {
    /// if ctx.assets.reloaded_textures().contains(&level) {
    ///     println!("level image changed: rebuilding the map");
    /// }
    /// # }
    /// ```
    pub fn reloaded_textures(&self) -> &[crate::texture::Texture] {
        &self.reloaded_textures
    }

    /// File `name` was read again without a mistake: what was said about it
    /// before is settled.
    pub(crate) fn settle(&self, name: &str) {
        if let Some(began) = self.reload_began {
            ponko_base::messages::repaired(name, began);
        }
    }

    pub(crate) fn report_reload(&mut self, name: String, applied: Result<(), String>) {
        match applied {
            Ok(()) => {
                self.settle(&name);
                ponko_base::say!(Done in &name, "reloaded {name}");
                self.reloaded_files.push(name);
            }
            Err(e) => ponko_base::say!(Error in &name, "could not reload {name} (keeping the old one): {e}"),
        }
    }
}

/// Takes the references of `e`'s `components` to entities outside the prefab
/// at `path` out of it, and says which they were: a copy spawned later, or in
/// another level, can't find them.
pub(crate) fn drop_references(
    world: &World,
    path: &str,
    e: Entity,
    inside: &std::collections::HashSet<Entity>,
    components: &mut Value,
) {
    let label = |e: Entity| match world.get::<crate::hierarchy::EntityName>(e) {
        Some(name) => format!("entity {} (\"{name}\")", e.to_bits()),
        None => format!("entity {}", e.to_bits()),
    };
    for (component, field, to) in crate::reflect::drop_outside_references(world, components, inside) {
        let place = if field.is_empty() {
            component
        } else {
            format!("{component}.{field}")
        };
        ponko_base::say!(Warn in path,
            "prefab {path}: `{place}` of {} names {}, which isn't in the prefab, so in a spawned copy it names \
             nobody: set it after spawning, or attach that entity to the prefab's root before saving",
            label(e),
            label(to)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn missing_assets_suggest_case_and_extension_near_misses() {
        let root = std::env::temp_dir().join(format!("ponko-nearby-assets-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("Wall.PNG"), []).unwrap();
        std::fs::write(root.join("wall.jpg"), []).unwrap();
        let suggestions = nearby_assets("wall.png", std::slice::from_ref(&root), &[]);
        assert!(suggestions.contains("Wall.PNG"), "{suggestions}");
        assert!(suggestions.contains("wall.jpg"), "{suggestions}");
        assert!(suggestions.contains("Check spelling and case"), "{suggestions}");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(not(feature = "compressed-textures"))]
    #[test]
    fn ktx2_files_without_the_feature_name_it() {
        let header = [
            0xAB, b'K', b'T', b'X', b' ', b'2', b'0', 0xBB, b'\r', b'\n', 0x1A, b'\n',
        ];
        let Err(err) = decode_image(&header, "rock.ktx2", "rock.ktx2") else {
            panic!("decoded");
        };
        assert_eq!(err.kind(), crate::error::ErrorKind::Unsupported);
        assert!(err.to_string().contains("rock.ktx2"), "{err}");
        assert!(err.message().contains("compressed-textures"), "{err}");
    }

    /// The usual disks of macOS and Windows take `Hero.png` for `hero.png`;
    /// a pack doesn't. On any system `./` and `//` are such slips too.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn a_name_only_this_disk_understands_is_told_the_real_one() {
        let root = std::env::temp_dir().join(format!("ponko-real-names-{}", std::process::id()));
        std::fs::create_dir_all(root.join("Props")).unwrap();
        std::fs::write(root.join("Props/crate.png"), []).unwrap();
        assert_eq!(real_name(&root, "Props/crate.png"), None);
        for wrong in [
            "props/Crate.png",
            "Props//crate.png",
            "./Props/crate.png",
            "Props/../Props/crate.png",
        ] {
            assert_eq!(real_name(&root, wrong).as_deref(), Some("Props/crate.png"), "{wrong}");
        }
        // A file added later is found, though the folder was listed before.
        std::fs::write(root.join("Props/new.png"), []).unwrap();
        assert_eq!(real_name(&root, "Props/new.png"), None);
        assert_eq!(real_name(&root, "../elsewhere.png"), None, "outside: left alone");
        // An accent typed as one character and one written as a letter and a
        // mark are the same to who reads them.
        std::fs::write(root.join("Props/cafe\u{301}.png"), []).unwrap();
        assert_eq!(real_name(&root, "Props/caf\u{e9}.png"), None);
        assert_eq!(real_name(&root, "Props/cafe\u{301}.png"), None);
        assert!(other_accents(&root, "Props/caf\u{e9}.png").is_some());
        assert_eq!(other_accents(&root, "Props/cafe.png"), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_name_missing_from_a_pack_lists_the_names_like_it() {
        let packed = ["hero.png", "props/crate.png", "music/theme.ogg"];
        let message = |name| nearby_assets(name, &[], &packed);
        assert!(message("Hero.png").ends_with("hero.png\nDid you mean \"hero.png\"?"));
        assert!(message("Props/crate.png").contains("Did you mean \"props/crate.png\"?"));
        assert!(message("crate.png").contains("Did you mean \"props/crate.png\"?"));
        assert!(message("volcano.glb").contains("(none)"));
    }

    fn root(path: &str, reasons: &[&'static str]) -> AssetRoot {
        AssetRoot {
            path: PathBuf::from(path),
            reasons: reasons.to_vec(),
        }
    }

    #[test]
    fn a_game_started_from_another_folder_is_told_where_assets_are_looked_for() {
        let roots = [
            root("/games/crabs/assets", &["next to the program"]),
            root("/home/me/assets", &["in the working directory"]),
        ];
        let message = not_found_message("crab.png", &roots, &[false, false], Some(Path::new("/home/me")), &[]);
        assert_eq!(
            message,
            "\"crab.png\" not found in assets/. Looked in:\n  \
             /games/crabs/assets (next to the program; no such folder)\n  \
             /home/me/assets (in the working directory; no such folder)\n\
             Check spelling and case, or place the file under one of these assets/ folders. Nearby names: (none)\n\
             Hint: none of these assets/ folders exists: the game was likely started from another folder. \
             Start it from the folder that holds assets/ (here /home/me), or put assets/ next to the program \
             (`ponko package` does); with `cargo run` it is found next to Cargo.toml."
        );
    }

    #[test]
    fn cargo_run_without_an_assets_folder_says_to_make_one_next_to_cargo_toml() {
        let roots = [
            root("/src/crabs/assets", &["next to Cargo.toml", "in the working directory"]),
            root("/src/crabs/target/debug/assets", &["next to the program"]),
        ];
        let message = not_found_message("crab.png", &roots, &[false, false], Some(Path::new("/src/crabs")), &[]);
        assert!(
            message.contains("  /src/crabs/assets (next to Cargo.toml, in the working directory; no such folder)\n"),
            "{message}"
        );
        assert!(
            message.ends_with(
                "Hint: none of these assets/ folders exists: make an assets/ folder next to Cargo.toml \
                 (where `cargo run` looks) and put the file in it."
            ),
            "{message}"
        );
    }

    #[test]
    fn an_existing_assets_folder_leaves_the_folder_hint_out() {
        let roots = [root("/src/crabs/assets", &["next to Cargo.toml"])];
        let message = not_found_message("crab.png", &roots, &[true], None, &[]);
        assert!(
            message.contains("  /src/crabs/assets (next to Cargo.toml)\n"),
            "{message}"
        );
        assert!(!message.contains("Hint: none of these"), "{message}");
    }

    #[test]
    fn missing_asset_error_names_file_and_folders() {
        let err = resolve("definitely-not-here.png").unwrap_err();
        assert!(err.contains("\"definitely-not-here.png\" not found in assets/"));
        assert!(err.contains("assets"));
    }

    #[test]
    fn a_macos_app_bundle_finds_assets_in_its_resources() {
        let exe_dir = Path::new("/Games/Coin Dash.app/Contents/MacOS");
        assert_eq!(
            bundle_resources(exe_dir),
            Some(PathBuf::from("/Games/Coin Dash.app/Contents/Resources"))
        );
        // A plain folder, or one that only looks partly like a bundle, is not one.
        for dir in [
            "/Games/coin-dash",
            "/Games/Coin Dash/Contents/MacOS",
            "/x.app/Other/MacOS",
            "/MacOS",
        ] {
            assert_eq!(bundle_resources(Path::new(dir)), None, "{dir}");
        }
    }

    #[test]
    fn sources_are_asked_in_order_and_say_not_found() {
        let mut sources = Sources::default();
        sources.add(Slot::Game(Box::new(MemorySource::new("a").with("x", *b"from a"))));
        sources.add(Slot::Game(Box::new(
            MemorySource::new("b").with("x", *b"from b").with("y", *b"only b"),
        )));
        let x = sources.find("x").unwrap();
        assert_eq!(
            x.origin,
            Origin::Source {
                source: "a".into(),
                name: "x".into()
            }
        );
        assert_eq!(x.into_bytes().unwrap(), b"from a");
        assert_eq!(sources.find("y").unwrap().into_text("y").unwrap(), "only b");
        let missing = MemorySource::new("a").read("z").unwrap_err();
        assert_eq!(missing.kind(), crate::error::ErrorKind::NotFound);
        let err = sources.find("definitely-not-here.png").err().unwrap();
        assert_eq!(err.kind(), crate::error::ErrorKind::NotFound);
        assert!(
            err.message().ends_with("Asset sources searched first: \"a\", \"b\""),
            "{err}"
        );
    }

    /// A source that only implements `read`: `contains` falls back to it.
    struct ReadOnly;
    impl AssetSource for ReadOnly {
        fn id(&self) -> &str {
            "read-only"
        }
        fn read(&self, name: &str) -> Result<Vec<u8>, crate::error::Error> {
            match name {
                "here" => Ok(b"x".to_vec()),
                "broken" => Err(crate::error::Error::new(crate::error::ErrorKind::Io, "disk on fire")),
                _ => Err(crate::error::Error::new(
                    crate::error::ErrorKind::NotFound,
                    format!("no {name:?}"),
                )),
            }
        }
    }

    #[test]
    fn locate_names_the_first_source_that_has_a_name_without_reading_memory() {
        let mut sources = Sources::default();
        sources.add(Slot::Game(Box::new(ReadOnly)));
        sources.add(Slot::Game(Box::new(
            MemorySource::new("mem").with("here", *b"y").with("only-mem", *b"z"),
        )));
        let in_source = |source: &str, name: &str| Origin::Source {
            source: source.into(),
            name: name.into(),
        };
        assert_eq!(sources.locate("here"), Some(in_source("read-only", "here")));
        assert_eq!(sources.locate("only-mem"), Some(in_source("mem", "only-mem")));
        // A source that has it but fails to read it still has it: the
        // load reports the error.
        assert_eq!(sources.locate("broken"), Some(in_source("read-only", "broken")));
        assert_eq!(sources.locate("definitely-not-here.png"), None);
    }

    #[test]
    fn loose_files_win_over_default_packs_which_fill_in_the_rest() {
        // `crab.png` is a loose file of this crate's assets/ folder.
        let pack = pack::write_for_test(&[("crab.png", b"packed crab", false), ("only/packed.txt", b"hi", true)]);
        let mut sources = Sources::with_packs(vec![PackSource::from_bytes("assets.pack", pack).unwrap()]);
        let found = sources.find("crab.png").unwrap();
        assert!(matches!(found.origin, Origin::File(_)), "the loose file wins");
        let found = sources.find("only/packed.txt").unwrap();
        let in_pack = Origin::Source {
            source: "assets.pack".into(),
            name: "only/packed.txt".into(),
        };
        assert_eq!(found.origin, in_pack);
        assert_eq!(found.into_bytes().unwrap(), b"hi");
        assert_eq!(sources.locate("only/packed.txt"), Some(in_pack.clone()));
        // Added sources still come first.
        sources.add(Slot::Game(Box::new(
            MemorySource::new("mem").with("only/packed.txt", *b"mem"),
        )));
        assert_eq!(sources.find("only/packed.txt").unwrap().into_bytes().unwrap(), b"mem");
        // A missing name says where it looked, packs included.
        let err = sources.find("nowhere.png").err().unwrap();
        assert_eq!(err.kind(), crate::error::ErrorKind::NotFound);
        assert!(
            err.message().contains("Asset packs searched after them: assets.pack"),
            "{}",
            err.message()
        );
    }

    #[test]
    fn a_name_loaded_from_a_pack_is_cached_without_unpacking_it_again() {
        let pack = pack::write_for_test(&[("packed.txt", b"hi", false)]);
        let mut bytes = pack.clone();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xff; // reading it would fail its checksum
        let sources = Sources::with_packs(vec![PackSource::from_bytes("assets.pack", bytes).unwrap()]);
        assert_eq!(
            sources.find("packed.txt").err().unwrap().kind(),
            crate::error::ErrorKind::Io
        );
        let cached = sources.lookup("packed.txt", |origin| {
            matches!(origin, Origin::Source { source, .. } if source == "assets.pack").then_some(7)
        });
        assert!(matches!(cached, Ok(Lookup::Cached(_, 7))));
    }

    #[test]
    fn garbage_bytes_are_rejected() {
        assert!(decode_image(b"not a png", "a.png", "\"a.png\"").is_err());
    }

    #[test]
    fn decodes_a_jpeg_to_rgba() {
        if !image::ImageFormat::Jpeg.reading_enabled() {
            return;
        }
        let jpeg = include_bytes!("../tests/fixtures/images/red-blue.jpg");
        let img = decode_image(jpeg, "bg.jpg", "\"bg.jpg\"").unwrap();
        assert_eq!((img.width, img.height), (16, 8));
        let px = |x: usize| &img.rgba[(3 * 16 + x) * 4..][..4];
        let (left, right) = (px(2), px(13));
        assert!(left[0] > 200 && left[1] < 60 && left[2] < 60, "left is red: {left:?}");
        assert!(
            right[2] > 200 && right[0] < 60 && right[1] < 60,
            "right is blue: {right:?}"
        );
        assert_eq!(left[3], 255);
    }

    #[test]
    fn a_compiled_out_format_is_found_from_its_magic_bytes() {
        // Never decoded: the check comes first. Skip when the build has WebP.
        if image::ImageFormat::WebP.reading_enabled() {
            return;
        }
        let webp = b"RIFF\x0c\0\0\0WEBPVP8 \0\0\0\0";
        let err = decode_image(webp, "x.png", "\"x.png\"").err().unwrap();
        assert_eq!(err.kind(), crate::error::ErrorKind::Unsupported);
        assert!(err.message().contains("`image-webp`"), "{}", err.message());
        assert!(err.message().contains("is a WebP image"), "{}", err.message());
    }

    #[test]
    fn a_format_the_engine_never_reads_says_so() {
        let err = format_unavailable(image::ImageFormat::Avif, "\"a.avif\"", "a.avif", false);
        assert_eq!(err.kind(), crate::error::ErrorKind::Unsupported);
        assert!(err.message().contains("can't read"), "{}", err.message());
    }

    /// A PNG with a header and no pixel data, claiming `width` x `height`.
    pub(crate) fn png_header(width: u32, height: u32) -> Vec<u8> {
        fn crc32(bytes: &[u8]) -> u32 {
            let mut crc = !0u32;
            for &b in bytes {
                crc ^= u32::from(b);
                for _ in 0..8 {
                    crc = if crc & 1 != 0 {
                        (crc >> 1) ^ 0xEDB8_8320
                    } else {
                        crc >> 1
                    };
                }
            }
            !crc
        }
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = width.to_be_bytes().to_vec();
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
        // An empty zlib stream for pixels: the header is what matters.
        for (kind, data) in [
            (b"IHDR", &ihdr[..]),
            (b"IDAT", &[0x78, 0x9c, 3, 0, 0, 0, 0, 1]),
            (b"IEND", &[]),
        ] {
            png.extend_from_slice(&(data.len() as u32).to_be_bytes());
            let mut chunk = kind.to_vec();
            chunk.extend_from_slice(data);
            png.extend_from_slice(&chunk);
            png.extend_from_slice(&crc32(&chunk).to_be_bytes());
        }
        png
    }

    #[test]
    fn an_image_wider_than_the_limit_is_refused() {
        let mut png = Vec::new();
        image::RgbaImage::new(MAX_IMAGE_SIDE + 1, 1)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let err = decode_image(&png, "wide.png", "\"wide.png\"").err().unwrap();
        assert_eq!(err.kind(), crate::error::ErrorKind::Limit, "{}", err.message());
    }

    #[test]
    fn an_image_header_claiming_gigabytes_is_refused_before_allocating() {
        // 16000 x 16000 RGBA is 1 GB, from a 33-byte file.
        for (w, h) in [(16_000, 16_000), (u32::MAX, u32::MAX), (1, 100_000)] {
            let err = decode_image(&png_header(w, h), "big.png", "\"big.png\"").err().unwrap();
            assert_eq!(
                err.kind(),
                crate::error::ErrorKind::Limit,
                "{w} x {h}: {}",
                err.message()
            );
        }
        assert!(check_image_size(16_384, 8_192, "a", "a").is_ok());
        assert!(check_image_size(16_384, 8_193, "a", "a").is_err());
    }

    #[test]
    fn scoped_limits_apply_to_the_decoder_and_end_with_the_call() {
        let mut png = Vec::new();
        image::RgbaImage::new(40, 20)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let tight = ImageLimits::new(32, 1 << 20);
        let err = with_image_limits(tight, || decode_image(&png, "a.png", "\"a.png\""))
            .err()
            .unwrap();
        assert_eq!(err.kind(), crate::error::ErrorKind::Limit, "{}", err.message());
        assert!(err.message().contains("32 pixels a side, 1 MiB"), "{}", err.message());
        // Bytes: 40 x 20 x 4 is 3 200.
        let few = ImageLimits::new(64, 3_199);
        let err = with_image_limits(few, || decode_image(&png, "a.png", "\"a.png\""))
            .err()
            .unwrap();
        assert_eq!(err.kind(), crate::error::ErrorKind::Limit, "{}", err.message());
        assert!(err.message().contains("3199 bytes"), "{}", err.message());
        let exact = ImageLimits::new(64, 3_200);
        assert!(with_image_limits(exact, || decode_image(&png, "a.png", "\"a.png\"")).is_ok());
        // Afterwards the limits in force are the process's again (nested calls restore too).
        let outer = image_limits();
        with_image_limits(tight, || {
            with_image_limits(few, || assert_eq!(image_limits(), few));
            assert_eq!(image_limits(), tight);
        });
        assert_eq!(image_limits(), outer);
        assert!(decode_image(&png, "a.png", "\"a.png\"").is_ok());
    }

    #[test]
    fn load_with_decodes_under_the_limits_of_the_source_the_file_came_from() {
        let mut png = Vec::new();
        image::RgbaImage::new(40, 20)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let mut assets = Assets::default();
        assets.add_source_with_image_limits(
            MemorySource::new("mods").with("mod.png", png.clone()),
            ImageLimits::new(32, 1 << 20),
        );
        assets.add_source(MemorySource::new("own").with("own.png", png));
        let decode = |bytes: &[u8]| decode_image(bytes, "x.png", "\"x.png\"").map(|i| i.width);
        let err = assets.load_with("mod.png", decode).err().unwrap();
        assert_eq!(err.kind(), crate::error::ErrorKind::Limit, "{}", err.message());
        assert!(err.message().contains("asset source \"mods\""), "{}", err.message());
        assert_eq!(assets.load_with("own.png", decode).unwrap(), 40);
    }

    #[test]
    fn an_error_names_where_the_limits_came_from() {
        let png = {
            let mut png = Vec::new();
            image::RgbaImage::new(40, 20)
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .unwrap();
            png
        };
        let tight = ImageLimits::new(32, 1 << 20);
        let sources = SourceLimits({
            let mut map = HashMap::new();
            map.insert("mods".to_string(), tight);
            Arc::new(map)
        });
        let origin = |id: &str| Origin::Source {
            source: id.to_string(),
            name: "a.png".to_string(),
        };
        let from_source = sources
            .scope(&origin("mods"), || decode_image(&png, "a.png", "\"a.png\""))
            .err()
            .unwrap();
        assert!(
            from_source.message().contains("the limits of asset source \"mods\""),
            "{}",
            from_source.message()
        );
        let from_call = with_image_limits(tight, || decode_image(&png, "a.png", "\"a.png\""))
            .err()
            .unwrap();
        assert!(
            from_call.message().contains("limits given for this picture"),
            "{}",
            from_call.message()
        );
        // A source without limits of its own, and a loose file, follow the game's.
        assert!(
            sources
                .scope(&origin("other"), || decode_image(&png, "a.png", "a"))
                .is_ok()
        );
        assert!(
            sources
                .scope(&Origin::File("a.png".into()), || decode_image(&png, "a.png", "a"))
                .is_ok()
        );
    }

    #[test]
    fn scoped_limits_are_restored_when_the_call_panics() {
        let outer = image_limits();
        let result = std::panic::catch_unwind(|| with_image_limits(ImageLimits::new(1, 4), || panic!("boom")));
        assert!(result.is_err());
        assert_eq!(image_limits(), outer);
    }

    #[test]
    fn scoped_limits_are_per_thread() {
        let tight = ImageLimits::new(1, 4);
        with_image_limits(tight, || {
            let elsewhere = std::thread::spawn(image_limits).join().unwrap();
            assert_ne!(elsewhere, tight, "another thread still reads the process's limits");
        });
    }

    #[test]
    fn raised_bytes_let_a_header_past_the_default_bytes_through() {
        // 12000 x 12000 RGBA is 576 000 000 bytes: within the side, past 512 MiB.
        let header = png_header(12_000, 12_000);
        let err = decode_image(&header, "b.png", "\"b.png\"").err().unwrap();
        assert_eq!(err.kind(), crate::error::ErrorKind::Limit, "{}", err.message());
        let raised = ImageLimits::new(16_384, 1 << 30);
        let err = with_image_limits(raised, || decode_image(&header, "b.png", "\"b.png\""))
            .err()
            .unwrap();
        assert_ne!(
            err.kind(),
            crate::error::ErrorKind::Limit,
            "the size is within the raised limits (the file has no pixels): {}",
            err.message()
        );
        assert!(with_image_limits(raised, || check_image_size(12_000, 12_000, "b", "b")).is_ok());
    }

    #[test]
    fn the_size_check_names_the_limits_in_force() {
        let limits = ImageLimits::new(100, 4_000);
        with_image_limits(limits, || {
            assert!(check_image_size(100, 10, "a", "a").is_ok());
            let wide = check_image_size(101, 1, "a", "a").unwrap_err();
            assert_eq!(wide.kind(), crate::error::ErrorKind::Limit);
            assert!(
                wide.message().contains("100 pixels a side, 4000 bytes"),
                "{}",
                wide.message()
            );
            assert!(check_image_size(100, 11, "a", "a").is_err(), "4 400 bytes");
        });
        assert!(check_image_size(100, 11, "a", "a").is_ok());
    }

    #[test]
    fn the_texture_fuzz_entry_point_survives_cut_and_lying_files() {
        let mut png = Vec::new();
        image::RgbaImage::new(3, 2)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        for cut in [0, 8, 20, png.len() / 2, png.len()] {
            fuzz_texture(&png[..cut]);
        }
        fuzz_texture(&png_header(16_000, 16_000));
        fuzz_texture(b"\xabKTX 20\xbb\r\n\x1a\n");
        fuzz_texture(b"DDS |");
    }

    #[test]
    fn decodes_png() {
        // 1x1 red pixel PNG, encoded in the test so no asset file is needed.
        let mut png = Vec::new();
        image::RgbaImage::from_raw(1, 1, vec![255, 0, 0, 255])
            .unwrap()
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let img = decode_image(&png, "red.png", "\"red.png\"").unwrap();
        assert_eq!((img.width, img.height), (1, 1));
        assert_eq!(img.rgba, [255, 0, 0, 255]);
    }
}
