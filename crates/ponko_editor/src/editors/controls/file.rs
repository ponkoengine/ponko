//! The file of actions as the page changes it. It is changed as JSON: what a
//! newer version wrote there stays.

use ponko::actions::{Action, ActionMap};
use serde_json::{Value, json};

/// The actions in the file.
///
/// # Errors
/// Says what in it is no action.
pub fn read(json: &Value) -> Result<ActionMap, String> {
    let mut json = json.clone();
    if json["bindings"].is_null()
        && let Some(map) = json.as_object_mut()
    {
        map.insert("bindings".into(), json!({}));
    }
    ActionMap::from_json(&json.to_string()).map_err(|e| e.to_string())
}

/// The names in the file, group by group and the others last, under `None`.
pub fn groups(json: &Value, map: &ActionMap) -> Vec<(Option<String>, Vec<String>)> {
    let mut left: Vec<&str> = map.iter().map(|(name, _)| name).collect();
    let mut all = Vec::new();
    for group in json["groups"].as_array().into_iter().flatten() {
        let names = group["actions"].as_array().into_iter().flatten();
        let mut inside = Vec::new();
        for name in names.filter_map(Value::as_str) {
            if let Some(at) = left.iter().position(|other| *other == name) {
                left.remove(at);
                inside.push(name.to_string());
            }
        }
        all.push((group["name"].as_str().map(String::from), inside));
    }
    if !left.is_empty() || all.is_empty() {
        all.push((None, left.into_iter().map(String::from).collect()));
    }
    all
}

/// Binds `name` to `action`.
pub fn set(json: &mut Value, name: &str, action: &Action) {
    // As text first, which has 0.15 where a `Value` would get the double
    // 0.15000000596046448.
    let written = serde_json::to_string(action).and_then(|text| serde_json::from_str(&text));
    if let Ok(action) = written {
        json["bindings"][name] = action;
    }
}

/// Every list of bindings: the game's, and those of single players.
fn lists(json: &mut Value) -> Vec<&mut serde_json::Map<String, Value>> {
    let Some(whole) = json.as_object_mut() else {
        return Vec::new();
    };
    let mut lists = Vec::new();
    for (key, value) in whole {
        match (key.as_str(), value) {
            ("bindings", Value::Object(list)) => lists.push(list),
            ("players", Value::Object(players)) => {
                lists.extend(players.values_mut().filter_map(Value::as_object_mut));
            }
            _ => {}
        }
    }
    lists
}

fn names_of_groups(json: &mut Value) -> impl Iterator<Item = &mut Vec<Value>> {
    let groups = json["groups"].as_array_mut().into_iter().flatten();
    groups.filter_map(|group| group["actions"].as_array_mut())
}

pub fn remove(json: &mut Value, name: &str) {
    for list in lists(json) {
        list.remove(name);
    }
    // `json["groups"]` would make one.
    if json["groups"].is_array() {
        for names in names_of_groups(json) {
            names.retain(|other| other != name);
        }
    }
}

pub fn rename(json: &mut Value, old: &str, new: &str) {
    for list in lists(json) {
        if let Some(action) = list.remove(old) {
            list.insert(new.into(), action);
        }
    }
    if json["groups"].is_array() {
        for names in names_of_groups(json) {
            names
                .iter_mut()
                .filter(|other| **other == old)
                .for_each(|other| *other = new.into());
        }
    }
}

/// Puts an action into a group, made if there is none of that name, or into
/// none.
pub fn put_in(json: &mut Value, name: &str, group: Option<&str>) {
    if json["groups"].is_array() {
        for names in names_of_groups(json) {
            names.retain(|other| other != name);
        }
    }
    let Some(group) = group else { return };
    if !json["groups"].is_array() {
        json["groups"] = json!([]);
    }
    let Some(groups) = json["groups"].as_array_mut() else {
        return;
    };
    match groups.iter_mut().find(|other| other["name"] == group) {
        Some(there) if there["actions"].is_array() => {
            if let Some(names) = there["actions"].as_array_mut() {
                names.push(name.into());
            }
        }
        Some(there) => there["actions"] = json!([name]),
        None => groups.push(json!({ "name": group, "actions": [name] })),
    }
}

pub fn rename_group(json: &mut Value, old: &str, new: &str) {
    let groups = json["groups"].as_array_mut().into_iter().flatten();
    for group in groups.filter(|group| group["name"] == old) {
        group["name"] = new.into();
    }
}

/// Takes a group away; its actions stay, in none.
pub fn remove_group(json: &mut Value, name: &str) {
    if let Some(groups) = json["groups"].as_array_mut() {
        groups.retain(|group| group["name"] != name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ponko::input::Key;

    #[test]
    fn numbers_have_the_digits_somebody_would_write() {
        let mut json = json!({ "bindings": {} });
        let axis: Action = serde_json::from_value(json!({ "Axis2": [{ "Drag": { "scale": 0.004 } }] })).unwrap();
        set(&mut json, "look", &axis);
        assert_eq!(json["bindings"]["look"]["Axis2"][0]["Drag"]["scale"], json!(0.004));
    }

    #[test]
    fn changes_keep_what_else_is_in_the_file() {
        let mut json = json!({ "bindings": {}, "players": { "1": {} }, "later": 7 });
        set(&mut json, "jump", &Action::button(Key::Space));
        set(&mut json, "back", &Action::button(Key::Escape));
        json["players"]["1"]["jump"] = json["bindings"]["jump"].clone();
        put_in(&mut json, "back", Some("Menu"));
        rename(&mut json, "jump", "hop");
        rename(&mut json, "back", "leave");
        let map = read(&json).unwrap();
        assert_eq!(map.player_action(1, "hop"), Some(&Action::button(Key::Space)));
        let list = groups(&json, &map);
        let menu = (Some("Menu".to_string()), vec!["leave".to_string()]);
        assert_eq!(list, [menu, (None, vec!["hop".to_string()])]);
        rename_group(&mut json, "Menu", "Pause");
        put_in(&mut json, "leave", None);
        assert_eq!(json["groups"], json!([{ "name": "Pause", "actions": [] }]));
        remove_group(&mut json, "Pause");
        remove(&mut json, "hop");
        assert_eq!(json["players"]["1"], json!({}));
        assert_eq!(json["later"], 7);
        assert_eq!(read(&json).unwrap().len(), 1);
        assert!(read(&json!({})).unwrap().is_empty(), "a new file");
    }
}
