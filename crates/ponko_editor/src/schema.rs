//! What components there are, and the shape of each: the engine's own, and
//! the game's once it told us (`project.rs` runs it for the list).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

/// A kind of component.
#[derive(Debug, Clone, PartialEq)]
pub struct Component {
    pub name: String,
    /// Its JSON Schema, if it was described.
    pub schema: Option<Value>,
    /// What a new one is; `None` if it has no defaults of its own.
    pub default: Option<Value>,
    /// Of the game, not the engine.
    pub from_game: bool,
}

/// Every known component by name.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    list: BTreeMap<String, Component>,
    /// All that the game has, the engine's in it too.
    in_game: BTreeSet<String>,
}

/// Components the editor keeps for itself: shown by the name field, the
/// hierarchy or the prefab tools, not as a section of the inspector.
pub const INTERNAL: [&str; 7] = [
    "EntityName",
    "Children",
    "Attached",
    "Attached3D",
    "PrefabInstance",
    "PrefabParts",
    "SaveRegion",
];

impl Catalog {
    /// Adds the components of a list as `ponko::reflect::component_list`
    /// makes it. The engine's are added first; the game's list repeats them.
    pub fn add(&mut self, list: &Value, from_game: bool) {
        for item in list["components"].as_array().into_iter().flatten() {
            let Some(name) = item["name"].as_str() else { continue };
            if from_game {
                self.in_game.insert(name.to_string());
            }
            let known = |value: &Value| (!value.is_null()).then(|| value.clone());
            let component = Component {
                name: name.to_string(),
                schema: known(&item["schema"]),
                default: known(&item["default"]),
                from_game,
            };
            self.list.entry(name.to_string()).or_insert(component);
        }
    }

    /// Forgets the game's components, before reading them again.
    pub fn forget_game(&mut self) {
        self.list.retain(|_, c| !c.from_game);
        self.in_game.clear();
    }

    /// Whether the game said that it has component `name`.
    pub fn in_game(&self, name: &str) -> bool {
        self.in_game.contains(name)
    }

