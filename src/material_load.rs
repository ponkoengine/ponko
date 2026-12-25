//! What loading a [material file](crate::assets::MaterialFile) needs whether
//! it is for models or sprites, and the materials of sprites. Those of
//! models are in `three::material_file`.
//!
//! One file is one material, whoever names it: a change is seen on everything
//! that uses it. What is wrong in a file is told and doesn't stop a level:
//! a missing image is drawn as squares, a missing file as the plain look.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::assets::{self, Image};
use crate::ctx::Ctx;
use crate::error::Error;
use crate::gfx::Graphics;
use crate::hot_reload::Asset;
use crate::material_file::{MaterialFile, ReadMaterial};
use crate::sprite_material::{SpriteMaterial, SpriteMaterialDesc};
use crate::texture::Texture;

/// What the game knows of its material files, whatever they are for.
#[derive(Default)]
pub(crate) struct MaterialFiles {
    /// What is wrong in each file that was loaded.
    problems: HashMap<String, Vec<String>>,
    /// What each was read from: itself and the files it is based on.
    made_of: HashMap<String, Vec<String>>,
    /// The squares of a missing image, by their two colours.
    squares: HashMap<[u32; 2], Texture>,
    /// Sprite materials whose file couldn't be read: it is tried again when
    /// it is asked for.
    stand_ins: Vec<SpriteMaterial>,
}

/// What one reading of a file goes through.
pub(crate) struct Look {
    pub problems: Vec<String>,
    /// Files it is made of beside its own images, which are watched
    /// themselves.
    pub watch: Vec<String>,
}

/// # Material files
impl Ctx {
    /// Loads a material file for sprites: one that names a [sprite
    /// shader](crate::render::SpriteShader), its values and images. For
    /// those of models see `load_material`.
    ///
    /// ```json
    /// { "format": "ponko-material", "version": 1,
    ///   "shader": "dissolve.wgsl", "shader_textures": ["noise.png"],
    ///   "params": [{ "name": "edge", "value": "#ff8000" }, { "name": "amount", "value": 0.5 }] }
    /// ```
    ///
    /// Give what it returns to an entity with a [`Sprite`](crate::d2::Sprite).
    /// Loading the same file again gives the same material, and while the
    /// game runs a changed file changes it everywhere (hot reload). Levels
    /// name one with `"SpriteMaterial": { "file": "materials/dissolve.json" }`.
    ///
    /// A missing shader or image or a wrong value is no error: it is logged
    /// and listed by [`material_problems`](Self::material_problems), and the
    /// rest of the material counts.
    ///
    /// # Errors
    ///
    /// [`NotFound`](crate::error::ErrorKind::NotFound) if there is no such
    /// file, [`Json`](crate::error::ErrorKind::Json) if it isn't a material.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx, crab: Texture) -> Result<(), ponko::error::Error> {
    /// let dissolve = ctx.load_sprite_material("materials/dissolve.json")?;
    /// ctx.world.spawn((ponko::d2::Transform::at(vec2(100.0, 100.0)), Sprite::new(crab), dissolve));
    /// # Ok(())
    /// # }
    /// ```
    pub fn load_sprite_material(&mut self, path: &str) -> Result<SpriteMaterial, Error> {
        let _loading = crate::slow_frames::loading("load_sprite_material", path);
        self.gfx.file_sprite_material(path)
    }

    /// What is wrong in material file `path`, which was loaded: images that
    /// are missing, keys no material has. Each names its key.
    ///
    /// ```no_run
    /// # fn f(ctx: &mut ponko::prelude::Ctx) -> Result<(), ponko::error::Error> {
    /// ctx.load_sprite_material("materials/dissolve.json")?;
    /// for problem in ctx.material_problems("materials/dissolve.json") {
    ///     eprintln!("dissolve: {problem}");
    /// }
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn material_problems(&self, path: &str) -> &[String] {
        self.gfx.material_files.problems.get(path).map_or(&[], Vec::as_slice)
    }

