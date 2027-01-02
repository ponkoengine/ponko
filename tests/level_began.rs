//! `LevelBegan` and `Game::on_level`: once for each level, whichever way it
//! came, and before any system sees the level.
mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::reload::{FRAME, edit};
use ponko::assets::MemorySource;
use ponko::prelude::*;
use ponko::tilemap::LevelOptions;
use serde::{Deserialize, Serialize};

#[derive(Component, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Coin {
    worth: u32,
}

/// What `on_level` puts on every coin.
#[derive(Component)]
struct Shines;

/// The levels that began: as `on_level` and as a system reading the event
/// were told.
#[derive(Default)]
struct Told {
    ready: Vec<(String, bool, LevelWhy)>,
    read: Vec<(String, bool, LevelWhy)>,
}

fn level(worth: u32) -> String {
    format!(
        r#"{{ "format": "ponko-world", "version": 1, "resources": {{}}, "entities": [
        {{ "entity": 1, "components": {{ "Transform2D": {{ "position": [0, 0] }}, "Coin": {{ "worth": {worth} }} }} }} ] }}"#
    )
}

const MAP: &str = r#"<map version="1.10" orientation="orthogonal" width="1" height="1" tilewidth="16" tileheight="16">
 <objectgroup id="1" name="Objects"><object id="1" type="Coin" x="10" y="10"><point/></object></objectgroup>
</map>"#;

fn said(level: &LevelBegan) -> (String, bool, LevelWhy) {
    (level.path.clone(), level.root.is_some(), level.why)
}

fn shine(ctx: &mut Ctx, level: &LevelBegan) {
    ctx.world.resource_mut::<Told>().ready.push(said(level));
    for coin in ctx.world.query::<Entity>().filter::<With<Coin>>().iter() {
        ctx.commands.insert(coin, Shines);
    }
}

/// Every coin a system sees shines.
fn look(ctx: &mut Ctx) {
    let mut dull = ctx.world.query::<Entity>().filter::<(With<Coin>, Without<Shines>)>();
    assert_eq!(dull.iter().count(), 0, "a level that isn't ready");
}

fn game() -> Game {
    let files = MemorySource::new("levels")
        .with("one.json", level(1))
        .with("two.json", level(2))
        .with("room.tmx", MAP);
    Game::new("levels", 1, 1)
        .level_class("Coin", |e, _| {
            e.insert(Coin { worth: 5 });
        })
        .on_level(shine)
        .setup(move |ctx| {
            ctx.assets.add_source(files);
            ctx.world.reflect::<Coin>();
            ctx.world.insert_resource(Told::default());
        })
        .sim_system(look)
}

/// Runs `step` in the third tick, and gives what was told from then on.
fn told(game: Game, mut step: impl FnMut(&mut Ctx) + 'static) -> Vec<(String, bool, LevelWhy)> {
    let world = game
        .sim_system(move |ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 2 {
                *ctx.world.resource_mut::<Told>() = Told::default();
                step(ctx);
            }
        })
        .sim_system(look)
        .sim_system(|ctx: &mut Ctx| {
            for level in ctx.events.read::<LevelBegan>() {
                ctx.world.resource_mut::<Told>().read.push(said(level));
            }
        })
        .run_headless(8);
    let told = world.resource::<Told>();
    assert_eq!(told.ready, told.read, "the work and the event say the same");
    told.ready.clone()
}

fn began(path: &str, root: bool, why: LevelWhy) -> (String, bool, LevelWhy) {
    (path.into(), root, why)
}

#[test]
fn a_loaded_level_begins_once() {
    let told = told(game(), |ctx| ctx.load_scene("one.json").unwrap());
    assert_eq!(told, [began("one.json", false, LevelWhy::Loaded)]);
}

#[test]
fn an_entered_level_begins_and_begins_again_when_the_player_comes_back() {
    let told = told(game(), |ctx| {
        let go = |ctx: &mut Ctx, path| ctx.go_to_level(path, LevelOptions::default()).unwrap();
        go(ctx, "one.json");
        ctx.later.run(move |ctx| {
            go(ctx, "two.json");
            ctx.later.run(move |ctx| go(ctx, "one.json"));
        });
    });
    assert_eq!(
        told,
        [
            began("one.json", true, LevelWhy::Entered),
            began("two.json", true, LevelWhy::Entered),
            began("one.json", true, LevelWhy::CameBack),
        ]
    );
}

