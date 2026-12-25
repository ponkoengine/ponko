//! The files a level, a prefab or a map names, found in its JSON: what is
//! loaded before it is spawned, at once or behind a loading screen
//! ([`AssetGroup::scene`](crate::assets::AssetGroup::scene)).

use std::time::SystemTime;

use serde_json::Value;

use crate::assets::Origin;
use crate::ctx::Ctx;
use crate::error::Error;
use crate::reflect;
use crate::stand_in::{Missing, Named};
use crate::tilemap::{LayerKind, Level, LevelOptions, ReadFile, TileMapFile};

/// A file something names, and what it is loaded as.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Need {
    Named(Named, String),
    /// The clips of a `SpriteAnimator`: the file and its layer.
    Clips(String, Option<String>),
    SpriteMaterial(String),
    #[cfg(feature = "3d")]
    Material(String),
    /// The images of a material file, so that they load before it.
    #[cfg(feature = "3d")]
    ImagesOfMaterial(String),
    #[cfg(feature = "physics3d")]
    Collider(Value),
    /// The clips and the skeleton of a `CharacterAnimator`.
    #[cfg(feature = "3d")]
    Character(Value),
    /// A timeline and the sounds in it.
    Timeline(String),
    /// A field of a game's component, by its number in
    /// [`Assets::scene_asset_field`](crate::assets::Assets::scene_asset_field).
    Field(usize, String),
    /// A Tiled or LDtk map: its file, and which level of a project.
    Map(String, Option<String>),
}

impl Need {
    /// The file it is about, for messages.
    pub(crate) fn path(&self) -> String {
        match self {
            Self::Named(_, path)
            | Self::Clips(path, _)
            | Self::SpriteMaterial(path)
            | Self::Timeline(path)
            | Self::Field(_, path)
            | Self::Map(path, _) => path.clone(),
            #[cfg(feature = "3d")]
            Self::Material(path) | Self::ImagesOfMaterial(path) => path.clone(),
            #[cfg(feature = "physics3d")]
            Self::Collider(json) => json["file"].as_str().unwrap_or("a collider").to_string(),
            #[cfg(feature = "3d")]
            Self::Character(json) => json["file"].as_str().unwrap_or("a character").to_string(),
        }
    }
}

/// What loading a [`Need`] found that has to be loaded too.
pub(crate) enum Found {
    /// An image; `kept`: something the engine keeps is made of it.
    Image {
        path: String,
        kept: bool,
    },
    Prefab(String),
}

/// When a file on disk was written: what was read of it before is good as
/// long as this is the same.
fn written(origin: &Origin) -> Option<SystemTime> {
    match origin {
        Origin::File(file) => std::fs::metadata(file).and_then(|m| m.modified()).ok(),
        Origin::Source { .. } => None,
    }
}

/// Levels and maps read ahead of being loaded, each for one load.
#[derive(Default)]
pub(crate) struct Prepared {
    scenes: Vec<(String, Origin, Option<SystemTime>, Value)>,
    maps: Vec<PreparedMap>,
}

struct PreparedMap {
    path: String,
    /// Which level of an LDtk project.
    of: Option<String>,
    /// The files it was read from, and when they were written.
    files: Vec<ReadFile>,
    written: Vec<Option<SystemTime>>,
    level: Level,
}

fn written_files(files: &[ReadFile]) -> Vec<Option<SystemTime>> {
    let when = |(_, file): &ReadFile| std::fs::metadata(file.as_ref()?).and_then(|m| m.modified()).ok();
    files.iter().map(when).collect()
}

impl Prepared {
    pub(crate) fn keep_scene(&mut self, path: &str, origin: Origin, json: Value) {
        self.forget(path);
        let written = written(&origin);
        self.scenes.push((path.to_string(), origin, written, json));
    }

    /// The level `path`, if it was read ahead and didn't change since.
    pub(crate) fn take_scene(&mut self, path: &str) -> Option<Value> {
        let i = self.scenes.iter().position(|(p, ..)| p == path)?;
        let (_, origin, was, json) = self.scenes.swap_remove(i);
        (written(&origin) == was).then_some(json)
    }

    fn keep_map(&mut self, path: &str, of: Option<String>, level: Level, files: Vec<ReadFile>) {
        self.maps.retain(|m| m.path != path || m.of != of);
        self.maps.push(PreparedMap {
            path: path.to_string(),
            of,
            written: written_files(&files),
            files,
            level,
        });
    }

