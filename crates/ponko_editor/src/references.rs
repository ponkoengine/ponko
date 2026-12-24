//! Which texts in the project's files name other files, and what they become
//! when those get other names. Only the texts themselves are replaced: a
//! file keeps everything else, byte for byte.

use std::collections::HashSet;
use std::ops::Range;

use serde_json::Value;

use crate::index::{self, COOK, Named, path_beside, resolve};
use crate::literals::{Lang, Literal, literals};
use crate::pieces;
use crate::project::AssetKind;
use crate::schema::Catalog;

/// New names of assets: files, or folders with all that is in them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Renames(pub Vec<(String, String)>);

impl Renames {
    /// What asset `name` is called afterwards, if it is another name.
    pub fn new_name(&self, name: &str) -> Option<String> {
        self.0.iter().find_map(|(from, to)| {
            let rest = name.strip_prefix(from.as_str())?;
            (rest.is_empty() || rest.starts_with('/')).then(|| format!("{to}{rest}"))
        })
    }

    /// The way back.
    pub fn back(&self) -> Self {
        Self(self.0.iter().map(|(from, to)| (to.clone(), from.clone())).collect())
    }

    fn after(&self, name: &str) -> String {
        self.new_name(name).unwrap_or_else(|| name.to_string())
    }
}

/// A step on the way to a value in a JSON file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Step {
    Key(String),
    At(usize),
}

/// How sure it is that a text names a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Sure {
    /// The format says so.
    Yes,
    /// It is the path of one, in a place only the game knows.
    Maybe,
    /// In code, which is changed by hand.
    Code,
}

/// A text that names a file.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// Its bytes between the quotes.
    pub at: Range<usize>,
    pub line: u32,
    pub text: String,
    /// The asset it names.
    pub names: String,
    /// What it has to be afterwards.
    pub new: String,
    pub sure: Sure,
    /// Where it is, in a JSON file.
    pub way: Vec<Step>,
}

/// The game's own data that names things in a JSON file, in words:
/// `Shop: icon`.
pub fn way_in_words(way: &[Step]) -> String {
    let (component, fields) = component(way).unwrap_or(("", way));
    let fields = fields.iter().filter_map(|step| match step {
        Step::Key(key) => Some(key.as_str()),
        Step::At(_) => None,
    });
    let fields = fields.collect::<Vec<_>>().join(".");
    match (component, fields.as_str()) {
        ("", fields) => fields.to_string(),
        (component, "") => component.to_string(),
        (component, fields) => format!("{component}: {fields}"),
    }
}

/// The component a way in a level or prefab leads through, and on in it.
fn component(way: &[Step]) -> Option<(&str, &[Step])> {
    let last = way.iter().rposition(|step| *step == Step::Key("components".into()))?;
    let Some(Step::Key(name)) = way.get(last + 1) else {
        return None;
    };
    Some((name, &way[last + 2..]))
}

/// Finds what names files, and what that becomes.
pub struct Reader<'a> {
    /// The assets as they were before the renaming.
    pub names: HashSet<&'a str>,
    pub catalog: &'a Catalog,
    pub renames: &'a Renames,
    /// The files stay where they are: others are used in their place.
    pub stays: bool,
    /// The names are those of collision layers, not of files.
    pub layers: bool,
}

