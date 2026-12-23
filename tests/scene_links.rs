//! Levels link to their prefabs: what a level keeps of an instance, and what
//! a changed prefab file does to levels and running games.

mod common;

use common::TempAsset;
use ponko::attach::Attached;
use ponko::d2::Transform as Transform2D;
use ponko::hierarchy::{Children, PrefabInstance};
use ponko::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Component)]
struct Crab {
    speed: f32,
    legs: u32,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Component)]
struct Shadow(f32);

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Component)]
struct Claw(String);

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Component)]
struct Follows(Entity);

fn game() -> Game {
    Game::new("links", 1, 1)
}

/// A crab with a shadow, two claws attached to it, and a pearl on the left one.
fn crab() -> Value {
    json!({ "format": "ponko-prefab", "version": 2, "entities": [
        { "entity": 1, "components": { "Transform2D": {}, "Crab": { "speed": 3.0, "legs": 8 }, "Shadow": 1.0 } },
        { "entity": 2, "components": { "Transform2D": {}, "Claw": "left", "Shadow": 0.5,
            "Attached": { "to": 1, "offset": [-10.0, 0.0], "rotation": 0.0 } } },
        { "entity": 3, "components": { "Transform2D": {}, "Claw": "right",
            "Attached": { "to": 1, "offset": [10.0, 0.0], "rotation": 0.0 } } },
        { "entity": 4, "components": { "Transform2D": {}, "Claw": "pearl", "Follows": 1,
            "Attached": { "to": 2, "offset": [0.0, -5.0], "rotation": 0.0 } } }
    ] })
}

fn claw(world: &mut World, root: Entity, name: &str) -> Option<Entity> {
    let parts = world.get::<PrefabParts>(root)?.0.clone();
    parts
        .into_iter()
        .find(|&p| world.get::<Claw>(p).is_some_and(|c| c.0 == name))
}

fn load(ctx: &mut Ctx, level: &TempAsset) -> Entity {
    ctx.load_scene(level.name()).unwrap();
    Entity::from_bits(12)
}

/// As somebody wrote it: fields left out, their own order of entities, the
/// editor's notes, and a hat that hangs off a part.
fn level(prefab: &str) -> String {
    format!(
        r#"{{
  "format": "ponko-world",
  "version": 1,
  "editor": {{ "folders": ["beach"] }},
  "entities": [
    {{ "entity": 30, "components": {{ "Crab": {{ "legs": 2, "speed": 0.1 }}, "Shadow": 0.1 }} }},
    {{
      "entity": 12,
      "prefab": "{prefab}",
      "components": {{ "Crab": {{ "speed": 6.0 }}, "Transform2D": {{ "position": [320.0, 64.0] }} }},
      "editor": {{ "folder": 0 }},
      "parts": {{
        "2": {{ "components": {{ "Claw": "big" }}, "remove": ["Shadow"] }},
        "3": {{ "gone": true }}
      }},
      "remove": ["Shadow"]
    }},
    {{
      "entity": 5,
      "components": {{
        "Attached": {{ "offset": [0.0, -20.0], "rotation": 0.0, "to": "12/2" }},
        "Follows": "12/4",
        "Transform2D": {{ "scale": [0.5, 0.5] }}
      }}
    }}
  ]
}}
"#
    )
}

#[test]
fn a_level_saves_back_byte_for_byte_and_changes_only_what_changed() {
    let prefab = TempAsset::with_contents("test-links-crab.json", &crab().to_string());
    let text = level(prefab.name());
    let file = TempAsset::with_contents("test-links-level.json", &text);
    game().run_headless_with(0, |ctx| {
        let root = load(ctx, &file);
        let world = &mut ctx.world;
        assert_eq!(world.get::<Crab>(root), Some(&Crab { speed: 6.0, legs: 8 }));
        assert_eq!(world.get::<Shadow>(root), None, "removed here");
        assert_eq!(world.get::<PrefabInstance>(root).unwrap().path, prefab.name());
        let big = claw(world, root, "big").unwrap();
        let pearl = claw(world, root, "pearl").unwrap();
        assert_eq!(world.get::<Shadow>(big), None);
        assert!(claw(world, root, "right").is_none(), "gone here");
        let hat = Entity::from_bits(5);
        assert_eq!(world.get::<Attached>(hat).unwrap().to, big);
        assert_eq!(world.get::<Follows>(hat), Some(&Follows(pearl)));
        assert_eq!(world.get::<Follows>(pearl), Some(&Follows(root)));
        assert_eq!(world.get::<Transform2D>(hat).unwrap().position, vec2(310.0, 44.0));
        assert_eq!(world.len(), 5);

        ctx.save_scene(file.name()).unwrap();
        assert_eq!(file.read(), text);
    });
    // After a while in the game, too; and moving the crab moves one line.
    let mut world = None;
    game().run_headless_with(3, |ctx| {
        let root = load(ctx, &file);
        ctx.world.get_mut::<Transform2D>(root).unwrap().position.x = 100.0;
        ctx.world.update_hierarchy();
        ctx.save_scene(file.name()).unwrap();
        world = Some(ctx.world.len());
    });
    let moved = file.read();
    let lines = text.lines().zip(moved.lines()).filter(|(a, b)| a != b).count();
    assert_eq!((lines, moved.lines().count()), (1, text.lines().count()), "{moved}");
}

