//! `Game::level_class`: what a level's objects become, by their class.

use ponko::assets::MemorySource;
use ponko::prelude::*;
use ponko::reflect::WorldReflect;
use ponko::tilemap::{LevelObject, LevelOptions};
use serde::{Deserialize, Serialize};

mod common;

fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/tilemaps/{name}", env!("CARGO_MANIFEST_DIR"))
}

#[derive(Component, Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
struct Coin {
    value: i64,
}
#[derive(Component)]
struct Shiny;
#[derive(Component, Debug, PartialEq)]
struct Door {
    to: String,
    locked: bool,
}

/// Coins and doors, with what the level editor says about them.
fn game() -> Game {
    Game::new("classes", 1, 1)
        .level_class("Coin", |e, object| {
            e.insert((
                Coin {
                    value: object.properties.i64("value").unwrap_or(1),
                },
                Shiny,
            ));
        })
        .level_class("Door", |e, object| {
            e.insert(Door {
                to: object.text("target"),
                locked: object.bool("locked"),
            });
        })
}

fn coins(world: &mut World) -> Vec<i64> {
    let mut coins: Vec<i64> = world.query::<(&Coin, &Shiny)>().iter().map(|(c, _)| c.value).collect();
    coins.sort_unstable();
    coins
}

#[test]
fn tiled_objects_and_ldtk_entities_get_the_components_of_their_class() {
    let mut world = game().run_headless_with(0, |ctx| {
        ctx.spawn_level(&fixture("level.tmx"), Vec2::ZERO).unwrap();
        // The second visit, too.
        ctx.spawn_level(&fixture("level.tmx"), vec2(500.0, 0.0)).unwrap();
    });
    assert_eq!(coins(&mut world), [1, 1, 10, 10]);
    let door = Door {
        to: "level2.tmj".into(),
        locked: true,
    };
    assert_eq!(world.query::<&Door>().iter().collect::<Vec<_>>(), [&door, &door]);

    let mut world = game().run_headless_with(0, |ctx| {
        ctx.spawn_level(&fixture("world.ldtk"), Vec2::ZERO).unwrap();
    });
    assert_eq!(world.query::<(&Coin, &LevelObject)>().iter().count(), 1);
}

#[test]
fn a_class_registered_twice_runs_both_and_the_second_can_spawn_and_load() {
    let mut world = game()
        .level_class("Door", |e, object| {
            let at = object.position;
            let sign = e.ctx().world.spawn((ponko::d2::Transform::at(at), Shiny));
            assert_ne!(e.id(), sign);
        })
        .run_headless_with(0, |ctx| {
            ctx.spawn_level(&fixture("level.tmx"), Vec2::ZERO).unwrap();
        });
    assert_eq!(world.query::<&Door>().iter().count(), 1);
    assert_eq!(world.query::<&Shiny>().iter().count(), 3, "two coins and the sign");
}

#[test]
fn a_missing_or_wrong_property_is_an_error_that_names_the_level_the_object_and_the_property() {
    let spawn = |make: fn(&mut ponko::tilemap::LevelEntity, &ponko::tilemap::ClassObject)| {
        let mut error = String::new();
        Game::new("classes", 1, 1)
            .level_class("Door", make)
            .run_headless_with(0, |ctx| {
                error = ctx
                    .spawn_level(&fixture("level.tmx"), Vec2::ZERO)
                    .unwrap_err()
                    .to_string();
                assert_eq!(
                    ctx.world.query::<&LevelObject>().iter().count(),
                    0,
                    "nothing half spawned"
                );
            });
        error
    };
    let missing = spawn(|_, object| drop(object.text("to")));
    for part in ["level.tmx", "object 3", "`Door`", "`to` is missing"] {
        assert!(missing.contains(part), "{part:?} in {missing:?}");
    }
    let mut ldtk = String::new();
    Game::new("classes", 1, 1)
        .level_class("Coin", |_, object| drop(object.text("sound")))
        .run_headless_with(0, |ctx| {
            let result = ctx.spawn_level(&fixture("world.ldtk"), Vec2::ZERO);
            ldtk = result.unwrap_err().to_string();
        });
    for part in ["world.ldtk Level_0", "iid coin-1", "`sound` is missing"] {
        assert!(ldtk.contains(part), "{part:?} in {ldtk:?}");
    }
    let wrong = spawn(|_, object| {
        let _ = object.f32("locked");
    });
    for part in ["object 3", "`locked` is true, not a number"] {
        assert!(wrong.contains(part), "{part:?} in {wrong:?}");
    }
}

