//! Cookbook, "Levels and objects": loading a level, spawning a prefab,
//! attaching one entity to another and drawing debug shapes. Every recipe
//! between `ANCHOR` lines is what `book/src/cookbook/world.md` shows, and each
//! test runs it headless for a few ticks and checks that it did its job.
#![allow(clippy::type_complexity)]

use ponko::actions::InputEvent;
use ponko::assets::AssetGroup;
use ponko::d2::*;
use ponko::fog::{FogLook, FogOfWar, FogPicture, Team};
use ponko::prelude::*;
use ponko::scenario::InputScenario;
use ponko::tilemap::{LevelObject, LevelOptions};
use serde::{Deserialize, Serialize};

// ANCHOR: load_level
#[derive(Component, Serialize, Deserialize)]
struct Hero;

#[derive(Component)]
struct Coin {
    value: i64,
}

/// Says what the objects of a Tiled map become, by their class: the "Spawn"
/// object is where the hero starts, each "Coin" object is a coin.
fn level_objects(game: Game) -> Game {
    game.level_class("Spawn", |e, _| {
        e.insert(Hero);
    })
    .level_class("Coin", |e, object| {
        let value = object.properties.i64("value").unwrap_or(1);
        e.insert(Coin { value });
    })
}

fn load_level(ctx: &mut Ctx) -> Result<Entity, Error> {
    // Tiles, colliders and objects. Keep the entity:
    // `ctx.despawn_level(level)` removes it all again.
    ctx.spawn_level("tutorial_2d/cove.tmx", Vec2::ZERO)
}
// ANCHOR_END: load_level

#[test]
fn the_level_puts_the_hero_at_its_spawn_object_and_a_coin_at_each_coin_object() {
    let mut world = level_objects(Game::new("level", 800, 600))
        .setup(|ctx| {
            let level = load_level(ctx).expect("the level loads");
            ctx.world.insert_resource(level);
        })
        .run_headless(2);
    let hero = world
        .query::<(&Hero, &Transform)>()
        .iter()
        .map(|(_, t)| t.position)
        .collect::<Vec<_>>();
    assert_eq!(hero.len(), 1);
    assert_eq!(hero[0], vec2(40.0, 180.0), "the Spawn object of cove.tmx");
    let mut coins = world.query::<&Coin>();
    assert_eq!(coins.iter().map(|c| c.value).sum::<i64>(), 12, "one per Coin object");
}

#[test]
fn removing_the_level_removes_what_it_spawned_so_a_restart_can_load_it_again() {
    let mut world = Game::new("level", 800, 600)
        .setup(|ctx| {
            let level = load_level(ctx).unwrap();
            let objects = ctx.world.query::<&LevelObject>().count();
            assert!(objects > 0);
            assert!(ctx.despawn_level(level));
            assert_eq!(
                ctx.world.query::<&LevelObject>().count(),
                0,
                "the level's own entities are gone"
            );
            load_level(ctx).unwrap();
        })
        .run_headless(1);
    assert!(world.query::<&LevelObject>().count() > 0, "loaded again");
}

// ANCHOR: rooms
/// A door leads to the room its property "to" names.
#[derive(Component)]
struct Door {
    to: String,
}

#[derive(Component, Serialize, Deserialize)]
struct Chest {
    open: bool,
}

/// The room the hero is in: part of saves.
#[derive(Serialize, Deserialize)]
struct Room(Entity);

fn rooms(game: Game) -> Game {
    level_objects(game) // the coins of the recipe above
        .level_class("Door", |e, object| {
            e.insert(Door { to: object.text("to") });
        })
        .level_class("Chest", |e, _| {
            e.insert(Chest { open: false });
        })
        .setup(|ctx| {
            ctx.world.reflect_resource::<Room>();
            ctx.world.spawn((Hero, Transform::at(vec2(48.0, 96.0))));
            go_to(ctx, "rooms/hall.tmx").expect("the first room");
        })
        .sim_system(use_doors)
}

/// Leaves the room as it is, and comes into the other as it was left.
fn go_to(ctx: &mut Ctx, path: &str) -> Result<(), Error> {
    if let Some(Room(here)) = ctx.world.remove_resource::<Room>() {
        ctx.leave_level(here);
    }
    let options = LevelOptions::default().forgets("Bat"); // the bats are back each time
    let room = ctx.enter_level(path, Vec2::ZERO, options)?;
    ctx.world.insert_resource(Room(room));
    Ok(())
}