#[test]
fn a_level_keeps_its_order_and_what_an_editor_wrote_down() {
    let child = |id: u64| {
        json!({ "entity": id, "editor": { "folder": 1 }, "components": {
        "Transform2D": {}, "Attached": { "to": 7, "offset": [0.0, 0.0], "rotation": 0.0 } } })
    };
    let text = json!({ "format": "ponko-world", "version": 1,
        "editor": { "folders": [{ "id": 1, "name": "Claws" }] },
        "entities": [child(4), { "entity": 7, "components": { "Transform2D": {} } }, child(9), child(2)] });
    let file = TempAsset::with_contents("test-links-order.json", &text.to_string());
    game().run_headless_with(0, |ctx| {
        ctx.load_scene(file.name()).unwrap();
        let children = |world: &World| world.get::<Children>(Entity::from_bits(7)).unwrap().to_vec();
        let ids: Vec<u64> = children(&ctx.world).iter().map(|e| e.to_bits()).collect();
        assert_eq!(ids, [4, 9, 2], "as in the file, not by id");

        ctx.save_scene(file.name()).unwrap();
        let saved: Value = serde_json::from_str(&file.read()).unwrap();
        let entities = saved["entities"].as_array().unwrap();
        let ids: Vec<u64> = entities.iter().map(|e| e["entity"].as_u64().unwrap()).collect();
        assert_eq!(ids, [4, 7, 9, 2]);
        assert_eq!(saved["editor"], text["editor"]);
        assert_eq!(entities[0]["editor"], json!({ "folder": 1 }));
        assert_eq!(entities[1].get("editor"), None);
    });
}

#[test]
fn a_disabled_instance_stays_a_link_and_its_parts_have_no_changes_of_their_own() {
    let prefab = TempAsset::with_contents("test-links-off-crab.json", &crab().to_string());
    let file = TempAsset::new("test-links-off.json");
    game().run_headless_with(1, |ctx| {
        let e = ctx.spawn_prefab(prefab.name(), vec2(5.0, 6.0)).unwrap();
        ctx.world.set_disabled(e, true);
        let left = claw(&mut ctx.world, e, "left").unwrap();
        assert!(ctx.world.is_disabled(left), "its parts are off with it");
        ctx.save_scene(file.name()).unwrap();
        let saved: Value = serde_json::from_str(&file.read()).unwrap();
        let entry = &saved["entities"][0];
        assert_eq!(entry["prefab"], prefab.name());
        assert_eq!(entry["components"]["Disabled"], json!({ "itself": true }));
        assert_eq!(entry.get("parts"), None);

        ctx.load_scene(file.name()).unwrap();
        ctx.world.update_hierarchy();
        let left = claw(&mut ctx.world, e, "left").unwrap();
        assert!(ctx.world.is_disabled(e) && ctx.world.is_disabled(left));
        ctx.world.set_disabled(e, false);
        assert!(!ctx.world.is_disabled(left));
    });
}

#[test]
fn a_changed_prefab_changes_every_level_and_overrides_stay_with_their_part() {
    let prefab = TempAsset::with_contents("test-links-change-crab.json", &crab().to_string());
    let text = level(prefab.name());
    let file = TempAsset::with_contents("test-links-change.json", &text);
    // Every part is somewhere else in the list, one is new, one is gone.
    let mut changed = crab();
    let list = changed["entities"].as_array_mut().unwrap();
    list[0]["components"]["Crab"] = json!({ "speed": 4.0, "legs": 10 });
    list[0]["components"]["Follows"] = json!(7);
    list.remove(2);
    list.swap(1, 2);
    list.insert(
        1,
        json!({ "entity": 7, "components": { "Transform2D": { "position": [0.0, 9.0] }, "Claw": "tail" } }),
    );
    prefab.write(&changed.to_string());
    game().run_headless_with(0, |ctx| {
        let root = load(ctx, &file);
        let world = &mut ctx.world;
        assert_eq!(world.get::<Crab>(root), Some(&Crab { speed: 6.0, legs: 10 }));
        let tail = claw(world, root, "tail").unwrap();
        assert_eq!(world.get::<Follows>(root), Some(&Follows(tail)));
        assert_eq!(world.get::<Transform2D>(tail).unwrap().position, vec2(320.0, 73.0));
        let big = claw(world, root, "big").expect("part 2 kept its override");
        assert_eq!(world.get::<Shadow>(big), None);
        // Part 3 isn't in the prefab any more: the file still says it.
        ctx.save_scene(file.name()).unwrap();
        assert_eq!(file.read(), text);
    });
}

