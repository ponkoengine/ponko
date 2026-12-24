//! Plays the game without a window, by pressing keys. `cargo test` runs it.

use ponko::actions::InputEvent;
use ponko::d2;
use ponko::prelude::*;
use ponko::scenario::InputScenario;
use ponko::state::State;

use {{crate_name}}::{Enemy, HEARTS, Player, Run, Screen, Waves, game};

/// When the first level is there after a press on "New game".
const START: u64 = 80;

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

fn player(world: &mut World) -> Vec2 {
    let at = world.query::<&d2::Transform>().filter::<With<Player>>().single();
    at.expect("the player is there").position
}

#[test]
fn a_new_game_starts_in_the_first_level() {
    let mut world = play("start", &[], 1);
    assert_eq!(world.resource::<State<Screen>>().get(), &Screen::Playing);
    assert_eq!(world.resource::<Run>().hearts, HEARTS);
    player(&mut world);
}

#[test]
fn a_dash_goes_further_than_walking() {
    let walk = (1, InputEvent::Key(Key::D, true));
    let dash = (1, InputEvent::Key(Key::Space, true));
    let start = player(&mut play("dash", &[], 1)).x;
    let walked = player(&mut play("dash", std::slice::from_ref(&walk), 12)).x - start;
    let dashed = player(&mut play("dash", &[walk, dash], 12)).x - start;
    assert!(walked > 5.0, "it walks {walked}");
    assert!(dashed > walked * 1.8, "walked {walked}, dashed {dashed}");
}

#[test]
fn a_wave_comes_and_hurts_who_stands_still() {
    let mut world = play("wave", &[], 240);
    assert_eq!(world.query::<&Waves>().single().unwrap().come, 1);
    assert!(world.query::<&Enemy>().iter().count() > 0);
    let world = play("wave", &[], 1500);
    assert!(world.resource::<Run>().hearts < HEARTS);
}

#[test]
fn the_world_waits_while_the_game_is_paused() {
    let keys = [
        (1, InputEvent::Key(Key::D, true)),
        (20, InputEvent::Key(Key::Escape, true)),
        (21, InputEvent::Key(Key::Escape, false)),
    ];
    let (mut at_once, mut later) = (play("pause", &keys, 30), play("pause", &keys, 200));
    assert_eq!(later.resource::<State<Screen>>().get(), &Screen::Paused);
    assert_eq!(player(&mut at_once), player(&mut later));
}