/// E at a door goes through it. The hero comes out of the door that leads back.
fn use_doors(ctx: &mut Ctx) {
    if !ctx.input.key_pressed(Key::E) {
        return;
    }
    let from = ctx
        .level_name(ctx.world.resource::<Room>().0)
        .unwrap_or_default()
        .to_string();
    let mut heroes = ctx.world.query::<(&Hero, &Transform)>();
    let Some(hero) = heroes.iter().next().map(|(_, t)| t.position) else {
        return;
    };
    let mut doors = ctx.world.query::<(&Door, &Transform)>();
    let near = doors.iter().find(|(_, t)| t.position.distance(hero) < 24.0);
    let Some(to) = near.map(|(door, _)| door.to.clone()) else {
        return;
    };
    go_to(ctx, &to).unwrap_or_else(|e| panic!("the door to {to}: {e}"));
    let mut doors = ctx.world.query::<(&Door, &Transform)>();
    let back = doors.iter().find(|(door, _)| door.to == from).map(|(_, t)| t.position);
    ctx.world.query::<(&Hero, &mut Transform)>().for_each(|(_, t)| {
        t.position = back.unwrap_or(t.position);
    });
}
// ANCHOR_END: rooms

#[derive(Component)]
struct Bat;

/// What is in the room the hero is in: its path, the coins, the bats, and
/// whether the chest is open.
fn room(ctx: &mut Ctx) -> (String, usize, usize, bool) {
    let root = ctx.world.resource::<Room>().0;
    let path = ctx.level_name(root).unwrap().to_string();
    assert_eq!(ctx.entered_level(&path), Some(root), "the room is the open level");
    let open = ctx.world.query::<&Chest>().iter().map(|c| c.open).collect::<Vec<_>>();
    assert_eq!(open.len(), 1, "one chest, of one room");
    let coins = ctx.world.query::<&Coin>().count();
    (path, coins, ctx.world.query::<&Bat>().count(), open[0])
}

