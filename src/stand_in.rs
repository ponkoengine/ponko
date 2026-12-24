//! What a level shows for files that are missing or broken: squares for an
//! image, a cube of them for a model, silence for a sound. The level loads,
//! the log says what is wrong, and a stand-in keeps the file's name, so that
//! saving the level loses nothing.

use std::collections::HashMap;

use crate::ctx::Ctx;
use crate::error::Error;
use crate::hot_reload::Asset;
use crate::material_load::{COLOR, squares_of};
use crate::texture::Texture;

/// The stand-ins made so far, by the name of the file that isn't there.
#[derive(Default)]
pub(crate) struct StandIns {
    pub(crate) textures: HashMap<String, Texture>,
    #[cfg(feature = "3d")]
    pub(crate) meshes: HashMap<String, crate::render::Mesh>,
}

/// A file that a component names.
#[derive(Clone, Copy)]
pub(crate) enum Named {
    Texture,
    Skeleton2d,
    #[cfg(feature = "3d")]
    Mesh,
    /// The image that a model is drawn with instead of its own materials.
    #[cfg(feature = "3d")]
    ModelTexture,
    Sound,
    Font,
}

/// What to do about a file that can't be loaded.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Missing {
    /// It is an error.
    Fails,
    /// Something else is shown in its place, and the log says so.
    StandsIn,
}

impl Ctx {
    /// Loads file `name`, which `json` needs; what `missing` says if that
    /// fails.
    pub(crate) fn load_named(
        &mut self,
        kind: Named,
        name: &str,
        json: &serde_json::Value,
        missing: Missing,
    ) -> Result<(), Error> {
        let loaded = match kind {
            Named::Texture => self.gfx.try_load_texture(name).map(drop),
            Named::Skeleton2d => self.try_load_skeleton2d(name).map(drop),
            #[cfg(feature = "3d")]
            Named::Mesh => self.gfx.try_load_mesh(name).map(drop),
            #[cfg(feature = "3d")]
            Named::ModelTexture => self.gfx.texture_material(name).map(drop),
            Named::Sound => self.audio.try_load_sound(name).map(drop),
            Named::Font => self.gfx.try_load_font(name).map(drop),
        };
        match loaded {
            Err(e) if missing == Missing::StandsIn => self.stand_in(kind, name, json, &e),
            loaded => loaded,
        }
    }

    /// Loads the clips that the `SpriteAnimator`s in `json` play.
    pub(crate) fn load_clips_named(&mut self, json: &serde_json::Value, missing: Missing) -> Result<(), Error> {
        let mut files = Vec::new();
        crate::reflect::components_within(json, crate::reflect::ANIMATOR, &mut |animator| {
            if let Some(file) = animator["file"].as_str() {
                files.push((file.to_string(), animator["layer"].as_str().map(str::to_string)));
            }
        });
        for (file, layer) in files {
            match self.gfx.sprite_clips(&file, layer.as_deref()) {
                Err(e) if missing == Missing::StandsIn => {
                    if self.gfx.stand_in_clips(&file, layer.as_deref()) {
                        eprintln!("ponko: error: {e}");
                    }
                }
                loaded => drop(loaded?),
            }
        }
        Ok(())
    }

    /// Has something stand for file `name`, which `json` needs and which
    /// couldn't be loaded because of `e`.
    fn stand_in(&mut self, kind: Named, name: &str, json: &serde_json::Value, e: &Error) -> Result<(), Error> {
        let new = match kind {
            Named::Texture => self.gfx.stand_in_texture(name),
            Named::Skeleton2d => self.stand_in_skeleton2d(name),
            #[cfg(feature = "3d")]
            Named::Mesh => self.gfx.stand_in_mesh(name),
            #[cfg(feature = "3d")]
            Named::ModelTexture => self.gfx.stand_in_material(name)?,
            Named::Sound => self.audio.stand_in_sound(name),
            Named::Font => self.gfx.stand_in_font(name),
        };
        if new {
            match who_needs(json, name) {
                Some(who) => eprintln!("ponko: error: {e} ({who} needs it)"),
                None => eprintln!("ponko: error: {e}"),
            }
        }
        Ok(())
    }

    /// Has something stand for file `name` that a game's own component
    /// names; whether there is something for its kind.
    pub(crate) fn stand_in_for(&mut self, name: &str, e: &Error) -> bool {
        let ending = name
            .rsplit_once('.')
            .map_or("", |(_, ending)| ending)
            .to_ascii_lowercase();
        let kind = match ending.as_str() {
            "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif" | "tga" | "ktx2" => Named::Texture,
            #[cfg(feature = "3d")]
            "glb" | "gltf" => Named::Mesh,
            "ogg" | "wav" | "mp3" | "flac" => Named::Sound,
            "ttf" | "otf" | "ttc" => Named::Font,
            _ => return false,
        };
        self.stand_in(kind, name, &serde_json::Value::Null, e).is_ok()
    }
}

