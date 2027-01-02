//! Resources that are part of the game's state by themselves
//! (`#[derive(Resource)]`), and what saves say about the others.

use ponko::messages::Level;
use ponko::prelude::*;
use ponko::reflect::{ReflectError, component_list};
use serde::{Deserialize, Serialize};

/// What the player has collected.
#[derive(Resource, Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
struct Purse {
    /// The round yellow ones.
    #[field(range = 0.0..=99.0)]
    coins: u32,
}

/// What somebody says now: gone with the next load.
#[derive(Resource, Clone)]
#[resource(no_reflect)]
struct Talk(u32);

#[derive(Resource, Serialize, Deserialize, Clone)]
#[resource(name = "Balance", no_save, no_snapshot)]
struct Tuning {
    speed: u32,
}

/// Can be shown and saved, but not copied.
#[derive(Resource, Serialize, Deserialize)]
struct Heavy(u32);

#[derive(Resource)]
struct Forgotten;
struct Plain;
struct Of<T>(#[allow(dead_code)] T);
#[derive(Deserialize)]
struct FromFile {
    #[allow(dead_code)]
    speed: u32,
}

mod north {
    #[derive(super::Resource, serde::Serialize, serde::Deserialize)]
    pub struct Weather(pub u32);
}
mod south {
    #[derive(super::Resource, serde::Serialize, serde::Deserialize)]
    pub struct Weather(pub u32);
}

/// Has the name of one of the engine's.
#[derive(Resource, Serialize, Deserialize)]
struct LevelLook(u32);

mod town {
    #[derive(super::Resource, serde::Serialize, serde::Deserialize)]
    pub struct Market(pub u32);
}
mod other_crate {
    #[derive(serde::Serialize, serde::Deserialize)]
    pub struct Market(pub u32);
}

/// Runs `test` in the setup of a game.
fn in_game(test: impl FnOnce(&mut Ctx) + 'static) {
    Game::new("derived", 1, 1).run_headless_with(1, test);
}

fn said(part: &str) -> Vec<ponko::messages::Message> {
    let all = ponko::messages::all().into_iter();
    all.filter(|m| m.text.contains(part)).collect()
}

#[test]
fn a_save_has_the_resource_without_a_call() {
    in_game(|ctx| {
        assert!(
            ctx.world.save().unwrap()["resources"].get("Purse").is_none(),
            "no value yet"
        );
        ctx.world.insert_resource(Purse { coins: 7 });
        ctx.world.insert_resource(Talk(1));
        ctx.world.insert_resource(Tuning { speed: 3 });
        ctx.world.insert_resource(Heavy(5));
        let save = ctx.world.save().expect("saves");
        assert_eq!(save["resources"]["Purse"], json!({ "coins": 7 }));
        assert_eq!(save["resources"]["Heavy"], 5);
        for left_out in ["Talk", "Tuning", "Balance"] {
            assert!(save["resources"].get(left_out).is_none(), "{left_out}");
        }

        in_game(move |ctx| {
            ctx.world.insert_resource(Tuning { speed: 4 });
            ctx.world.load(&save).expect("loads");
            assert_eq!(ctx.world.resource::<Purse>(), &Purse { coins: 7 });
            assert_eq!(ctx.world.resource::<Tuning>().speed, 4, "stays");
        });
    });
}

#[test]
fn tools_see_it_with_its_notes() {
    in_game(|ctx| {
        ctx.world.insert_resource(Purse { coins: 7 });
        ctx.world.insert_resource(Tuning { speed: 3 });
        ctx.world
            .set_resource_json("Purse", json!({ "coins": 8 }))
            .expect("by name");
        assert_eq!(ctx.world.resource::<Purse>().coins, 8);
        assert_eq!(ctx.world.resource_json("Balance").unwrap()["speed"], 3);
        let names = ctx.world.reflected_resources();
        assert!(names.contains(&"Purse") && !names.contains(&"Talk"), "{names:?}");

        let list = component_list(&ctx.world);
        let all = list["resources"].as_array().unwrap();
        let purse = all.iter().find(|r| r["name"] == "Purse").expect("it is listed");
        let coins = &purse["schema"]["properties"]["coins"];
        assert_eq!(coins["description"], "The round yellow ones.");
        assert!(purse.to_string().contains("What the player has collected."), "{purse}");
    });
}

#[test]
fn a_call_besides_the_derive_changes_nothing() {
    in_game(|ctx| {
        ctx.world.reflect_resource::<Tuning>();
        ctx.world.insert_resource(Tuning { speed: 3 });
        assert!(ctx.world.resource_json("Balance").is_ok());
        assert!(matches!(
            ctx.world.resource_json("Tuning"),
            Err(ReflectError::UnknownResource(_))
        ));
    });
}

#[test]
fn it_goes_back_with_the_game() {
    Game::new("rewind", 1, 1)
        .setup(|ctx: &mut Ctx| {
            ctx.rewind.keep_seconds(1.0);
            ctx.world.insert_resource(Purse { coins: 0 });
            ctx.world.insert_resource(Talk(0));
            ctx.world.insert_resource(Tuning { speed: 0 });
            ctx.world.insert_resource(Heavy(0));
        })
        .sim_system(|ctx: &mut Ctx| {
            if ctx.rewind.is_rewinding() {
                let coins = ctx.world.resource::<Purse>().coins;
                assert!(coins < 10, "{coins}");
                assert_eq!(ctx.world.resource::<Talk>().0, coins);
                assert_eq!(ctx.world.resource::<Tuning>().speed, 10, "`no_snapshot`");
                assert_eq!(
                    ctx.rewind.left_out(),
                    ["derived_resources::Heavy"],
                    "the one not meant to stay"
                );
                return ctx.quit();
            }
            ctx.world.resource_mut::<Purse>().coins += 1;
            ctx.world.resource_mut::<Talk>().0 += 1;
            ctx.world.resource_mut::<Tuning>().speed += 1;
            if ctx.world.resource::<Purse>().coins == 10 {
                ctx.rewind.back(5);
            }
        })
        .run_headless(30);
}

/// What a call says about snapshots goes before the derive.
#[test]
fn a_part_by_hand_replaces_the_whole() {
    in_game(|ctx| {
        ctx.world.insert_resource(Purse { coins: 3 });
        ctx.world
            .snapshot_resource_part::<Purse, u32>(|p| p.coins * 2, |p, twice| p.coins = *twice);
        let mut snapshot = ponko::ecs_core::WorldSnapshot::new();
        ctx.world.save_snapshot(&mut snapshot).unwrap();
        ctx.world.restore_snapshot(&snapshot).unwrap();
        assert_eq!(ctx.world.resource::<Purse>().coins, 6);
    });
}

#[test]
fn two_of_one_name_are_named_and_neither_is_taken() {
    in_game(|ctx| {
        ctx.world.insert_resource(north::Weather(1));
        ctx.world.insert_resource(south::Weather(2));
        let save = ctx.world.save().expect("the rest is saved");
        assert!(save["resources"].get("Weather").is_none());
        let error = ctx.world.resource_json("Weather").expect_err("which?");
        assert!(matches!(&error, ReflectError::ResourceNameClash { types, .. } if types.len() == 2));
        let text = error.to_string();
        for part in ["north::Weather", "south::Weather", "resource(name ="] {
            assert!(text.contains(part), "{part} in {text}");
        }
    });
    assert!(!said("south::Weather").is_empty(), "said after setup");
}

#[test]
fn the_engine_and_a_call_go_before_the_derive() {
    in_game(|ctx| {
        ctx.world.insert_resource(town::Market(1));
        ctx.world.insert_resource(other_crate::Market(2));
        assert_eq!(ctx.world.resource_json("Market").unwrap(), 1);
        ctx.world.reflect_resource::<other_crate::Market>();
        assert_eq!(ctx.world.resource_json("Market").unwrap(), 2);

        ctx.world.insert_resource(LevelLook(9));
        assert_ne!(ctx.world.save().unwrap()["resources"]["LevelLook"], 9);
    });
    assert!(!said("derived_resources::LevelLook").is_empty());
}

#[test]
fn a_save_names_what_it_leaves_out_once() {
    let dir = std::env::temp_dir().join(format!("ponko-left-out-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("rules.json");
    std::fs::write(&file, r#"{"speed": 2}"#).unwrap();
    in_game(move |ctx| {
        ctx.world.insert_resource(Forgotten);
        ctx.world.insert_resource(Plain);
        ctx.world.insert_resource(Of(1u32));
        ctx.world.insert_resource(Purse::default());
        ctx.world.insert_resource(Talk(1));
        ctx.assets
            .load_resource::<FromFile>(&mut ctx.world, file.to_str().unwrap());
        ctx.world.save().expect("saves");
        ctx.world.save().expect("saves");
    });
    let _ = std::fs::remove_dir_all(dir);
    let said = said("`Forgotten`");
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!((said[0].level, said[0].count), (Level::Warn, 1));
    let text = &said[0].text;
    for part in [
        "`Forgotten` (derive Serialize and Deserialize for it too)",
        "`Plain` (derive Resource, Serialize and Deserialize for it)",
        "`Of<u32>` (call `ctx.world.reflect_resource::<Of<u32>>()` in setup)",
        "no_reflect",
    ] {
        assert!(text.contains(part), "{part} in {text}");
    }
    for part in ["Purse", "Talk", "FromFile"] {
        assert!(!text.contains(part), "{part} in {text}");
    }
}
