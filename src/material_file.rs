//! Material files (`"format": "ponko-material"`): what a surface looks like,
//! in a file of its own that levels, prefabs and code name. This is the
//! reading of one: which keys it has, what they mean, and a material file it
//! is [based on](MaterialFile::based_on). What draws it is made in
//! `three::material_file` (models) and `sprite_material` (sprites).

use glam::{Vec2, Vec3, Vec4};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::color::Color;
use crate::error::{Error, ErrorKind};
use crate::reflect::parts::Part;
use crate::reflect::{Form, schema_item};

/// What a file says first, to be known as a material.
pub(crate) const FORMAT: &str = "ponko-material";
pub(crate) const VERSION: u64 = 1;

::inventory::submit! { Part::File(|| schema_item(FORMAT, None, Some(Form::of::<MaterialFile>()))) }

/// What a material without a colour is: visible in any light.
const GREY: Color = Color::rgb(0.5, 0.5, 0.5);
/// How many files may be based on each other in a row.
const MAX_BASES: usize = 16;

/// A material file: every key it can have. What is left out ([`None`]) is as
/// the file it is [based on](Self::based_on) has it, or the default.
///
/// ```json
/// { "format": "ponko-material", "version": 1,
///   "base_color": "#8a8f98", "base_color_texture": "stone.png",
///   "roughness": 0.35, "normal_texture": "stone_n.png", "tiling": [2, 2] }
/// ```
///
/// Files are named from the folder of the material file. A game loads one
/// with [`Ctx::load_material`](crate::ctx::Ctx::load_material); this struct is
/// for tools that write them:
///
/// ```
/// use ponko::assets::MaterialFile;
/// let wet = MaterialFile { roughness: Some(0.1), ..MaterialFile::based_on("stone.json") };
/// assert_eq!(wet.to_json()["roughness"], 0.1);
/// ```
#[derive(ponko_macros::Describe, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct MaterialFile {
    /// Another material file: this one is the same but for what it says.
    #[field(asset = "material")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub based_on: Option<String>,

    /// The colour, as `#rrggbb` or `#rrggbbaa`; an image is multiplied by it.
    #[serde(with = "hex", skip_serializing_if = "Option::is_none")]
    pub base_color: Option<Color>,
    /// The image on the surface.
    #[field(asset = "image")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_color_texture: Option<String>,

    /// 0 is a mirror, 1 is matte.
    #[field(limit = 0.0..=1.0)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roughness: Option<f32>,
    /// A grey image that roughness is multiplied by.
    #[field(asset = "image")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roughness_texture: Option<String>,
    /// 0 for most things, 1 for bare metal.
    #[field(limit = 0.0..=1.0)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metallic: Option<f32>,
    /// A grey image that metal is multiplied by: white is metal.
    #[field(asset = "image")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metallic_texture: Option<String>,
    /// A grey image of the shade in cracks and corners.
    #[field(asset = "image")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub occlusion_texture: Option<String>,
    /// Shade, roughness and metal in the red, green and blue of one image,
    /// instead of three.
    #[field(asset = "image")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orm_texture: Option<String>,

    /// The bumps, as a normal map.
    #[field(asset = "image")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normal_texture: Option<String>,
    /// How high the bumps are.
    #[field(range = 0.0..=2.0)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normal_strength: Option<f32>,
    /// The normal map was made for DirectX: without this, its bumps look
    /// like dents.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normal_directx: Option<bool>,

    /// The colour it glows in.
    #[serde(with = "hex", skip_serializing_if = "Option::is_none")]
    pub emissive: Option<Color>,
    /// The image it glows in.
    #[field(asset = "image")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emissive_texture: Option<String>,
    /// How brightly it glows. Above 1 it blooms.
    #[field(range = 0.0..=20.0)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emissive_strength: Option<f32>,

    /// How often the images repeat, across and down.
    #[field(range = 0.0..=20.0)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tiling: Option<Vec2>,
    /// How large one repeat of the images is in the world, in metres: the
    /// same on every side of every box, however large the box. 0: by the
    /// model's own texture coordinates.
    #[field(range = 0.0..=20.0)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile_size: Option<f32>,
    /// With a tile size, for things that move: the images are measured from
    /// the thing, not from the world, and stay where they are on it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile_follows_model: Option<bool>,
    /// How far the images are moved, in images.
    #[field(range = -1.0..=1.0)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<Vec2>,
    /// How far the images are turned.
    #[field(angle)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation: Option<f32>,

    /// How it covers what is behind it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blend: Option<MaterialBlend>,
    /// With `cutout`: what is less solid than this is left out.
    #[field(limit = 0.0..=1.0)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alpha_cutoff: Option<f32>,
    /// Seen from behind too: leaves, cloth, paper.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub double_sided: Option<bool>,
    /// Drawn in its own colours, whatever the light.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unlit: Option<bool>,
    /// How much rain and snow show on it.
    #[field(limit = 0.0..=1.0)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weathering: Option<f32>,

    /// A layer of varnish: car paint, a wet floor.
    #[field(limit = 0.0..=1.0)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clearcoat: Option<f32>,
    /// How rough the varnish is.
    #[field(limit = 0.0..=1.0)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clearcoat_roughness: Option<f32>,
    /// The colour of the soft edge that velvet and moss have.
    #[serde(with = "hex", skip_serializing_if = "Option::is_none")]
    pub sheen: Option<Color>,
    /// How wide that edge is.
    #[field(limit = 0.0..=1.0)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sheen_roughness: Option<f32>,
    /// How much light goes through, bent: glass, water.
    #[field(limit = 0.0..=1.0)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transmission: Option<f32>,
    /// How much it bends light: 1.33 water, 1.5 glass, 2.4 diamond.
    #[field(limit = 1.0..=3.0)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ior: Option<f32>,

    /// A shader of your own that draws it (`.wgsl`).
    #[field(asset = "shader")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shader: Option<String>,
    /// The values the shader declares, by name: what isn't here is as the
    /// shader has it. A shader that declares none reads them in this order,
    /// as `material.custom[0]` to `[3]` (for a sprite, `params[0]` to `[3]`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<MaterialParam>,
    /// The images the shader reads, in the order it declares them: at most
    /// two. An empty name is none (white).
    #[field(asset = "image")]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shader_textures: Vec<String>,
}

