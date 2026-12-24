//! Levels that remember what happened in them (`Ctx::enter_level`,
//! `Ctx::leave_level`): Tiled maps, LDtk levels and glTF files left and
//! entered again, and saved while one is open.

use ponko::assets::MemorySource;
use ponko::d2::Transform;
use ponko::prelude::*;
use ponko::tilemap::{LevelObject, LevelOptions, LevelRoot, LevelTile};
use serde::{Deserialize, Serialize};

#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Chest {
    open: bool,
    holds: String,
    /// Who opened it.
    by: Option<Entity>,
}

/// Not saved: what the class makes of the object.
#[derive(Component)]
struct Coin;

#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Bat {
    hp: i32,
}

/// Something in the save that names an entity in the level.
#[derive(Serialize, Deserialize, Debug, PartialEq, Clone, Copy)]
struct Here {
    room: Entity,
    chest: Entity,
}

const ROOM: &str = r#"<map version="1.10" orientation="orthogonal" width="4" height="4" tilewidth="16" tileheight="16">
 <tileset firstgid="1" name="t" tilewidth="16" tileheight="16" tilecount="8" columns="4"><image source="tiles.png" width="64" height="32"/></tileset>
 <layer id="1" name="Ground" width="4" height="4"><data encoding="csv">1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1</data></layer>
 <objectgroup id="2" name="Objects">
  <object id="1" type="Coin" x="10" y="10"><point/></object>
  <object id="2" type="Coin" x="20" y="10"><point/></object>
  <object id="3" type="Chest" x="30" y="10"><point/></object>
  <object id="4" type="Bat" x="40" y="10"><point/></object>
  <object id="5" type="Cart" x="50" y="10"><point/></object>
 </objectgroup>
</map>"#;

const CART: &str = r#"{ "format": "ponko-prefab", "version": 2, "entities": [
  { "entity": 1, "components": { "Transform2D": { "position": [0, 0] } } },
  { "entity": 2, "components": { "Transform2D": { "position": [-4, 3] } } },
  { "entity": 3, "components": { "Transform2D": { "position": [4, 3] } } } ] }"#;

fn game() -> Game {
    let tiles = include_bytes!("fixtures/tilemaps/tiles.png").to_vec();
    let ldtk = include_bytes!("fixtures/tilemaps/world.ldtk").to_vec();
    let source = MemorySource::new("rooms")
        .with("rooms/crypt.tmx", ROOM)
        .with("rooms/hall.tmx", ROOM)
        .with("rooms/tiles.png", tiles.clone())
        .with("tiles.png", tiles)
        .with("world.ldtk", ldtk)
        .with("cart.json", CART);
    Game::new("rooms", 1, 1)
        .level_class("Coin", |e, _| {
            e.insert(Coin);
        })
        .level_class("Chest", |e, _| {
            e.insert(Chest {
                open: false,
                holds: "key".into(),
                by: None,
            });
        })
        .level_class("Bat", |e, _| {
            e.insert(Bat { hp: 3 });
        })
        .setup(move |ctx| {
            ctx.assets.add_source(source.clone());
            ctx.world.reflect_resource::<Here>();
        })
}

fn options() -> LevelOptions {
    LevelOptions::default().prefab("Cart", "cart.json")
}

fn enter(ctx: &mut Ctx, path: &str) -> Entity {
    ctx.enter_level(path, Vec2::ZERO, options()).unwrap()
}

fn object(ctx: &mut Ctx, id: u64) -> Option<Entity> {
    let mut q = ctx.world.query::<(Entity, &LevelObject)>();
    let found: Vec<Entity> = q.iter().filter(|(_, o)| o.id == id).map(|(e, _)| e).collect();
    assert!(found.len() < 2, "object {id} is there {} times", found.len());
    found.first().copied()
}

fn at(ctx: &Ctx, e: Entity) -> Vec2 {
    ctx.world.get::<Transform>(e).unwrap().position
}

/// Takes a coin, opens the chest, hits the bat, pushes the cart, breaks a
/// wheel, digs a hole and drops a coin of the game's own.
fn play(ctx: &mut Ctx, room: Entity) {
    let hero = ctx.world.spawn((Transform::at(vec2(1.0, 1.0)),));
    let [coin, chest, bat, cart] = [1, 3, 4, 5].map(|id| object(ctx, id).unwrap());
    ctx.world.despawn(coin);
    let c = ctx.world.get_mut::<Chest>(chest).unwrap();
    (c.open, c.by) = (true, Some(hero));
    ctx.world.get_mut::<Bat>(bat).unwrap().hp = 1;
    ctx.world.get_mut::<Transform>(cart).unwrap().position.x = 99.0;
    let wheel = ctx.world.get::<PrefabParts>(cart).unwrap().0[1];
    ctx.world.despawn(wheel);
    let ground = ctx.level_layer(room, "Ground").unwrap();
    assert!(ctx.set_level_tile(room, ground, ivec2(2, 3), None));
    ctx.world
        .spawn((Transform::at(vec2(7.0, 8.0)), Bat { hp: 9 }, BelongsToLevel(room)));
}

