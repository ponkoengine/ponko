//! A game started by a tool, like the editor's Play, doesn't outlive it.

use ponko::prelude::*;
use ponko::server::ServerConfig;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const CHILD: &str = "PONKO_PLAYED_GAME_TEST_CHILD";

/// Starts this program again, to run only the test `name`.
fn play(name: &str) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env(CHILD, "1")
        .env("PONKO_END_WITH_STDIN", "1")
        .env("PONKO_CONTROL", "1")
        .env("PONKO_START_PAUSED", "1")
        .env("PONKO_INSTANCES_DIR", env!("CARGO_TARGET_TMPDIR"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

/// What the game said, once it has ended after its tool did.
fn said_without_its_tool(mut game: Child) -> String {
    let mut out = game.stdout.take().unwrap();
    let said = std::thread::spawn(move || {
        let mut text = String::new();
        out.read_to_string(&mut text).map(|_| text)
    });
    std::thread::sleep(Duration::from_secs(1));
    assert!(game.try_wait().unwrap().is_none(), "ended while its tool was there");
    // As the system does for a tool that was killed.
    drop(game.stdin.take());
    let since = Instant::now();
    let status = loop {
        if let Some(status) = game.try_wait().unwrap() {
            break status;
        }
        if since.elapsed() > Duration::from_secs(30) {
            let _ = game.kill();
            panic!("the game went on without its tool");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(status.success(), "{status}");
    said.join().unwrap().unwrap()
}

#[test]
fn a_game_ends_when_the_tool_that_started_it_is_gone() {
    if std::env::var_os(CHILD).is_some() {
        Game::new("played", 1, 1).run_server(ServerConfig::default());
        println!("ended in order");
        return;
    }
    let said = said_without_its_tool(play("a_game_ends_when_the_tool_that_started_it_is_gone"));
    assert!(said.contains("ended in order"), "{said}");
}

fn hang(_: &mut Ctx) {
    loop {
        std::thread::sleep(Duration::from_secs(1));
    }
}

#[test]
fn a_game_that_hangs_ends_too() {
    if std::env::var_os(CHILD).is_some() {
        Game::new("played", 1, 1).sim_system(hang).run_headless(1);
        return;
    }
    said_without_its_tool(play("a_game_that_hangs_ends_too"));
}
