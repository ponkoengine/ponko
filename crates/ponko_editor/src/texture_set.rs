//! Which image of a downloaded set is for what, by its name: `rock_nor_gl`
//! is the bumps, `Rock035_1K-JPG_AmbientOcclusion` the shade.

use serde_json::{Map, Value, json};

use crate::index::path_beside;

/// The keys of a material file that images go into, with the words that
/// say so at the end of a name. The longer ones first.
const WORDS: [(&str, &[&str]); 8] = [
    (
        "normal_texture",
        &[
            "normalgl",
            "norgl",
            "normalmap",
            "normals",
            "normal",
            "norm",
            "nrm",
            "nor",
            "bump",
        ],
    ),
    ("orm_texture", &["occlusionroughnessmetallic", "aorm", "orm", "arm"]),
    ("occlusion_texture", &["ambientocclusion", "occlusion", "occ", "ao"]),
    ("roughness_texture", &["roughness", "rough", "rgh"]),
    ("metallic_texture", &["metallic", "metalness", "metal", "mtl"]),
    ("emissive_texture", &["emissive", "emission", "emit", "glow"]),
    (
        "base_color_texture",
        &[
            "basecolor",
            "basecolour",
            "albedo",
            "diffuse",
            "color",
            "colour",
            "diff",
            "col",
            "base",
        ],
    ),
    (
        OTHER,
        &[
            "displacement",
            "height",
            "disp",
            "opacity",
            "alpha",
            "glossiness",
            "gloss",
            "smoothness",
            "specular",
            "spec",
            "mask",
            "preview",
            "thumb",
        ],
    ),
];

/// Images of a set that a material has no place for.
const OTHER: &str = "";
/// Made for the other way up.
const DIRECTX: [&str; 3] = ["normaldx", "nordx", "normaldirectx"];

/// What an image is, as its name says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    /// The key of a material file; empty if it has none for it.
    pub key: &'static str,
    pub directx: bool,
    /// The name without what says that: the same for all of a set.
    pub set: String,
}

/// The words of a name: `Rock035_1K-JPG_NormalGL` is `rock035`, `1k`,
/// `jpg`, `normal`, `gl`.
fn words(stem: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut before = ' ';
    for c in stem.chars() {
        let starts = !c.is_alphanumeric() || (c.is_uppercase() && before.is_lowercase());
        if starts || out.is_empty() {
            out.push(String::new());
        }
        if let Some(last) = out.last_mut().filter(|_| c.is_alphanumeric()) {
            last.extend(c.to_lowercase());
        }
        before = c;
    }
    out.retain(|word| !word.is_empty());
    out
}

/// A word that says how large an image is or what kind of file.
fn is_size(word: &str) -> bool {
    let number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    matches!(word, "png" | "jpg" | "jpeg" | "webp" | "tga" | "exr")
        || word.strip_suffix('k').is_some_and(number)
        || (word.len() >= 3 && number(word) && word.parse::<u32>().is_ok_and(u32::is_power_of_two))
}

/// What the image `name` is for; `None` if its name doesn't say.
pub fn slot(name: &str) -> Option<Slot> {
    let file = name.rsplit('/').next().unwrap_or(name);
    let mut words = words(file.rsplit_once('.').map_or(file, |(stem, _)| stem));
    words.retain(|word| !is_size(word));
    // From the end on, as `stone_color_wet` may be a colour, too.
    for end in (1..=words.len()).rev() {
        for start in end.saturating_sub(3)..end {
            let said = words[start..end].concat();
            let directx = DIRECTX.contains(&said.as_str());
            let key = if directx {
                Some("normal_texture")
            } else {
                let fits = |(_, list): &&(&str, &[&str])| list.contains(&said.as_str());
                WORDS.iter().find(fits).map(|(key, _)| *key)
            };
            // A whole name is what a picture shows: `metal.png`.
            let Some(key) = key.filter(|_| words.len() > end - start) else {
                continue;
            };
            words.drain(start..end);
            return Some(Slot {
                key,
                directx,
                set: words.join("_"),
            });
        }
    }
    None
}