/// The room is as [`play`] left it.
fn check(ctx: &mut Ctx, room: Entity) {
    assert_eq!(object(ctx, 1), None, "the coin that was taken");
    assert!(object(ctx, 2).is_some(), "the other coin");
    assert_eq!(ctx.world.query::<&Coin>().count(), 1);
    let chest = object(ctx, 3).unwrap();
    let c = ctx.world.get::<Chest>(chest).unwrap().clone();
    assert!(c.open && c.holds == "key");
    assert!(
        ctx.world.is_alive(c.by.unwrap()),
        "the hero is outside the level and stays"
    );
    let mut bats: Vec<i32> = ctx.world.query::<&Bat>().iter().map(|b| b.hp).collect();
    bats.sort_unstable();
    assert_eq!(bats, [1, 9], "the one that was hit, and the one that was dropped");
    let cart = object(ctx, 5).unwrap();
    assert_eq!(at(ctx, cart).x, 99.0);
    let wheels = ctx.world.get::<PrefabParts>(cart).unwrap().0.clone();
    let there: Vec<bool> = wheels.iter().map(|&w| ctx.world.is_alive(w)).collect();
    assert_eq!(there, [true, false], "the wheel that broke");
    let ground = ctx.level_layer(room, "Ground").unwrap();
    assert_eq!(ctx.level_tile(room, ground, ivec2(2, 3)), None, "the hole");
    assert_eq!(ctx.level_tile(room, ground, ivec2(1, 3)), Some(LevelTile::new(0, 0)));
}

#[test]
fn a_room_is_as_it_was_left() {
    game().run_headless_with(0, |ctx| {
        let crypt = enter(ctx, "rooms/crypt.tmx");
        play(ctx, crypt);
        assert!(ctx.leave_level(crypt));
        assert_eq!(ctx.world.query::<&Bat>().count(), 0, "all of it goes, the dropped too");
        assert_eq!(ctx.world.query::<&Transform>().count(), 1, "but for the hero");
        let hall = enter(ctx, "rooms/hall.tmx");
        assert!(object(ctx, 1).is_some(), "another room is another room");
        assert!(ctx.leave_level(hall));

        let crypt = enter(ctx, "rooms/crypt.tmx");
        check(ctx, crypt);
        // And again, with nothing done.
        ctx.leave_level(crypt);
        let crypt = enter(ctx, "rooms/crypt.tmx");
        check(ctx, crypt);
        assert_eq!(enter(ctx, "rooms/crypt.tmx"), crypt, "it is open already");
        assert!(ctx.despawn_level(crypt));

        assert!(ctx.level_memory().forget("rooms/crypt.tmx"));
        enter(ctx, "rooms/crypt.tmx");
        assert!(object(ctx, 1).is_some(), "it starts over");
    });
}

