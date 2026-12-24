//! Material files with what the materials of a model have, so that they can
//! be changed without touching the artist's file, or used on other things.

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::index::{beside, from_address, path_beside};
use crate::json::num;

/// A material of a model as files.
#[derive(Debug)]
pub struct Made {
    /// As the artist called it; empty if it has no name.
    pub part: String,
    /// The name of its file, and what is in that.
    pub file: String,
    pub json: Value,
    /// Images that were inside of the model, by their new names.
    pub images: Vec<(String, Vec<u8>)>,
}

/// A model file, read as far as its materials need.
struct Model {
    json: Value,
    /// What a binary file has after its JSON.
    rest: Vec<u8>,
}

impl Model {
    fn read(bytes: &[u8]) -> Result<Self, String> {
        let bad = |e: serde_json::Error| format!("It can't be read: {e}");
        if !bytes.starts_with(b"glTF") {
            let json = serde_json::from_slice(bytes).map_err(bad)?;
            return Ok(Self { json, rest: Vec::new() });
        }
        let mut chunks = Vec::new();
        let mut at = 12;
        while let Some(head) = bytes.get(at..at + 8) {
            let long = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
            let Some(chunk) = bytes.get(at + 8..).and_then(|rest| rest.get(..long)) else {
                return Err("The end of the file is missing".into());
            };
            chunks.push(chunk);
            at += 8 + long;
        }
        let mut chunks = chunks.into_iter();
        let json = chunks.next().ok_or("The file is empty")?;
        Ok(Self {
            json: serde_json::from_slice(json).map_err(bad)?,
            rest: chunks.next().unwrap_or_default().to_vec(),
        })
    }

    /// The number of the image that `info` of a material shows.
    fn image_of(&self, info: &Value) -> Option<usize> {
        let texture = &self.json["textures"][index(&info["index"])?];
        let other = texture["extensions"].as_object().into_iter().flatten();
        let own = index(&texture["source"]);
        own.or_else(|| other.filter_map(|(_, e)| index(&e["source"])).next())
    }

    /// The bytes of buffer view `view`.
    fn view(&self, view: usize, read: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Vec<u8>> {
        let view = &self.json["bufferViews"][view];
        let from = index(&view["byteOffset"]).unwrap_or(0);
        let to = from.checked_add(index(&view["byteLength"])?)?;
        let buffer = &self.json["buffers"][index(&view["buffer"])?];
        let whole = match buffer["uri"].as_str() {
            Some(uri) => uri_bytes(uri, read)?,
            None => self.rest.clone(),
        };
        Some(whole.get(from..to)?.to_vec())
    }
}

fn index(value: &Value) -> Option<usize> {
    usize::try_from(value.as_u64()?).ok()
}

/// What `uri` of a model has: the bytes in it, or those of a file.
fn uri_bytes(uri: &str, read: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    match uri.strip_prefix("data:") {
        Some(data) => from_base64(data.split_once("base64,")?.1),
        None => read(&from_address(uri)),
    }
}

pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut bits, mut count) = (0u32, 0);
    for c in text.bytes().filter(|c| *c != b'=') {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = (bits << 6 | u32::from(value)) & 0xff_ffff;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count & 0xff) as u8);
        }
    }
    Some(out)
}

fn to_srgb(linear: f64) -> f64 {
    if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}

/// A linear colour of a model as `#rrggbb`, or `#rrggbbaa` where it is
/// see-through.
fn code(color: &Value) -> Option<String> {
    let list: Vec<f64> = color.as_array()?.iter().filter_map(Value::as_f64).collect();
    let part = |c: f64| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    let mut code = String::from("#");
    for c in list.get(..3)? {
        code += &format!("{:02x}", part(to_srgb(*c)));
    }
    if let Some(alpha) = list.get(3).filter(|a| **a < 1.0) {
        code += &format!("{:02x}", part(*alpha));
    }
    Some(code)
}