/// The first entity in `json` with file `name` in one of its components: its
/// name, or else its number.
fn who_needs(json: &serde_json::Value, name: &str) -> Option<String> {
    use serde_json::Value;
    fn says(value: &Value, name: &str) -> bool {
        match value {
            Value::String(s) => s == name,
            Value::Array(list) => list.iter().any(|v| says(v, name)),
            Value::Object(map) => map.values().any(|v| says(v, name)),
            _ => false,
        }
    }
    let called = |components: &Value| components["EntityName"].as_str().map(|n| format!("\"{n}\""));
    match json {
        Value::Array(list) => list.iter().find_map(|v| who_needs(v, name)),
        Value::Object(map) => match map.get("components") {
            Some(components) if says(components, name) => {
                called(components).or_else(|| Some(format!("entity {}", map.get("entity")?)))
            }
            _ => map
                .values()
                .find_map(|v| who_needs(v, name))
                .or_else(|| called(json).filter(|_| says(json, name))),
        },
        _ => None,
    }
}

impl crate::gfx::Graphics {
    /// Has squares stand for image `name`; whether they are new.
    pub(crate) fn stand_in_texture(&mut self, name: &str) -> bool {
        let live = |t: &Texture| self.textures_live.contains(t.id);
        if self.stand_ins.textures.get(name).is_some_and(live) {
            return false;
        }
        // Its own, not the shared ones: the file may come and replace them.
        let image = squares_of(COLOR);
        let texture = self.create_texture(image.width, image.height, &image.rgba);
        self.texture_names.set(texture.id, name, texture);
        self.stand_ins.textures.insert(name.to_string(), texture);
        if let Some(place) = self.place_of(name) {
            self.watcher.watch(name, place, Asset::Texture(texture));
        }
        true
    }

    /// Has the built-in font stand for font `name`; whether it is new.
    fn stand_in_font(&mut self, name: &str) -> bool {
        if self.font_names.get(name).is_some() {
            return false;
        }
        // Its own, so that the file can take its place.
        let Ok(font) = self.text.add_font(epaint_default_fonts::UBUNTU_LIGHT) else {
            return false;
        };
        self.font_names.set(font.0, name, font);
        if let Some(place) = self.place_of(name) {
            self.watcher.watch(name, place, Asset::Font(font.0));
        }
        true
    }

    /// Has a cube of squares stand for model `name`; whether it is new.
    #[cfg(feature = "3d")]
    fn stand_in_mesh(&mut self, name: &str) -> bool {
        use crate::error::OrPanic as _;
        use crate::render::{MaterialDesc, MeshData};
        if self.stand_ins.meshes.get(name).is_some_and(|m| self.is_live(*m)) {
            return false;
        }
        let texture = self.squares(COLOR);
        // Its own, as the file's will take its place.
        let material = self
            .try_create_material(MaterialDesc::default().with_texture(texture))
            .or_panic();
        let mesh = self.create_mesh(&MeshData::cube(1.0), material);
        self.mesh_names.set(mesh.id, name, mesh);
        self.stand_ins.meshes.insert(name.to_string(), mesh);
        if let Some(place) = self.place_of(name) {
            self.watcher.watch(name, place, Asset::Model);
        }
        true
    }

    /// Has a material with squares stand for one with image `name`; whether
    /// it is new.
    #[cfg(feature = "3d")]
    fn stand_in_material(&mut self, name: &str) -> Result<bool, Error> {
        let new = self.stand_in_texture(name);
        if let Some(&texture) = self.stand_ins.textures.get(name) {
            self.material_with(name, texture)?;
        }
        Ok(new)
    }
}

impl crate::audio::Audio {
    /// Has silence stand for sound `name`; whether it is new.
    fn stand_in_sound(&mut self, name: &str) -> bool {
        if self.names.get(name).is_some_and(|s| self.sounds_live.contains(s.id)) {
            return false;
        }
        let sound = self.create(22_050, &[0.0; 2205]);
        self.names.set(sound.id, name, sound);
        if let Some(place) = crate::assets::place_of(&self.asset_sources, name) {
            self.watcher.watch(name, place, Asset::Sound(sound.id));
        }
        true
    }
}
