//! Level files saved while the game runs: what changed in the file changes in
//! the world, and what the game itself did stays.
mod common;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use common::reload::{FRAME, edit};
use ponko::attach::Attached;
use ponko::prelude::*;
use ponko::tilemap::LevelOptions;
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Component, serde::Serialize, serde::Deserialize)]
struct Coin {
    worth: u32,
    taken: u32,
}

#[derive(Clone, Debug, PartialEq, Component, serde::Serialize, serde::Deserialize)]
struct Opens(Entity);

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Rules {
    gravity: f32,
    lives: u32,
}

/// A folder for the files of one test.
struct Files(PathBuf);

impl Files {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ponko-level-reload-{}-{test}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn name(&self, file: &str) -> String {
        self.0.join(file).to_str().unwrap().replace('\\', "/")
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        if !path.exists() {
            std::fs::write(&path, text).unwrap();
        }
        edit(&path, || std::fs::write(&path, text).unwrap());
    }

    fn level(&self, entities: &[(u64, Value)]) {
        self.level_with(entities, &json!({}));
    }

    fn level_with(&self, entities: &[(u64, Value)], resources: &Value) {
        let entities: Vec<Value> = (entities.iter())
            .map(|(id, components)| match components.get("prefab") {
                Some(_) => {
                    let mut link = components.clone();
                    link["entity"] = (*id).into();
                    link
                }
                None => json!({ "entity": id, "components": components }),
            })
            .collect();
        let level = json!({ "format": "ponko-world", "version": 1, "resources": resources, "entities": entities });
        self.write("level.json", &level.to_string());
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

type Step = Box<dyn FnMut(&mut Ctx)>;

/// Runs `setup`, then one of `steps` in every third frame: what one saves,
/// the next one sees.
fn play(setup: impl FnOnce(&mut Ctx) + 'static, steps: Vec<Step>) {
    let left = Rc::new(RefCell::new(steps.into_iter()));
    let count = left.borrow().len() as u64;
    let after = left.clone();
    Game::new("levels", 1, 1)
        .hot_reload(true)
        .headless_frame_duration(FRAME)
        .sim_system(move |ctx: &mut Ctx| {
            if ctx.time.sim_tick() % 3 == 2
                && let Some(mut step) = left.borrow_mut().next()
            {
                step(ctx);
            }
        })
        .run_headless_with(3 * count + 3, |ctx| {
            ctx.world.reflect::<Coin>();
            ctx.world.reflect::<Opens>();
            ctx.world.reflect_resource::<Rules>();
            setup(ctx);
        });
    assert_eq!(after.borrow().len(), 0, "every step ran");
}

fn at(x: f32) -> Value {
    json!({ "position": [x, 0.0] })
}

fn coin(x: f32, worth: u32) -> Value {
    json!({ "Transform2D": at(x), "Coin": { "worth": worth, "taken": 0 } })
}

/// Where the coins are, and what they are worth.
fn coins(ctx: &Ctx) -> Vec<(f32, u32, u32)> {
    let coins = ctx.world.query_ref::<(&d2::Transform, &Coin)>();
    let mut all: Vec<_> = coins.iter().map(|(t, c)| (t.position.x, c.worth, c.taken)).collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all
}

fn step(f: impl FnMut(&mut Ctx) + 'static) -> Step {
    Box::new(f)
}

fn id(id: u64) -> Entity {
    Entity::from_bits(id)
}

#[test]
fn a_loaded_level_follows_its_file_and_keeps_what_the_game_did() {
    let files = Rc::new(Files::new("loaded"));
    files.level(&[
        (1, coin(10.0, 1)),
        (2, coin(20.0, 1)),
        (3, coin(30.0, 1)),
        (4, coin(40.0, 1)),
    ]);
    let (name, f) = (files.name("level.json"), files.clone());
    let g = files.clone();
    let h = files.clone();
    let mine = Rc::new(RefCell::new(None));
    let (put, got) = (mine.clone(), mine.clone());
    play(
        move |ctx| ctx.load_scene(&name).unwrap(),
        vec![
            step(move |ctx| {
                // The game took one, moved one, and made one that has the id
                // the next of the file will have.
                ctx.world.despawn(id(1));
                ctx.world.get_mut::<d2::Transform>(id(2)).unwrap().position.x = 25.0;
                ctx.world.get_mut::<Coin>(id(2)).unwrap().taken = 7;
                *put.borrow_mut() = Some(ctx.world.spawn((d2::Transform::at(vec2(99.0, 0.0)),)));
                f.level(&[
                    (1, coin(11.0, 2)),
                    (2, coin(21.0, 2)),
                    (3, coin(31.0, 1)),
                    (
                        5,
                        json!({ "Transform2D": at(50.0), "Coin": { "worth": 5, "taken": 0 }, "Opens": 3 }),
                    ),
                ]);
            }),
            step(move |ctx| {
                assert_eq!(coins(ctx), [(25.0, 2, 7), (31.0, 1, 0), (50.0, 5, 0)]);
                let door = ctx.world.query_ref::<&Opens>().iter().next().cloned();
                assert_eq!(door, Some(Opens(id(3))));
                assert!(ctx.world.is_alive(got.borrow().unwrap()), "the game's own stays");
                assert!(ctx.world.is_alive(id(3)), "the same entity");
                g.write("level.json", "{ \"format\": \"ponko-world\", ");
            }),
            step(move |ctx| {
                assert_eq!(coins(ctx).len(), 3, "a broken file changes nothing");
                h.level(&[
                    (2, coin(21.0, 2)),
                    (3, json!({ "Transform2D": at(31.0) })),
                    (5, coin(55.0, 5)),
                ]);
            }),
            step(move |ctx| {
                assert_eq!(coins(ctx), [(25.0, 2, 7), (55.0, 5, 0)]);
                assert!(ctx.world.query_ref::<&Opens>().iter().next().is_none());
                assert!(ctx.world.has::<d2::Transform>(id(3)));
            }),
        ],
    );
}

#[test]
fn an_entered_level_follows_its_file_where_it_was_put_and_remembers_what_happened() {
    let files = Rc::new(Files::new("entered"));
    files.level(&[(1, coin(10.0, 1)), (2, coin(20.0, 1)), (3, coin(30.0, 1))]);
    let name = files.name("level.json");
    let enter = move |ctx: &mut Ctx| {
        ctx.enter_level(&name, vec2(100.0, 0.0), LevelOptions::default())
            .unwrap()
    };
    let again = enter.clone();
    let f = files.clone();
    let room = Rc::new(RefCell::new(None));
    let (put, got) = (room.clone(), room.clone());
    play(
        move |ctx| *put.borrow_mut() = Some(enter(ctx)),
        vec![
            step(move |ctx| {
                let first = ctx
                    .world
                    .query_ref::<(Entity, &d2::Transform)>()
                    .iter()
                    .find(|(_, t)| t.position.x == 110.0);
                let first = first.map(|(e, _)| e).unwrap();
                ctx.world.despawn(first);
                f.level(&[
                    (1, coin(11.0, 1)),
                    (2, coin(22.0, 1)),
                    (3, coin(30.0, 3)),
                    (4, coin(40.0, 4)),
                ]);
            }),
            step(move |ctx| {
                let now = [(122.0, 1, 0), (130.0, 3, 0), (140.0, 4, 0)];
                assert_eq!(coins(ctx), now);
                let mut last = ctx.world.query::<(&d2::Transform, &mut Coin)>();
                last.for_each(|(t, c)| c.taken += u32::from(t.position.x == 140.0));
                assert!(ctx.leave_level(got.borrow().unwrap()));
                assert_eq!(coins(ctx), []);
                let memory = serde_json::to_value(ctx.level_memory().clone()).unwrap().to_string();
                assert!(
                    !memory.contains("122"),
                    "what the file moved, the game didn't: {memory}"
                );
                again(ctx);
                assert_eq!(coins(ctx), [(122.0, 1, 0), (130.0, 3, 0), (140.0, 4, 1)]);
            }),
        ],
    );
}

#[test]
fn a_level_gone_to_follows_its_file_with_its_prefabs_and_resources() {
    let files = Rc::new(Files::new("gone-to"));
    let cart = json!({ "format": "ponko-prefab", "version": 2, "entities": [
        { "entity": 1, "components": { "Transform2D": at(0.0), "Coin": { "worth": 1, "taken": 0 } } },
        { "entity": 2, "components": { "Transform2D": at(4.0), "Coin": { "worth": 2, "taken": 0 } } },
    ] });
    files.write("cart.json", &cart.to_string());
    let link = files.name("cart.json");
    let cart_at = move |x: f32| json!({ "prefab": link, "components": { "Transform2D": at(x) } });
    let rules = |gravity: f32| json!({ "Rules": { "gravity": gravity, "lives": 3 } });
    files.level_with(&[(1, cart_at(10.0)), (2, cart_at(20.0))], &rules(1.0));
    let name = files.name("level.json");
    let f = files.clone();
    play(
        move |ctx| ctx.go_to_level(&name, LevelOptions::default()).unwrap(),
        vec![
            step(move |ctx| {
                ctx.world.resource_mut::<Rules>().lives = 1;
                // Its cart lost the wheel.
                let wheel = ctx.world.get::<PrefabParts>(id(2)).unwrap().0[0];
                ctx.world.despawn(wheel);
                f.level_with(
                    &[(1, cart_at(11.0)), (2, cart_at(22.0)), (3, cart_at(30.0))],
                    &rules(2.0),
                );
            }),
            step(move |ctx| {
                assert_eq!(
                    coins(ctx),
                    [(11.0, 1, 0), (15.0, 2, 0), (22.0, 1, 0), (30.0, 1, 0), (34.0, 2, 0)]
                );
                assert_eq!(*ctx.world.resource::<Rules>(), Rules { gravity: 2.0, lives: 1 });
                let third = ctx
                    .world
                    .query_ref::<(Entity, &d2::Transform)>()
                    .iter()
                    .find(|(_, t)| t.position.x == 30.0);
                let third = third.map(|(e, _)| e).unwrap();
                assert_eq!(ctx.world.get::<PrefabParts>(third).unwrap().0.len(), 1);
                assert!(ctx.world.has::<BelongsToLevel>(third));
                assert!(ctx.world.get::<Attached>(third).is_none());
            }),
        ],
    );
}

#[test]
fn a_level_the_game_saves_itself_is_as_it_was() {
    let files = Rc::new(Files::new("saved"));
    files.level(&[(1, coin(10.0, 1))]);
    let (name, save) = (files.name("level.json"), files.name("level.json"));
    let path = files.0.join("level.json");
    play(
        move |ctx| ctx.load_scene(&name).unwrap(),
        vec![
            step(move |ctx| {
                ctx.world
                    .spawn((d2::Transform::at(vec2(20.0, 0.0)), Coin { worth: 2, taken: 0 }));
                edit(&path, || ctx.save_scene(&save).unwrap());
            }),
            step(|ctx| assert_eq!(coins(ctx), [(10.0, 1, 0), (20.0, 2, 0)])),
        ],
    );
}

/// A cart whose wheel is part 2, with `more` parts at the end.
fn cart(more: &[Value]) -> String {
    let mut entities = vec![
        json!({ "entity": 1, "components": { "Transform2D": at(0.0), "Coin": { "worth": 1, "taken": 0 } } }),
        json!({ "entity": 2, "components": { "Transform2D": at(4.0), "Coin": { "worth": 2, "taken": 0 } } }),
    ];
    entities.extend_from_slice(more);
    json!({ "format": "ponko-prefab", "version": 2, "entities": entities }).to_string()
}

#[test]
fn files_saved_together_are_read_in_the_order_they_need_each_other() {
    let files = Rc::new(Files::new("together"));
    files.write("cart.json", &cart(&[]));
    let link = files.name("cart.json");
    let train = {
        let link = link.clone();
        move |parts: Value| {
            json!({ "format": "ponko-prefab", "version": 2, "entities": [
                { "entity": 1, "components": { "Transform2D": at(0.0) } },
                { "entity": 2, "prefab": link, "components": { "Transform2D": at(100.0) }, "parts": parts },
            ] })
            .to_string()
        }
    };
    files.write("train.json", &train(json!({})));
    files.level(&[(1, coin(10.0, 1))]);
    let name = files.name("level.json");
    let (f, g) = (files.clone(), files.clone());
    let again = (link.clone(), files.name("train.json"));
    play(
        move |ctx| ctx.go_to_level(&name, LevelOptions::default()).unwrap(),
        vec![
            // The level comes first in what is watched, then the train.
            step(move |_| {
                f.level(&[
                    (1, coin(10.0, 1)),
                    (
                        2,
                        json!({ "prefab": again.1, "components": { "Transform2D": at(1000.0) } }),
                    ),
                    (
                        3,
                        json!({ "prefab": again.0, "components": { "Transform2D": at(20.0) } }),
                    ),
                ]);
            }),
            step(move |ctx| {
                assert_eq!(coins(ctx).len(), 5);
                let third = json!({ "entity": 3, "components": { "Transform2D": at(8.0), "Coin": { "worth": 3, "taken": 0 } } });
                let worth = |n: u32| json!({ "3": { "components": { "Coin": { "worth": n, "taken": 0 } } } });
                g.level(&[
                    (1, coin(10.0, 1)),
                    (
                        2,
                        json!({ "prefab": g.name("train.json"), "components": { "Transform2D": at(1000.0) } }),
                    ),
                    (
                        3,
                        json!({ "prefab": link, "components": { "Transform2D": at(20.0) }, "parts": worth(30) }),
                    ),
                ]);
                g.write("train.json", &train(worth(40)));
                g.write("cart.json", &cart(&[third]));
            }),
            step(move |ctx| {
                assert_eq!(
                    coins(ctx),
                    [
                        (10.0, 1, 0),
                        (20.0, 1, 0),
                        (24.0, 2, 0),
                        (28.0, 30, 0),
                        (1100.0, 1, 0),
                        (1104.0, 2, 0),
                        (1108.0, 40, 0),
                    ]
                );
            }),
        ],
    );
}

#[test]
fn a_prefab_that_loses_things_takes_nothing_else_with_it() {
    let files = Rc::new(Files::new("loses"));
    files.write("cart.json", &cart(&[]));
    let link = files.name("cart.json");
    let on = |to: &str| json!({ "to": to, "offset": [0.0, 5.0], "rotation": 0.0 });
    let level = files.name("level.json");
    let entities = [
        // The second cart hangs off the first one's wheel, with its own loose
        // wheel.
        (
            1,
            json!({ "prefab": link, "components": { "Transform2D": at(100.0), "Coin": { "worth": 10, "taken": 0 } } }),
        ),
        (2, json!({ "prefab": link, "components": { "Attached": on("1/2") } })),
        (3, json!({ "Transform2D": at(0.0), "Opens": "1/2" })),
    ];
    files.level(&entities);
    let g = files.clone();
    let (saved, all, last) = (files.name("saved.json"), files.name("saved.json"), level.clone());
    files.write(
        "empty.json",
        &json!({ "format": "ponko-world", "version": 1, "entities": [] }).to_string(),
    );
    let empty = files.name("empty.json");
    play(
        move |ctx| ctx.go_to_level(&level, LevelOptions::default()).unwrap(),
        vec![
            step(move |ctx| {
                let mut all = coins(ctx);
                all.sort_by_key(|&(x, worth, _)| (x as i32, worth));
                assert_eq!(all, [(100.0, 10, 0), (104.0, 1, 0), (104.0, 2, 0), (108.0, 2, 0)]);
                // No coin any more, and another wheel.
                let entities = json!([
                    { "entity": 1, "components": { "Transform2D": at(0.0) } },
                    { "entity": 3, "components": { "Transform2D": at(6.0), "Coin": { "worth": 3, "taken": 0 } } },
                ]);
                let cart = json!({ "format": "ponko-prefab", "version": 2, "entities": entities });
                g.write("cart.json", &cart.to_string());
            }),
            step(move |ctx| {
                // The first was given a worth, so it still has it.
                assert_eq!(coins(ctx), [(100.0, 10, 0), (106.0, 3, 0), (106.0, 3, 0)]);
                let first = ctx
                    .world
                    .query_ref::<(Entity, &Coin)>()
                    .iter()
                    .find(|(_, c)| c.worth == 10);
                let first = first.unwrap().0;
                let door = ctx.world.query_ref::<&Opens>().iter().next().cloned();
                assert_eq!(door, Some(Opens(first)));
                let on = ctx.world.query_ref::<&Attached>().iter().next().copied();
                assert_eq!(on.unwrap().to, first);
                // The new wheels are the level's, as the old ones were.
                ctx.save_scene(&saved).unwrap();
                ctx.go_to_level(&empty, LevelOptions::default()).unwrap();
            }),
            step(move |ctx| {
                assert_eq!(coins(ctx), []);
                ctx.load_scene(&all).unwrap();
                assert_eq!(coins(ctx), []);
                ctx.load_scene(&last).unwrap();
                ctx.world.update_hierarchy();
                assert_eq!(coins(ctx), [(100.0, 10, 0), (106.0, 3, 0), (106.0, 3, 0)]);
                ctx.save_scene(&all).unwrap();
                ctx.load_scene(&all).unwrap();
                ctx.world.update_hierarchy();
                assert_eq!(coins(ctx), [(100.0, 10, 0), (106.0, 3, 0), (106.0, 3, 0)]);
            }),
        ],
    );
}

#[test]
fn a_part_that_names_one_the_level_took_out_names_the_root() {
    let files = Rc::new(Files::new("names"));
    let door = json!({ "entity": 3, "components": { "Transform2D": at(8.0), "Opens": 2 } });
    files.write("cart.json", &cart(&[door]));
    let link = files.name("cart.json");
    let level = files.name("level.json");
    files.level(&[(
        1,
        json!({ "prefab": link, "components": { "Transform2D": at(100.0) }, "parts": { "2": { "gone": true } } }),
    )]);
    let path = files.0.join("saved.json");
    play(
        move |ctx| ctx.load_scene(&level).unwrap(),
        vec![step(move |ctx| {
            let door = ctx.world.query_ref::<&Opens>().iter().next().cloned();
            assert_eq!(door, Some(Opens(id(1))));
            ctx.save_scene(path.to_str().unwrap()).unwrap();
            let saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            assert_eq!(saved["entities"][0]["parts"], json!({ "2": { "gone": true } }));
        })],
    );
}