    /// The map `path`, if it was read ahead and no file of it changed since.
    pub(crate) fn take_map(&mut self, path: &str, of: Option<&str>) -> Option<(Level, Vec<ReadFile>)> {
        let i = self.maps.iter().position(|m| m.path == path && m.of.as_deref() == of)?;
        let map = self.maps.swap_remove(i);
        (written_files(&map.files) == map.written).then_some((map.level, map.files))
    }

    /// Which entity of the levels read ahead needs file `name`.
    pub(crate) fn who_needs(&self, name: &str) -> Option<String> {
        self.scenes
            .iter()
            .find_map(|(.., json)| crate::stand_in::who_needs(json, name))
    }

    /// What was read of `path` isn't needed, or is old.
    pub(crate) fn forget(&mut self, path: &str) {
        self.scenes.retain(|(p, ..)| p != path);
        self.maps.retain(|m| m.path != path);
    }
}

/// Adds a need for each of `names`, and empties them.
fn put(needs: &mut Vec<Need>, names: &mut Vec<String>, need: &dyn Fn(String) -> Need) {
    needs.extend(names.drain(..).map(need));
}

impl Ctx {
    /// The files that components anywhere in `json` name, in the order they
    /// are loaded.
    pub(crate) fn needs_of(&self, json: &Value) -> Vec<Need> {
        #[cfg(feature = "3d")]
        use crate::reflect::MATERIALS;
        let mut needs = Vec::new();
        let mut names = Vec::new();
        reflect::asset_names(json, "Sprite", "texture", &mut names);
        reflect::asset_names(json, "ParticleEmitter2D", "texture", &mut names);
        reflect::asset_names(json, "Animation", "texture", &mut names);
        put(&mut needs, &mut names, &|n| Need::Named(Named::Texture, n));
        reflect::components_within(json, reflect::ANIMATOR, &mut |animator| {
            if let Some(file) = animator["file"].as_str() {
                let layer = animator["layer"].as_str().map(str::to_string);
                needs.push(Need::Clips(file.to_string(), layer));
            }
        });
        reflect::asset_names(json, "Skeleton2D", "skeleton", &mut names);
        put(&mut needs, &mut names, &|n| Need::Named(Named::Skeleton2d, n));
        reflect::asset_names(json, "SpriteMaterial", "file", &mut names);
        put(&mut needs, &mut names, &Need::SpriteMaterial);
        #[cfg(feature = "3d")]
        {
            reflect::asset_names(json, "Model", "mesh", &mut names);
            reflect::asset_names(json, "ShadowMesh", "mesh", &mut names);
            reflect::asset_names(json, "ParticleEmitter3D", "mesh", &mut names);
            reflect::mesh_names_within(json, &mut names);
            names.sort_unstable();
            names.dedup();
            put(&mut needs, &mut names, &|n| Need::Named(Named::Mesh, n));
            reflect::names_within(json, &MATERIALS, "texture", &mut names);
            put(&mut needs, &mut names, &|n| Need::Named(Named::ModelTexture, n));
            reflect::names_within(json, &MATERIALS, "file", &mut names);
            put(&mut needs, &mut names, &Need::Material);
        }
        let (sounds, fonts) = (["AudioSource2D", "AudioSource3D"], ["Text2D", "Text3D"]);
        for (kind, components, field) in [(Named::Sound, sounds, "sound"), (Named::Font, fonts, "font")] {
            for component in components {
                reflect::asset_names(json, component, field, &mut names);
            }
            // One whose file isn't chosen yet is quiet, or in the built-in font.
            names.retain(|name| !name.is_empty());
            put(&mut needs, &mut names, &|n| Need::Named(kind, n));
        }
        reflect::components_within(json, "Timelines", &mut |timelines| {
            let all = timelines.as_array().into_iter().flatten();
            names.extend(all.filter_map(|one| one["file"].as_str()).map(str::to_string));
        });
        names.retain(|name| !name.is_empty());
        names.sort_unstable();
        names.dedup();
        put(&mut needs, &mut names, &Need::Timeline);
        #[cfg(feature = "physics3d")]
        {
            let mut files = Vec::new();
            crate::physics3d_impl::collider_files(json, &mut files);
            needs.extend(files.into_iter().map(|file| Need::Collider(file.clone())));
        }
        for i in 0..self.assets.scene_asset_fields.len() {
            let mut names = self.scene_asset_names(i, json);
            names.sort_unstable();
            names.dedup();
            needs.extend(names.into_iter().map(|n| Need::Field(i, n)));
        }
        needs
    }

