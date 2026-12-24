//! What tools are told of a component: its shape from its own `Deserialize`,
//! and the notes of its doc comments and `#[field(..)]`.

use std::collections::BTreeMap;

use ponko::prelude::*;
use ponko::reflect::{FieldNotes, ValueSchema};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// How the crab moves,
/// in a sentence of two lines.
///
/// This part is for programmers.
#[derive(Component, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Crab {
    /// Steps per second. See [`Mood`].
    #[field(range = 0.0..=10.0, unit = "m/s")]
    top_speed: f32,
    #[field(angle, range = -1.0..)]
    view: f32,
    #[field(asset = "sound")]
    snap: String,
    #[field(handle = "points")]
    patrol: Vec<Vec2>,
    #[field(limit = 1..=5)]
    legs: Option<u8>,
    #[field(layers)]
    seen_by: u32,
    #[field(read_only)]
    steps: u64,
    mood: Mood,
    #[serde(rename = "prey")]
    target: Option<Entity>,
    #[serde(skip)]
    scratch: f32,
    pincers: [Pincer; 2],
    seen: BTreeMap<String, i32>,
}

#[derive(Serialize, Deserialize, Default, Describe)]
enum Mood {
    /// Doesn't move.
    #[default]
    Sleepy,
    Angry,
    /// Walks up and down.
    Restless {
        /// Between turns.
        #[field(unit = "s")]
        pause: f32,
    },
    Named(String),
}

/// One of its hands.
#[derive(Serialize, Deserialize, Default, Describe)]
struct Pincer {
    /// What it can lift.
    #[field(unit = "kg", limit = 0.0..=2.0)]
    strength: f32,
    #[serde(default)]
    held: Weight,
}

