//! What `ponko cook` checks in UI files (`"format": "ponko-ui"`): that they
//! are JSON, and that the pictures, fonts and texts they name are there. The
//! engine checks the kinds and keys, with the line, when it opens one.

use super::normalize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// What is wrong in the UI files among `files`, by their names.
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
    let mut found = BTreeMap::new();
    for (name, bytes) in files
        .iter()
        .filter(|(name, bytes)| json(name) && has(bytes, "ponko-ui"))
    {
        let mut problems = Vec::new();
        match serde_json::from_slice::<Value>(bytes) {
            Ok(file) if file["format"] == "ponko-ui" => {
                node(&file["root"], name, files, texts.as_ref(), &mut problems);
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

fn node(
    json: &Value,
    file: &str,
    files: &BTreeMap<String, Vec<u8>>,
    texts: Option<&BTreeSet<String>>,
    problems: &mut Vec<String>,
) {
    for (key, value) in json.as_object().into_iter().flatten() {
        match (key.as_str(), value) {
            ("texture" | "font", Value::String(asset)) if !asset.starts_with('{') => {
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
                { "kind": "image", "texture": "coin.png" }, { "kind": "button", "text_key": "menu.quit" } ] } }"#,
        );
        add("ui/broken.json", r#"{ "format": "ponko-ui", "root": "#);
        let found = check(&files);
        assert_eq!(found.keys().collect::<Vec<_>>(), ["ui/bad.json", "ui/broken.json"]);
        assert_eq!(
            found["ui/bad.json"],
            "its texture \"coin.png\" isn't there; no string table has \"menu.quit\""
        );
    }
}