/// How a material covers what is behind it.
#[derive(ponko_macros::Describe, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialBlend {
    /// Solid. The fastest.
    #[default]
    Opaque,
    /// See-through, by the alpha of its colour and image.
    Transparent,
    /// Solid with holes where the image is see-through: leaves, fences.
    Cutout,
    /// Adds its light to what is behind it: flames, glows.
    Additive,
}

/// A value of a material's own shader.
#[derive(ponko_macros::Describe, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialParam {
    /// What the shader calls it.
    pub name: String,
    /// The value: one to four numbers, `true` or `false`, or a colour.
    pub value: ParamValue,
}

/// What a [`MaterialParam`] holds. A shader reads it as a `vec4f`, with 0 in
/// the numbers it doesn't have.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ParamValue {
    /// One number.
    Number(f32),
    /// On or off.
    Switch(bool),
    /// Two numbers.
    Two(Vec2),
    /// Three numbers.
    Three(Vec3),
    /// Four numbers.
    Four(Vec4),
    /// A colour, as `#rrggbb` or `#rrggbbaa`.
    Color(#[serde(with = "hex_color")] Color),
}

impl ParamValue {
    /// As the shader reads it.
    ///
    /// ```
    /// use ponko::assets::ParamValue;
    /// use ponko::prelude::*;
    /// assert_eq!(ParamValue::Number(2.0).vec4(), vec4(2.0, 0.0, 0.0, 0.0));
    /// ```
    #[must_use]
    pub fn vec4(&self) -> Vec4 {
        match self {
            Self::Number(x) => Vec4::new(*x, 0.0, 0.0, 0.0),
            Self::Switch(on) => Vec4::new(f32::from(u8::from(*on)), 0.0, 0.0, 0.0),
            Self::Two(v) => v.extend(0.0).extend(0.0),
            Self::Three(v) => v.extend(0.0),
            Self::Four(v) => *v,
            Self::Color(c) => Vec4::new(c.r, c.g, c.b, c.a),
        }
    }
}

/// `#rrggbb` in a file.
mod hex_color {
    use serde::{Deserialize, Deserializer, Serializer, de::Error as _};

    use crate::color::Color;

    /// By its name [`shape_of`](crate::reflect::shape::shape_of) knows it.
    #[derive(Deserialize)]
    struct ColorCode(String);

    pub fn serialize<S: Serializer>(c: &Color, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(c)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Color, D::Error> {
        ColorCode::deserialize(d)?.0.parse().map_err(D::Error::custom)
    }
}

/// [`hex_color`], or nothing.
pub(crate) mod hex {
    use serde::{Deserialize, Deserializer, Serializer};

    use crate::color::Color;