#[test]
fn rooms_entered_beside_each_other_begin_each() {
    let told = told(game(), |ctx| {
        let room = ctx
            .enter_level("room.tmx", Vec2::ZERO, LevelOptions::default())
            .unwrap();
        ctx.enter_level("one.json", Vec2::ZERO, LevelOptions::default())
            .unwrap();
        // Open already.
        ctx.enter_level("room.tmx", Vec2::ZERO, LevelOptions::default())
            .unwrap();
        ctx.later.run(move |ctx| {
            assert!(ctx.leave_level(room));
            ctx.enter_level("room.tmx", Vec2::ZERO, LevelOptions::default())
                .unwrap();
        });
    });
    assert_eq!(
        told,
        [
            began("room.tmx", true, LevelWhy::Entered),
            began("one.json", true, LevelWhy::Entered),
            began("room.tmx", true, LevelWhy::CameBack),
        ]
    );
}

#[test]
fn the_levels_of_a_save_begin() {
    let dir = std::env::temp_dir().join(format!("ponko-level-began-{}", std::process::id()));
    let went = told(game().data_dir(&dir), |ctx| {
        ctx.go_to_level("one.json", LevelOptions::default()).unwrap();
        ctx.save_world("slot").unwrap();
        ctx.later.run(|ctx| ctx.load_world("slot").unwrap());
    });
    assert_eq!(
        went,
        [
            began("one.json", true, LevelWhy::Entered),
            began("one.json", true, LevelWhy::FromSave),
        ]
    );
    let without = told(game().data_dir(&dir), |ctx| {
        ctx.save_world("other").unwrap();
        ctx.load_world("other").unwrap();
    });
    assert_eq!(without, [began("", false, LevelWhy::FromSave)]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_level_that_is_saved_while_the_game_runs_begins_again() {
    for entered in [false, true] {
        let file = std::env::temp_dir().join(format!("ponko-level-began-{}-{entered}.json", std::process::id()));
        std::fs::write(&file, level(1)).unwrap();
        let path = file.to_str().unwrap().replace('\\', "/");
        let (name, on_disk) = (path.clone(), file.clone());
        let game = game()
            .hot_reload(true)
            .headless_frame_duration(FRAME)
            .setup(move |ctx: &mut Ctx| match entered {
                true => ctx.go_to_level(&name, LevelOptions::default()).unwrap(),
                false => ctx.load_scene(&name).unwrap(),
            });
        let told = told(game, move |_| {
            edit(&on_disk, || std::fs::write(&on_disk, level(7)).unwrap())
        });
        assert_eq!(told, [began(&path, entered, LevelWhy::Reloaded)]);
        std::fs::remove_file(file).unwrap();
    }
}

#[test]
fn a_level_of_a_setup_waits_for_the_other_setups() {
    struct Glitter(u32);
    let order = Rc::new(RefCell::new(Vec::new()));
    let (first, second) = (order.clone(), order.clone());
    game()
        .setup(|ctx| ctx.load_scene("one.json").unwrap())
        .on_level(move |ctx, _| first.borrow_mut().push(ctx.world.resource::<Glitter>().0))
        .on_level(move |_, _| second.borrow_mut().push(0))
        .setup(|ctx| ctx.world.insert_resource(Glitter(3)))
        .run_headless(3);
    assert_eq!(*order.borrow(), [3, 0], "once, in the order registered");
}

#[test]
fn a_level_that_sends_the_player_on_is_left_out_from_there() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    game()
        .on_level(|ctx, level| {
            if level.path == "one.json" {
                ctx.load_scene("two.json").unwrap();
            }
        })
        .on_level(move |_, level| log.borrow_mut().push(level.path.clone()))
        .run_headless_with(3, |ctx| ctx.load_scene("one.json").unwrap());
    assert_eq!(*seen.borrow(), ["two.json"]);
}
