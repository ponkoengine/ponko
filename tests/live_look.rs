//! `live.look`: what the editor shows of a running game.

use ponko::d2::Transform as Transform2D;
use ponko::hierarchy::EntityName;
use ponko::prelude::*;
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

mod common;

use common::TempAsset;

/// Something of the game's own.
#[derive(serde::Serialize, serde::Deserialize, Component)]
struct Bullet {
    speed: f32,
}

/// A game without a window, and the connection of a tool to it.
struct Played {
    lines: BufReader<TcpStream>,
    token: String,
    game: Option<thread::JoinHandle<World>>,
}

impl Played {
    fn start(setup: impl FnOnce(&mut Ctx) + Send + 'static) -> Self {
        let (tell, told) = mpsc::channel();
        let game = thread::spawn(move || {
            Game::new("live-look", 800, 600)
                .control_endpoint(true)
                .run_headless_with(u64::MAX, move |ctx| {
                    ctx.world.reflect::<Bullet>();
                    setup(ctx);
                    tell.send(ctx.control_addr().unwrap()).unwrap();
                })
        });
        let addr = told.recv_timeout(Duration::from_secs(30)).unwrap();
        let stream = TcpStream::connect(addr).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let dir = std::env::var_os("PONKO_INSTANCES_DIR").map_or_else(
            || {
                let home = if cfg!(windows) { "LOCALAPPDATA" } else { "HOME" };
                let below = if cfg!(windows) {
                    "ponko/instances"
                } else {
                    ".ponko/instances"
                };
                std::path::PathBuf::from(std::env::var_os(home).unwrap()).join(below)
            },
            Into::into,
        );
        let file = dir.join(format!("{}-{}.json", std::process::id(), addr.port()));
        let info: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        Played {
            lines: BufReader::new(stream),
            token: info["token"].as_str().unwrap().to_string(),
            game: Some(game),
        }
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        let request = json!({ "id": 1, "token": self.token, "method": method, "params": params });
        writeln!(self.lines.get_mut(), "{request}").unwrap();
        let mut line = String::new();
        self.lines.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert!(reply["error"].is_null(), "{method}: {reply}");
        reply["result"].clone()
    }

    fn look(&mut self, params: Value) -> Value {
        self.call("live.look", params)
    }
}

impl Drop for Played {
    fn drop(&mut self) {
        let request = json!({ "id": 1, "token": self.token, "method": "game.quit", "params": {} });
        let _ = writeln!(self.lines.get_mut(), "{request}");
        let ended = self.game.take().unwrap().join();
        assert!(ended.is_ok() || thread::panicking());
    }
}

/// The rows by what they are called, with their depth.
fn shown(answer: &Value) -> Vec<String> {
    let rows = answer["rows"].as_array().unwrap();
    let text = |row: &Value| {
        if let Some(made) = row["made"].as_u64() {
            return format!("made {made}");
        }
        if let Some(group) = row["group"].as_str() {
            return format!("{group} x{}", row["count"]);
        }
        let depth = row["depth"].as_u64().unwrap() as usize;
        format!("{}{}", "  ".repeat(depth), row["name"].as_str().unwrap())
    };
    rows.iter().map(text).collect()
}

/// A level with a player at (100, 100) and a cart, and bullets the game made.
fn level() -> TempAsset {
    let level = json!({
        "format": "ponko-world", "version": 1,
        "entities": [
            { "entity": 0, "components": {
                "EntityName": "Player",
                "Transform2D": { "position": [100, 100] },
                "Sprite": { "texture": "crab.png" } } },
            { "entity": 1, "prefab": "prefabs/cart.json", "components": {
                "EntityName": "Cart",
                "Transform2D": { "position": [500, 400] } } }
        ]
    });
    TempAsset::with_contents("live-look.json", &level.to_string())
}

fn with_bullets(level: &TempAsset, bullets: usize) -> Played {
    let name = level.name().to_string();
    Played::start(move |ctx| {
        ctx.load_scene(&name).unwrap();
        for i in 0..bullets {
            let at = Transform2D::at(vec2(-1000.0, i as f32));
            ctx.world.spawn((at, Bullet { speed: i as f32 }));
        }
    })
}

#[test]
fn the_level_comes_first_and_what_the_game_made_is_grouped() {
    let level = level();
    let mut game = with_bullets(&level, 300);
    let all = json!({ "first": 0, "count": 50 });
    let answer = game.look(json!({ "rows": all }));
    assert_eq!(answer["level"], level.name());
    assert_eq!(shown(&answer), ["Player", "Cart", "made 300", "Bullet x300"]);
    assert_eq!(answer["total"], 4);

    // An open one lists what hangs off it, and a page has only its rows.
    let cart = answer["rows"][1]["entity"].clone();
    let open = game.look(json!({ "rows": { "first": 0, "count": 50, "open": [cart] } }));
    assert_eq!(open["total"], 4 + open["rows"][1]["under"].as_u64().unwrap());
    let page = game.look(json!({ "rows": { "first": 204, "count": 3, "open": ["Bullet"] } }));
    assert_eq!(shown(&page), ["  Bullet"; 3]);
    assert_eq!(page["total"], 304);
    let id = page["rows"][0]["entity"].clone();
    let one = game.look(json!({ "entity": id }))["entity"].clone();
    assert_eq!(one["components"]["Bullet"]["speed"], 200.0);

    let search = json!({ "first": 0, "count": 50, "search": "play" });
    assert_eq!(shown(&game.look(json!({ "rows": search }))), ["Player"]);
}

