//! What `ponko cook` checks in UI files (`"format": "ponko-ui"`) and themes
//! (`"ponko-ui-theme"`): that they are JSON, and that the parts, pictures, fonts,
//! sounds and texts they name are there. The engine checks the kinds and keys, with the
//! line, when it opens one.

use super::normalize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// What is wrong in the UI files and themes among `files`, by their names.
pub fn check(files: &BTreeMap<String, Vec<u8>>) -> BTreeMap<String, String> {
    let has = |bytes: &[u8], word: &str| bytes.windows(word.len()).any(|w| w == word.as_bytes());
    let json = |name: &str| name.ends_with(".json");
    // The keys of every string table; `None` if the assets have none.
    let mut texts: Option<BTreeSet<String>> = None;
    for (_, bytes) in files
        .iter()
        .filter(|(name, bytes)| json(name) && has(bytes, "\"strings\""))
    {
        let Ok(table) = serde_json::from_slice::<Value>(bytes) else {
            continue;
        };
        if let (Some(strings), true) = (table["strings"].as_object(), table["language"].is_string()) {
            texts.get_or_insert_default().extend(strings.keys().cloned());
        }
    }
    // All languages in one table: its first column has the keys.
    for (_, bytes) in files.iter().filter(|(name, _)| name.ends_with(".csv")) {
        let text = ponko_base::csv::decode(bytes).unwrap_or_default();
        let rows = ponko_base::csv::rows(&text, ponko_base::csv::separator(&text)).unwrap_or_default();
        if rows.first().is_some_and(|head| head.cells[0].text.trim() == "key") {
            let keys = rows[1..].iter().map(|row| row.cells[0].text.trim());
            let keys = keys.map(|key| key.split_once('#').map_or(key, |(key, _)| key).to_string());
            texts.get_or_insert_default().extend(keys);
        }
    }
    let mut found = BTreeMap::new();
    for (name, bytes) in files
        .iter()
        .filter(|(name, bytes)| json(name) && has(bytes, "ponko-ui"))
    {
        let mut problems = Vec::new();
        match serde_json::from_slice::<Value>(bytes) {
            Ok(file) if file["format"] == "ponko-ui" => {
                asset("theme", &file["theme"], name, files, &mut problems);
                node(&file["root"], name, files, texts.as_ref(), &mut problems);
            }
            Ok(file) if file["format"] == "ponko-ui-theme" => {
                asset("font", &file["font"], name, files, &mut problems);
                for sound in ["focus", "confirm", "change", "back", "refused"] {
                    asset(sound, &file["sounds"][sound], name, files, &mut problems);
                }
                for style in file["styles"].as_object().into_iter().flat_map(|s| s.values()) {
                    look(style, name, files, &mut problems);
                }
            }
            Ok(_) => {}
            Err(e) => problems.push(format!("not JSON: {e}")),
        }
        if !problems.is_empty() {
            problems.dedup();
            found.insert(name.clone(), problems.join("; "));
        }
    }
    found
}

/// Checks that what a key of `file` names is there; `"{name}"` is a value of
/// the running game.
fn asset(key: &str, value: &Value, file: &str, files: &BTreeMap<String, Vec<u8>>, problems: &mut Vec<String>) {
    let Some(asset) = value.as_str().filter(|asset| !asset.starts_with('{')) else {
        return;
    };
    let place = if asset.starts_with("./") || asset.starts_with("../") {
        let folder = file.rfind('/').map_or("", |i| &file[..=i]);
        normalize(&format!("{folder}{asset}"))
    } else {
        normalize(asset)
    };
    if !files.contains_key(&place) {
        problems.push(format!("its {key} \"{asset}\" isn't there"));
    }
}

/// A style, or what one of its states changes.
fn look(json: &Value, file: &str, files: &BTreeMap<String, Vec<u8>>, problems: &mut Vec<String>) {
    for (key, value) in json.as_object().into_iter().flatten() {
        match key.as_str() {
            "texture" | "font" | "sound" => asset(key, value, file, files, problems),
            _ => look(value, file, files, problems),
        }
    }
}

fn node(
    json: &Value,
    file: &str,
    files: &BTreeMap<String, Vec<u8>>,
    texts: Option<&BTreeSet<String>>,
    problems: &mut Vec<String>,
) {
    for (key, value) in json.as_object().into_iter().flatten() {
        match (key.as_str(), value) {
            ("texture" | "font" | "sound" | "file" | "row", value) => asset(key, value, file, files, problems),
            // What a part's nodes get instead of their own, by their names.
            ("change", Value::Object(changes)) => {
                for change in changes.values() {
                    node(change, file, files, texts, problems);
                }
            }
            ("children", Value::Array(children)) => {
                for child in children {
                    node(child, file, files, texts, problems);
                }
            }
            (key, value) if key == "item_keys" || key.ends_with("_key") => {
                let one = std::slice::from_ref(value);
                for name in value
                    .as_array()
                    .map_or(one, Vec::as_slice)
                    .iter()
                    .filter_map(Value::as_str)
                {
                    if texts.is_some_and(|texts| !texts.contains(name)) {
                        problems.push(format!("no string table has \"{name}\""));
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ui_file_names_only_what_is_there() {
        let mut files = BTreeMap::new();
        let mut add = |name: &str, text: &str| files.insert(name.to_string(), text.as_bytes().to_vec());
        add("ui/coin.png", "");
        add("ui/face.ttf", "");
        add("en.json", r#"{ "language": "en", "strings": { "menu.play": "Play" } }"#);
        add(
            "ui/good.json",
            r#"{ "format": "ponko-ui", "root": { "kind": "panel", "children": [
                { "kind": "image", "texture": "ui/coin.png" }, { "kind": "image", "texture": "{portrait}" },
                { "kind": "button", "text_key": "menu.play", "font": "./face.ttf" } ] } }"#,
        );
        add(
            "ui/bad.json",
            r#"{ "format": "ponko-ui", "root": { "kind": "panel", "children": [
                { "kind": "image", "texture": "coin.png" }, { "kind": "button", "text_key": "menu.quit" },
                { "kind": "list", "row": "./card.json" }, { "kind": "part", "file": "ui/good.json",
                  "change": { "icon": { "texture": "ui/gone.png" } } } ] } }"#,
        );
        add(
            "ui/main.theme.json",
            r#"{ "format": "ponko-ui-theme", "font": "ui/face.ttf", "sounds": { "back": "ui/back.ogg" }, "styles": {
                "card": { "texture": "./coin.png", "hover": { "texture": "ui/lit.png" } } } }"#,
        );
        add("ui/broken.json", r#"{ "format": "ponko-ui", "root": "#);
        let found = check(&files);
        assert_eq!(
            found.keys().collect::<Vec<_>>(),
            ["ui/bad.json", "ui/broken.json", "ui/main.theme.json"]
        );
        assert_eq!(
            found["ui/main.theme.json"],
            "its back \"ui/back.ogg\" isn't there; its texture \"ui/lit.png\" isn't there"
        );
        assert_eq!(
            found["ui/bad.json"],
            "its texture \"coin.png\" isn't there; no string table has \"menu.quit\"; \
             its row \"./card.json\" isn't there; its texture \"ui/gone.png\" isn't there"
        );
    }
}
