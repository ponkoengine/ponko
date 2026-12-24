//! What components there are, and the shape of each: the engine's own, and
//! the game's once it told us (`project.rs` runs it for the list).

use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use serde_json::{Map, Value, json};

/// A kind of component.
#[derive(Debug, Clone, PartialEq)]
pub struct Component {
    pub name: String,
    /// Its JSON Schema, if it was described.
    pub schema: Option<Value>,
    /// What a new one is, without the fields that have to be given; `None`
    /// if nothing is known.
    pub default: Option<Value>,
    /// Whether a field of it is marked as something to drag in the view.
    pub handles: bool,
    /// Of the game, not the engine.
    pub from_game: bool,
}

/// Whether a field somewhere in `schema` has a handle.
fn has_handle(schema: &Value) -> bool {
    match schema {
        Value::Object(map) => map.contains_key("x-ponko-handle") || map.values().any(has_handle),
        Value::Array(list) => list.iter().any(has_handle),
        _ => false,
    }
}

impl Component {
    /// `value` with the fields it leaves out filled in from the default.
    pub fn filled(&self, value: &Value) -> Value {
        self.default.as_ref().map_or_else(|| value.clone(), |d| fill(d, value))
    }
}

/// Every known component by name, and the resources levels keep.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    list: BTreeMap<String, Component>,
    /// All that the game has, the engine's in it too.
    in_game: BTreeSet<String>,
    resources: BTreeMap<String, Component>,
    /// The schemas of the engine's own kinds of files.
    files: BTreeMap<String, Value>,
    /// The game's collision layers that touch no other.
    alone: BTreeSet<String>,
    /// Settings of the project that the game's code sets to something else, by
    /// their keys, such as `window.size`.
    set_in_code: Map<String, Value>,
    /// The type of the game's own settings in the project file.
    game_settings: Option<Component>,
    /// Goes up with every change.
    version: usize,
}

/// Components the editor keeps for itself: shown by the name field, the
/// hierarchy or the prefab tools, not as a section of the inspector.
pub const INTERNAL: [&str; 11] = [
    "HeldLayers",
    "EntityName",
    "Hidden",
    "Disabled",
    "Children",
    "Attached",
    "Attached3D",
    "PrefabInstance",
    "PrefabParts",
    "FromLevel",
    "SaveRegion",
];

impl Catalog {
    /// Adds the components of a list as `ponko::reflect::component_list`
    /// makes it. The engine's are added first; the game's list repeats them,
    /// with what only the game knows in their schemas, such as the names of
    /// its collision layers.
    pub fn add(&mut self, list: &Value, from_game: bool) {
        self.version += 1;
        if let Some(layers) = list["collision_layers"].as_object().filter(|_| from_game) {
            let alone = layers.iter().filter(|(_, touched)| **touched == json!([]));
            self.alone = alone.map(|(name, _)| name.clone()).collect();
        }
        if from_game {
            self.set_in_code = list["set_in_code"].as_object().cloned().unwrap_or_default();
            let own = &list["game_settings"];
            let known = |value: &Value| (!value.is_null()).then(|| value.clone());
            self.game_settings = own["name"].as_str().map(|name| Component {
                name: name.to_string(),
                schema: known(&own["schema"]),
                default: known(&own["default"]),
                from_game,
                handles: false,
            });
        }
        let of = |kind: &str| list[kind].as_array().cloned().unwrap_or_default();
        for item in of("files") {
            if let Some(format) = item["name"].as_str().filter(|_| !from_game) {
                self.files.insert(format.to_string(), item["schema"].clone());
            }
        }
        let all = of("components").into_iter().map(|item| (item, true));
        for (item, is_component) in all.chain(of("resources").into_iter().map(|item| (item, false))) {
            let Some(name) = item["name"].as_str() else { continue };
            if from_game {
                self.in_game.insert(name.to_string());
            }
            let known = |value: &Value| (!value.is_null()).then(|| value.clone());
            let component = Component {
                name: name.to_string(),
                schema: known(&item["schema"]),
                default: known(&item["default"]),
                handles: has_handle(&item["schema"]),
                from_game,
            };
            let to = if is_component {
                &mut self.list
            } else {
                &mut self.resources
            };
            match to.entry(component.name.clone()) {
                Entry::Vacant(free) => drop(free.insert(component)),
                Entry::Occupied(mut engine) => {
                    if component.schema.is_some() {
                        engine.get_mut().schema = component.schema;
                        engine.get_mut().handles = component.handles;
                    }
                }
            }
        }
    }

    /// Forgets the game's components, before reading them again.
    pub fn forget_game(&mut self) {
        self.list.retain(|_, c| !c.from_game);
        self.in_game.clear();
        self.alone.clear();
        self.set_in_code.clear();
        self.game_settings = None;
        self.resources.retain(|_, c| !c.from_game);
        self.version += 1;
    }