#[test]
fn an_entity_says_which_file_it_is_from() {
    let level = level();
    let mut game = with_bullets(&level, 1);
    let rows = game.look(json!({ "rows": { "first": 0, "count": 50 } }))["rows"].clone();
    let mut from = |id: &Value| game.look(json!({ "entity": id }))["entity"]["from"].clone();
    let (player, cart) = (from(&rows[0]["entity"]), from(&rows[1]["entity"]));
    assert_eq!(player, json!({ "level": level.name() }));
    assert_eq!(cart["prefab"], "prefabs/cart.json");
    assert_eq!(cart["root"], rows[1]["entity"]);
    assert_eq!(from(&rows[3]["entity"]), json!({ "level": null }), "the game made it");

    let open = json!({ "first": 2, "count": 1, "open": [rows[1]["entity"]] });
    let part = game.look(json!({ "rows": open }))["rows"][0]["entity"].clone();
    let part = game.look(json!({ "entity": part }))["entity"]["from"].clone();
    assert_eq!(part["prefab"], "prefabs/cart.json");
    assert!(part["part"].is_string(), "{part}");
    assert_eq!(part["root"], rows[1]["entity"]);
}

#[test]
fn a_click_picks_what_is_there_and_stops_the_game() {
    let level = level();
    let mut game = with_bullets(&level, 1);
    let before = game.look(json!({ "pick": true }));
    assert_eq!((&before["picking"], &before["paused"]), (&json!(true), &json!(false)));
    let hit = game.look(json!({ "pick_at": [104, 97] }));
    assert_eq!((&hit["picking"], &hit["paused"]), (&json!(false), &json!(true)));
    let picked = game.look(json!({ "entity": hit["picked"] }));
    assert_eq!(picked["entity"]["name"], "Player");
    let corner = |i: usize| -> Vec2 { serde_json::from_value(picked["entity"]["corners"][i].clone()).unwrap() };
    let at = vec2(104.0, 97.0);
    assert!(
        corner(0).cmple(at).all() && corner(2).cmpge(at).all(),
        "around the click"
    );
    let miss = game.look(json!({ "pick_at": [790, 10] }));
    assert_eq!((&miss["picks"], &miss["picked"]), (&json!(2), &Value::Null));
}

#[test]
fn watched_numbers_follow_the_game() {
    let level = level();
    let mut game = with_bullets(&level, 1);
    let rows = game.look(json!({ "rows": { "first": 0, "count": 50 } }))["rows"].clone();
    let (player, bullet) = (rows[0]["entity"].clone(), rows[3]["entity"].clone());
    let change = json!({ "entity": bullet, "component": "Bullet", "value": { "speed": 7.5 } });
    game.call("component.set", change);
    let watch = json!([
        [bullet, "Bullet", "speed"],
        [player, "Transform2D", "position.1"],
        [player, "Bullet", "speed"],
    ]);
    let answer = game.look(json!({ "watch": watch }));
    assert_eq!(answer["watched"], json!([7.5, 100.0, null]));
    game.call("entity.despawn", json!({ "entity": bullet }));
    let answer = game.look(json!({ "watch": watch, "entity": bullet }));
    assert_eq!(answer["watched"][0], Value::Null);
    assert_eq!(answer["entity"]["alive"], false);
}

/// Seen from the front, a ground is a line: a click above it is not on it,
/// though it is as wide as everything.
#[cfg(feature = "3d")]
#[test]
fn in_3d_a_ground_is_picked_only_where_nothing_stands_on_it() {
    use ponko::d3::Transform;
    use ponko::render::{MaterialDesc, MeshData, Model};
    let mut game = Played::start(|ctx| {
        let grey = ctx.gfx.create_material(MaterialDesc::color(Color::WHITE));
        let ground = ctx.gfx.create_mesh(&MeshData::plane(100.0), grey);
        let stone = ctx.gfx.create_mesh(&MeshData::cube(1.0), grey);
        let name = |name: &str| EntityName::new(name);
        ctx.world
            .spawn((name("Ground"), Transform::default(), Model::new(ground)));
        let at = Transform::at(vec3(0.0, 0.5, 0.0));
        ctx.world.spawn((name("Stone"), at, Model::new(stone)));
        ctx.scene3d.camera.position = vec3(0.0, 3.0, 8.0);
        ctx.scene3d.camera.look_at(vec3(0.0, 0.5, 0.0));
    });
    let mut at = |x: u32, y: u32| {
        let picked = game.look(json!({ "pick_at": [x, y] }))["picked"].clone();
        game.look(json!({ "entity": picked }))["entity"]["name"].clone()
    };
    assert_eq!(at(400, 300), "Stone");
    assert_eq!(at(400, 500), "Ground");
    assert_eq!(at(100, 300), "Ground");
    assert_eq!(at(400, 5), Value::Null, "the sky");
    let picked = game.look(json!({ "pick_at": [400, 300] }))["picked"].clone();
    let corners = game.look(json!({ "entity": picked }))["entity"]["corners"].clone();
    let corners: Vec<Vec2> = serde_json::from_value(corners).unwrap();
    assert_eq!(corners.len(), 8);
    let min = corners.iter().fold(Vec2::MAX, |min, at| min.min(*at));
    let max = corners.iter().fold(Vec2::MIN, |max, at| max.max(*at));
    assert!(
        min.cmple(vec2(400.0, 300.0)).all() && max.cmpge(vec2(400.0, 300.0)).all(),
        "{min} {max}"
    );
}