    /// Reads material file `path` again, and those based on it, for all that
    /// use them. A running game does so by itself when a file changes; this
    /// is for a tool that changed it just now, or has it in memory.
    ///
    /// # Errors
    ///
    /// As [`load_sprite_material`](Self::load_sprite_material); the materials
    /// are then left as they were.
    ///
    /// ```no_run
    /// # fn f(ctx: &mut ponko::prelude::Ctx, shinier: &str) -> Result<(), Box<dyn std::error::Error>> {
    /// std::fs::write("assets/materials/stone.json", shinier)?;
    /// ctx.reload_material("materials/stone.json")?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn reload_material(&mut self, path: &str) -> Result<(), Error> {
        self.gfx.read_material(path)?;
        let made = &self.gfx.material_files.made_of;
        let of_it = made.iter().filter(|(_, files)| files.iter().any(|f| f == path));
        let names: Vec<String> = of_it.map(|(name, _)| name.clone()).collect();
        for name in &names {
            if self.gfx.sprite_material_names.get(name).is_some() {
                // Read a moment ago, or told when it was loaded.
                let _ = self.gfx.reload_sprite_material(name);
            }
        }
        #[cfg(feature = "3d")]
        {
            let made = |name: &String| self.gfx.has_file_material(name);
            let files: Vec<_> = names.into_iter().filter(made).map(|n| (PathBuf::new(), n)).collect();
            self.gfx.reload_materials(&files);
        }
        Ok(())
    }
}

impl Graphics {
    /// The sprite material of file `path`, made once.
    fn file_sprite_material(&mut self, path: &str) -> Result<SpriteMaterial, Error> {
        if let Some(made) = self.sprite_material_names.get(path)
            && !self.material_files.stand_ins.contains(&made)
        {
            return Ok(made);
        }
        let read = self.read_material(path)?;
        Ok(self.make_file_sprite_material(path, read))
    }

    /// The sprite material a level or prefab names. A file that is missing or
    /// no material is told and drawn as if there were none, so that the level
    /// loads and still names it when it is saved.
    pub(crate) fn named_sprite_material(&mut self, path: &str) -> SpriteMaterial {
        let e = match self.file_sprite_material(path) {
            Ok(material) => return material,
            Err(e) => e,
        };
        if let Some(made) = self.sprite_material_names.get(path) {
            return made;
        }
        let made = self.keep_sprite_material(path, SpriteMaterialDesc::default(), Look::without(path, &e));
        self.material_files.stand_ins.push(made);
        made
    }

    fn make_file_sprite_material(&mut self, path: &str, read: ReadMaterial) -> SpriteMaterial {
        let mut look = Look::of(&read);
        let mut desc = SpriteMaterialDesc::default();
        if let Some(name) = &read.file.shader {
            match self.try_load_sprite_shader(name) {
                Ok(shader) => desc.shader = Some(shader),
                Err(e) => look.missing("shader", name, &e),
            }
        }
        let shader = desc.shader.map(crate::render::DeclaresValues::key);
        self.shader_inputs(&read.file, shader, &mut desc.params, &mut desc.textures, &mut look);
        let made = self.keep_sprite_material(path, desc, look);
        self.material_files.stand_ins.retain(|m| *m != made);
        made
    }

    fn keep_sprite_material(&mut self, path: &str, desc: SpriteMaterialDesc, look: Look) -> SpriteMaterial {
        let material = match self.sprite_material_names.get(path) {
            Some(material) => {
                self.update_sprite_material(material, desc);
                material
            }
            None => {
                let material = self.create_sprite_material(desc);
                self.sprite_material_names.add(material.id, path, material);
                material
            }
        };
        self.keep_look(path, look, Asset::SpriteMaterial);
        material
    }

    /// Reads the sprite material in file `path` again, in place.
    pub(crate) fn reload_sprite_material(&mut self, path: &str) -> Result<(), String> {
        let read = self.read_material(path).map_err(|e| e.to_string())?;
        self.make_file_sprite_material(path, read);
        Ok(())
    }

    /// Forgets the file of freed sprite material `id`.
    pub(crate) fn forget_sprite_material(&mut self, id: u32) {
        if let Some(path) = self.sprite_material_names.name(id) {
            self.sprite_material_names.remove(id);
            self.material_files.stand_ins.retain(|m| m.id != id);
            self.forget_look(&path, Asset::SpriteMaterial);
        }
    }

    pub(crate) fn read_material(&self, path: &str) -> Result<ReadMaterial, Error> {
        crate::material_file::read(path, &|name| self.asset_sources.find(name)?.into_text(name))
    }