    /// The files that are loaded once the entities of `json` are there: maps
    /// and characters. A loading screen has them too.
    pub(crate) fn later_needs_of(&self, json: &Value) -> Vec<Need> {
        let mut needs = Vec::new();
        #[cfg(feature = "3d")]
        reflect::components_within(json, "CharacterAnimator", &mut |c| {
            needs.push(Need::Character(c.clone()))
        });
        reflect::components_within(json, "TileMapFile", &mut |map| {
            if let Ok(map) = serde_json::from_value::<TileMapFile>(map.clone())
                && !map.path.is_empty()
            {
                needs.push(Need::Map(map.path, Some(map.level).filter(|l| !l.is_empty())));
            }
        });
        needs
    }

    /// Loads `need` of `json` (null if that isn't at hand), unless it is
    /// loaded; what `missing` says if that fails. Gives the files it needs in
    /// turn, which only a loading screen loads ahead.
    pub(crate) fn load_need(&mut self, need: &Need, json: &Value, missing: Missing) -> Result<Vec<Found>, Error> {
        crate::assets::named::by_data(|| self.load_need_of(need, json, missing))
    }

    fn load_need_of(&mut self, need: &Need, json: &Value, missing: Missing) -> Result<Vec<Found>, Error> {
        let mut found = Vec::new();
        match need {
            Need::Named(kind, name) => self.load_named(*kind, name, json, missing)?,
            Need::Clips(file, layer) => self.load_clips_named(file, layer.as_deref(), missing)?,
            Need::SpriteMaterial(file) => drop(self.gfx.named_sprite_material(file)),
            Need::Timeline(file) => {
                let timeline = crate::timeline::load(self, file);
                for sound in timeline.iter().flat_map(|timeline| timeline.sounds()) {
                    self.load_named(Named::Sound, sound, json, missing)?;
                }
            }
            #[cfg(feature = "3d")]
            Need::Material(file) => drop(self.gfx.named_material(file)),
            #[cfg(feature = "3d")]
            Need::ImagesOfMaterial(file) => {
                let images = self.gfx.images_of_material(file);
                found.extend(images.into_iter().map(|path| Found::Image { path, kept: true }));
            }
            #[cfg(feature = "physics3d")]
            Need::Collider(file) => self.load_collider_file(file, missing)?,
            // Loading the level says what is wrong with it.
            #[cfg(feature = "3d")]
            Need::Character(json) => self.gfx.load_character_named(json),
            Need::Field(i, name) => self.load_scene_asset_field(*i, name, missing)?,
            Need::Map(path, of) => {
                let mut options = LevelOptions::default();
                options.level.clone_from(of);
                let (level, files) = match Level::read(&self.assets, path, &options) {
                    Ok(read) => read,
                    // As above.
                    Err(_) if missing == Missing::StandsIn => return Ok(found),
                    Err(e) => return Err(e),
                };
                for set in &level.tilesets {
                    if set.margin == 0 && set.spacing == 0 {
                        found.push(Found::Image {
                            path: set.image.clone(),
                            kept: false,
                        });
                    } else {
                        let _ = crate::tilemap::sheet_of(self, set);
                    }
                }
                for layer in &level.layers {
                    match &layer.kind {
                        LayerKind::Image(path) => found.push(Found::Image {
                            path: path.clone(),
                            kept: false,
                        }),
                        LayerKind::Objects(objects) => {
                            let prefabs = objects.iter().filter_map(|o| o.properties.str("prefab"));
                            found.extend(prefabs.map(|p| Found::Prefab(p.to_string())));
                        }
                        LayerKind::Tiles(_) => {}
                    }
                }
                self.assets.prepared.keep_map(path, of.clone(), level, files);
            }
        }
        Ok(found)
    }

    /// Loads the assets `json` names, as a level or a prefab that is opened
    /// does with [`Missing::StandsIn`].
    pub(crate) fn load_assets_named(&mut self, json: &Value, missing: Missing) -> Result<(), Error> {
        for need in self.needs_of(json) {
            self.load_need(&need, json, missing)?;
        }
        Ok(())
    }

    /// The map at `path`: what was read of it ahead, or its file.
    pub(crate) fn read_map(&mut self, path: &str, options: &LevelOptions) -> Result<(Level, Vec<ReadFile>), Error> {
        match self.assets.prepared.take_map(path, options.level.as_deref()) {
            Some(read) => Ok(read),
            None => Level::read(&self.assets, path, options),
        }
    }

    /// The level file `path` as JSON: what was read of it ahead, or its file.
    pub(crate) fn read_scene_json(&mut self, path: &str) -> Result<Value, Error> {
        if let Some(json) = self.assets.prepared.take_scene(path) {
            return Ok(json);
        }
        let (_, text) = self.assets.read_text(path)?;
        serde_json::from_str(&text).map_err(|e| crate::error::json_syntax(&text, &e).context(path).with_path(path))
    }
}
