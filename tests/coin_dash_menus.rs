//! The `coin_dash` reference game's menus, played headlessly with frames
//! (`Game::headless_frames`): the real input mapping, the
//! retained-UI settings screen and the HUD all run, with no window or GPU.
//! An input scenario presses keys and clicks a button of the options page
//! by name, and checks the UI tree at every step: title, settings, back to
//! the title, a round, the pause screen, the title again, and the settings
//! closed with Escape.

#[path = "../examples/coin_dash/game.rs"]
mod game;

use game::*;
use ponko::actions::InputEvent;
use ponko::prelude::*;
use ponko::scenario::{InputScenario, ScenarioCheck};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// A key tapped: down on `tick`, up on the next.
fn tap(scenario: InputScenario, tick: u64, key: Key) -> InputScenario {
    scenario
        .at(tick, InputEvent::Key(key, true))
        .at(tick + 1, InputEvent::Key(key, false))
}

/// What the player sees after one frame: the screen, and whether the
/// settings screen (retained UI) is up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Shown {
    screen: Screen,
    settings_ui: bool,
}

/// The scenario file `name` in `examples/coin_dash/scenarios`, which the C++
/// port (`examples/cpp/coin_dash/scenarios.cpp`) runs: it must hold exactly
/// `scenario`, so both builds pass the same test. `PONKO_UPDATE_SCENARIOS=1`
/// rewrites it.
fn same_as_file(scenario: &InputScenario, name: &str) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples/coin_dash/scenarios")
        .join(name);
    if std::env::var_os("PONKO_UPDATE_SCENARIOS").is_some() {
        let text = serde_json::to_string_pretty(&scenario.to_json()).expect("a scenario is JSON");
        std::fs::write(&path, text + "\n").expect("the scenarios folder is writable");
    }
    let file = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let read = InputScenario::from_json(&file).unwrap_or_else(|e| panic!("{}: {e:?}", path.display()));
    assert_eq!(
        read.to_json(),
        scenario.to_json(),
        "{name} is not this test's scenario: run it with PONKO_UPDATE_SCENARIOS=1"
    );
}

#[test]
fn coin_dash_menus_lead_into_play_and_back_with_the_ui_checked_at_each_step() {
    // ANCHOR: menus
    // The options page is the engine's; its button "Done" is named `done`.
    let done = || ScenarioCheck::ui("done");
    let mut scenario = InputScenario::new()
        // Title: the options are not there yet.
        .expect(5, done().exists(false));
    // O opens the options: the rules change the screen in tick 10, and the
    // page is up when the next tick starts.
    scenario = tap(scenario, 10, Key::O).expect(11, done().shown(true).text("Done").focused(false));
    // The first row is the loudness of everything: a step quieter.
    scenario = tap(scenario, 14, Key::Left);
    // "Done" (clicked in frame 25) closes the page, and the game leaves the
    // screen in the next tick.
    scenario = scenario
        .expect(24, done().shown(true))
        .click(25, "done")
        .expect(26, done().exists(false));
    // Enter starts a round; Escape pauses it; Q goes back to the title.
    scenario = tap(scenario, 30, Key::Enter).expect(31, done().exists(false));
    scenario = tap(scenario, 40, Key::Escape).expect(41, done().exists(false));
    scenario = tap(scenario, 45, Key::Q);
    // The options again; Escape closes them.
    scenario = tap(scenario, 50, Key::O).expect(51, done().shown(true));
    scenario = tap(scenario, 55, Key::Escape)
        .expect(57, done().exists(false))
        .duration(60)
        .named("coin dash menus");
    // ANCHOR_END: menus
    same_as_file(&scenario, "menus.json");

    // Every frame, what was shown, for the screens the scenario can't name.
    let seen = Rc::new(RefCell::new(Vec::<(u64, Shown)>::new()));
    let log = seen.clone();
    let quieter = Rc::new(Cell::new(false));
    let heard = quieter.clone();
    let game = Game::new("coin dash menus", ARENA.x as u32, ARENA.y as u32)
        .seed(SEED)
        .headless_frames(true)
        .plugin(CoinDash)
        .system(move |ctx: &mut Ctx| {
            let shown = Shown {
                screen: screen(&ctx.world),
                settings_ui: ctx.options_open(),
            };
            heard.set(ctx.settings.volume("master") < 1.0);
            log.borrow_mut().push((ctx.time.sim_tick() - 1, shown));
        });
    let (world, report) = game.run_headless_scenario(scenario);
    report.assert_passed();

    let at = |tick: u64| seen.borrow()[tick as usize].1;
    let shown = |screen, settings_ui| Shown { screen, settings_ui };
    assert_eq!(at(5), shown(Screen::Title, false));
    assert_eq!(at(11), shown(Screen::Settings, true));
    assert_eq!(at(27), shown(Screen::Title, false));
    assert_eq!(at(31), shown(Screen::Playing, false));
    assert_eq!(at(41), shown(Screen::Paused, false));
    assert_eq!(at(46), shown(Screen::Title, false));
    assert_eq!(at(51), shown(Screen::Settings, true));
    assert_eq!(at(57), shown(Screen::Title, false));
    // The screens in order, each once: nothing in between.
    let mut order: Vec<Screen> = Vec::new();
    for (_, s) in seen.borrow().iter() {
        if order.last() != Some(&s.screen) {
            order.push(s.screen);
        }
    }
    use Screen::*;
    assert_eq!(order, [Title, Settings, Title, Playing, Paused, Title, Settings, Title]);
    // Left made it quieter, and a round was started.
    assert!(quieter.get(), "the options changed the volume");
    assert_eq!(world.resource::<Round>().number, 1);
}

#[test]
fn coin_dash_menus_fade_in_on_the_ui_clock() {
    // O opens the options in frame 26, Escape closes them in frame 40.
    let scenario = tap(tap(InputScenario::new(), 25, Key::O), 40, Key::Escape)
        .duration(70)
        .named("coin dash menu motion");
    // Every frame: the screen, how far its text has come in, and whether the
    // options are open.
    let seen = Rc::new(RefCell::new(Vec::<(Screen, f32, bool)>::new()));
    let log = seen.clone();
    let game = Game::new("coin dash menu motion", ARENA.x as u32, ARENA.y as u32)
        .seed(SEED)
        .headless_frames(true)
        .plugin(CoinDash)
        .system(move |ctx: &mut Ctx| {
            let text = ctx.world.resource::<MenuFade>().shown;
            log.borrow_mut().push((screen(&ctx.world), text, ctx.options_open()));
        });
    let (_, report) = game.run_headless_scenario(scenario);
    report.assert_passed();
    let seen = seen.borrow();
    let fades_in = |values: &[f32]| {
        values.iter().any(|&v| v > 0.0 && v < 1.0)
            && values.windows(2).all(|w| w[1] >= w[0])
            && values.last() == Some(&1.0)
    };
    // The title's text fades and rises in.
    let title: Vec<f32> = seen.iter().take_while(|s| s.0 == Screen::Title).map(|s| s.1).collect();
    assert!(fades_in(&title), "the title text fades in: {title:?}");
    // The options are open, and the title's text comes in again after them.
    assert!(seen.iter().any(|s| s.0 == Screen::Settings && s.2), "the options open");
    let back = seen.iter().rposition(|s| s.0 == Screen::Settings).unwrap() + 1;
    let after = &seen[back..];
    assert!(after.iter().all(|s| s.0 == Screen::Title && !s.2));
    let title_again: Vec<f32> = after.iter().map(|s| s.1).collect();
    assert!(fades_in(&title_again), "the title text fades in again: {title_again:?}");
}