/// `name` as a part of a file's name.
fn plain(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// The materials of the model `name` as files beside it. `read` gives the
/// bytes of an asset, `free` a name for a new one with such a stem and
/// ending.
///
/// # Errors
/// Says why the model can't be read.
pub fn materials(
    name: &str,
    read: &dyn Fn(&str) -> Option<Vec<u8>>,
    free: &dyn Fn(&str, &str) -> String,
) -> Result<Vec<Made>, String> {
    let model = Model::read(&read(name).ok_or("It can't be read")?)?;
    let near = |uri: &str| read(&beside(name, uri)?);
    let stem = Path::new(name).file_stem().unwrap_or_default().to_string_lossy();
    // Each image once, whichever materials show it.
    let mut images: Vec<Option<String>> = vec![None; model.json["images"].as_array().map_or(0, Vec::len)];
    let mut out: Vec<Made> = Vec::new();
    for (number, material) in model.json["materials"].as_array().into_iter().flatten().enumerate() {
        let part = material["name"].as_str().unwrap_or("").to_string();
        let title = match plain(&part) {
            title if title.is_empty() => format!("{}-{number}", plain(&stem)),
            title => format!("{}-{title}", plain(&stem)),
        };
        let taken = |file: &String| out.iter().any(|made| made.file == *file);
        let mut file = free(&title, ".json");
        if taken(&file) {
            // Two names that are the same as files.
            file = free(&format!("{title}-{number}"), ".json");
        }
        let mut new = Vec::new();
        let mut image = |info: &Value| -> Option<String> {
            let at = model.image_of(info)?;
            if images.get(at)?.is_none() {
                let image = &model.json["images"][at];
                let known = match image["uri"].as_str().filter(|uri| !uri.starts_with("data:")) {
                    Some(uri) => beside(name, &from_address(uri))?,
                    None => {
                        let bytes = match (image["uri"].as_str(), index(&image["bufferView"])) {
                            (Some(uri), _) => uri_bytes(uri, &near)?,
                            (None, Some(view)) => model.view(view, &near)?,
                            (None, None) => return None,
                        };
                        let ending = match bytes.as_slice() {
                            [0x89, b'P', ..] => ".png",
                            [0xff, 0xd8, ..] => ".jpg",
                            [b'R', b'I', b'F', b'F', ..] => ".webp",
                            [0xab, b'K', ..] => ".ktx2",
                            _ => return None,
                        };
                        let own = match plain(image["name"].as_str().unwrap_or("")) {
                            own if own.is_empty() => format!("{}-image-{at}", plain(&stem)),
                            own if own.starts_with(&plain(&stem)) => own,
                            own => format!("{}-{own}", plain(&stem)),
                        };
                        let own = free(&own, ending);
                        new.push((own.clone(), bytes));
                        own
                    }
                };
                *images.get_mut(at)? = Some(known);
            }
            Some(path_beside(&file, images[at].as_ref()?))
        };
        let mut keys = keys(material, &mut image);
        if material["occlusionTexture"].is_null()
            && let Some(gloss) = keys.get("orm_texture").and_then(Value::as_str)
        {
            let gloss = beside(&file, gloss).unwrap_or_default();
            let inside = new.iter().chain(out.iter().flat_map(|made| &made.images));
            let inside = inside
                .into_iter()
                .find(|(name, _)| *name == gloss)
                .map(|(_, bytes)| bytes.clone());
            if let Some(bytes) = inside.or_else(|| read(&gloss)).and_then(|bytes| without_shade(&bytes)) {
                let own = free(&format!("{title}-gloss"), ".png");
                keys.insert("orm_texture".into(), path_beside(&file, &own).into());
                new.push((own, bytes));
            }
        }
        let mut json = json!({ "format": "ponko-material", "version": 1 });
        json.as_object_mut().ok_or("no object")?.extend(keys);
        out.push(Made {
            part,
            file,
            json,
            images: new,
        });
    }
    Ok(out)
}

/// The image without what is in its red, if that is anything: a model that
/// names no shade has any numbers there, which a material would take for it.
fn without_shade(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut image = image::load_from_memory(bytes).ok()?.into_rgb8();
    if image.pixels().all(|p| p[0] == 255) {
        return None;
    }
    for pixel in image.pixels_mut() {
        pixel[0] = 255;
    }
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

/// The keys of a material file that say what `material` of a model does.
fn keys(material: &Value, image: &mut dyn FnMut(&Value) -> Option<String>) -> Map<String, Value> {
    let pbr = &material["pbrMetallicRoughness"];
    let more = &material["extensions"];
    let mut keys = Map::new();
    let mut set = |key: &str, value: Option<Value>| {
        if let Some(value) = value.filter(|v| !v.is_null()) {
            keys.insert(key.to_string(), value);
        }
    };
    let number = |value: &Value, usual: f64| value.as_f64().unwrap_or(usual);
    let short = |value: f64| Some(num(value as f32));
    let other = |value: &Value, usual: f64| value.as_f64().filter(|v| *v != usual).and_then(short);

    set(
        "base_color",
        Some(code(&pbr["baseColorFactor"]).unwrap_or_else(|| "#ffffff".into()).into()),
    );
    set("base_color_texture", image(&pbr["baseColorTexture"]).map(Value::from));
    set("roughness", short(number(&pbr["roughnessFactor"], 1.0)));
    set("metallic", short(number(&pbr["metallicFactor"], 1.0)));
    // In a model, shade, roughness and metal are the same three colours of
    // an image as here, though the shade may be in one of its own.
    let gloss = image(&pbr["metallicRoughnessTexture"]);
    let shade = image(&material["occlusionTexture"]);
    if shade != gloss {
        set("occlusion_texture", shade.map(Value::from));
    }
    set("orm_texture", gloss.map(Value::from));

    let bumps = &material["normalTexture"];
    set("normal_texture", image(bumps).map(Value::from));
    set("normal_strength", other(&bumps["scale"], 1.0));

    let glow = code(&material["emissiveFactor"]).filter(|code| code != "#000000");
    if glow.is_some() {
        set("emissive", glow.map(Value::from));
        set("emissive_texture", image(&material["emissiveTexture"]).map(Value::from));
        let strength = &more["KHR_materials_emissive_strength"]["emissiveStrength"];
        set("emissive_strength", other(strength, 1.0));
    }

    let placed = &pbr["baseColorTexture"]["extensions"]["KHR_texture_transform"];
    set("tiling", Some(placed["scale"].clone()));
    set("offset", Some(placed["offset"].clone()));
    set("rotation", other(&placed["rotation"], 0.0));

    match material["alphaMode"].as_str() {
        Some("BLEND") => set("blend", Some("transparent".into())),
        Some("MASK") => {
            set("blend", Some("cutout".into()));
            set("alpha_cutoff", other(&material["alphaCutoff"], 0.5));
        }
        _ => {}
    }
    set("double_sided", (material["doubleSided"] == true).then_some(true.into()));
    set("unlit", more["KHR_materials_unlit"].is_object().then_some(true.into()));
    let varnish = &more["KHR_materials_clearcoat"];
    set("clearcoat", other(&varnish["clearcoatFactor"], 0.0));
    if varnish.is_object() {
        set(
            "clearcoat_roughness",
            short(number(&varnish["clearcoatRoughnessFactor"], 0.0)),
        );
    }
    let sheen = &more["KHR_materials_sheen"];
    if let Some(color) = code(&sheen["sheenColorFactor"]) {
        set("sheen", Some(color.into()));
        set("sheen_roughness", short(number(&sheen["sheenRoughnessFactor"], 0.0)));
    }
    let through = &more["KHR_materials_transmission"]["transmissionFactor"];
    set("transmission", other(through, 0.0));
    set("ior", other(&more["KHR_materials_ior"]["ior"], 1.5));
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(model: &Value) -> Vec<Made> {
        let text = model.to_string().into_bytes();
        let read = |name: &str| (name == "props/Well.gltf").then(|| text.clone());
        let free = |stem: &str, ending: &str| format!("props/{stem}{ending}");
        materials("props/Well.gltf", &read, &free).unwrap()
    }

    #[test]
    fn the_materials_of_a_model_become_files_that_say_the_same() {
        let list = made(&json!({
            "images": [{ "uri": "../art/stone%20wall.png" }, { "uri": "gloss.png" }],
            "textures": [{ "source": 0 }, { "source": 1 }],
            "materials": [
                { "name": "Wet Stone", "pbrMetallicRoughness": {
                    "baseColorFactor": [1, 0.216, 0, 1], "metallicFactor": 0, "roughnessFactor": 0.35,
                    "baseColorTexture": { "index": 0 }, "metallicRoughnessTexture": { "index": 1 } },
                  "occlusionTexture": { "index": 1 }, "alphaMode": "MASK" },
                {},
            ],
        }));
        assert_eq!(list[0].file, "props/well-wet-stone.json");
        assert_eq!(
            list[0].json,
            json!({
                "format": "ponko-material", "version": 1, "base_color": "#ff8000",
                "base_color_texture": "../art/stone wall.png", "roughness": 0.35, "metallic": 0.0,
                "orm_texture": "gloss.png", "blend": "cutout",
            })
        );
        assert_eq!(
            (list[1].part.as_str(), list[1].file.as_str()),
            ("", "props/well-1.json")
        );
        assert_eq!(list[1].json["metallic"], 1.0);
        for made in &list {
            let (_, problems) = ponko::assets::MaterialFile::parse(&made.json.to_string()).unwrap();
            assert!(problems.is_empty(), "{problems:?}");
        }
    }

    #[test]
    fn an_image_inside_of_the_model_becomes_a_file_once() {
        let list = made(&json!({
            "images": [{ "name": "Rock", "uri": "data:image/png;base64,iVBORw0KGgo=" }],
            "textures": [{ "source": 0 }],
            "materials": [
                { "name": "a", "pbrMetallicRoughness": { "baseColorTexture": { "index": 0 } } },
                { "name": "b", "pbrMetallicRoughness": { "baseColorTexture": { "index": 0 } } },
            ],
        }));
        assert_eq!(
            list[0].images,
            [("props/well-rock.png".to_string(), b"\x89PNG\r\n\x1a\n".to_vec())]
        );
        assert!(list[1].images.is_empty());
        assert_eq!(list[1].json["base_color_texture"], "well-rock.png");
    }
}