    pub fn serialize<S: Serializer>(c: &Option<Color>, s: S) -> Result<S::Ok, S::Error> {
        match c {
            Some(c) => super::hex_color::serialize(c, s),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Color>, D::Error> {
        #[derive(Deserialize)]
        struct Hex(#[serde(with = "super::hex_color")] Color);
        Ok(Option::<Hex>::deserialize(d)?.map(|h| h.0))
    }
}

/// The keys that name a file.
const FILES: [&str; 9] = [
    "base_color_texture",
    "roughness_texture",
    "metallic_texture",
    "occlusion_texture",
    "orm_texture",
    "normal_texture",
    "emissive_texture",
    "shader",
    "based_on",
];

impl MaterialFile {
    /// A variant: `file` with what else is set here.
    #[must_use]
    pub fn based_on(file: &str) -> Self {
        Self {
            based_on: Some(file.to_string()),
            ..Self::default()
        }
    }

    /// With every key that is left out as it counts: the defaults, for tools
    /// that show them. An image says it all unless the number or colour beside
    /// it says otherwise. The files it is based on aren't read. What is still
    /// [`None`] is not there: an image, a shader, the soft edge of `sheen`.
    ///
    /// ```
    /// use ponko::assets::MaterialFile;
    /// let mut file = MaterialFile::default();
    /// assert_eq!(file.filled().roughness, Some(0.5));
    /// file.roughness_texture = Some("rough.png".into());
    /// assert_eq!(file.filled().roughness, Some(1.0));
    /// ```
    #[must_use]
    pub fn filled(&self) -> Self {
        let packed = self.orm_texture.is_some();
        let by = |image: bool, with: f32, without: f32| Some(if image { with } else { without });
        let color = |image: &Option<String>, without| Some(if image.is_some() { Color::WHITE } else { without });
        let rough = by(packed || self.roughness_texture.is_some(), 1.0, 0.5);
        let metal = by(packed || self.metallic_texture.is_some(), 1.0, 0.0);
        Self {
            base_color: self.base_color.or(color(&self.base_color_texture, GREY)),
            roughness: self.roughness.or(rough),
            metallic: self.metallic.or(metal),
            normal_strength: self.normal_strength.or(Some(1.0)),
            normal_directx: self.normal_directx.or(Some(false)),
            emissive: self.emissive.or(color(&self.emissive_texture, Color::BLACK)),
            emissive_strength: self.emissive_strength.or(Some(1.0)),
            tiling: self.tiling.or(Some(Vec2::ONE)),
            tile_size: self.tile_size.or(Some(0.0)),
            tile_follows_model: self.tile_follows_model.or(Some(false)),
            offset: self.offset.or(Some(Vec2::ZERO)),
            rotation: self.rotation.or(Some(0.0)),
            blend: self.blend.or(Some(MaterialBlend::Opaque)),
            alpha_cutoff: self.alpha_cutoff.or(Some(0.5)),
            double_sided: self.double_sided.or(Some(false)),
            unlit: self.unlit.or(Some(false)),
            weathering: self.weathering.or(Some(0.0)),
            clearcoat: self.clearcoat.or(Some(0.0)),
            clearcoat_roughness: self.clearcoat_roughness.or(Some(0.1)),
            sheen_roughness: self.sheen_roughness.or(Some(0.5)),
            transmission: self.transmission.or(Some(0.0)),
            ior: self.ior.or(Some(1.5)),
            ..self.clone()
        }
    }

    /// The file's JSON, with only the keys that are set.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut out = Map::new();
        out.insert("format".into(), FORMAT.into());
        out.insert("version".into(), VERSION.into());
        // Numbers as they were typed: 0.35, not 0.3499999940395355.
        if let Ok(Value::Object(keys)) = crate::reflect::with_short_floats(|| crate::reflect::to_json(self)) {
            out.extend(keys);
        }
        Value::Object(out)
    }

    /// Reads the text of one file, without the one it is based on. Wrong
    /// keys and values are left out and told in the list.
    ///
    /// # Errors
    /// [`ErrorKind::Json`] if it isn't JSON or isn't a material.
    ///
    /// ```
    /// use ponko::assets::MaterialFile;
    /// let text = r#"{ "format": "ponko-material", "version": 1, "roughness": 0.2, "metalic": 1 }"#;
    /// let (file, problems) = MaterialFile::parse(text)?;
    /// assert_eq!(file.roughness, Some(0.2));
    /// assert_eq!(problems, ["\"metalic\": a material has no such key; did you mean \"metallic\"?"]);
    /// # Ok::<(), ponko::error::Error>(())
    /// ```
    pub fn parse(text: &str) -> Result<(Self, Vec<String>), Error> {
        let mut problems = Vec::new();
        let keys = keys_of(text, &mut problems)?;
        Ok((Self::from_keys(keys), problems))
    }

    /// From keys that [`keys_of`] checked. `null` is as left out.
    fn from_keys(mut keys: Map<String, Value>) -> Self {
        keys.retain(|_, value| !value.is_null());
        serde_json::from_value(Value::Object(keys)).unwrap_or_default()
    }
}

/// The keys of the material in `text`. A wrong one doesn't take the others
/// with it: it goes to `problems`.
fn keys_of(text: &str, problems: &mut Vec<String>) -> Result<Map<String, Value>, Error> {
    let not = |why: String| Error::new(ErrorKind::Json, why);
    let json = serde_json::from_str(text).map_err(|e| not(e.to_string()))?;
    let Value::Object(mut keys) = json else {
        return Err(not(
            "a material file is a JSON object: { \"format\": \"ponko-material\", .. }".into(),
        ));
    };
    let format = keys.remove("format").unwrap_or_default();
    if format != FORMAT {
        return Err(not(format!(
            "this is no material: its \"format\" is {format}, not \"{FORMAT}\""
        )));
    }
    match keys.remove("version").as_ref().map(Value::as_u64) {
        Some(Some(VERSION)) => {}
        Some(Some(newer)) if newer > VERSION => {
            return Err(not(format!(
                "this material is of version {newer}; this ponko reads version {VERSION}"
            )));
        }
        _ => problems.push(format!("\"version\": it should be {VERSION}")),
    }
    keys.retain(|key, value| {
        let known = KEYS.contains(&key.as_str());
        if known && value.is_null() {
            return true;
        }
        let alone = Value::Object(Map::from_iter([(key.clone(), value.clone())]));
        let Err(e) = serde_json::from_value::<MaterialFile>(alone) else {
            return true;
        };
        problems.push(if known {
            format!("\"{key}\": {e}")
        } else {
            let near = crate::suggest::suggestions(key, &KEYS);
            let hint = near
                .first()
                .map_or_else(String::new, |k| format!("; did you mean \"{k}\"?"));
            format!("\"{key}\": a material has no such key{hint}")
        });
        false
    });
    Ok(keys)
}

/// A material file as it counts: with the files it is based on, and every
/// file named as an asset.
pub(crate) struct ReadMaterial {
    pub file: MaterialFile,
    /// The material files that were read, this one first.
    pub files: Vec<String>,
    /// What is wrong in them, each with its key.
    pub problems: Vec<String>,
}

/// Reads material file `path` and those it is based on through `read`.
///
/// # Errors
/// If `path` itself can't be read or isn't a material. What is wrong with one
/// it is based on is a problem.
pub(crate) fn read(path: &str, read: &dyn Fn(&str) -> Result<String, Error>) -> Result<ReadMaterial, Error> {
    let mut problems = Vec::new();
    let mut files = vec![path.to_string()];
    let mut all = own_keys(path, &read(path)?, &mut problems).map_err(|e| e.with_path(path))?;
    let mut next = all.remove("based_on");
    while let Some(Value::String(base)) = next.take() {
        let from = &files[files.len() - 1];
        if files.contains(&base) || files.len() == MAX_BASES {
            problems.push(format!("\"based_on\": {from} is based on {base}, which is based on it"));
            break;
        }
        let mut said = Vec::new();
        let keys = read(&base).and_then(|text| own_keys(&base, &text, &mut said));
        problems.extend(said.into_iter().map(|p| format!("{base}: {p}")));
        files.push(base);
        match keys {
            Ok(mut keys) => {
                next = keys.remove("based_on");
                for (key, value) in keys {
                    all.entry(key).or_insert(value);
                }
            }
            Err(e) => problems.push(format!("\"based_on\": {e}")),
        }
    }
    Ok(ReadMaterial {
        file: MaterialFile::from_keys(all),
        files,
        problems,
    })
}

/// The keys of one file, with the files they name as assets.
fn own_keys(path: &str, text: &str, problems: &mut Vec<String>) -> Result<Map<String, Value>, Error> {
    let mut keys = keys_of(text, problems)?;
    let asset = |v: &mut Value| {
        if let Value::String(name) = v {
            *name = crate::tilemap::resolve_relative_asset(path, name);
        }
    };
    for key in FILES {
        keys.get_mut(key).map(asset);
    }
    if let Some(Value::Array(list)) = keys.get_mut("shader_textures") {
        list.iter_mut().for_each(asset);
    }
    Ok(keys)
}

/// Every key of a material but its format and version.
const KEYS: [&str; 34] = [
    "based_on",
    "base_color",
    "base_color_texture",
    "roughness",
    "roughness_texture",
    "metallic",
    "metallic_texture",
    "occlusion_texture",
    "orm_texture",
    "normal_texture",
    "normal_strength",
    "normal_directx",
    "emissive",
    "emissive_texture",
    "emissive_strength",
    "tiling",
    "tile_size",
    "tile_follows_model",
    "offset",
    "rotation",
    "blend",
    "alpha_cutoff",
    "double_sided",
    "unlit",
    "weathering",
    "clearcoat",
    "clearcoat_roughness",
    "sheen",
    "sheen_roughness",
    "transmission",
    "ior",
    "shader",
    "params",
    "shader_textures",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn read_from(files: &[(&str, &str)], path: &str) -> ReadMaterial {
        read(path, &|name| {
            let found = files.iter().find(|(n, _)| *n == name);
            found
                .map(|(_, keys)| format!("{{ \"format\": \"ponko-material\", \"version\": 1, {keys} }}"))
                .ok_or_else(|| Error::new(ErrorKind::NotFound, format!("no {name}")))
        })
        .unwrap()
    }

    #[test]
    fn every_key_is_known_by_name() {
        let full: Map<String, Value> = KEYS.iter().map(|k| ((*k).to_string(), Value::Null)).collect();
        for key in KEYS {
            let one = Value::Object(Map::from_iter([(key.to_string(), full[key].clone())]));
            let error = serde_json::from_value::<MaterialFile>(one).err().map(|e| e.to_string());
            assert!(!error.is_some_and(|e| e.contains("unknown field")), "{key}");
        }
    }

    #[test]
    fn a_variant_keeps_what_it_doesnt_say_and_null_takes_away() {
        let files = [
            (
                "mats/stone.json",
                r##""base_color": "#808080", "roughness": 0.9, "base_color_texture": "img/stone.png", "normal_texture": "n.png""##,
            ),
            (
                "mats/wet/stone.json",
                r#""based_on": "../stone.json", "roughness": 0.1, "normal_texture": null"#,
            ),
        ];
        let wet = read_from(&files, "mats/wet/stone.json");
        assert!(wet.problems.is_empty(), "{:?}", wet.problems);
        assert_eq!(wet.files, ["mats/wet/stone.json", "mats/stone.json"]);
        assert_eq!(wet.file.roughness, Some(0.1));
        assert_eq!(wet.file.base_color, Some(Color::hex(0x808080)));
        // From the folder of the file that says it.
        assert_eq!(wet.file.base_color_texture.as_deref(), Some("mats/img/stone.png"));
        assert_eq!(wet.file.normal_texture, None);
    }

    #[test]
    fn a_wrong_value_is_told_and_leaves_the_rest() {
        let m = read_from(
            &[("a.json", r#""roughness": "very", "metallic": 1.0, "blend": "solid""#)],
            "a.json",
        );
        assert_eq!(
            (m.file.metallic, m.file.roughness, m.file.blend),
            (Some(1.0), None, None)
        );
        assert_eq!(m.problems.len(), 2, "{:?}", m.problems);
        assert!(
            m.problems.iter().any(|p| p.starts_with("\"roughness\"")),
            "{:?}",
            m.problems
        );
    }

    #[test]
    fn files_based_on_each_other_or_on_nothing_are_told() {
        let round = read_from(
            &[
                ("a.json", r#""based_on": "b.json""#),
                ("b.json", r#""based_on": "a.json", "roughness": 0.2"#),
            ],
            "a.json",
        );
        assert_eq!(round.file.roughness, Some(0.2));
        assert!(round.problems[0].contains("based on"), "{:?}", round.problems);
        let gone = read_from(&[("a.json", r#""based_on": "b.json", "metallic": 1"#)], "a.json");
        assert_eq!(gone.file.metallic, Some(1.0));
        assert!(gone.problems[0].contains("no b.json"), "{:?}", gone.problems);
    }

    #[test]
    fn a_written_file_reads_back() {
        let file = MaterialFile {
            base_color: Some(Color::hex(0x8a8f98)),
            roughness: Some(0.35),
            tiling: Some(Vec2::splat(2.0)),
            blend: Some(MaterialBlend::Cutout),
            params: vec![MaterialParam {
                name: "glow".into(),
                value: ParamValue::Color(Color::hex(0xff8800)),
            }],
            ..MaterialFile::based_on("stone.json")
        };
        let json = file.to_json();
        assert_eq!(json["base_color"], "#8a8f98");
        assert_eq!(json["roughness"].to_string(), "0.35");
        assert_eq!(MaterialFile::parse(&json.to_string()).unwrap(), (file, vec![]));
    }
}
