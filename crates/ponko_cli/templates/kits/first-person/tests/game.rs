//! Plays the game without a window, by pressing keys. `cargo test` runs it.

use ponko::actions::InputEvent;
use ponko::d3;
use ponko::prelude::*;
use ponko::scenario::InputScenario;
use ponko::state::State;

use {{crate_name}}::{Gem, HEARTS, Player, Run, Screen, game};

/// When the first level is there after a press on "New game".
const START: u64 = 120;

/// Starts a new game and then feeds `input`, each at its tick. `test` keeps
/// the saves of the tests apart.
fn play(test: &str, input: &[(u64, InputEvent)], ticks: u64) -> World {
    let saves = std::env::temp_dir().join(format!("{{crate_name}}-{test}"));
    let _ = std::fs::remove_dir_all(&saves);
    let mut scenario = InputScenario::new()
        .at(5, InputEvent::Key(Key::Enter, true))
        .at(7, InputEvent::Key(Key::Enter, false));
    for (tick, event) in input {
        scenario = scenario.at(START + tick, event.clone());
    }
    let (world, report) = game()
        .headless_frames(true)
        .data_dir(saves)
        .run_headless_scenario(scenario.duration(START + ticks));
    report.assert_passed();
    world
}

fn player(world: &mut World) -> Vec3 {
    let at = world.query::<&d3::Transform>().filter::<With<Player>>().single();
    at.expect("the player is there").position
}

#[test]
fn a_new_game_starts_in_the_first_level() {
    let mut world = play("start", &[], 1);
    assert_eq!(world.resource::<State<Screen>>().get(), &Screen::Playing);
    assert_eq!(world.resource::<Run>().hearts, HEARTS);
    player(&mut world);
}

/// The first level begins before a door with boxes and a table in the way.
#[test]
fn only_who_crouches_gets_under_the_table() {
    let walk = (5, InputEvent::Key(Key::W, true));
    let crouch = (1, InputEvent::Key(Key::C, true));
    let start = player(&mut play("table", &[], 1));
    let stands = player(&mut play("table", std::slice::from_ref(&walk), 240)).distance(start);
    let crouches = player(&mut play("table", &[crouch, walk], 240)).distance(start);
    assert!(stands < 3.0, "it came {stands} m far");
    assert!(crouches > 4.0, "it came {crouches} m far");
}

#[test]
fn there_are_gems_to_find() {
    let mut world = play("gems", &[], 1);
    assert_eq!(world.query::<&Gem>().iter().count(), 3);
    assert_eq!(world.resource::<Run>().gems, 0);
}

#[test]
fn the_world_waits_while_the_game_is_paused() {
    let keys = [
        (1, InputEvent::Key(Key::W, true)),
        (20, InputEvent::Key(Key::Escape, true)),
        (21, InputEvent::Key(Key::Escape, false)),
    ];
    let (mut at_once, mut later) = (play("pause", &keys, 30), play("pause", &keys, 200));
    assert_eq!(later.resource::<State<Screen>>().get(), &Screen::Paused);
    assert_eq!(player(&mut at_once), player(&mut later));
}
