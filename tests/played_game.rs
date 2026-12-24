//! A game started by a tool, like the editor's Play: it begins in the level
//! that is open there, and doesn't outlive the tool.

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

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
enum Screen {
    Title,
    Playing,
}

#[derive(Component, Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Shell(u32);

/// A game with a title over its first level, which goes into another one when
/// it is played. What it shows after some ticks.
fn a_game_with_a_title() -> String {
    let level = |shells: u32| {
        format!(
            r#"{{ "format": "ponko-world", "version": 1, "resources": {{}},
                "entities": [{{ "entity": 0, "components": {{ "Shell": {shells} }} }}] }}"#
        )
    };
    let files = ponko::assets::MemorySource::new("test")
        .with("levels/title.json", level(0).as_bytes())
        .with("levels/one.json", level(1).as_bytes())
        .with("levels/three.json", level(3).as_bytes());
    let mut world = Game::new("played", 1, 1)
        .state(Screen::Title)
        .play_from(Screen::Playing)
        .on_enter(Screen::Playing, |ctx: &mut Ctx| {
            ctx.load_scene("levels/one.json").unwrap()
        })
        .run_headless_with(3, move |ctx| {
            ctx.assets.add_source(files);
            ctx.load_scene("levels/title.json").unwrap();
            let wanted = ctx.level_to_play();
            ctx.world.insert_resource(wanted);
        });
    let shells: Vec<u32> = world.query::<&Shell>().iter().map(|s| s.0).collect();
    let screen = *world.resource::<ponko::state::State<Screen>>().get();
    format!("{screen:?} {shells:?} {:?}", world.resource::<Option<String>>())
}

#[test]
fn play_goes_past_the_title_to_the_open_level() {
    if std::env::var_os(CHILD).is_some() {
        println!("shows {}", a_game_with_a_title());
        return;
    }
    assert_eq!(a_game_with_a_title(), "Title [0] None", "as a player starts it");
    let played = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "play_goes_past_the_title_to_the_open_level", "--nocapture"])
        .env(CHILD, "1")
        .env("PONKO_LEVEL", "levels/three.json")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&played.stdout);
    assert!(
        said.contains(r#"shows Playing [3] Some("levels/three.json")"#),
        "{said}"
    );
}