impl Reader<'_> {
    /// Everything in `bytes`, the contents of the file that is `path` from
    /// the project's folder on before the renaming, that has to change.
    /// With no renames, everything that names a file.
    pub fn read(&self, path: &str, kind: AssetKind, bytes: &[u8]) -> Vec<Found> {
        // Its entries go along by themselves.
        if index::is_settings(path) {
            return Vec::new();
        }
        let glb = path.to_ascii_lowercase().ends_with(".glb");
        let Some(lang) = Lang::of(path).or(glb.then_some(Lang::Json)) else {
            return Vec::new();
        };
        let (skip, text) = match glb.then(|| json_of_glb(bytes)) {
            Some(json) => (GLB_HEAD, json.unwrap_or_default()),
            None => (0, bytes),
        };
        let json = lang == Lang::Json && !path.ends_with(".toml");
        let mut found = Vec::new();
        let mut look = |literal: Literal, way: Vec<Step>, format: &str| {
            if let Some((names, new, sure)) = self.change(path, kind, &way, format, &literal.text) {
                found.push(Found {
                    at: literal.at.start + skip..literal.at.end + skip,
                    line: literal.line,
                    text: literal.text,
                    names,
                    new,
                    sure,
                    way,
                });
            }
        };
        if json {
            let mut all = Vec::new();
            ways(text, self.layers, &mut |literal, way| all.push((literal, way)));
            let format = [Step::Key("format".into())];
            // The key itself is in the list too, before what it says.
            let format = all.iter().rfind(|(_, way)| *way == format);
            let format = format.map(|(literal, _)| literal.text.clone()).unwrap_or_default();
            for (literal, way) in all {
                look(literal, way, &format);
            }
        } else {
            for literal in literals(text, lang) {
                look(literal, Vec::new(), "");
            }
        }
        found
    }

    /// The asset that `text` names there, what it has to be afterwards, and
    /// how sure that is.
    pub fn change(
        &self,
        path: &str,
        kind: AssetKind,
        way: &[Step],
        format: &str,
        text: &str,
    ) -> Option<(String, String, Sure)> {
        let asset = path.strip_prefix("assets/");
        if self.layers {
            return self.layer(asset, kind, way, text);
        }
        if asset == Some(COOK) {
            return self.rule(way, text);
        }
        if !index::could_name(text) {
            return None;
        }
        let quoted = index::is_gltf(path);
        let plain = if quoted {
            index::from_address(text)
        } else {
            text.to_string()
        };
        // Of `kit.glb#Wall`, the object stays.
        let object = plain[pieces::file(&plain).len()..].to_string();
        let plain = pieces::file(&plain).to_string();
        let outside = index::from_itself(path, Some(&kind))
            || matches!(
                format,
                "ponko-skeleton2d" | "ponko-terrain" | "ponko-material" | "ponko-look"
            )
            || is_sheet_image(way);
        let Named::Files(files) = resolve(&plain, path, outside, &self.names) else {
            return None;
        };
        let all = self.renames.0.is_empty();
        let Some(asset) = asset else {
            let named = files.into_iter().find(|f| all || self.renames.new_name(f).is_some())?;
            let new = self.renames.after(&named) + &object;
            return Some((named, new, Sure::Code));
        };
        let [names] = files.as_slice() else { return None };
        if names == asset {
            return None;
        }
        let own = if self.stays {
            asset.to_string()
        } else {
            self.renames.after(asset)
        };
        let to = self.renames.after(names);
        let start = ["assets/", "./"]
            .into_iter()
            .find(|s| plain.starts_with(s))
            .unwrap_or("");
        let direct = plain[start.len()..] == *names;
        let beside = index::beside(asset, &plain).as_ref() == Some(names);
        let new = if beside && (outside || !direct) {
            // It stays as it was written if that still leads there.
            if index::beside(&own, &plain).as_ref() == Some(&to) {
                plain.clone()
            } else {
                path_beside(&own, &to)
            }
        } else {
            format!("{start}{to}")
        };
        if !all && new == plain {
            return None;
        }
        let new = if quoted { index::to_address(&new) } else { new + &object };
        let sure = self.sure(path, kind, way, format);
        Some((names.clone(), new, sure))
    }

    /// The same for a text that names a collision layer.
    fn layer(&self, asset: Option<&str>, kind: AssetKind, way: &[Step], text: &str) -> Option<(String, String, Sure)> {
        let (from, to) = self.renames.0.iter().find(|(from, _)| from == text)?;
        let keys: Vec<&str> = way
            .iter()
            .map(|step| match step {
                Step::Key(key) => key.as_str(),
                Step::At(_) => "",
            })
            .collect();
        let sure = match (asset, kind) {
            (None, _) => Sure::Code,
            (Some("project.json"), _) => {
                matches!(keys[..], ["physics", "layers", ""] | ["physics", "apart", "", ""]).then_some(Sure::Yes)?
            }
            (_, AssetKind::Level | AssetKind::Prefab | AssetKind::Effect) => {
                let (name, fields) = component(way)?;
                let schema = self.catalog.get(name)?.schema.as_ref()?;
                let is_layer = |schema: &Value| schema["format"] == "collision-layer";
                is_marked(schema, schema, fields, 0, &is_layer).then_some(Sure::Yes)?
            }
            // A property of a tile, or a name by chance.
            (_, AssetKind::Tilemap) => Sure::Maybe,
            (_, AssetKind::Model) => (keys.last() == Some(&"collision_layer")).then_some(Sure::Maybe)?,
            _ => return None,
        };
        Some((from.clone(), to.clone(), sure))
    }

    /// Whether a text there surely is a file's name.
    fn sure(&self, path: &str, kind: AssetKind, way: &[Step], format: &str) -> Sure {
        let known = match kind {
            AssetKind::Material | AssetKind::Terrain | AssetKind::Scatter | AssetKind::Model | AssetKind::Shader => {
                true
            }
            AssetKind::Tilemap => true,
            AssetKind::Level | AssetKind::Prefab | AssetKind::Effect => self.is_known(way),
            _ => {
                format.starts_with("ponko-")
                    || path.ends_with(".atlas")
                    // A string table's font; the image of a sheet from Aseprite.
                    || matches!(way, [Step::Key(key)] if key == "font")
                    || is_sheet_image(way)
            }
        };
        if known { Sure::Yes } else { Sure::Maybe }
    }

    fn is_known(&self, way: &[Step]) -> bool {
        let (known, fields) = match (component(way), way) {
            (Some((name, fields)), _) => (self.catalog.get(name), fields),
            (None, [Step::Key(key), Step::Key(name), fields @ ..]) if key == "resources" => {
                (self.catalog.resource(name), fields)
            }
            (None, way) => return way.last() == Some(&Step::Key("prefab".into())),
        };
        let Some(known) = known else { return false };
        // The engine's have no texts that look like files and are none.
        !known.from_game
            || known
                .schema
                .as_ref()
                .is_some_and(|s| is_marked(s, s, fields, 0, &names_file))
    }

    /// A rule of `cook.json`: a file, or a pattern with stars.
    fn rule(&self, way: &[Step], text: &str) -> Option<(String, String, Sure)> {
        if !matches!(way, [Step::Key(assets), Step::Key(_)] if assets == "assets") {
            return None;
        }
        let all = self.renames.0.is_empty();
        if self.names.contains(text) {
            let new = self.renames.new_name(text).or_else(|| all.then(|| text.to_string()))?;
            return Some((text.to_string(), new, Sure::Yes));
        }
        let (folder, rest) = text.split_once('*').and_then(|(before, _)| {
            let at = before.rfind('/')?;
            Some((&text[..at], &text[at..]))
        })?;
        let new = self.renames.new_name(folder)?;
        Some((folder.to_string(), format!("{new}{rest}"), Sure::Yes))
    }
}