#[test]
fn an_instance_made_in_code_is_saved_as_what_differs() {
    let prefab = TempAsset::with_contents("test-links-code-crab.json", &crab().to_string());
    let file = TempAsset::new("test-links-code.json");
    let mut root = None;
    game().run_headless_with(0, |ctx| {
        let e = ctx.spawn_prefab(prefab.name(), vec2(5.0, 0.1)).unwrap();
        ctx.world.get_mut::<Crab>(e).unwrap().legs = 6;
        ctx.world.remove::<Shadow>(e);
        let left = claw(&mut ctx.world, e, "left").unwrap();
        ctx.world.insert(left, Shadow(0.25));
        let right = claw(&mut ctx.world, e, "right").unwrap();
        ctx.world.despawn(right);
        ctx.save_scene(file.name()).unwrap();
        root = Some(e);
    });
    let root = root.unwrap();
    let saved: Value = serde_json::from_str(&file.read()).unwrap();
    assert_eq!(
        saved["entities"],
        json!([{ "entity": root.to_bits(), "prefab": prefab.name(),
            "components": { "Transform2D": { "position": [5.0, 0.1] }, "Crab": { "legs": 6 } },
            "remove": ["Shadow"],
            "parts": { "2": { "components": { "Shadow": 0.25 } }, "3": { "gone": true } } }])
    );
    // A world save is a snapshot: it holds every entity.
    game().run_headless_with(0, |ctx| {
        ctx.load_scene(file.name()).unwrap();
        let save = ctx.world.save().unwrap();
        assert_eq!(save["entities"].as_array().unwrap().len(), 3);
        let err = ctx.world.load(&saved).unwrap_err();
        assert!(err.to_string().contains("ctx.load_scene"), "{err}");
    });
}

#[test]
fn variants_and_nested_prefabs_stay_links_when_saved() {
    let prefab = TempAsset::with_contents("test-links-inner-crab.json", &crab().to_string());
    let red = TempAsset::new("test-links-red-crab.json");
    let nest = TempAsset::new("test-links-nest.json");
    game().run_headless_with(0, |ctx| {
        let e = ctx.spawn_prefab(prefab.name(), vec2(50.0, 0.0)).unwrap();
        ctx.world.get_mut::<Crab>(e).unwrap().speed = 9.0;
        ctx.save_prefab(e, red.name()).unwrap();
        let saved: Value = serde_json::from_str(&red.read()).unwrap();
        assert_eq!(
            saved["entities"],
            json!([{ "entity": 1, "prefab": prefab.name(), "components": { "Crab": { "speed": 9.0 } } }])
        );

        // A nest with a red crab in it, changed there.
        let nest_root = ctx.world.spawn((Transform2D::at(vec2(100.0, 100.0)), Shadow(3.0)));
        let guard = ctx.spawn_prefab(red.name(), vec2(110.0, 100.0)).unwrap();
        ctx.world.set_parent(guard, nest_root).unwrap();
        let left = claw(&mut ctx.world, guard, "left").unwrap();
        ctx.world.insert(left, Claw("huge".into()));
        ctx.save_prefab(nest_root, nest.name()).unwrap();
        let saved: Value = serde_json::from_str(&nest.read()).unwrap();
        assert_eq!(saved["entities"][1]["prefab"], red.name());
        assert_eq!(
            saved["entities"][1]["parts"],
            json!({ "1/2": { "components": { "Claw": "huge" } } })
        );
    });
    // The crab at the bottom of it all gets faster claws.
    let mut changed = crab();
    changed["entities"][1]["components"]["Shadow"] = json!(7.0);
    prefab.write(&changed.to_string());
    game().run_headless_with(0, |ctx| {
        let root = ctx.spawn_prefab(nest.name(), vec2(0.0, 0.0)).unwrap();
        let huge = claw(&mut ctx.world, root, "huge").unwrap();
        assert_eq!(ctx.world.get::<Shadow>(huge), Some(&Shadow(7.0)));
        let guard = ctx.world.get::<Attached>(huge).unwrap().to;
        assert_eq!(ctx.world.get::<Crab>(guard).unwrap().speed, 9.0);
        // Saved over its own file, it is the same file.
        let was = nest.read();
        ctx.save_prefab(root, nest.name()).unwrap();
        assert_eq!(nest.read(), was);
    });
}