    /// Takes the collision layers from the project file, so that they are
    /// known before the game ran. Where code sets them, the game knows better.
    pub fn take_layers(&mut self, names: &[String], apart: &[[String; 2]]) {
        let in_code = |key: &str| self.set_in_code.contains_key(key);
        if in_code("physics.layers") || in_code("physics.apart") {
            return;
        }
        let mut all: Vec<&str> = names.iter().map(String::as_str).collect();
        if !all.contains(&"default") {
            all.push("default");
        }
        let touch = |a: &str, b: &str| !apart.iter().any(|[x, y]| (x == a && y == b) || (x == b && y == a));
        let alone = all.iter().filter(|a| all.iter().all(|b| !touch(a, b)));
        self.alone = alone.map(ToString::to_string).collect();
        let names = json!(all);
        for component in self.list.values_mut().chain(self.resources.values_mut()) {
            if let Some(schema) = &mut component.schema {
                name_layers(schema, &names);
            }
        }
        self.version += 1;
    }

    /// What code sets the project's setting `key` to.
    pub fn set_in_code(&self, key: &str) -> Option<&Value> {
        self.set_in_code.get(key)
    }

    pub fn game_settings(&self) -> Option<&Component> {
        self.game_settings.as_ref()
    }

    /// Whether the game said that it has component `name`.
    pub fn in_game(&self, name: &str) -> bool {
        self.in_game.contains(name)
    }

    /// Why something on `layer`, as a collider has it, touches nothing.
    pub fn touches_nothing(&self, layer: &Value) -> Option<String> {
        if let Some(name) = layer.as_str() {
            let text = || format!("Touches nothing: in this game the layer “{name}” passes through all others");
            return self.alone.contains(name).then(text);
        }
        let none = |field: &str| layer.get(field).is_some_and(|bits| bits == 0);
        let text = || "Touches nothing: its layers leave nothing over".to_string();
        (none("memberships") || none("filter")).then(text)
    }

    /// Another number whenever something in it changed.
    pub fn version(&self) -> usize {
        self.version
    }

    pub fn resource(&self, name: &str) -> Option<&Component> {
        self.resources.get(name)
    }

    /// The schema of files that say `"format": format`.
    pub fn file(&self, format: &str) -> Option<&Value> {
        self.files.get(format)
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
            // Those that are one number start as what does something.
            "RenderLayers" => return json!(1),
            "ReceivesDecals" => return json!(0xFFFF),
            "LodHysteresis" => return json!(0.1),
            "LodFadeTime" => return json!(0.5),
            "Buoyancy" => {
                let one = ponko::water::Buoyancy::cuboid(ponko::prelude::Vec3::ONE);
                return serde_json::to_value(one).unwrap_or_default();
            }
            "CharacterAnimator" => return json!({ "file": "", "play": "", "fade": 0.15, "root_motion": false }),
            "Brain" => return json!({ "tree": "", "period": 1 }),
            _ => {}
        }
        let Some(component) = self.get(name) else {
            return json!({});
        };
        let made = component.schema.as_ref().map(blank);
        match (made, &component.default) {
            // The default may lack what has to be given.
            (Some(made), Some(default)) if made.is_object() => fill(&made, default),
            (_, Some(default)) => default.clone(),
            (Some(made), None) => made,
            (None, None) => json!({}),
        }
    }

    /// The whole value of a component: `value` with the fields it leaves
    /// out filled in from the default.
    pub fn filled(&self, name: &str, value: &Value) -> Value {
        self.get(name).map_or_else(|| value.clone(), |c| c.filled(value))
    }
}

/// Gives the collision layers in a schema these names.
fn name_layers(schema: &mut Value, names: &Value) {
    match schema {
        Value::Object(map) => {
            if map.get("format").is_some_and(|format| format == "collision-layer") {
                map.insert("enum".into(), names.clone());
            } else {
                map.values_mut().for_each(|inner| name_layers(inner, names));
            }
        }
        Value::Array(list) => list.iter_mut().for_each(|inner| name_layers(inner, names)),
        _ => {}
    }
}

/// The schema of an optional value where there always is one, as a file's
/// settings have it that count with their defaults: without the tick.
pub fn always(schema: &Value) -> Value {
    let Some(inner) = crate::fields::optional(schema) else {
        return schema.clone();
    };
    let mut out = inner.clone();
    let notes = schema.as_object().into_iter().flatten();
    for (key, value) in notes.filter(|(key, _)| *key != "anyOf") {
        out[key.as_str()] = value.clone();
    }
    out
}