/// The image of a sheet that Aseprite or a texture packer wrote.
fn is_sheet_image(way: &[Step]) -> bool {
    matches!(way, [Step::Key(meta), Step::Key(image)] if meta == "meta" && image == "image")
}

/// Whether a schema is that of a file's name.
fn names_file(schema: &Value) -> bool {
    schema["x-ponko-asset"].is_string()
}

/// Whether the schema of the value there is one that `mark` accepts.
fn is_marked(whole: &Value, schema: &Value, way: &[Step], depth: usize, mark: &dyn Fn(&Value) -> bool) -> bool {
    if depth > 24 {
        return false;
    }
    let go = |schema: &Value, way: &[Step]| is_marked(whole, schema, way, depth + 1, mark);
    if let Some(name) = schema["$ref"].as_str().and_then(|r| r.strip_prefix('#')) {
        return whole.pointer(name).is_some_and(|there| go(there, way));
    }
    if way.is_empty() && mark(schema) {
        return true;
    }
    let here = match way.first() {
        Some(Step::Key(key)) => {
            let field = schema["properties"]
                .get(key)
                .or_else(|| schema.get("additionalProperties"));
            field.is_some_and(|field| go(field, &way[1..]))
        }
        Some(Step::At(at)) => {
            let item = schema["prefixItems"].get(at).or_else(|| schema.get("items"));
            item.is_some_and(|item| go(item, &way[1..]))
        }
        None => false,
    };
    let any = ["anyOf", "oneOf", "allOf"]
        .iter()
        .filter_map(|of| schema[of].as_array());
    here || any.flatten().any(|one| go(one, way))
}

