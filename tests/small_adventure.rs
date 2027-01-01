//! The game of the guide's "A small 3D adventure", played without a window:
//! the menus, the key and the gate, the crawlers, what a level remembers,
//! and the save.
#![cfg(all(feature = "physics3d", feature = "navmesh"))]

#[path = "../examples/small_adventure/lib.rs"]
mod adventure;

use adventure::parts::{Crawler, Crystal, DoorKey, Gate, Player};
use adventure::{HEARTS, Run, Screen, game}; // in your project: `use my_adventure::...`
// ANCHOR: play
use ponko::actions::InputEvent;
use ponko::d3::Transform;
use ponko::prelude::*;
use ponko::scenario::InputScenario;
use ponko::state::State;

/// Plays `scenario` with an empty folder for the saves; `test` names it.
fn play(test: &str, scenario: InputScenario, each_tick: impl FnMut(&mut Ctx) + 'static) -> World {
    let saves = std::env::temp_dir().join(format!("small-adventure-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&saves);
    let (world, report) = game()
        .headless_frames(true)
        .data_dir(&saves)
        .sim_system(each_tick)
        .run_headless_scenario(scenario);
    let _ = std::fs::remove_dir_all(&saves);
    report.assert_passed();
    world
}

/// Presses `key` for two ticks.
fn press(scenario: InputScenario, tick: u64, key: Key) -> InputScenario {
    scenario
        .at(tick, InputEvent::Key(key, true))
        .at(tick + 2, InputEvent::Key(key, false))
}

fn screen(world: &World) -> Screen {
    *world.resource::<State<Screen>>().get()
}

/// Puts the player beside the first `T` of the level.
fn go_to<T: Component>(ctx: &mut Ctx, from: Vec3) {
    let mut things = ctx.world.query::<&Transform>().filter::<With<T>>();
    let at = things.iter().next().expect("one is in the level").position + from;
    let player = ctx.world.query::<&mut Transform>().filter::<With<Player>>();
    player.single().expect("the player").position = at;
}
// ANCHOR_END: play

// ANCHOR: walk
#[test]
fn a_new_game_starts_and_w_walks() {
    // The title opens on "New game", as there is no save: Enter presses it.
    let scenario = press(InputScenario::new(), 5, Key::Enter)
        .at(100, InputEvent::Key(Key::W, true))
        .duration(150);
    let mut world = play("walk", scenario, |_| {});
    assert_eq!(screen(&world), Screen::Playing);
    let player = world.query::<&Transform>().filter::<With<Player>>().single();
    let walked = 14.0 - player.expect("the player").position.z;
    assert!((4.0..5.5).contains(&walked), "one second at 5 m/s: {walked}");
}
// ANCHOR_END: walk

// ANCHOR: whole
#[test]
fn the_key_opens_the_gate_and_the_crystal_wins() {
    let mut scenario = press(InputScenario::new(), 5, Key::Enter);
    for tick in [110, 160, 280] {
        scenario = press(scenario, tick, Key::E);
    }
    let world = play("whole", scenario.duration(320), |ctx| match ctx.time.sim_tick() {
        100 => go_to::<DoorKey>(ctx, vec3(0.0, 0.0, 1.5)),
        150 => go_to::<Gate>(ctx, vec3(0.0, 0.0, 1.5)),
        270 => go_to::<Crystal>(ctx, vec3(0.0, 0.0, 1.5)),
        _ => {}
    });
    assert!(world.resource::<Run>().key);
    assert_eq!(screen(&world), Screen::Won);
}
// ANCHOR_END: whole

#[test]
fn the_gate_stays_shut_without_the_key() {
    let scenario = press(press(InputScenario::new(), 5, Key::Enter), 110, Key::E).duration(200);
    let mut world = play("locked", scenario, |ctx| {
        if ctx.time.sim_tick() == 100 {
            go_to::<Gate>(ctx, vec3(0.0, 0.0, 1.5));
        }
    });
    assert_eq!(world.query::<&DoorKey>().iter().count(), 1, "still in the meadow");
}

#[test]
fn three_bites_lose_and_try_again_starts_the_level_again() {
    let scenario = press(InputScenario::new(), 5, Key::Enter).duration(500);
    let lost = play("lost", scenario.clone(), |ctx| {
        if ctx.time.sim_tick() == 100 {
            go_to::<Crawler>(ctx, vec3(0.0, 0.0, 1.0));
        }
    });
    assert_eq!(screen(&lost), Screen::Lost);
    assert_eq!(lost.resource::<Run>().hearts, 0);
    // The menu opens on "Try again".
    let again = play("again", press(scenario, 450, Key::Enter), |ctx| {
        if ctx.time.sim_tick() == 100 {
            go_to::<Crawler>(ctx, vec3(0.0, 0.0, 1.0));
        }
    });
    assert_eq!(screen(&again), Screen::Playing);
    assert_eq!(again.resource::<Run>().hearts, HEARTS);
}

#[test]
fn two_pulses_beat_a_crawler() {
    let scenario = press(InputScenario::new(), 5, Key::Enter);
    let scenario = press(press(scenario, 102, Key::J), 145, Key::J).duration(200);
    let mut world = play("fight", scenario, |ctx| {
        if ctx.time.sim_tick() == 100 {
            go_to::<Crawler>(ctx, vec3(0.0, 0.0, 1.6));
        }
    });
    assert_eq!(world.query::<&Crawler>().iter().count(), 0);
    assert_eq!(screen(&world), Screen::Playing);
}

#[test]
fn the_meadow_is_as_the_player_left_it() {
    let mut scenario = press(InputScenario::new(), 5, Key::Enter);
    for tick in [110, 160, 280] {
        scenario = press(scenario, tick, Key::E);
    }
    let mut world = play("back", scenario.duration(380), |ctx| match ctx.time.sim_tick() {
        100 => go_to::<DoorKey>(ctx, vec3(0.0, 0.0, 1.5)),
        150 => go_to::<Gate>(ctx, vec3(0.0, 0.0, 1.5)),
        270 => go_to::<Gate>(ctx, vec3(0.0, 0.0, -1.5)), // the way back
        _ => {}
    });
    assert_eq!(world.query::<&Crawler>().iter().count(), 1, "the meadow, not the yard");
    assert_eq!(world.query::<&DoorKey>().iter().count(), 0, "the key was taken");
}

#[test]
fn escape_pauses_and_escape_goes_on() {
    let scenario = press(press(InputScenario::new(), 5, Key::Enter), 100, Key::Escape);
    let paused = play("pause", scenario.clone().duration(120), |_| {});
    assert_eq!(screen(&paused), Screen::Paused);
    let on = play("on", press(scenario, 130, Key::Escape).duration(160), |_| {});
    assert_eq!(screen(&on), Screen::Playing);
}
