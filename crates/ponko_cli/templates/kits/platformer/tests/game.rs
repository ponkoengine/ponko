//! Plays the game without a window, by pressing keys. `cargo test` runs it.

use ponko::actions::InputEvent;
use ponko::d2;
use ponko::prelude::*;
use ponko::scenario::InputScenario;
use ponko::state::State;

use {{crate_name}}::{Coin, HEARTS, Player, Run, Screen, game};

/// When the first level is there after a press on "New game".
const START: u64 = 80;

/// Starts a new game and then presses keys: the tick, the key, and whether
/// it goes down or up. `test` keeps the saves of the tests apart.
fn play(test: &str, keys: &[(u64, Key, bool)], ticks: u64) -> World {
    let saves = std::env::temp_dir().join(format!("{{crate_name}}-{test}"));
    let _ = std::fs::remove_dir_all(&saves);
    let mut scenario = InputScenario::new()
        .at(5, InputEvent::Key(Key::Enter, true))
        .at(7, InputEvent::Key(Key::Enter, false));
    for &(tick, key, down) in keys {
        scenario = scenario.at(START + tick, InputEvent::Key(key, down));
    }
    let (world, report) = game()
        .headless_frames(true)
        .data_dir(saves)
        .run_headless_scenario(scenario.duration(START + ticks));
    report.assert_passed();
    world
}

fn player(world: &mut World) -> Vec2 {
    let at = world.query::<(&d2::Transform, &Player)>().iter().next().map(|(t, _)| t.position);
    at.expect("the player is there")
}

#[test]
fn a_new_game_starts_in_the_first_level() {
    let mut world = play("start", &[], 1);
    assert_eq!(world.resource::<State<Screen>>().get(), &Screen::Playing);
    assert_eq!(world.resource::<Run>().hearts, HEARTS);
    player(&mut world);
}

#[test]
fn holding_jump_goes_higher() {
    let mut highest = |up: u64| {
        let keys = [(1, Key::Space, true), (up, Key::Space, false)];
        let heights = (8..26).map(|ticks| player(&mut play("jump", &keys, ticks)).y);
        heights.fold(f32::MAX, f32::min)
    };
    let (short, long) = (highest(3), highest(40));
    // `y` grows downwards.
    assert!(long < short - 12.0, "short {short}, long {long}");
}

#[test]
fn coins_are_counted_and_gone() {
    let coins = |world: &mut World| world.query::<&Coin>().iter().count();
    let there = coins(&mut play("coins", &[], 1));
    let mut world = play("coins", &[(1, Key::D, true)], 90);
    let taken = world.resource::<Run>().coins as usize;
    assert!(taken > 0, "it ran past some");
    assert_eq!(coins(&mut world), there - taken);
}

#[test]
fn the_world_waits_while_the_game_is_paused() {
    let keys = [(1, Key::D, true), (30, Key::Escape, true), (31, Key::Escape, false)];
    let (mut at_once, mut later) = (play("pause", &keys, 40), play("pause", &keys, 200));
    assert_eq!(later.resource::<State<Screen>>().get(), &Screen::Paused);
    assert_eq!(player(&mut at_once), player(&mut later));
}