    /// Tells what is wrong in file `path`, and watches the files it is made
    /// of.
    pub(crate) fn keep_look(&mut self, path: &str, look: Look, asset: Asset) {
        for problem in &look.problems {
            ponko_base::say!(Error in path, "{path}: {problem}");
        }
        let watch = look.watch.iter().filter_map(|name| self.place_of(name)).collect();
        self.watcher.watch_files(path, watch, asset);
        self.material_files.made_of.insert(path.to_string(), look.watch);
        self.material_files.problems.insert(path.to_string(), look.problems);
    }

    pub(crate) fn forget_look(&mut self, path: &str, asset: Asset) {
        self.watcher.forget_named(path, asset);
        self.material_files.problems.remove(path);
        self.material_files.made_of.remove(path);
    }

    /// As [`assets::place_of`].
    pub(crate) fn place_of(&self, name: &str) -> Option<PathBuf> {
        assets::place_of(&self.asset_sources, name)
    }

    /// The values and images of a file's shader.
    pub(crate) fn shader_inputs(
        &mut self,
        file: &MaterialFile,
        shader: Option<crate::shader_api::ShaderKey>,
        params: &mut [glam::Vec4; 4],
        textures: &mut [Option<Texture>; 2],
        look: &mut Look,
    ) {
        match shader.map(|key| self.declared_by(key)).filter(|v| !v.is_empty()) {
            Some(values) => {
                for param in &file.params {
                    if let Err(e) = values.put(params, &param.name, &param.value) {
                        look.problems.push(format!("\"params\": {e}"));
                    }
                }
            }
            None => {
                for (to, param) in params.iter_mut().zip(&file.params) {
                    *to = param.value.vec4();
                }
                look.at_most("params", file.params.len(), params.len());
            }
        }
        for (to, name) in textures.iter_mut().zip(&file.shader_textures) {
            let name = Some(name.as_str()).filter(|name| !name.is_empty());
            *to = self.material_image("shader_textures", name, COLOR, look);
        }
        look.at_most("shader_textures", file.shader_textures.len(), textures.len());
    }

    /// The image a key names, or squares.
    pub(crate) fn material_image(
        &mut self,
        key: &str,
        name: Option<&str>,
        squares: [u32; 2],
        look: &mut Look,
    ) -> Option<Texture> {
        let name = name?;
        Some(match self.try_load_texture(name) {
            Ok(texture) => texture,
            Err(e) => {
                look.missing(key, name, &e);
                self.squares(squares)
            }
        })
    }

    /// What stands for a missing image.
    pub(crate) fn squares(&mut self, colors: [u32; 2]) -> Texture {
        if let Some(&texture) = self.material_files.squares.get(&colors)
            && self.textures_live.contains(texture.id)
        {
            return texture;
        }
        let image = squares_of(colors);
        let texture = self.create_texture(image.width, image.height, &image.rgba);
        self.material_files.squares.insert(colors, texture);
        texture
    }
}

impl Look {
    pub(crate) fn of(read: &ReadMaterial) -> Self {
        Self {
            problems: read.problems.clone(),
            watch: read.files.clone(),
        }
    }

    /// Of a file that couldn't be read.
    pub(crate) fn without(path: &str, e: &Error) -> Self {
        Self {
            problems: vec![e.to_string()],
            watch: vec![path.to_string()],
        }
    }

    /// Tells what key's file isn't there, and waits for it.
    pub(crate) fn missing(&mut self, key: &str, name: &str, e: &Error) {
        self.problems.push(format!("\"{key}\": {e}"));
        self.watch.push(name.to_string());
    }

    fn at_most(&mut self, key: &str, has: usize, most: usize) {
        if has > most {
            let what = format!("\"{key}\": a shader reads {most}, this has {has}");
            self.problems.push(what);
        }
    }
}

/// The two colours of the squares that stand for a missing colour image.
pub(crate) const COLOR: [u32; 2] = [0xff00_ffff, 0x2020_20ff];

pub(crate) fn squares_of(colors: [u32; 2]) -> Image {
    const SIDE: u32 = 64;
    let square = |i: u32| colors[((i % SIDE / 8 + i / SIDE / 8) % 2) as usize];
    Image {
        width: SIDE,
        height: SIDE,
        rgba: (0..SIDE * SIDE).flat_map(|i| square(i).to_be_bytes()).collect(),
    }
}
