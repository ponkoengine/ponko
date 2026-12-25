//! What a tool answers when asked for nothing in particular fits an agent's
//! context, however big the game is: every reading tool on a scene of 2,000
//! entities.

use std::sync::mpsc;
use std::time::Duration;

use ponko::attach::Attached;
use ponko::d2::Transform as Transform2D;
use ponko::prelude::*;
use ponko_mcp::{Config, Server};
use serde_json::{Value, json};

const UNITS: usize = 2_000;
/// The most characters of one answer.
const MOST: usize = 20_000;

#[derive(serde::Serialize, serde::Deserialize, Component)]
struct Unit {
    hp: f32,
    armor: f32,
    team: String,
    target: Option<u64>,
    path: Vec<[f32; 2]>,
}

fn army(ctx: &mut Ctx) {
    let home = ctx.world.spawn((Transform2D::at(vec2(0.0, 0.0)),));
    for i in 0..UNITS - 1 {
        let at = vec2((i % 50) as f32 * 1.37, (i / 50) as f32 * 2.11);
        let unit = Unit {
            hp: 100.0 - (i % 90) as f32 * 0.7,
            armor: 3.25,
            team: if i % 2 == 0 { "Red" } else { "Blue" }.into(),
            target: Some(i as u64),
            path: vec![[at.x, at.y], [at.y, at.x]],
        };
        ctx.world.spawn((Transform2D::at(at), unit, Attached::to(home)));
    }
}

fn call(server: &mut Server, tool: &str, args: Value) -> Result<String, String> {
    let request =
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": tool, "arguments": args } });
    let result = server.handle(&request).unwrap()["result"].clone();
    let text = result["content"][0]["text"].as_str().unwrap().to_string();
    if result["isError"] == true { Err(text) } else { Ok(text) }
}

#[test]
fn every_reading_tool_answers_in_few_words_on_a_big_scene() {
    let dir = std::env::temp_dir().join(format!("ponko-mcp-result-size-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // SAFETY: set before any other thread of this test binary starts (it
    // has this one test).
    unsafe { std::env::set_var("PONKO_INSTANCES_DIR", &dir) };
    let (tx, rx) = mpsc::channel();
    let game = std::thread::spawn(move || {
        Game::new("army", 1, 1)
            .control_endpoint(true)
            .developer_console(true)
            .run_headless_with(u64::MAX, move |ctx| {
                ctx.world.reflect::<Unit>();
                army(ctx);
                ctx.time.pause();
                tx.send(()).unwrap();
            })
    });
    rx.recv_timeout(Duration::from_secs(10)).unwrap();
    let mut server = Server::new(Config {
        instances_dir: dir.clone(),
        logs_dir: dir.join("logs"),
        read_only: false,
    });
    call(&mut server, "run_ticks", json!({ "ticks": 3 })).unwrap();

    let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} });
    let tools = server.handle(&list).unwrap()["result"]["tools"].clone();
    let mut sizes = Vec::new();
    for tool in tools.as_array().unwrap() {
        if tool["annotations"]["readOnlyHint"] != true {
            continue;
        }
        let name = tool["name"].as_str().unwrap();
        let args = match name {
            "get_entity" | "why_not_visible" => json!({ "entity": 5 }),
            "why_no_contact" => json!({ "a": 5, "b": 6 }),
            "get_resource" | "compare_images" | "screenshot" => continue,
            _ => json!({}),
        };
        match call(&mut server, name, args) {
            Ok(text) => sizes.push((text.len(), name.to_string())),
            Err(why) => eprintln!("{name}: {why}"),
        }
    }
    sizes.sort();
    sizes.reverse();
    eprintln!("{sizes:?}");
    let has = |name: &str| sizes.iter().any(|(_, n)| n == name);
    assert!(has("list_entities") && has("scene_hierarchy") && has("instance_capabilities"));
    let long: Vec<_> = sizes.iter().filter(|(size, _)| *size > MOST).collect();
    assert!(long.is_empty(), "over {MOST} characters: {long:?}");

    // The pages of the tree together are the whole tree.
    let (mut offset, mut seen) = (0, Vec::new());
    loop {
        let text = call(&mut server, "scene_hierarchy", json!({ "offset": offset })).unwrap();
        let page: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(page["total"], UNITS);
        seen.extend(page["nodes"].as_array().unwrap().iter().map(|n| n["entity"].clone()));
        match page["next_offset"].as_u64() {
            Some(next) => offset = next,
            None => break,
        }
    }
    let every = seen.len();
    seen.sort_by_key(Value::as_u64);
    seen.dedup();
    assert_eq!((every, seen.len()), (UNITS, UNITS));
    let top = call(&mut server, "scene_hierarchy", json!({ "depth": 0 })).unwrap();
    let top: Value = serde_json::from_str(&top).unwrap();
    assert_eq!(
        (&top["total"], &top["nodes"][0]["children"]),
        (&json!(1), &json!(UNITS - 1))
    );

    call(&mut server, "quit_instance", json!({})).unwrap();
    game.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