/// The images among `all` that belong with `name`, itself too: of the same
/// folder and the same set.
pub fn set_of<'n>(name: &str, all: impl IntoIterator<Item = &'n String>) -> Vec<String> {
    let folder = |name: &str| name.rsplit_once('/').map(|(folder, _)| folder.to_string());
    let Some(of) = slot(name) else {
        return vec![name.to_string()];
    };
    let same = |other: &&String| folder(other) == folder(name) && slot(other).is_some_and(|s| s.set == of.set);
    all.into_iter().filter(same).cloned().collect()
}

/// `images` as materials: those of each set together, with the name for it.
pub fn sets(images: &[String]) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for image in images {
        let file = image.rsplit('/').next().unwrap_or(image);
        let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
        let set = slot(image).map_or_else(|| words(stem).join("_"), |slot| slot.set);
        match out.iter_mut().find(|(of, _)| *of == set) {
            Some((_, list)) => list.push(image.clone()),
            None => out.push((set, vec![image.clone()])),
        }
    }
    out
}

/// The keys of a material in `file` that shows `images`, each where its
/// name says, and those there is no place for.
pub fn keys(file: &str, images: &[String]) -> (Map<String, Value>, Vec<String>) {
    let mut keys = Map::new();
    let mut left = Vec::new();
    // The way up that needs nothing first.
    let mut images: Vec<(&String, Option<Slot>)> = images.iter().map(|image| (image, slot(image))).collect();
    images.sort_by_key(|(_, slot)| slot.as_ref().is_some_and(|s| s.directx));
    for (image, slot) in images {
        let key = slot.as_ref().map_or("base_color_texture", |slot| slot.key);
        if key == OTHER || keys.contains_key(key) {
            // The other of two normal maps isn't missed.
            if key != "normal_texture" {
                left.push(image.clone());
            }
            continue;
        }
        keys.insert(key.to_string(), path_beside(file, image).into());
        if slot.is_some_and(|slot| slot.directx) {
            keys.insert("normal_directx".into(), json!(true));
        }
    }
    (keys, left)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> Option<&'static str> {
        slot(name).map(|slot| slot.key)
    }

    #[test]
    fn names_say_what_an_image_is_for() {
        for (name, expected) in [
            ("stone_color.png", "base_color_texture"),
            ("Rock035_1K-JPG_Color.jpg", "base_color_texture"),
            ("Rock035_1K-JPG_NormalGL.jpg", "normal_texture"),
            ("Rock035_1K-JPG_AmbientOcclusion.jpg", "occlusion_texture"),
            ("Rock035_1K-JPG_Metalness.jpg", "metallic_texture"),
            ("rock_wall_08_diff_2k.jpg", "base_color_texture"),
            ("rock_wall_08_nor_gl_2k.png", "normal_texture"),
            ("rock_wall_08_arm_2k.jpg", "orm_texture"),
            ("T_Brick_BaseColor.png", "base_color_texture"),
            ("bricks_base_color.png", "base_color_texture"),
            ("bricks-roughness-1024.png", "roughness_texture"),
            ("lava_emission.png", "emissive_texture"),
            ("Rock035_1K-JPG_Displacement.jpg", OTHER),
        ] {
            assert_eq!(key(name), Some(expected), "{name}");
        }
        assert_eq!(key("crab.png"), None);
        assert_eq!(key("art/metal.png"), None);
        assert!(slot("Rock_1K_NormalDX.jpg").unwrap().directx);
    }

    #[test]
    fn a_set_is_found_by_one_of_it() {
        let all: Vec<String> = [
            "tex/Rock035_1K-JPG_Color.jpg",
            "tex/Rock035_1K-JPG_NormalDX.jpg",
            "tex/Rock035_1K-JPG_NormalGL.jpg",
            "tex/Rock035_1K-JPG_Displacement.jpg",
            "tex/Wood_1K-JPG_Color.jpg",
            "other/Rock035_1K-JPG_Color.jpg",
        ]
        .map(String::from)
        .to_vec();
        let set = set_of("tex/Rock035_1K-JPG_Color.jpg", &all);
        assert_eq!(set, all[..4]);
        let (keys, left) = keys("materials/rock035.json", &set);
        assert_eq!(
            Value::Object(keys),
            json!({
                "base_color_texture": "../tex/Rock035_1K-JPG_Color.jpg",
                "normal_texture": "../tex/Rock035_1K-JPG_NormalGL.jpg",
            })
        );
        assert_eq!(left, all[3..4]);
        assert_eq!(sets(&all[..5]).len(), 2);
    }
}