#[derive(Serialize, Deserialize, Default, Describe)]
struct Weight(#[field(unit = "kg")] f32);

/// How fast it goes.
#[derive(Component, Serialize, Deserialize)]
struct Speed(#[field(range = 0.0..=20.0, unit = "m/s")] f32);

fn list(world: &World) -> Value {
    ponko::reflect::component_list(world)
}

fn component(list: &Value, name: &str) -> Value {
    let all = list["components"].as_array().unwrap();
    all.iter().find(|c| c["name"] == name).unwrap().clone()
}

fn crab() -> Value {
    let mut world = World::new();
    world.reflect::<Crab>();
    component(&list(&world), "Crab")
}

#[test]
fn a_component_says_its_fields_help_and_default() {
    let crab = crab();
    let schema = &crab["schema"];
    assert_eq!(schema["description"], "How the crab moves, in a sentence of two lines.");
    let fields = &schema["properties"];
    assert_eq!(
        fields["topSpeed"],
        json!({ "type": "number", "description": "Steps per second. See Mood.",
                "x-ponko-range": [0.0, 10.0], "x-ponko-unit": "m/s" })
    );
    assert_eq!(
        fields["view"],
        json!({ "type": "number", "x-ponko-angle": true, "x-ponko-range": [-1.0, null] })
    );
    assert_eq!(fields["snap"], json!({ "type": "string", "x-ponko-asset": "sound" }));
    assert_eq!(fields["patrol"]["x-ponko-handle"], "points");
    assert_eq!(fields["patrol"]["items"]["maxItems"], 2);
    assert_eq!(fields["seenBy"]["x-ponko-layers"], true);
    assert_eq!(fields["steps"]["readOnly"], true);
    assert_eq!(fields["prey"]["anyOf"][0]["format"], "entity");
    assert_eq!(fields["seen"]["additionalProperties"], json!({ "type": "integer" }));
    let legs = &fields["legs"]["anyOf"][0];
    assert_eq!((&legs["minimum"], &legs["maximum"]), (&json!(1), &json!(5)));
    // As the code lists them, by their saved names, without the skipped one.
    let order = json!([
        "topSpeed", "view", "snap", "patrol", "legs", "seenBy", "steps", "mood", "prey", "pincers", "seen"
    ]);
    assert_eq!(schema["x-ponko-order"], order);
    assert_eq!(fields.as_object().unwrap().len(), 11);
    assert_eq!(schema["required"], json!([]), "`#[serde(default)]`");
    assert_eq!(crab["default"]["mood"], "Sleepy");
    assert_eq!(crab["default"]["pincers"][1]["strength"], 0.0);
    let source = &crab["source"];
    assert_eq!(
        (&source["package"], &source["file"]),
        (&json!("ponko"), &json!("tests/field_notes.rs"))
    );
    let line = source["line"].as_u64().unwrap() as usize;
    let code = include_str!("field_notes.rs").lines().nth(line - 1).unwrap();
    assert!(code.contains("struct Crab"), "{code}");
}

#[test]
fn types_inside_a_component_say_theirs() {
    let crab = crab();
    let fields = &crab["schema"]["properties"];
    let mood = &fields["mood"]["anyOf"];
    assert_eq!(mood[0]["enum"], json!(["Sleepy", "Angry"]));
    assert_eq!(mood[0]["enumDescriptions"], json!(["Doesn't move.", ""]));
    assert_eq!(mood[1]["description"], "Walks up and down.");
    let restless = &mood[1]["properties"]["Restless"]["properties"];
    assert_eq!(restless["pause"]["x-ponko-unit"], "s");
    assert_eq!(mood[2]["properties"]["Named"], json!({ "type": "string" }));
    let pincer = &fields["pincers"]["items"];
    assert_eq!(fields["pincers"]["minItems"], 2);
    assert_eq!(pincer["description"], "One of its hands.");
    assert_eq!(pincer["properties"]["strength"]["maximum"], 2.0);
    assert_eq!(pincer["properties"]["held"]["x-ponko-unit"], "kg");
    assert_eq!(pincer["required"], json!(["strength"]), "`held` has a serde default");
}

#[test]
fn a_type_of_one_part_takes_the_notes_of_that_part() {
    let mut world = World::new();
    world.reflect::<Speed>();
    let speed = component(&list(&world), "Speed");
    assert_eq!(
        speed["schema"],
        json!({ "type": "number", "description": "How fast it goes.",
                "x-ponko-range": [0.0, 20.0], "x-ponko-unit": "m/s" })
    );
    assert_eq!(speed["default"], Value::Null, "it has none");
}

#[test]
fn what_nobody_can_know_is_opaque_for_that_field_only() {
    #[derive(Serialize, Deserialize)]
    #[serde(untagged)]
    enum Reach {
        Same(f32),
        PerSide(Vec2),
    }
    #[derive(Component, Serialize, Deserialize)]
    struct Claws {
        reach: Reach,
        sharp: bool,
    }
    let mut world = World::new();
    world.reflect::<Claws>();
    let schema = component(&list(&world), "Claws")["schema"].clone();
    assert_eq!(schema["properties"]["reach"], json!({ "x-ponko-opaque": true }));
    assert_eq!(schema["properties"]["sharp"], json!({ "type": "boolean" }));
    assert_eq!(schema["required"], json!(["reach", "sharp"]));
    // Unless the game says it.
    let reach = ValueSchema::any_of([ValueSchema::Number, ValueSchema::Vec2]);
    let shape = ValueSchema::object([("reach", reach), ("sharp", ValueSchema::Bool)]);
    world.describe_component("Claws", shape).unwrap();
    let notes = FieldNotes::new().help("From the body.").unit("m");
    world.describe_field("Claws", "reach", notes).unwrap();
    let schema = component(&list(&world), "Claws")["schema"].clone();
    assert_eq!(schema["properties"]["reach"]["x-ponko-unit"], "m");
    assert_eq!(schema["properties"]["reach"]["anyOf"][0]["type"], "number");
    assert!(world.describe_field("Claws", "raech", FieldNotes::new()).is_err());
}

/// Something was caught.
#[derive(Describe, Serialize, Deserialize)]
struct Caught {
    by: Entity,
}

#[test]
fn the_file_has_the_games_components_resources_and_events() {
    /// The score.
    #[derive(Describe, Serialize, Deserialize, Default)]
    struct Score {
        /// Crabs caught.
        crabs: u32,
    }
    let path = std::env::temp_dir().join(format!("ponko-field-notes-{}.json", std::process::id()));
    let out = path.clone();
    Game::new("t", 1, 1).run_headless_with(0, move |ctx| {
        ctx.world.reflect_resource::<Score>();
        ctx.events.reflect::<Caught>();
        ctx.write_schema(&out).unwrap();
    });
    let file: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!((&file["format"], &file["version"]), (&json!("ponko-schema"), &json!(1)));
    assert!(component(&file, "Crab")["schema"].is_object(), "a derive is enough");
    let resources = file["resources"].as_array().unwrap();
    let score = resources.iter().find(|r| r["name"] == "Score").unwrap();
    assert_eq!(score["schema"]["properties"]["crabs"]["description"], "Crabs caught.");
    assert_eq!(score["default"], json!({ "crabs": 0 }));
    let caught = &file["events"][0];
    assert_eq!(caught["name"], "Caught");
    assert_eq!(caught["schema"]["description"], "Something was caught.");
    assert_eq!(caught["schema"]["properties"]["by"]["format"], "entity");
}

/// An editor writes a component's defaults into files people read.
#[test]
fn defaults_have_the_digits_the_code_has() {
    #[derive(Component, Serialize, Deserialize)]
    #[serde(default)]
    struct Door {
        slide: Vec3,
        speed: f32,
    }
    impl Default for Door {
        fn default() -> Self {
            Self {
                slide: vec3(0.0, 2.6, 0.0),
                speed: 0.3,
            }
        }
    }
    let mut world = World::new();
    world.reflect::<Door>();
    let door = component(&list(&world), "Door");
    assert_eq!(door["default"], json!({ "slide": [0.0, 2.6, 0.0], "speed": 0.3 }));
}

/// Every component that people edit says what it is, and so does each of its
/// fields.
#[test]
fn the_engines_components_say_what_they_are() {
    let ctx = Game::new("t", 1, 1).run_headless(0);
    let list = list(&ctx);
    let mut silent = Vec::new();
    for item in list["components"].as_array().unwrap() {
        // Those of this file.
        if item["source"]["file"] == "tests/field_notes.rs" {
            continue;
        }
        let name = item["name"].as_str().unwrap();
        if item["schema"]["description"].is_null() {
            silent.push(name.to_string());
        }
        for (field, schema) in item["schema"]["properties"].as_object().into_iter().flatten() {
            if schema["description"].is_null() {
                silent.push(format!("{name}.{field}"));
            }
        }
    }
    assert!(silent.is_empty(), "no help on: {silent:?}");
    let light = component(&list, "PointLight2D");
    let radius = &light["schema"]["properties"]["range"];
    assert_eq!(
        (&radius["x-ponko-handle"], &radius["x-ponko-range"][0]),
        (&json!("radius"), &json!(0.0))
    );
    let sprite = component(&list, "Sprite");
    assert_eq!(sprite["schema"]["properties"]["texture"]["x-ponko-asset"], "image");
    assert_eq!(sprite["schema"]["description"].as_str().unwrap().find('['), None);
}

/// Prints the engine's list, to read it as somebody in the editor does:
/// `cargo test --test field_notes -- --ignored --nocapture`.
#[test]
#[ignore = "prints"]
fn print_the_engines_components() {
    let mut game = Game::new("t", 1, 1);
    #[cfg(feature = "physics")]
    {
        game = game.physics(Vec2::ZERO);
    }
    #[cfg(feature = "physics3d")]
    {
        game = game.physics3d(Vec3::ZERO);
    }
    let world = game.run_headless(0);
    println!("{}", serde_json::to_string_pretty(&list(&world)).unwrap());
}