    pub fn get(&self, name: &str) -> Option<&Component> {
        self.list.get(name)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Component> {
        self.list.values()
    }

    /// The value a new component `name` starts with.
    pub fn new_value(&self, name: &str) -> Value {
        // Those that show an asset start with a built-in one, so there is
        // something to see.
        match name {
            "Sprite" => return json!({ "texture": "shape:square" }),
            "Model" => return json!({ "mesh": "shape:cube" }),
            _ => {}
        }
        let Some(component) = self.get(name) else {
            return json!({});
        };
        let made = || component.schema.as_ref().map(blank);
        component.default.clone().or_else(made).unwrap_or_else(|| json!({}))
    }

    /// The whole value of a component: `value` with the fields it leaves
    /// out filled in from the default.
    pub fn filled(&self, name: &str, value: &Value) -> Value {
        match self.get(name).and_then(|c| c.default.as_ref()) {
            Some(default) => fill(default, value),
            None => value.clone(),
        }
    }
}

fn fill(default: &Value, value: &Value) -> Value {
    match (default, value) {
        (Value::Object(default), Value::Object(value)) => {
            let mut out = default.clone();
            for (key, value) in value {
                let filled = default.get(key).map_or_else(|| value.clone(), |d| fill(d, value));
                out.insert(key.clone(), filled);
            }
            Value::Object(out)
        }
        _ => value.clone(),
    }
}

/// The plainest value a schema allows: zeros, empty text, the first choice.
pub fn blank(schema: &Value) -> Value {
    if let Some(options) = schema["anyOf"].as_array() {
        // Optional values start as null.
        if options.iter().any(|o| o["type"] == "null") {
            return Value::Null;
        }
        return options.first().map_or(Value::Null, blank);
    }
    if let Some(first) = schema["enum"].as_array().and_then(|names| names.first()) {
        return first.clone();
    }
    match schema["type"].as_str() {
        Some("boolean") => json!(false),
        Some("integer") => json!(0),
        Some("number") => json!(0.0),
        Some("string") => json!(""),
        Some("array") => {
            let least = schema["minItems"].as_u64().unwrap_or(0) as usize;
            if let Some(items) = schema["prefixItems"].as_array() {
                return Value::Array(items.iter().map(blank).collect());
            }
            Value::Array(vec![blank(&schema["items"]); least.min(64)])
        }
        Some("object") => {
            if is_color(schema) {
                return json!({ "r": 1.0, "g": 1.0, "b": 1.0, "a": 1.0 });
            }
            let fields = schema["properties"].as_object();
            let blanks = fields.into_iter().flatten().map(|(k, s)| (k.clone(), blank(s)));
            Value::Object(blanks.collect::<Map<_, _>>())
        }
        _ => Value::Null,
    }
}

/// Whether a schema is a colour's: numbers r, g, b and a.
pub fn is_color(schema: &Value) -> bool {
    schema["properties"]
        .as_object()
        .is_some_and(|p| p.len() == 4 && ["r", "g", "b", "a"].iter().all(|c| p.contains_key(*c)))
}

/// Guesses a schema from a value, for components nobody described.
pub fn guess(value: &Value) -> Value {
    match value {
        Value::Null => json!({}),
        Value::Bool(_) => json!({ "type": "boolean" }),
        Value::Number(n) if n.is_f64() => json!({ "type": "number" }),
        Value::Number(_) => json!({ "type": "integer" }),
        Value::String(_) => json!({ "type": "string" }),
        Value::Array(items) => {
            let numbers = items.iter().all(Value::is_number);
            if numbers && (2..=4).contains(&items.len()) {
                let n = items.len();
                return json!({ "type": "array", "items": { "type": "number" }, "minItems": n, "maxItems": n });
            }
            json!({ "type": "array", "items": items.first().map_or_else(|| json!({}), guess) })
        }
        Value::Object(map) => {
            let fields: Map<String, Value> = map.iter().map(|(k, v)| (k.clone(), guess(v))).collect();
            json!({ "type": "object", "properties": fields })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_component_that_only_some_engines_have_names_its_feature() {
        let list = crate::stage::components();
        let names = list["components"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap());
        let (some, all): (Vec<&str>, Vec<&str>) = names.partition(|name| ponko::reflect::feature_of(name).is_some());
        println!("with a feature: {some:?}\nin every engine: {all:?}");
        assert!(some.contains(&"Collider") && some.contains(&"Transform3D"));
        let forgotten: Vec<&&str> = all.iter().filter(|name| name.ends_with("3D")).collect();
        assert!(
            forgotten.is_empty(),
            "add these to FEATURE_COMPONENTS of the engine: {forgotten:?}"
        );
    }

    #[test]
    fn the_engine_list_comes_first_and_the_games_goes_away() {
        let engine = json!({ "components": [{ "name": "Sprite", "schema": null, "default": null }] });
        let game = json!({ "components": [
            { "name": "Sprite", "schema": null, "default": null },
            { "name": "Walker", "default": { "speed": 2.0, "feet": { "left": 1, "right": 1 } }, "schema": null },
        ] });
        let mut catalog = Catalog::default();
        catalog.add(&engine, false);
        catalog.add(&game, true);
        assert!(!catalog.get("Sprite").unwrap().from_game && catalog.get("Walker").unwrap().from_game);
        let filled = catalog.filled("Walker", &json!({ "feet": { "left": 5 } }));
        assert_eq!(filled, json!({ "speed": 2.0, "feet": { "left": 5, "right": 1 } }));
        catalog.forget_game();
        assert!(catalog.get("Sprite").is_some());
    }

    #[test]
    fn blanks_fit_their_schema() {
        let schema = json!({ "type": "object", "properties": {
            "at": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
            "team": { "type": "string", "enum": ["Red", "Blue"] },
            "target": { "anyOf": [{ "type": "integer" }, { "type": "null" }] },
        } });
        assert_eq!(
            blank(&schema),
            json!({ "at": [0.0, 0.0], "team": "Red", "target": null })
        );
    }
}