#[test]
fn rooms_are_as_they_were_left_also_in_a_save_and_the_bats_are_back() {
    fn stand_at_the_door(ctx: &mut Ctx) {
        let door = ctx
            .world
            .query::<(&Door, &Transform)>()
            .iter()
            .next()
            .unwrap()
            .1
            .position;
        ctx.world
            .query::<(&Hero, &mut Transform)>()
            .for_each(|(_, t)| t.position = door);
    }
    fn take<T: Component>(ctx: &mut Ctx) {
        let e = ctx.world.query::<(Entity, &T)>().iter().next().unwrap().0;
        ctx.world.despawn(e);
    }
    fn open_the_chest(ctx: &mut Ctx) {
        ctx.world.query::<&mut Chest>().for_each(|c| c.open = true);
    }
    // A storage folder of the test's own, in the system's temp folder.
    let folder = std::env::temp_dir().join(format!("ponko-cookbook-{}-rooms", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut keys = InputScenario::new();
    for tick in [5, 15, 25] {
        keys = keys
            .at(tick, InputEvent::Key(Key::E, true))
            .at(tick + 1, InputEvent::Key(Key::E, false));
    }
    let mut now = 0; // of its own: a load sets the game's clock back
    let mut steps = move |ctx: &mut Ctx| {
        match now {
            2 => {
                assert_eq!(room(ctx), ("rooms/hall.tmx".into(), 2, 0, false));
                take::<Coin>(ctx);
                stand_at_the_door(ctx);
            }
            10 => {
                assert_eq!(room(ctx), ("rooms/crypt.tmx".into(), 0, 1, false));
                take::<Bat>(ctx);
                open_the_chest(ctx);
            }
            20 => {
                assert_eq!(room(ctx), ("rooms/hall.tmx".into(), 1, 0, false), "one coin is taken");
                open_the_chest(ctx);
                ctx.save_world("quick").unwrap();
                take::<Coin>(ctx);
            }
            22 => {
                ctx.load_world("quick").unwrap();
                assert_eq!(room(ctx), ("rooms/hall.tmx".into(), 1, 0, true), "the save's");
            }
            30 => assert_eq!(room(ctx), ("rooms/crypt.tmx".into(), 0, 1, true), "the bat is back"),
            _ => {}
        }
        now += 1;
    };
    rooms(Game::new("rooms", 640, 480).data_dir(&folder))
        .level_class("Bat", |e, _| {
            e.insert(Bat);
        })
        .sim_system(move |ctx: &mut Ctx| steps(ctx))
        .run_headless_scenario(keys.duration(35))
        .1
        .assert_passed();
    let _ = std::fs::remove_dir_all(&folder);
}

// ANCHOR: loading_screen
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum Stage {
    Loading,
    Playing,
}

fn behind_a_loading_screen(game: Game) -> Game {
    game.state(Stage::Loading)
        // The level file and all it names: prefabs, pictures, models, sounds.
        .loading_state(
            Stage::Loading,
            |_| AssetGroup::new("level").scene("levels/cave.json"),
            Stage::Playing,
        )
        .add(Phase::Frame, loading_bar.run_if(in_state(Stage::Loading)))
        .on_enter(Stage::Playing, |ctx: &mut Ctx| {
            // Everything is there: no file is read here.
            ctx.load_scene("levels/cave.json").expect("the level loads");
        })
}

fn loading_bar(ctx: &mut Ctx) {
    let Some(group) = ctx.assets.group("level") else { return };
    let done = ctx.assets.group_progress(group).fraction();
    ctx.gfx.draw_rect(Rect::new(100.0, 280.0, 600.0, 40.0), Color::GRAY);
    ctx.gfx
        .draw_rect(Rect::new(100.0, 280.0, 600.0 * done, 40.0), Color::WHITE);
    if let Some(error) = ctx.assets.group_error(group) {
        ctx.gfx
            .draw_text(&error.to_string(), vec2(100.0, 340.0), 20.0, Color::RED);
    }
}
// ANCHOR_END: loading_screen

#[test]
fn the_level_opens_once_all_of_it_is_loaded() {
    let mut world = behind_a_loading_screen(Game::new("loading", 800, 600))
        // Headless ticks take no time; this gives the workers some to read.
        .sim_system(|_: &mut Ctx| std::thread::sleep(std::time::Duration::from_millis(2)))
        .run_headless(500);
    assert_eq!(world.resource::<ponko::state::State<Stage>>().get(), &Stage::Playing);
    assert_eq!(world.query::<&Sprite>().count(), 2, "the crabs of the level");
}

// ANCHOR: prefab
/// What the prefab file `prefabs/crab.json` says about a crab.
#[derive(Component, Serialize, Deserialize)]
struct Walker {
    speed: f32,
    heading: f32,
}

/// Three crabs from one file, each turned its own way.
fn spawn_crabs(ctx: &mut Ctx) -> Result<(), Error> {
    ctx.world.reflect::<Walker>(); // components in files must be reflected first
    let mut random = ctx.random().stream(1);
    for i in 0..3 {
        let crab = ctx.spawn_prefab("prefabs/crab.json", vec2(100.0 + 80.0 * i as f32, 200.0))?;
        ctx.world.get_mut::<Walker>(crab).unwrap().heading = random.angle(); // this copy only
    }
    Ok(())
}
// ANCHOR_END: prefab

#[test]
fn three_crabs_from_one_prefab_file_share_a_speed_and_differ_in_heading() {
    let mut world = Game::new("prefab", 800, 600).run_headless_with(0, |ctx| spawn_crabs(ctx).unwrap());
    let crabs: Vec<(f32, f32, f32)> = world
        .query::<(&Walker, &Transform)>()
        .iter()
        .map(|(w, t)| (w.speed, w.heading, t.position.x))
        .collect();
    assert_eq!(crabs.len(), 3);
    assert!(crabs.iter().all(|c| c.0 == 50.0), "the file's speed");
    let mut headings: Vec<u32> = crabs.iter().map(|c| c.1.to_bits()).collect();
    headings.dedup();
    assert_eq!(headings.len(), 3, "each its own heading: {crabs:?}");
    let mut xs: Vec<f32> = crabs.iter().map(|c| c.2).collect();
    xs.sort_by(f32::total_cmp);
    assert_eq!(xs, [100.0, 180.0, 260.0]);
}

// ANCHOR: attach
use ponko::attach::Attached;

#[derive(Component)]
struct Sword;

fn give_a_sword(ctx: &mut Ctx, hero: Entity) -> Entity {
    // The sword hangs 14 pixels to the hero's right, and follows wherever the hero goes.
    ctx.world
        .spawn((Sword, Transform::default(), Attached::to(hero).offset(vec2(14.0, 0.0))))
}
// ANCHOR_END: attach

#[test]
fn the_sword_follows_the_hero_and_goes_when_the_hero_does() {
    let mut world = Game::new("sword", 800, 600)
        .setup(|ctx| {
            let hero = ctx.world.spawn((Hero, Transform::at(vec2(100.0, 100.0))));
            give_a_sword(ctx, hero);
        })
        .sim_system(|ctx: &mut Ctx| {
            // The hero walks right one pixel a tick, and is gone at tick 40.
            let hero = ctx.world.query::<(Entity, &Hero)>().iter().next().map(|(e, _)| e);
            if let Some(hero) = hero {
                if ctx.time.sim_tick() < 30 {
                    ctx.world.get_mut::<Transform>(hero).unwrap().position.x += 1.0;
                }
                if ctx.time.sim_tick() == 40 {
                    ctx.world.despawn(hero);
                }
            }
        })
        .run_headless(30);
    let sword = world.query::<(&Sword, &Transform)>().iter().next().unwrap().1.position;
    assert_eq!(
        sword,
        vec2(100.0 + 30.0 + 14.0, 100.0),
        "14 pixels to the right of the hero"
    );
    let mut world = Game::new("sword", 800, 600)
        .setup(|ctx| {
            let hero = ctx.world.spawn((Hero, Transform::at(vec2(100.0, 100.0))));
            give_a_sword(ctx, hero);
            ctx.world.despawn(hero);
        })
        .run_headless(2);
    assert_eq!(world.query::<&Sword>().count(), 0, "no hero, no sword");
}

// ANCHOR: unknown_land
/// 100 by 60 cells of 16 pixels that nobody has seen yet. Once seen, a place
/// stays as it is.
fn unknown_land(ctx: &mut Ctx) {
    ctx.world.insert_resource(FogOfWar::new(uvec2(100, 60), 16.0));
    let stays = FogLook {
        remembered: 1.0,
        saturation: 1.0,
        ..default()
    };
    ctx.world.insert_resource(FogPicture::default().with_look(stays));
}

fn draw_the_map_in(ctx: &mut Ctx) {
    let heroes = ctx
        .world
        .query::<(&Transform, &Hero)>()
        .iter()
        .map(|(t, _)| t.position)
        .collect::<Vec<_>>();
    let fog = ctx.world.resource_mut::<FogOfWar>();
    for at in heroes {
        fog.reveal(Team(0), at, 120.0);
    }
}
// ANCHOR_END: unknown_land

#[test]
fn the_map_fills_in_where_the_hero_has_been_and_stays() {
    let world = Game::new("map", 800, 600)
        .setup(|ctx| {
            unknown_land(ctx);
            ctx.world.spawn((Transform::at(vec2(200.0, 300.0)), Hero));
        })
        .sim_system(|ctx: &mut Ctx| {
            ctx.world
                .query::<(&mut Transform, &Hero)>()
                .for_each(|(t, _)| t.position.x += 20.0);
        })
        .sim_system(draw_the_map_in)
        .run_headless(30);
    let fog = world.resource::<FogOfWar>();
    let known = |x: f32| fog.explored(Team(0), vec2(x, 300.0));
    assert!(known(220.0) && known(800.0) && !known(1200.0));
    assert!(fog.explored_part(Team(0)) < 0.3);
}

// ANCHOR: debug_draw
#[derive(Component)]
struct Watcher {
    sees: Option<Vec2>, // what it is aiming at, if anything
}

/// Shapes last until this system runs again. They only show in debug builds
/// of the engine, so there is nothing to remove for the release.
fn show_what_the_ai_thinks(ctx: &mut Ctx) {
    ctx.world.query::<(&Transform, &Watcher)>().for_each(|(t, watcher)| {
        ctx.debug.circle(t.position, 120.0, Color::YELLOW); // how far it can see
        match watcher.sees {
            Some(target) => ctx.debug.arrow(t.position, target, Color::RED),
            None => ctx.debug.text(t.position, "idle", Color::WHITE),
        };
    });
}
// ANCHOR_END: debug_draw

#[test]
fn the_ai_draws_its_reach_its_target_and_its_mood() {
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = seen.clone();
    Game::new("debug", 800, 600)
        .debug_draw(true)
        .headless_frames(true)
        .setup(|ctx| {
            ctx.world.spawn((
                Transform::at(vec2(100.0, 100.0)),
                Watcher {
                    sees: Some(vec2(200.0, 100.0)),
                },
            ));
            ctx.world
                .spawn((Transform::at(vec2(400.0, 100.0)), Watcher { sees: None }));
        })
        .system(show_what_the_ai_thinks)
        .add(Phase::Draw, move |ctx: &mut Ctx| {
            log.borrow_mut().push(ctx.debug.stats())
        })
        .run_headless_scenario(InputScenario::new().duration(3))
        .1
        .assert_passed();
    let stats = seen.borrow()[1];
    assert_eq!(stats.labels, 1, "one idle watcher");
    assert!(
        stats.lines_2d > 32 * 2,
        "two circles of 32 segments and an arrow: {}",
        stats.lines_2d
    );
}
