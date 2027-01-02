//! Materials of models made from [material files](crate::assets::MaterialFile):
//! what each key does to a [`MaterialDesc`], the images that are put together
//! while loading, and hot reload.
//!
//! One file is one material, whoever names it: a change is seen on everything
//! that uses it. What is wrong in a file is told and doesn't stop a level:
//! a missing image is drawn as squares, a missing file as grey ones.

use std::collections::HashMap;
use std::path::PathBuf;

use super::{Blend, Material, MaterialDesc, MaterialLayers, ModelMaterial, TextureTransform};
use crate::assets::{self, Image};
use crate::color::Color;
use crate::ctx::Ctx;
use crate::error::{Error, OrPanic as _};
use crate::gfx::Graphics;
use crate::hot_reload::Asset;
use crate::material_file::{MaterialBlend, MaterialFile, ReadMaterial};
use crate::material_load::{COLOR, Look, squares_of};
use crate::texture::Texture;

/// The materials that came from files.
#[derive(Default)]
pub(crate) struct MaterialFiles {
    made: HashMap<String, Made>,
    /// Images put together from others, by what they are made of.
    mixed: HashMap<String, Mixed>,
}

struct Made {
    material: Material,
    /// The file couldn't be read: it is tried again when it is asked for.
    stand_in: bool,
}

struct Mixed {
    texture: Texture,
    images: Vec<String>,
}

/// # Material files
impl Ctx {
    /// Loads a material file: what a surface looks like, in a file of its
    /// own that many things can use, like `materials/stone.json`:
    ///
    /// ```json
    /// { "format": "ponko-material", "version": 1,
    ///   "base_color": "#8a8f98", "base_color_texture": "stone.png",
    ///   "roughness": 0.35, "normal_texture": "stone_n.png", "tiling": [2, 2] }
    /// ```
    ///
    /// Give what it returns to an entity with a [`Model`](crate::render::Model).
    /// Loading the same file again gives the same material, and while the
    /// game runs a changed file changes it everywhere (hot reload).
    /// [`MaterialFile`] has every key; levels name one with
    /// `"ModelMaterial": { "file": "materials/stone.json" }`. For sprites see
    /// [`load_sprite_material`](Self::load_sprite_material).
    ///
    /// A missing image or a wrong value is no error: it is logged, listed by
    /// [`material_problems`](Self::material_problems), and the rest of the
    /// material counts. A missing image shows as squares.
    ///
    /// # Errors
    ///
    /// [`NotFound`](crate::error::ErrorKind::NotFound) if there is no such
    /// file, [`Json`](crate::error::ErrorKind::Json) if it isn't a material.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # use ponko::{d3, render::{MeshData, Model}};
    /// # fn setup(ctx: &mut Ctx) -> Result<(), ponko::error::Error> {
    /// let stone = ctx.load_material("materials/stone.json")?;
    /// let plain = ctx.gfx.default_material();
    /// let cube = ctx.gfx.create_mesh(&MeshData::cube(1.0), plain);
    /// ctx.world.spawn((d3::Transform::default(), Model::new(cube), stone));
    /// # Ok(())
    /// # }
    /// ```
    pub fn load_material(&mut self, path: &str) -> Result<ModelMaterial, Error> {
        self.gfx.file_material(path).map(ModelMaterial)
    }

    /// Takes the material files out of `changed` and reads them again: all
    /// of them together, as saving one image can change several.
    pub(crate) fn reload_materials(&mut self, changed: &mut Vec<(Asset, PathBuf, String)>) {
        let mut files = Vec::new();
        changed.retain_mut(|(asset, file, name)| {
            let other = *asset != Asset::Material;
            if !other {
                files.push((std::mem::take(file), std::mem::take(name)));
            }
            other
        });
        if files.is_empty() {
            return;
        }
        for (name, applied) in self.gfx.reload_materials(&files) {
            self.assets.report_reload(name, applied);
        }
    }
}

impl Graphics {
    /// The material of file `path`, made once.
    pub(crate) fn file_material(&mut self, path: &str) -> Result<Material, Error> {
        if let Some(made) = self.files3d.material_files.made.get(path)
            && !made.stand_in
        {
            return Ok(made.material);
        }
        let read = self.read_material(path)?;
        Ok(self.make_file_material(path, read))
    }