#[test]
fn a_save_has_the_open_room_and_the_others() {
    let dir = std::env::temp_dir().join(format!("ponko-test-level-memory-{}", std::process::id()));
    let play_and_save = |ctx: &mut Ctx, back: bool| {
        let crypt = enter(ctx, "rooms/crypt.tmx");
        play(ctx, crypt);
        let chest = object(ctx, 3).unwrap();
        ctx.world.insert_resource(Here { room: crypt, chest });
        if back {
            ctx.leave_level(crypt);
            enter(ctx, "rooms/hall.tmx");
        }
        ctx.save_world("slot").unwrap();
    };
    for elsewhere in [false, true] {
        game()
            .data_dir(&dir)
            .run_headless_with(0, |ctx| play_and_save(ctx, elsewhere));
        // The game was quit: nothing is known but the save.
        game().data_dir(&dir).run_headless_with(0, |ctx| {
            ctx.load_world("slot").unwrap();
            if elsewhere {
                assert_eq!(ctx.world.query::<&LevelRoot>().count(), 1);
                let hall = ctx.entered_level("rooms/hall.tmx").expect("open again");
                assert!(object(ctx, 1).is_some());
                ctx.leave_level(hall);
                enter(ctx, "rooms/crypt.tmx");
            }
            let crypt = ctx.entered_level("rooms/crypt.tmx").expect("open again");
            check(ctx, crypt);
            if !elsewhere {
                let here = *ctx.world.resource::<Here>();
                assert_eq!(here.room, crypt, "what names the room still does");
                assert_eq!(Some(here.chest), object(ctx, 3));
            }
        });
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_class_can_come_back_and_things_can_be_carried_out() {
    game().run_headless_with(0, |ctx| {
        let path = "rooms/crypt.tmx";
        let options = || options().forgets("Bat").remembers_only_gone("Chest");
        let crypt = ctx.enter_level(path, Vec2::ZERO, options()).unwrap();
        play(ctx, crypt);
        let (bat, cart) = (object(ctx, 4).unwrap(), object(ctx, 5).unwrap());
        ctx.world.despawn(bat);
        ctx.world.remove::<BelongsToLevel>(cart);
        ctx.leave_level(crypt);
        assert!(ctx.world.is_alive(cart), "carried out");

        // At another place this time.
        let crypt = ctx.enter_level(path, vec2(100.0, 0.0), options()).unwrap();
        let bat = object(ctx, 4).expect("bats come back");
        assert_eq!(ctx.world.get::<Bat>(bat).unwrap().hp, 3);
        assert_eq!(object(ctx, 5), Some(cart), "one cart, the one outside");
        let chest = object(ctx, 3).unwrap();
        assert!(!ctx.world.get::<Chest>(chest).unwrap().open, "only whether it is gone");
        let mut q = ctx.world.query::<(&Transform, &Bat)>();
        let dropped = q.iter().find(|(_, b)| b.hp == 9).unwrap().0.position;
        assert_eq!(dropped, vec2(107.0, 8.0), "it moved with the room");
        ctx.leave_level(crypt);
    });
}

#[test]
fn an_ldtk_level_remembers_too() {
    game().run_headless_with(0, |ctx| {
        let level = |ctx: &mut Ctx| ctx.enter_level("world.ldtk", Vec2::ZERO, LevelOptions::default());
        let root = level(ctx).unwrap();
        let mut all: Vec<Entity> = ctx
            .world
            .query::<(Entity, &LevelObject)>()
            .iter()
            .map(|(e, _)| e)
            .collect();
        all.sort_unstable_by_key(|e| e.to_bits());
        let (first, last) = (all[0], *all.last().unwrap());
        assert_ne!(first, last);
        ctx.world.despawn(first);
        ctx.world.get_mut::<Transform>(last).unwrap().position = vec2(3.0, 4.0);
        assert!(ctx.leave_level(root));
        level(ctx).unwrap();
        let now: Vec<Vec2> = ctx
            .world
            .query::<(&Transform, &LevelObject)>()
            .iter()
            .map(|(t, _)| t.position)
            .collect();
        assert_eq!(now.len(), all.len() - 1);
        assert!(now.contains(&vec2(3.0, 4.0)));
    });
}

#[cfg(feature = "3d")]
#[test]
fn a_gltf_level_remembers_too() {
    use ponko::d3;
    const YARD: &str = r#"{ "asset": { "version": "2.0" }, "scene": 0, "scenes": [ { "nodes": [0, 1, 2] } ], "nodes": [
      { "name": "Coin", "extras": { "ponko:Bat": { "hp": 1 } } },
      { "name": "Chest", "translation": [1, 0, 0], "extras": { "ponko:Chest": { "open": false, "holds": "key", "by": null } } },
      { "name": "Crate", "translation": [2, 0, 0], "extras": { "ponko:prefab": "crate.json" } } ] }"#;
    const CRATE: &str = r#"{ "format": "ponko-prefab", "version": 1, "components": { "Bat": { "hp": 5 } } }"#;
    let dir = std::env::temp_dir().join(format!("ponko-test-level-memory-3d-{}", std::process::id()));
    let game = || {
        let files = MemorySource::new("yard")
            .with("yard.gltf", YARD)
            .with("crate.json", CRATE);
        game().data_dir(&dir).setup(move |ctx| {
            ctx.assets.add_source(files.clone());
            ctx.world.reflect::<Bat>();
            ctx.world.reflect::<Chest>();
        })
    };
    let node = |ctx: &Ctx, root: Entity, name: &str| ctx.world.get::<d3::GltfRoot>(root).unwrap().entity(name);
    let check = move |ctx: &mut Ctx, root: Entity| {
        let alive = |ctx: &Ctx, name: &str| node(ctx, root, name).is_some_and(|e| ctx.world.is_alive(e));
        assert!(!alive(ctx, "Coin"));
        let chest = node(ctx, root, "Chest").unwrap();
        assert!(ctx.world.get::<Chest>(chest).unwrap().open);
        let crate_ = node(ctx, root, "Crate").unwrap();
        assert_eq!(ctx.world.get::<Bat>(crate_), Some(&Bat { hp: 2 }));
        assert_eq!(
            ctx.world.get::<d3::Transform>(crate_).unwrap().position,
            vec3(2.0, 0.0, 7.0)
        );
        assert_eq!(ctx.world.query::<&Bat>().count(), 1);
    };
    let enter = |ctx: &mut Ctx| {
        ctx.enter_level("yard.gltf", Vec3::ZERO, LevelOptions::default())
            .unwrap()
    };
    game().run_headless_with(0, |ctx| {
        let root = enter(ctx);
        let [coin, chest, crate_] = ["Coin", "Chest", "Crate"].map(|n| node(ctx, root, n).unwrap());
        ctx.world.despawn(coin);
        ctx.world.get_mut::<Chest>(chest).unwrap().open = true;
        ctx.world.get_mut::<Bat>(crate_).unwrap().hp = 2;
        ctx.world.get_mut::<d3::Transform>(crate_).unwrap().position.z = 7.0;
        ctx.save_world("open").unwrap();
        assert!(ctx.leave_level(root));
        assert_eq!(ctx.world.query::<&Bat>().count(), 0);
        ctx.save_world("left").unwrap();
        let root = enter(ctx);
        check(ctx, root);
    });
    game().run_headless_with(0, |ctx| {
        ctx.load_world("open").unwrap();
        let root = ctx.entered_level("yard.gltf").expect("open again");
        check(ctx, root);
        ctx.load_world("left").unwrap();
        let root = enter(ctx);
        check(ctx, root);
    });
    let _ = std::fs::remove_dir_all(dir);
}