/// The texts of a JSON file that could name files, keys included, with the
/// way to each. A key's way ends with itself.
fn ways(bytes: &[u8], all: bool, found: &mut dyn FnMut(Literal, Vec<Step>)) {
    /// An object or a list around the place being read.
    struct Around {
        step: Option<Step>,
        object: bool,
        /// A key comes next, not a value.
        key: bool,
    }
    let mut around: Vec<Around> = Vec::new();
    let mut line = 1;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => line += 1,
            b @ (b'{' | b'[') => around.push(Around {
                step: (b == b'[').then_some(Step::At(0)),
                object: b == b'{',
                key: b == b'{',
            }),
            b'}' | b']' => drop(around.pop()),
            b',' => {
                if let Some(top) = around.last_mut() {
                    top.key = top.object;
                    if let Some(Step::At(at)) = &mut top.step {
                        *at += 1;
                    }
                }
            }
            b':' => {
                if let Some(top) = around.last_mut() {
                    top.key = false;
                }
            }
            b'"' => {
                let start = i + 1;
                let mut end = start;
                while end < bytes.len() && bytes[end] != b'"' {
                    end += if bytes[end] == b'\\' { 2 } else { 1 };
                }
                let end = end.min(bytes.len());
                i = end;
                let raw = &bytes[start..end];
                let is_key = around.last().is_some_and(|top| top.key);
                // Keys are few and short; of the values, only these can
                // name a file.
                if is_key || all || raw.contains(&b'.') || around.len() == 1 {
                    let quoted = &bytes[start - 1..(end + 1).min(bytes.len())];
                    let Ok(text) = serde_json::from_slice::<String>(quoted) else {
                        i += 1;
                        continue;
                    };
                    if let Some(top) = around.last_mut().filter(|_| is_key) {
                        top.step = Some(Step::Key(text.clone()));
                    }
                    if all || raw.contains(&b'.') || raw.contains(&b'*') || around.len() == 1 {
                        let way = around.iter().filter_map(|a| a.step.clone()).collect();
                        let at = start..end;
                        found(Literal { text, at, line }, way);
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
}

/// The bytes of a binary glTF before its JSON.
const GLB_HEAD: usize = 20;

fn json_of_glb(bytes: &[u8]) -> Option<&[u8]> {
    let long = u32::from_le_bytes(bytes.get(12..16)?.try_into().ok()?) as usize;
    bytes.get(GLB_HEAD..GLB_HEAD + long)
}

/// The file `path` with the texts of `found` replaced.
pub fn replace(path: &str, bytes: &[u8], found: &[Found]) -> Vec<u8> {
    let glb = path.to_ascii_lowercase().ends_with(".glb");
    let lang = Lang::of(path).unwrap_or(Lang::Json);
    let mut order: Vec<&Found> = found.iter().collect();
    order.sort_by_key(|f| f.at.start);
    let mut out = Vec::with_capacity(bytes.len() + 64);
    let mut at = 0;
    for one in order {
        out.extend_from_slice(&bytes[at..one.at.start]);
        out.extend_from_slice(lang.quoted(&one.new).as_bytes());
        at = one.at.end;
    }
    let old_json = json_of_glb(bytes).filter(|_| glb);
    let Some(old_json) = old_json else {
        out.extend_from_slice(&bytes[at..]);
        return out;
    };
    // Its parts have their lengths in front and begin at whole fours.
    let end = GLB_HEAD + old_json.len();
    out.extend_from_slice(&bytes[at..end]);
    while out.last() == Some(&b' ') {
        out.pop();
    }
    while out.len() % 4 != 0 {
        out.push(b' ');
    }
    let json = (out.len() - GLB_HEAD) as u32;
    out[12..16].copy_from_slice(&json.to_le_bytes());
    out.extend_from_slice(&bytes[end..]);
    let all = out.len() as u32;
    out[8..12].copy_from_slice(&all.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [&str; 6] = [
        "crab.png",
        "sea/fish.png",
        "sea/fish.json",
        "maps/a.tmj",
        "ship.gltf",
        "prefabs/crab.json",
    ];

    fn renamed(renames: &[(&str, &str)], path: &str, kind: AssetKind, text: &str) -> (String, Vec<Sure>) {
        let mut catalog = Catalog::default();
        let marked = serde_json::json!({ "components": [
            { "name": "Shop", "schema": { "type": "object", "properties": {
                "icon": { "type": "string", "x-ponko-asset": "image" }, "note": { "type": "string" } } } },
        ] });
        let engine = serde_json::json!({ "components": [{ "name": "Sprite" }] });
        catalog.add(&engine, false);
        catalog.add(&marked, true);
        let renames = renames.iter().map(|(a, b)| ((*a).to_string(), (*b).to_string()));
        let reader = Reader {
            names: HashSet::from(NAMES),
            catalog: &catalog,
            renames: &Renames(renames.collect()),
            stays: false,
            layers: false,
        };
        let found = reader.read(path, kind, text.as_bytes());
        let new = replace(path, text.as_bytes(), &found);
        (String::from_utf8(new).unwrap(), found.iter().map(|f| f.sure).collect())
    }

    #[test]
    fn a_level_follows_and_keeps_all_else() {
        let level = r#"{ "format": "ponko-world",  "mine": "crab.png",
  "entities": [ { "entity": 0, "prefab": "prefabs/crab.json", "components": {
    "Sprite": { "texture": "crab.png", "z": 1.50 }, "Shop": { "icon": "crab.png", "note": "crab.png" } } } ] }"#;
        let renames = [("crab.png", "sea/crab \"1\".png"), ("prefabs", "things")];
        let (new, sure) = renamed(&renames, "assets/main.json", AssetKind::Level, level);
        let expected = level
            .replace("\"crab.png\"", r#""sea/crab \"1\".png""#)
            .replace("prefabs/crab.json", "things/crab.json");
        assert_eq!(new, expected);
        assert_eq!(sure, [Sure::Maybe, Sure::Yes, Sure::Yes, Sure::Yes, Sure::Maybe]);
    }

    #[test]
    fn a_menu_and_the_project_surely_name_files() {
        let menu = r#"{ "format": "ponko-ui", "root": { "kind": "image", "texture": "crab.png" } }"#;
        let project = r#"{ "format": "ponko-project", "version": 1, "icon": "crab.png" }"#;
        for (file, text) in [("assets/ui/hud.json", menu), ("assets/project.json", project)] {
            let (new, sure) = renamed(&[("crab.png", "a.png")], file, AssetKind::Text, text);
            assert_eq!(
                (new, sure),
                (text.replace("crab.png", "a.png"), vec![Sure::Yes]),
                "{file}"
            );
        }
    }

    #[test]
    fn what_is_named_from_a_file_follows_both() {
        let map = r#"{"tilesets":[{"image":"..\/crab.png"},{"image":"../sea/fish.png"}]}"#;
        let one = |renames: &[(&str, &str)]| renamed(renames, "assets/maps/a.tmj", AssetKind::Tilemap, map).0;
        assert_eq!(one(&[("sea", "ocean")]), map.replace("sea/", "ocean/"));
        assert_eq!(
            one(&[("maps", "all/maps")]),
            map.replace("..\\/crab.png", "../../crab.png")
                .replace("../sea", "../../sea")
        );
        let ship = r#"{"images":[{"uri":"sea/fish.png"}]}"#;
        let (new, _) = renamed(&[("sea", "my sea")], "assets/ship.gltf", AssetKind::Model, ship);
        assert_eq!(new, ship.replace("sea/", "my%20sea/"));
    }

    #[test]
    fn rules_and_code_are_found() {
        let rules = r#"{ "assets": { "sea/*.png": "skip", "sea/**": "skip", "crab.png": "skip", "*.png": 1 } }"#;
        let renames = [("sea", "ocean"), ("crab.png", "a.png")];
        let (new, _) = renamed(&renames, "assets/cook.json", AssetKind::Text, rules);
        assert_eq!(new, rules.replace("sea/", "ocean/").replace("crab.png", "a.png"));
        let code = "// \"crab.png\"\nlet a = load(\"crab.png\");\nload(\"assets/sea/fish.png\")";
        let (_, sure) = renamed(&renames, "src/main.rs", AssetKind::Code, code);
        assert_eq!(sure, [Sure::Code, Sure::Code]);
    }

    #[test]
    fn a_binary_model_keeps_its_buffers() {
        let json = br#"{"images":[{"uri":"crab.png"}]} "#;
        let mut glb = b"glTF\x02\0\0\0\0\0\0\0".to_vec();
        glb.extend((json.len() as u32).to_le_bytes());
        glb.extend(b"JSON");
        glb.extend(json);
        glb.extend(b"\x04\0\0\0BIN\0\x01\x02\x03\x04");
        let catalog = Catalog::default();
        let reader = Reader {
            names: HashSet::from(NAMES),
            catalog: &catalog,
            renames: &Renames(vec![("crab.png".into(), "sea/crab.png".into())]),
            stays: false,
            layers: false,
        };
        let found = reader.read("assets/ship.glb", AssetKind::Model, &glb);
        let new = replace("assets/ship.glb", &glb, &found);
        let json = String::from_utf8(json_of_glb(&new).unwrap().to_vec()).unwrap();
        assert_eq!(json.trim_end(), r#"{"images":[{"uri":"sea/crab.png"}]}"#);
        assert_eq!(json.len() % 4, 0);
        assert_eq!(new[8..12], (new.len() as u32).to_le_bytes());
        assert!(new.ends_with(b"\x04\0\0\0BIN\0\x01\x02\x03\x04"));
    }
}
