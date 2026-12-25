//! Asset hot reload: textures and data files loaded from files are reloaded
//! when the file changes (textures under the same handle), so edits in an
//! image or text editor show up in the running game.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use web_time::Instant;

use crate::sheet::SpriteSheet;
use crate::texture::Texture;
use glam::Vec2;

/// Environment variable that turns hot reload on (`1`) or off (`0`),
/// overriding [`Game::hot_reload`](crate::game::Game::hot_reload).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const ENV_HOT_RELOAD: &str = "PONKO_HOT_RELOAD";

/// How often watched files are checked.
const CHECK_EVERY: Duration = Duration::from_millis(250);

/// What a file looked like when it was last loaded.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
    /// How often the page was given the file (web builds, which have no
    /// file times).
    #[cfg(target_arch = "wasm32")]
    given: u32,
}

impl Stamp {
    #[cfg(target_arch = "wasm32")]
    fn of(path: &Path) -> Option<Self> {
        let (len, given) = crate::assets::web_file_given(path)?;
        Some(Stamp {
            modified: None,
            len,
            given,
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn of(path: &Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        Some(Stamp {
            modified: meta.modified().ok(),
            len: meta.len(),
        })
    }
}

/// What a watched file was loaded into.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Asset {
    Texture(Texture),
    /// A font id.
    Font(u32),
    /// A sound id.
    Sound(u32),
    /// The id of a sound that is streamed: it is read as it is each time it
    /// is played, and only what is said of it is applied again.
    Stream(u32),
    /// Index into `Ctx`'s data loaders.
    Data(usize),
    /// A sprite shader id.
    SpriteShader(u32),
    /// A 2D screen effect id.
    Effect2D(u32),
    /// A material file for sprites, one it is based on, or an image or
    /// shader it misses; the watched name is the material file's path.
    SpriteMaterial,
    /// The same for models, and images it puts together.
    #[cfg(feature = "3d")]
    Material,
    /// An animation graph of characters.
    #[cfg(feature = "3d")]
    Graph,
    /// A 3D material shader id.
    #[cfg(feature = "3d")]
    Shader(u32),
    /// A 3D screen effect id.
    #[cfg(feature = "3d")]
    Effect(u32),
    /// A 3D compute pass id.
    #[cfg(feature = "3d")]
    Compute(u32),
    /// A 3D sky shader id.
    #[cfg(feature = "3d")]
    SkyShader(u32),
    /// A file of a level (`Ctx::spawn_level`); the watched name is the level's path.
    Level,
    /// A level file of the engine's own (`Ctx::load_scene`,
    /// `Ctx::spawn_scene`, `Ctx::enter_level`); the watched name is its path.
    SceneFile,
    /// A prefab file (`Ctx::spawn_prefab`, a level's link).
    Prefab,
    /// The texture a tileset's image is packed into, and how.
    PackedTileset(Texture, crate::tilemap::TilePacking),
    /// An Aseprite export or sheet, keyed by the JSON name and split mode.
    Aseprite(bool),
    /// An `import.json`.
    Import,
    /// A file that stands in for missing clips.
    Clips,
    /// A glTF file spawned as a scene (`GltfRoot::spawn`); the watched name is its path.
    #[cfg(feature = "3d")]
    GltfScene,
    /// A glTF file loaded with `load_mesh`, `load_clips` and the like, or a
    /// file its geometry is in; the watched name is the glTF file's path.
    #[cfg(feature = "3d")]
    Model,
    /// An image a glTF file names, for its materials; the watched name is the
    /// glTF file's path.
    #[cfg(feature = "3d")]
    ModelImage,
    /// A glTF file made solid (`Ctx::load_collision_mesh`, or a scene's
    /// collider), or a file its geometry is in; the watched name is the glTF
    /// file's path.
    #[cfg(feature = "physics3d")]
    CollisionMesh,
    /// A look file the level's look is based on.
    Look,
    /// A UI file that was opened, or a picture or font it misses; the watched
    /// name is the UI file's.
    UiFile,
    /// The project file (`Game::from_project`), or its file of keys.
    Project,
    /// A mixer file (`Audio::load_mixer`), applied again whole.
    Mixer,
}

impl Asset {
    /// Whether an `import.json` can say something of it.
    fn has_settings(self) -> bool {
        match self {
            Self::Texture(_) | Self::Sound(_) | Self::Stream(_) | Self::Aseprite(_) => true,
            #[cfg(feature = "3d")]
            Self::GltfScene | Self::Model => true,
            #[cfg(feature = "physics3d")]
            Self::CollisionMesh => true,
            _ => false,
        }
    }
}

struct Watched {
    /// The name the game loaded it by, for messages.
    name: String,
    path: PathBuf,
    stamp: Option<Stamp>,
    asset: Asset,
}

/// Files the game loaded, and which of them changed.
pub(crate) struct Watcher {
    pub(crate) on: bool,
    files: Vec<Watched>,
    next_check: Instant,
}

impl Default for Watcher {
    fn default() -> Self {
        Watcher {
            on: false,
            files: Vec::new(),
            next_check: Instant::now(),
        }
    }
}

/// The [`Watcher`] of a game, shared by every service that loads files:
/// each registers what it loaded, and `ctx.assets` owns the reloading.
#[derive(Clone, Default)]
pub(crate) struct SharedWatcher(std::rc::Rc<std::cell::RefCell<Watcher>>);

impl SharedWatcher {
    /// Turns watching on or off; files loaded while it was off are not watched.
    pub(crate) fn set_on(&self, on: bool) {
        self.0.borrow_mut().on = on;
    }

    pub(crate) fn on(&self) -> bool {
        self.0.borrow().on
    }

    /// As [`Watcher::watched`].
    #[cfg(test)]
    pub(crate) fn watched(&self) -> usize {
        self.0.borrow().watched()
    }

    /// As [`Watcher::watch`].
    pub(crate) fn watch(&self, name: &str, path: PathBuf, asset: Asset) {
        self.0.borrow_mut().watch(name, path, asset);
    }

    /// Watches `files` for the asset loaded as `name`, and stops watching
    /// files it was made from before and isn't now.
    pub(crate) fn watch_files(&self, name: &str, files: Vec<PathBuf>, asset: Asset) {
        let mut watcher = self.0.borrow_mut();
        watcher
            .files
            .retain(|f| f.name != name || f.asset != asset || files.contains(&f.path));
        for file in files {
            // One already watched keeps its stamp: a change since it was
            // read is still seen.
            watcher.watch(name, file, asset);
        }
    }

    /// The files of the assets with a name that is one of `these`, that
    /// settings are kept for (`import.json`).
    pub(crate) fn loaded(&self, these: impl Fn(&str) -> bool) -> Vec<(Asset, PathBuf, String)> {
        let watcher = self.0.borrow();
        let files = watcher
            .files
            .iter()
            .filter(|f| f.asset.has_settings() && these(&f.name));
        files.map(|f| (f.asset, f.path.clone(), f.name.clone())).collect()
    }

    /// Stops watching the previous dependencies of this named asset.
    pub(crate) fn forget_named(&self, name: &str, asset: Asset) {
        self.0.borrow_mut().files.retain(|f| f.name != name || f.asset != asset);
    }

    /// As [`Watcher::forget`].
    pub(crate) fn forget(&self, matches: impl Fn(&Asset) -> bool) {
        self.0.borrow_mut().forget(matches);
    }

    /// As [`Watcher::changed`].
    pub(crate) fn changed(&self, now: Instant, out: &mut Vec<(Asset, PathBuf, String)>) {
        self.0.borrow_mut().changed(now, out);
    }
}

/// Whether the page gives the game the assets saved while it runs, as the
/// one of `ponko run --web` does.
#[cfg(target_arch = "wasm32")]
pub(crate) fn enabled(on: bool) -> bool {
    #[cfg(feature = "window")]
    let gives = crate::web::assets_change();
    #[cfg(not(feature = "window"))]
    let gives = false;
    on && gives
}

/// `on` unless `PONKO_HOT_RELOAD` says otherwise.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn enabled(on: bool) -> bool {
    match std::env::var(ENV_HOT_RELOAD).as_deref() {
        Ok("1") => true,
        Ok("0") => false,
        _ => on,
    }
}

impl Watcher {
    /// How many files are watched, without the `import.json` files beside
    /// them.
    #[cfg(test)]
    pub(crate) fn watched(&self) -> usize {
        self.files.iter().filter(|f| f.asset != Asset::Import).count()
    }