    /// The images that making the material of file `path` loads as they are:
    /// not those that are mixed into others. None if it is made already, or
    /// can't be.
    pub(crate) fn images_of_material(&self, path: &str) -> Vec<String> {
        if self.has_file_material(path) {
            return Vec::new();
        }
        let Ok(ReadMaterial { file, .. }) = self.read_material(path) else {
            return Vec::new();
        };
        let mixed = [&file.occlusion_texture, &file.roughness_texture, &file.metallic_texture];
        let packed = file.orm_texture.filter(|_| mixed.iter().all(|m| m.is_none()));
        let bumps = file.normal_texture.filter(|_| file.normal_directx != Some(true));
        let images = [file.base_color_texture, file.emissive_texture, bumps, packed];
        images.into_iter().flatten().collect()
    }

    /// The file `material` was made from, if it was.
    pub(crate) fn path_of_material(&self, material: Material) -> Option<String> {
        let mut made = self.files3d.material_files.made.iter();
        made.find(|(_, m)| m.material == material).map(|(path, _)| path.clone())
    }

    pub(crate) fn has_file_material(&self, path: &str) -> bool {
        self.files3d.material_files.made.contains_key(path)
    }

    /// The material a level or prefab names: a file that is missing or no
    /// material is told, and drawn as grey squares, so that the level loads
    /// and still names it when it is saved.
    pub(crate) fn named_material(&mut self, path: &str) -> Material {
        let e = match self.file_material(path) {
            Ok(material) => return material,
            Err(e) => e,
        };
        let files = &self.files3d.material_files.made;
        if let Some(made) = files.get(path) {
            return made.material;
        }
        let desc = MaterialDesc::default().with_texture(self.squares(COLOR));
        self.keep_file_material(path, desc, Look::without(path, &e), true)
    }

    fn make_file_material(&mut self, path: &str, read: ReadMaterial) -> Material {
        let mut look = Look::of(&read);
        let desc = self.file_material_desc(&read.file, &mut look);
        self.keep_file_material(path, desc, look, false)
    }

    /// Makes or changes the material of file `path`, and watches the files
    /// it is made of.
    fn keep_file_material(&mut self, path: &str, desc: MaterialDesc, mut look: Look, stand_in: bool) -> Material {
        let had = self.files3d.material_files.made.get(path).map(|m| m.material);
        let mut put = |desc| match had {
            Some(m) => self.try_update_material(m, desc).map(|()| m),
            None => self.try_create_material(desc),
        };
        let material = put(desc).unwrap_or_else(|e| {
            // The layers and the shader are what can be refused.
            look.problems.push(e.to_string());
            put(literal!(MaterialDesc {
                shader: None,
                layers: MaterialLayers::NONE,
                ..desc
            }))
            .or_panic()
        });
        if had.is_none() {
            let class = crate::inventory::AssetClass::Material;
            self.asset_ledger.own(class, material.id, path);
            self.material_names.add_file(path, material);
        }
        self.keep_look(path, look, Asset::Material);
        let made = Made { material, stand_in };
        self.files3d.material_files.made.insert(path.to_string(), made);
        material
    }

    fn file_material_desc(&mut self, file: &MaterialFile, look: &mut Look) -> MaterialDesc {
        // Every number is there, as it counts.
        let file = &file.filled();
        let texture = self.material_image("base_color_texture", file.base_color_texture.as_deref(), COLOR, look);
        let emissive_map = self.material_image("emissive_texture", file.emissive_texture.as_deref(), COLOR, look);
        let normal_map = if file.normal_directx == Some(true) {
            self.turned_from_directx(file.normal_texture.as_deref(), look)
        } else {
            self.material_image("normal_texture", file.normal_texture.as_deref(), BUMPS, look)
        };
        let orm_map = self.orm(file, look);

        let mut desc = literal!(MaterialDesc {
            color: file.base_color.unwrap_or_default(),
            texture,
            roughness: unit("roughness", file.roughness, look),
            metallic: unit("metallic", file.metallic, look),
            emissive: brighter(
                file.emissive.unwrap_or_default(),
                file.emissive_strength.unwrap_or_default(),
            ),
            emissive_map,
            normal_map,
            normal_strength: file.normal_strength.unwrap_or_default(),
            orm_map,
            blend: match file.blend.unwrap_or_default() {
                MaterialBlend::Opaque => Blend::Opaque,
                MaterialBlend::Transparent => Blend::Transparent,
                MaterialBlend::Cutout => Blend::Cutout,
                MaterialBlend::Additive => Blend::Additive,
            },
            alpha_cutoff: unit("alpha_cutoff", file.alpha_cutoff, look),
            double_sided: file.double_sided.unwrap_or_default(),
            unlit: file.unlit.unwrap_or_default(),
            weathering: unit("weathering", file.weathering, look),
            sway: file.sway.unwrap_or_default().clamp(0.0, 4.0),
            light_through: unit("light_through", file.light_through, look),
            outlined: file.outlined.unwrap_or(true),
            layers: layers(file, look),
            texture_transform: literal!(TextureTransform {
                offset: file.offset.unwrap_or_default(),
                rotation: file.rotation.unwrap_or_default(),
                scale: file.tiling.unwrap_or_default(),
                ..Default::default()
            }),
            tile_size: file.tile_size.unwrap_or_default(),
            tile_follows_model: file.tile_follows_model.unwrap_or_default(),
            ..MaterialDesc::default()
        });
        if desc.tile_size < 0.0 {
            let what = format!("\"tile_size\": metres, 0 for off, not {}", desc.tile_size);
            look.problems.push(what);
        }
        if let Some(name) = &file.shader {
            match self.try_load_shader(name) {
                Ok(shader) => desc.shader = Some(shader),
                Err(e) => look.missing("shader", name, &e),
            }
            if desc.layers.is_on() {
                desc.layers = MaterialLayers::NONE;
                let what = "\"shader\": the varnish, sheen and transmission are drawn by the built-in shader only";
                look.problems.push(what.to_string());
            }
        }
        let shader = desc.shader.map(crate::render::DeclaresValues::key);
        self.shader_inputs(file, shader, &mut desc.custom, &mut desc.custom_textures, look);
        desc
    }

