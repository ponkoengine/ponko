//! Repeated tool calls to a paused game, including after it restarts.

use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use ponko::prelude::*;
use ponko_mcp::{Config, Server};
use serde_json::{Value, json};

/// Starts a paused headless game named `name`; returns its port and thread.
fn start_game(name: &'static str) -> (u16, thread::JoinHandle<World>) {
    let (tx, rx) = mpsc::channel();
    let h = thread::spawn(move || {
        Game::new(name, 1, 1)
            .control_endpoint(true)
            .run_headless(u64::MAX, move |ctx| {
                ctx.time.pause();
                tx.send(ctx.control_addr().unwrap().port()).unwrap();
            })
    });
    (rx.recv_timeout(Duration::from_secs(10)).unwrap(), h)
}

fn tool(server: &mut Server, name: &str, args: Value) -> Result<Value, String> {
    let reply = server
        .handle(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } }))
        .unwrap();
    let r = &reply["result"];
    let text = r["content"][0]["text"].as_str().unwrap().to_string();
    if r["isError"] == true {
        Err(text)
    } else {
        Ok(serde_json::from_str(&text).unwrap())
    }
}

fn check_calls(server: &mut Server, calls: u32) {
    std::thread::sleep(Duration::from_secs(3));
    for call in 0..calls {
        let reply = tool(server, "instance_info", json!({})).unwrap();
        assert_eq!(reply["tick"], 0, "call {call}: {reply}");
    }
}

// One test function: it sets the environment variable that tells the games
// where to register, and tests in a file run in parallel.
#[test]
fn tool_calls_follow_the_running_game_across_a_restart() {
    let dir = std::env::temp_dir().join(format!("ponko-mcp-latency-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // SAFETY: set before any other thread of this test binary starts.
    unsafe { std::env::set_var("PONKO_INSTANCES_DIR", &dir) };
    let mut server = Server::new(Config {
        instances_dir: dir.clone(),
        logs_dir: dir.join("logs"),
        read_only: false,
    });

    let (_, game) = start_game("latency");
    tool(&mut server, "instance_info", json!({})).unwrap(); // warm up
    check_calls(&mut server, 200);

    // The game restarts: it registers again, with another port and token.
    // The next call finds it and connects to it, with no error in between.
    tool(&mut server, "run_ticks", json!({ "ticks": 5 })).unwrap();
    assert_eq!(tool(&mut server, "instance_info", json!({})).unwrap()["tick"], 5);
    tool(&mut server, "quit_instance", json!({})).unwrap();
    game.join().unwrap();
    let (new_port, game) = start_game("latency");
    let info = tool(&mut server, "instance_info", json!({})).unwrap();
    assert_eq!(info["tick"], 0, "the new game answered: {info}");
    let listed = tool(&mut server, "list_instances", json!({})).unwrap();
    assert_eq!(listed[0]["port"], new_port, "{listed}");
    check_calls(&mut server, 50);
    tool(&mut server, "quit_instance", json!({})).unwrap();
    game.join().unwrap();
    assert_eq!(tool(&mut server, "list_instances", json!({})).unwrap(), json!([]));
    let _ = std::fs::remove_dir_all(Path::new(&dir));
}