#[test]
fn a_level_file_saved_while_the_game_runs_gives_its_new_objects_their_components() {
    let dir = std::env::temp_dir().join(format!("ponko-level-classes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for f in ["level.tmx", "ground.tsx", "coin.tx", "tiles.png", "spaced.png"] {
        std::fs::copy(fixture(f), dir.join(f)).unwrap();
    }
    let file = dir.join("level.tmx");
    let path = file.to_str().unwrap().to_string();
    let mut world = game()
        .hot_reload(true)
        .headless_frame_duration(common::reload::FRAME)
        .sim_system(move |ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 2 {
                let text = std::fs::read_to_string(&file).unwrap();
                let more = r#"  <object id="9" type="Coin" x="8" y="8"><properties><property name="value" type="int" value="7"/></properties></object>
 </objectgroup>"#;
                common::reload::rewrite(&file, text.replace(" </objectgroup>", more));
            }
        })
        .run_headless_with(5, move |ctx| {
            ctx.spawn_level(&path, Vec2::ZERO).unwrap();
        });
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(coins(&mut world), [1, 7, 10]);
}

#[test]
fn a_prefab_object_gets_them_after_its_prefab_and_a_loaded_save_not_again() {
    fn prepare(ctx: &mut Ctx) {
        ctx.world.reflect::<Coin>();
        let prefab = r#"{"format": "ponko-prefab", "version": 1, "components": {"Coin": {"value": 99}}}"#;
        ctx.assets
            .add_source(MemorySource::new("prefabs").with("prefabs/coin.json", prefab));
    }
    let options = || LevelOptions::default().prefab("Coin", "prefabs/coin.json");
    let path = fixture("level.tmx");
    let mut save = serde_json::Value::Null;
    game().run_headless_with(0, |ctx| {
        prepare(ctx);
        ctx.spawn_level_with(&path, Vec2::ZERO, options()).unwrap();
        assert_eq!(coins(&mut ctx.world), [1, 10], "the object's value, not the prefab's");
        // The game changed one before the save.
        ctx.world.query::<&mut Coin>().for_each(|c| c.value += 100);
        save = ctx.world.save().unwrap();
    });
    let mut world = game().run_headless_with(0, |ctx| {
        prepare(ctx);
        ctx.world.load(&save).unwrap();
        let options = options().without_saved_objects();
        ctx.spawn_level_with(&path, Vec2::ZERO, options).unwrap();
    });
    let mut values: Vec<i64> = world.query::<&Coin>().iter().map(|c| c.value).collect();
    values.sort_unstable();
    assert_eq!(values, [101, 110], "as saved, once each");
    let entities = save["entities"].to_string();
    assert!(!entities.contains("LevelObject"), "it is in the level file");
    let mut found = world.query::<(&Coin, &LevelObject)>();
    let mut objects: Vec<_> = found
        .iter()
        .map(|(c, o)| (c.value, o.class.as_str(), o.properties.i64("value")))
        .collect();
    objects.sort_unstable();
    assert_eq!(
        objects,
        [(101, "Coin", None), (110, "Coin", Some(10))],
        "each has what the level says about it again"
    );
    assert_eq!(
        world.query::<&Door>().iter().count(),
        1,
        "the door comes from the level"
    );
}