    /// Shade, roughness and metal as one image, red, green and blue, as the
    /// renderer reads them.
    fn orm(&mut self, file: &MaterialFile, look: &mut Look) -> Option<Texture> {
        let own = [
            ("occlusion_texture", file.occlusion_texture.as_deref()),
            ("roughness_texture", file.roughness_texture.as_deref()),
            ("metallic_texture", file.metallic_texture.as_deref()),
        ];
        let packed = file.orm_texture.as_deref();
        if own.iter().all(|(_, name)| name.is_none()) {
            return self.material_image("orm_texture", packed, GLOSS, look);
        }
        let named = [("orm_texture", packed), own[0], own[1], own[2]];
        Some(self.mixed("orm", &named, GLOSS, look, |images| {
            let size = |of: fn(&Image) -> u32| images.iter().flatten().map(of).max().unwrap_or(1);
            let (width, height) = (size(|i| i.width), size(|i| i.height));
            let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
            for y in 0..height {
                for x in 0..width {
                    let at = |i: usize| images[i].as_ref().map(|image| texel(image, x, y, (width, height)));
                    let all = at(0).unwrap_or([255; 4]);
                    let one = |i: usize| at(i + 1).map_or(all[i], |p| p[0]);
                    rgba.extend([one(0), one(1), one(2), 255]);
                }
            }
            Image { width, height, rgba }
        }))
    }

    /// A normal map made for DirectX, with its green the way the engine and
    /// glTF have it.
    fn turned_from_directx(&mut self, name: Option<&str>, look: &mut Look) -> Option<Texture> {
        let named = [("normal_texture", Some(name?))];
        Some(self.mixed("directx", &named, BUMPS, look, |images| {
            let mut image = images.into_iter().flatten().next().unwrap_or_else(|| squares_of(BUMPS));
            for p in image.rgba.as_chunks_mut::<4>().0 {
                p[1] = 255 - p[1];
            }
            image
        }))
    }

    /// The texture that `mix` makes of the images the keys name, made once
    /// for all materials that need the same.
    fn mixed(
        &mut self,
        how: &str,
        named: &[(&str, Option<&str>)],
        squares: [u32; 2],
        look: &mut Look,
        mix: impl FnOnce(Vec<Option<Image>>) -> Image,
    ) -> Texture {
        let names: Vec<&str> = named.iter().map(|(_, name)| name.unwrap_or("")).collect();
        let key = format!("{how}:{}", names.join("|"));
        let images = || names.iter().filter(|n| !n.is_empty()).map(|n| (*n).to_string());
        look.watch.extend(images());
        if let Some(mixed) = self.files3d.material_files.mixed.get(&key)
            && self.textures_live.contains(mixed.texture.id)
        {
            return mixed.texture;
        }
        let before = look.problems.len();
        let read = named.iter().map(|&(key, name)| {
            Some(self.pixels(name?).unwrap_or_else(|e| {
                look.missing(key, name.unwrap_or(""), &e);
                squares_of(squares)
            }))
        });
        let image = mix(read.collect());
        let texture = self.create_texture(image.width, image.height, &image.rgba);
        let class = crate::inventory::AssetClass::Texture;
        self.asset_ledger.own(class, texture.id, &key);
        // One with a hole in it is made again by the next who asks, who is
        // told what is missing too.
        if look.problems.len() == before {
            let images = images().collect();
            let mixed = Mixed { texture, images };
            self.files3d.material_files.mixed.insert(key, mixed);
        }
        texture
    }