    /// Remembers that `asset` came from `path`.
    pub(crate) fn watch(&mut self, name: &str, path: PathBuf, asset: Asset) {
        if !self.on
            || self
                .files
                .iter()
                .any(|f| f.path == path && f.asset == asset && f.name == name)
        {
            return;
        }
        let stamp = Stamp::of(&path);
        self.files.push(Watched {
            name: name.to_string(),
            path,
            stamp,
            asset,
        });
    }

    /// Stops watching the files of assets `matches` picks (freed ones).
    pub(crate) fn forget(&mut self, matches: impl Fn(&Asset) -> bool) {
        self.files.retain(|f| !matches(&f.asset));
    }

    /// Files that changed since they were loaded (or last checked), at most
    /// every [`CHECK_EVERY`]. Each comes back once per change.
    pub(crate) fn changed(&mut self, now: Instant, out: &mut Vec<(Asset, PathBuf, String)>) {
        out.clear();
        if !self.on || self.files.is_empty() || now < self.next_check {
            return;
        }
        self.next_check = now + CHECK_EVERY;
        for f in &mut self.files {
            let stamp = Stamp::of(&f.path);
            // A file that's gone (mid-save, or deleted) keeps its old texture.
            if stamp.is_some() && stamp != f.stamp {
                f.stamp = stamp;
                out.push((f.asset, f.path.clone(), f.name.clone()));
            }
        }
    }
}

impl crate::ctx::Ctx {
    /// Image `name` had `was`'s size and has `now`'s: a map that is one tile
    /// showing all of it follows, and one line says so when something is
    /// left showing pixels it no longer has.
    pub(crate) fn image_resized(&mut self, name: &str, was: Texture, now: Texture) {
        use crate::ecs::Sprite;
        use crate::sheet::Animation;
        use crate::tilemap::TileMap;
        crate::tilemap::image_resized(&mut self.world, was, now);
        if now.width() >= was.width() && now.height() >= was.height() {
            return;
        }
        let outside = |to: Vec2| to.cmpgt(now.size()).any();
        let cut = |sheet: &SpriteSheet| {
            let cells = glam::uvec2(sheet.columns, sheet.len.div_ceil(sheet.columns.max(1)));
            sheet.texture == now && outside(cells.as_vec2() * sheet.frame_size)
        };
        let mut left = 0;
        self.world
            .query::<&Sprite>()
            .filter::<ponko_ecs::Without<Animation>>()
            .for_each(|s| {
                left += usize::from(s.texture == now && s.region.is_some_and(|r| outside(r.max)));
            });
        self.world
            .query::<&Animation>()
            .for_each(|a| left += usize::from(cut(&a.sheet)));
        self.world
            .query::<&TileMap>()
            .for_each(|m| left += usize::from(cut(&m.sheet)));
        if left > 0 {
            ponko_base::say!(Warn in name,
                "{left} of the sprites, animations and tile maps drawn with {name} use parts outside the \
                 smaller image: those parts are cut off"
            );
        }
    }