#[test]
fn saving_an_instance_over_its_prefab_keeps_ids_and_updates_the_others() {
    let prefab = TempAsset::with_contents("test-links-apply-crab.json", &crab().to_string());
    game().run_headless_with(0, |ctx| {
        let a = ctx.spawn_prefab(prefab.name(), vec2(0.0, 0.0)).unwrap();
        let b = ctx.spawn_prefab(prefab.name(), vec2(100.0, 0.0)).unwrap();
        ctx.world.get_mut::<Crab>(b).unwrap().speed = 1.0;
        // a loses its last part, its legs change, and it gets a tail.
        let pearl = claw(&mut ctx.world, a, "pearl").unwrap();
        ctx.world.despawn(pearl);
        ctx.world.insert(a, Crab { speed: 5.0, legs: 12 });
        ctx.world.spawn((
            Transform2D::at(vec2(0.0, 30.0)),
            Claw("tail".into()),
            Attached::to(a).offset(vec2(0.0, 30.0)),
        ));
        ctx.save_prefab(a, prefab.name()).unwrap();

        let saved: Value = serde_json::from_str(&prefab.read()).unwrap();
        let ids: Vec<_> = saved["entities"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["entity"].as_u64())
            .collect();
        assert_eq!(ids, [Some(1), Some(2), Some(3), Some(5)], "4 is never given out again");
        assert_eq!(
            ctx.world.get::<Crab>(b),
            Some(&Crab { speed: 1.0, legs: 12 }),
            "b keeps its speed"
        );
        assert!(claw(&mut ctx.world, b, "pearl").is_none());
        let tail = claw(&mut ctx.world, b, "tail").unwrap();
        assert_eq!(ctx.world.get::<Transform2D>(tail).unwrap().position, vec2(100.0, 30.0));
        assert_eq!(ctx.world.len(), 8);
    });
}

#[test]
fn hot_reload_updates_the_instances_of_a_running_game() {
    let prefab = TempAsset::with_contents("test-links-hot-crab.json", &crab().to_string());
    let name = prefab.name().to_string();
    let mut root = None;
    let mut world = game()
        .hot_reload(true)
        .headless_frames(true)
        // Files are looked at a few times a second, by the clock.
        .system(|_: &mut Ctx| std::thread::sleep(std::time::Duration::from_millis(20)))
        .run_headless_with(60, |ctx| {
            let e = ctx.spawn_prefab(&name, vec2(40.0, 0.0)).unwrap();
            ctx.world.get_mut::<Crab>(e).unwrap().speed = 8.0; // the game's own doing
            root = Some(e);
            let mut changed = crab();
            changed["entities"][0]["components"]["Crab"]["legs"] = json!(100);
            changed["entities"][2]["components"]["Claw"] = json!("better");
            prefab.write(&changed.to_string());
        });
    let root = root.unwrap();
    assert_eq!(world.get::<Crab>(root), Some(&Crab { speed: 8.0, legs: 100 }));
    assert!(claw(&mut world, root, "better").is_some());
    assert_eq!(world.get::<Transform2D>(root).unwrap().position, vec2(40.0, 0.0));
}

#[test]
fn a_level_that_does_not_load_changes_nothing() {
    let prefab = TempAsset::with_contents("test-links-bad-crab.json", &crab().to_string());
    let file = TempAsset::new("test-links-bad.json");
    game().run_headless_with(0, |ctx| {
        let kept = ctx.world.spawn((Shadow(1.0),));
        for (link, says) in [
            (
                json!({ "entity": 1, "prefab": "test-no-such.json" }),
                "test-no-such.json",
            ),
            (
                json!({ "entity": 1, "prefab": prefab.name(), "components": { "Crab": { "legs": "many" } } }),
                "entity 1",
            ),
            (
                json!({ "entity": 1, "prefab": prefab.name(), "parts": [] }),
                "names parts by their id",
            ),
            (json!({ "entity": 1, "prefab": "models/crab.glb" }), "glTF"),
        ] {
            let level = json!({ "format": "ponko-world", "version": 1, "entities": [link] });
            file.write(&level.to_string());
            let err = ctx.load_scene(file.name()).unwrap_err();
            assert!(err.to_string().contains(says), "{err}");
            assert_eq!(ctx.world.len(), 1);
            assert!(ctx.world.is_alive(kept));
        }
    });
}