/// Two level files that lead to each other, each with a chest.
fn two_levels() -> Game {
    let file = |fog: f32| {
        serde_json::json!({ "format": "ponko-world", "version": 1,
            "resources": { "LevelLook": { "picture": { "vignette": fog } } },
            "entities": [
                { "entity": 4, "components": { "Transform2D": { "position": [10.0, 0.0] },
                  "Chest": { "open": false, "holds": "key", "by": null } } },
                { "entity": 7, "components": { "Transform2D": {}, "Bat": { "hp": 3 } } },
            ] })
    };
    let source = MemorySource::new("levels")
        .with("village.json", file(0.1).to_string())
        .with("crypt.json", file(0.6).to_string());
    Game::new("levels", 1, 1).setup(move |ctx| {
        ctx.assets.add_source(source.clone());
        ctx.world.reflect::<Chest>();
        ctx.world.reflect::<Bat>();
    })
}

fn go(ctx: &mut Ctx, path: &str) {
    ctx.go_to_level(path, LevelOptions::default()).unwrap();
}

fn chest(ctx: &mut Ctx) -> (bool, f32) {
    let q = ctx.world.query::<(&Chest, &Transform)>().single();
    let (chest, t) = q.expect("one level at a time");
    (chest.open, t.position.x)
}

fn vignette(ctx: &Ctx) -> Option<f32> {
    ctx.world
        .get_resource::<ponko::look::LevelLook>()
        .and_then(|look| look.picture.vignette)
}

#[test]
fn a_level_one_comes_back_to_is_as_it_was_left() {
    let dir = std::env::temp_dir().join(format!("ponko-test-go-to-level-{}", std::process::id()));
    two_levels().data_dir(&dir).run_headless_with(0, |ctx| {
        go(ctx, "village.json");
        for (chest, t) in ctx.world.query::<(&mut Chest, &mut Transform)>().iter() {
            chest.open = true;
            t.position.x = 44.0;
        }
        let bat = ctx.world.query::<Entity>().filter::<With<Bat>>().single().unwrap();
        ctx.world.despawn(bat);
        ctx.world.spawn((Bat { hp: 9 },)); // of no level: gone with the world

        go(ctx, "crypt.json");
        assert_eq!(chest(ctx), (false, 10.0));
        assert_eq!(ctx.world.query::<&Bat>().single().unwrap().hp, 3);
        assert_eq!(vignette(ctx), Some(0.6), "each level brings its look");

        go(ctx, "village.json");
        assert_eq!(chest(ctx), (true, 44.0));
        assert_eq!(ctx.world.query::<&Bat>().count(), 0);
        assert_eq!(vignette(ctx), Some(0.1));

        // A save has both levels, and which one is open.
        ctx.save_world("village").unwrap();
        go(ctx, "crypt.json");
        ctx.load_world("village").unwrap();
        assert_eq!(chest(ctx), (true, 44.0));
        assert_eq!(vignette(ctx), Some(0.1));
        go(ctx, "crypt.json");
        assert_eq!(chest(ctx), (false, 10.0));

        assert!(ctx.go_to_level("nowhere.json", LevelOptions::default()).is_err());
        assert_eq!(chest(ctx), (false, 10.0), "the world stays");

        // A new game, also from the middle of the first level.
        go(ctx, "village.json");
        ctx.forget_levels();
        go(ctx, "village.json");
        assert_eq!(chest(ctx), (false, 10.0));
        assert_eq!(ctx.world.query::<&Bat>().count(), 1);
    });
    let _ = std::fs::remove_dir_all(&dir);
}