    fn pixels(&self, name: &str) -> Result<Image, Error> {
        let found = self.asset_sources.find(name)?;
        let origin = found.origin.clone();
        let bytes = found.into_bytes().map_err(|e| e.with_path(name))?;
        let what = origin.describe(name);
        self.asset_sources.image_limits().scope(&origin, || {
            #[cfg(feature = "compressed-textures")]
            if let Some(image) = crate::compressed::decode_rgba(&bytes, name, &what) {
                return image;
            }
            assets::decode_image(&bytes, name, &what)
        })
    }

    /// Reads the material files again that `changed` files (of
    /// [`Asset::Material`]) are part of, in place. The names of the
    /// materials, and what kept one as it was.
    pub(crate) fn reload_materials(&mut self, changed: &[(PathBuf, String)]) -> Vec<(String, Result<(), String>)> {
        let mut names: Vec<&String> = changed.iter().map(|(_, name)| name).collect();
        names.sort_unstable();
        names.dedup();
        // Images made of a changed one are made anew, once.
        let (keep, old): (HashMap<_, _>, HashMap<_, _>) = std::mem::take(&mut self.files3d.material_files.mixed)
            .into_iter()
            .partition(|(_, mixed)| {
                let places: Vec<_> = mixed.images.iter().filter_map(|name| self.place_of(name)).collect();
                !changed.iter().any(|(file, _)| places.contains(file))
            });
        self.files3d.material_files.mixed = keep;
        let done = names
            .into_iter()
            .map(|name| {
                let read = self.read_material(name).map_err(|e| e.to_string());
                let applied = read.map(|read| {
                    self.make_file_material(name, read);
                });
                (name.clone(), applied)
            })
            .collect();
        for mixed in old.into_values() {
            let used = self.assets3d.material_descs.values();
            let used = used
                .flat_map(|d| [d.orm_map, d.normal_map])
                .any(|t| t == Some(mixed.texture));
            if !used {
                self.free(mixed.texture);
            }
        }
        done
    }

    /// Forgets the file of freed material `id`.
    pub(crate) fn forget_file_material(&mut self, id: u32) {
        let made = &mut self.files3d.material_files.made;
        let Some(path) = made
            .iter()
            .find(|(_, m)| m.material.id == id)
            .map(|(path, _)| path.clone())
        else {
            return;
        };
        made.remove(&path);
        self.forget_look(&path, Asset::Material);
    }
}

/// Roughness and metal: shiny and matte.
const GLOSS: [u32; 2] = [0xff20_00ff, 0xffff_00ff];
/// Bumps to the left and to the right.
const BUMPS: [u32; 2] = [0x5080_e0ff, 0xb080_e0ff];

/// The texel of `image` at `(x, y)` of a bigger picture `of` that size.
fn texel(image: &Image, x: u32, y: u32, of: (u32, u32)) -> [u8; 4] {
    let scaled = |at: u32, side: u32, of: u32| (u64::from(at) * u64::from(side) / u64::from(of)) as usize;
    let at = scaled(y, image.height, of.1) * image.width as usize + scaled(x, image.width, of.0);
    image.rgba.as_chunks::<4>().0[at]
}

/// A number from 0 to 1; one that isn't is told, and the nearest counts.
fn unit(key: &str, value: Option<f32>, look: &mut Look) -> f32 {
    within(key, value, (0.0, 1.0), look)
}

fn within(key: &str, value: Option<f32>, (from, to): (f32, f32), look: &mut Look) -> f32 {
    let value = value.unwrap_or(from);
    if !(from..=to).contains(&value) {
        let what = format!("\"{key}\": it goes from {from} to {to}, not {value}");
        look.problems.push(what);
    }
    value.clamp(from, to)
}

fn layers(file: &MaterialFile, look: &mut Look) -> MaterialLayers {
    let mut layers = MaterialLayers::NONE;
    layers.clearcoat = unit("clearcoat", file.clearcoat, look);
    layers.clearcoat_roughness = unit("clearcoat_roughness", file.clearcoat_roughness, look);
    if let Some(sheen) = file.sheen {
        layers = layers.with_sheen(sheen, unit("sheen_roughness", file.sheen_roughness, look));
    }
    layers.transmission.factor = unit("transmission", file.transmission, look);
    layers.ior = within("ior", file.ior, (1.0, 3.0), look);
    layers
}

/// `color`, that much brighter.
fn brighter(color: Color, times: f32) -> Color {
    let part = |c: f32| {
        let linear = if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        };
        super::to_srgb(linear * times.max(0.0))
    };
    Color::rgb(part(color.r), part(color.g), part(color.b))
}
