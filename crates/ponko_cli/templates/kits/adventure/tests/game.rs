//! Plays the game without a window, by pressing keys. `cargo test` runs it.

use ponko::actions::InputEvent;
use ponko::d3;
use ponko::prelude::*;
use ponko::scenario::InputScenario;
use ponko::state::State;

use {{crate_name}}::{HEARTS, Player, Run, Screen, game};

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

#[test]
fn a_roll_goes_further_than_running() {
    let run = (1, InputEvent::Key(Key::W, true));
    let roll = (15, InputEvent::Key(Key::Space, true));
    let start = player(&mut play("roll", &[], 1));
    let ran = player(&mut play("roll", std::slice::from_ref(&run), 40)).distance(start);
    let rolled = player(&mut play("roll", &[run, roll], 40)).distance(start);
    assert!(ran > 2.0, "it runs {ran}");
    assert!(rolled > ran + 0.7, "ran {ran}, rolled {rolled}");
}

#[test]
fn the_elder_says_what_to_do() {
    // From the start straight up the road to the well.
    let keys = [
        (1, InputEvent::Key(Key::W, true)),
        (240, InputEvent::Key(Key::W, false)),
        (245, InputEvent::Key(Key::E, true)),
        (247, InputEvent::Key(Key::E, false)),
    ];
    let world = play("elder", &keys, 260);
    assert_eq!(world.resource::<State<Screen>>().get(), &Screen::Talking);
    assert!(world.resource::<Run>().asked);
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
