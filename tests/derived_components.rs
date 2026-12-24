//! Components that reflect themselves (`#[derive(Component, Serialize,
//! Deserialize)]`), and what saves say about the others.

use ponko::prelude::*;
use ponko::reflect::ReflectError;
use serde::{Deserialize, Serialize};

#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Health(f32);

#[derive(Component, Clone)]
struct PathCache(#[allow(dead_code)] Vec<Vec2>);

#[derive(Component, Serialize, Deserialize, Clone)]
#[component(no_reflect)]
struct Secret(u32);

#[derive(Component, Serialize, Deserialize, Clone)]
#[component(name = "HitPoints")]
struct Renamed(u32);

#[derive(Component, Serialize, Deserialize, Clone)]
struct Slot<T>(T);

mod dungeon {
    #[derive(super::Component, serde::Serialize, serde::Deserialize, Clone)]
    pub struct Door(pub u32);
}
mod shop {
    #[derive(super::Component, serde::Serialize, serde::Deserialize, Clone)]
    pub struct Door(pub u32);
}

/// Runs `test` in the setup of a game.
fn in_game(test: impl FnOnce(&mut Ctx) + 'static) {
    Game::new("derived", 1, 1).run_headless_with(1, test);
}

#[test]
fn a_component_with_serde_derives_is_saved_without_a_call() {
    in_game(|ctx| {
        ctx.world
            .spawn((Health(3.0), PathCache(Vec::new()), Secret(1), Renamed(7), Slot(2u32)));
        let save = ctx.world.save().expect("saves");
        assert_eq!(
            save["entities"][0]["components"],
            json!({ "Health": 3.0, "HitPoints": 7 })
        );
        assert_eq!(
            save["not_saved"],
            json!({ "PathCache": 1, "Secret": 1, "Slot<u32>": 1 })
        );

        // Loads into a world that never had one.
        in_game(move |ctx| {
            ctx.world.load(&save).expect("loads");
            assert_eq!(ctx.world.query::<&Health>().iter().next(), Some(&Health(3.0)));
            let e = ctx.world.spawn_json(json!({ "Health": 5.0 })).expect("spawns by name");
            assert_eq!(ctx.world.get::<Health>(e), Some(&Health(5.0)));
        });

        ctx.world.reflect::<Slot<u32>>();
        assert_eq!(ctx.world.save().unwrap()["entities"][0]["components"]["Slot<u32>"], 2);
    });
}

#[test]
fn two_components_of_one_name_are_an_error_that_names_both() {
    in_game(|ctx| {
        let e = ctx.world.spawn((shop::Door(4),));
        let error = ctx.world.save().expect_err("which Door?");
        assert_eq!(ctx.world.get_json(e, "Door"), Err(error.clone()));
        assert!(matches!(&error, ReflectError::NameClash { name, types } if name == "Door" && types.len() == 2));
        let text = error.to_string();
        for part in ["dungeon::Door", "shop::Door", "component(name =", "reflect_as"] {
            assert!(text.contains(part), "{part} in {text}");
        }

        ctx.world.reflect_as::<shop::Door>("ShopDoor");
        let other = ctx.world.spawn((dungeon::Door(5),));
        assert_eq!(ctx.world.get_json(e, "ShopDoor").unwrap(), 4);
        assert_eq!(ctx.world.get_json(other, "Door").unwrap(), 5);
        ctx.world.save().expect("both have a name now");
    });
}