/// `value`, and what it leaves out from `default`.
pub fn fill(default: &Value, value: &Value) -> Value {
    match (default, value) {
        // Another choice, like a circle where the default is a box.
        (Value::Object(default), Value::Object(chosen))
            if default.len() == 1 && chosen.len() == 1 && default.keys().ne(chosen.keys()) =>
        {
            value.clone()
        }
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
    if schema["format"] == "entity" {
        return json!(ponko::prelude::Entity::NOBODY.to_bits());
    }
    if schema["format"] == "color" {
        return json!("#ffffff");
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

/// Whether `value` can be where `schema` is.
pub fn accepts(schema: &Value, value: &Value) -> bool {
    if let Some(options) = schema["anyOf"].as_array() {
        return options.iter().any(|option| accepts(option, value));
    }
    if let Some(names) = schema["enum"].as_array() {
        return names.contains(value);
    }
    match schema["type"].as_str() {
        Some("null") => value.is_null(),
        Some("boolean") => value.is_boolean(),
        Some("string") => value.is_string(),
        Some("number") => value.is_number(),
        Some("integer") => value.is_i64() || value.is_u64(),
        Some("array") => value.as_array().is_some_and(|list| {
            let long = |key: &str, or: usize| schema[key].as_u64().map_or(or, |n| n as usize);
            let fits = (long("minItems", 0)..=long("maxItems", usize::MAX)).contains(&list.len());
            let first = schema["prefixItems"].as_array();
            fits && list.iter().enumerate().all(|(i, item)| {
                let schema = first.and_then(|first| first.get(i)).unwrap_or(&schema["items"]);
                accepts(schema, item)
            })
        }),
        Some("object") => value.as_object().is_some_and(|map| {
            let Some(fields) = schema["properties"].as_object() else {
                let each = &schema["additionalProperties"];
                return map.values().all(|value| accepts(each, value));
            };
            // One of several shapes is told by its only field.
            (fields.len() != 1 || fields.keys().all(|name| map.contains_key(name)))
                && map
                    .iter()
                    .all(|(name, value)| fields.get(name).is_some_and(|schema| accepts(schema, value)))
        }),
        _ => true,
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
        assert!(some.contains(&"Collider") && some.contains(&"Transform3D"));
        // What an engine without features has.
        const EVERY: &[&str] = &[
            "Animation",
            "Attached",
            "AudioSource2D",
            "Backdrop",
            "BelongsToLevel",
            "Blackboard",
            "Brain",
            "CameraTarget",
            "Children",
            "Clickable",
            "DirectionalLight2D",
            "Disabled",
            "Draggable",
            "EntityName",
            "FromLevel",
            "Hidden",
            "Lifetime",
            "MaskedBy",
            "MovingPlatform",
            "Occluder2D",
            "Parallax",
            "ParticleEmitter2D",
            "Path",
            "PathFollower",
            "PointLight2D",
            "PrefabInstance",
            "PrefabParts",
            "RealTime",
            "RenderLayers",
            "SaveRegion",
            "Shared",
            "Skeleton2D",
            "SmoothMotion",
            "SpotLight2D",
            "Sprite",
            "SpriteAnimator",
            "SpriteMask",
            "SpriteMaterial",
            "SpriteSlice",
            "Text2D",
            "TileMapFile",
            "Transform2D",
            "Tweens",
            "Usable",
            "Uses",
        ];
        let forgotten: Vec<&&str> = all.iter().filter(|name| !EVERY.contains(name)).collect();
        assert!(
            forgotten.is_empty(),
            "new components: say which feature has them, in FEATURE_COMPONENTS of the engine, or add them here if \
             every engine has them: {forgotten:?}"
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
    fn what_only_the_game_knows_is_in_the_engines_schemas() {
        let layer = |names: &[&str]| json!({ "type": "string", "format": "collision-layer", "enum": names });
        let list = |names: &[&str]| json!({ "components": [{ "name": "Collider", "schema": layer(names) }] });
        let mut catalog = Catalog::default();
        catalog.add(&list(&["default"]), false);
        catalog.add(&list(&["default", "bullet"]), true);
        let collider = catalog.get("Collider").unwrap();
        assert_eq!(collider.schema, Some(layer(&["default", "bullet"])));
        assert!(!collider.from_game, "still the engine's");
    }

    #[test]
    fn values_are_told_apart_by_their_schema() {
        let color = json!({ "type": "object", "properties": { "r": { "type": "number" }, "g": { "type": "number" } } });
        assert!(accepts(&color, &json!({ "r": 1.0 })));
        assert!(!accepts(&color, &json!({ "size": 1.0 })));
        let circle = json!({ "type": "object", "properties": { "Circle": color } });
        assert!(!accepts(&circle, &json!({})) && accepts(&circle, &json!({ "Circle": {} })));
        let two = json!({ "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 });
        assert!(accepts(&two, &json!([1, 2.5])) && !accepts(&two, &json!([1])) && !accepts(&two, &json!([1, "a"])));
        assert!(accepts(&json!({ "type": "string", "enum": ["A"] }), &json!("A")));
        assert!(!accepts(&json!({ "type": "integer" }), &json!(1.5)));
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