    /// A normal map lines up with its image pixel for pixel: says so when one
    /// of `resized`, images or normal maps, no longer has the other's size.
    pub(crate) fn check_normal_map_sizes(&self, resized: &[Texture]) {
        if resized.is_empty() {
            return;
        }
        let gfx = &self.gfx;
        for (&id, &map) in &gfx.lights2d.normal_maps {
            if !resized.iter().any(|t| t.id == id || *t == map) {
                continue;
            }
            let names = &gfx.texture_names;
            let (Some(name), map_name) = (names.name(id), names.name(map.id)) else {
                continue;
            };
            let (Some(image), map) = (names.get(&name), gfx.resized.now(map)) else {
                continue;
            };
            if image.size() != map.size() {
                ponko_base::say!(Warn in &name,
                    "{name} is {} x {} and its normal map {} is {} x {}: save both at one size, so its bumps \
                     stay in place",
                    image.width(),
                    image.height(),
                    map_name.unwrap_or_default(),
                    map.width(),
                    map.height()
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str, bytes: &[u8]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ponko-hot-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn changes_are_reported_once_and_not_before_the_next_check() {
        let path = temp_file("a.png", b"one");
        let mut w = Watcher {
            on: true,
            ..Default::default()
        };
        let tex = Texture::new(7, 2, 2);
        w.watch("a.png", path.clone(), Asset::Texture(tex));
        let mut out = Vec::new();
        let t0 = Instant::now();
        w.changed(t0, &mut out);
        assert!(out.is_empty(), "nothing changed yet");

        std::fs::write(&path, b"three").unwrap(); // a different length is a change even within one mtime tick
        w.changed(t0 + Duration::from_millis(10), &mut out);
        assert!(out.is_empty(), "too soon after the last check");
        w.changed(t0 + CHECK_EVERY * 2, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, Asset::Texture(tex));
        assert_eq!(out[0].2, "a.png");
        w.changed(t0 + CHECK_EVERY * 4, &mut out);
        assert!(out.is_empty(), "reported once");
    }

    #[test]
    fn missing_files_keep_their_texture() {
        let path = temp_file("b.png", b"one");
        let mut w = Watcher {
            on: true,
            ..Default::default()
        };
        w.watch("b.png", path.clone(), Asset::Texture(Texture::new(1, 1, 1)));
        std::fs::remove_file(&path).unwrap();
        let mut out = Vec::new();
        w.changed(Instant::now() + CHECK_EVERY, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn nothing_is_watched_while_off() {
        let path = temp_file("c.png", b"one");
        let mut w = Watcher::default();
        w.watch("c.png", path, Asset::Data(0));
        assert!(w.files.is_empty());
    }
}
