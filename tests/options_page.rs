//! The ready-made options page, driven as a player does: with the keyboard
//! and a controller, headless.

use ponko::actions::InputEvent;
use ponko::locale::{StringTable, Strings};
use ponko::options::{OptionsPage, OptionsTab};
use ponko::prelude::*;
use ponko::ui::UiId;
use ponko::window::WindowMode;
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize)]
struct Own {
    shake: bool,
    speed: f32,
    crosshair: usize,
}

fn page() -> OptionsPage {
    OptionsPage::default()
        .rename_action("jump", "options.jump")
        .toggle("Game", "Screen shake", |s: &mut Own| &mut s.shake)
        .slider("Game", "Speed", 0.0..=2.0, |s: &mut Own| &mut s.speed)
        .choice("Game", "Crosshair", ["Dot", "Cross"], |s: &mut Own| &mut s.crosshair)
}

fn game() -> Game {
    Game::new("options", 1280, 800)
        .headless_frames(true)
        .player_settings::<Own>()
        .setup(|ctx: &mut Ctx| {
            let mut keys = ActionMap::default();
            keys.button("jump", (Key::Space, GamepadButton::South));
            keys.button("dash", Key::K);
            keys.axis2("move", ([Key::A, Key::D, Key::W, Key::S], GamepadStick::Left));
            ctx.input.set_actions(keys);
            ctx.audio.bus("sfx");
            ctx.audio.bus("music");
            let mut strings = Strings::default();
            let mut english = StringTable::new("en");
            english.set("options.jump", "Hop");
            strings.insert(english);
            let mut german = StringTable::new("de");
            german.set("options.jump", "Springen");
            german.set("options.sound", "Ton");
            strings.insert(german);
            ctx.world.insert_resource(strings);
        })
}

/// What is on the screen, as a screen reader has it.
fn seen(ctx: &Ctx) -> String {
    ctx.ui.accessibility_tree().to_string()
}

/// The control that a screen reader calls `name`.
fn control(ctx: &Ctx, name: &str) -> UiId {
    let tree = ctx.ui.accessibility_tree();
    let found = tree.nodes().iter().find(|node| node.focusable && node.name == name);
    found.unwrap_or_else(|| panic!("no control {name:?} in\n{tree}")).id
}

/// The button actions that have `key`.
fn using(ctx: &Ctx, key: Key) -> Vec<&str> {
    let has = |action: &Action| action.buttons().contains(&ButtonBinding::Key(key));
    let actions = ctx.input.actions().iter();
    actions.filter(|(_, a)| has(a)).map(|(name, _)| name).collect()
}

fn tap(ctx: &mut Ctx, key: Key) {
    ctx.input.feed(InputEvent::Key(key, true));
    ctx.input.feed(InputEvent::Key(key, false));
}

fn press(ctx: &mut Ctx, button: GamepadButton) {
    let pad = Gamepad::from_slot(0).unwrap();
    ctx.input.feed(InputEvent::GamepadConnected(pad));
    ctx.input.feed(InputEvent::GamepadButton(pad, button, true));
    ctx.input.feed(InputEvent::GamepadButton(pad, button, false));
}

/// Runs `steps`, one in each third frame, so that each sees what the one
/// before it did.
fn play(steps: Vec<fn(&mut Ctx)>) {
    let (mut frame, count) = (0, steps.len());
    let done = std::rc::Rc::new(std::cell::Cell::new(0));
    let ran = done.clone();
    game()
        .system(move |ctx: &mut Ctx| {
            if frame % 3 == 0
                && let Some(step) = steps.get(frame / 3)
            {
                step(ctx);
                ran.set(ran.get() + 1);
            }
            frame += 1;
        })
        .run_headless(3 * count as u64 + 3);
    assert_eq!(done.get(), count);
}

fn open(ctx: &mut Ctx) {
    ctx.open_options(page());
}

/// Opens the tab called `name`.
fn tab(ctx: &mut Ctx, name: &str) {
    let tab = control(ctx, name);
    assert!(ctx.ui.set_focus(tab));
    tap(ctx, Key::Enter);
}

#[test]
fn the_keyboard_changes_what_the_game_and_the_engine_keep() {
    play(vec![
        open,
        |ctx| {
            // The game's own tab is first, with the first row ready.
            let shake = control(ctx, "Screen shake");
            assert_eq!(ctx.ui.focus(), Some(shake));
            tap(ctx, Key::Enter);
        },
        |ctx| {
            assert!(ctx.settings.get::<Own>().shake);
            let speed = control(ctx, "Speed");
            ctx.ui.set_focus(speed);
            tap(ctx, Key::Right);
        },
        |ctx| {
            assert!(ctx.settings.get::<Own>().speed > 0.0);
            tab(ctx, "Sound");
        },
        |ctx| {
            let music = control(ctx, "Music");
            ctx.ui.set_focus(music);
            tap(ctx, Key::Left);
        },
        |ctx| {
            assert!(ctx.settings.volume("music") < 1.0);
            assert_eq!(ctx.settings.volume("sfx"), 1.0);
            let defaults = control(ctx, "Defaults");
            ctx.ui.set_focus(defaults);
            tap(ctx, Key::Enter);
        },
        // The question opens with "Set back" ready.
        |ctx| tap(ctx, Key::Enter),
        |ctx| {
            assert_eq!(ctx.settings.volume("music"), 1.0);
            assert!(ctx.settings.get::<Own>().shake, "another tab stays as it is");
            ctx.settings.set_language("de");
        },
        |ctx| {
            assert!(seen(ctx).contains("\"Ton\""), "{}", seen(ctx));
            tap(ctx, Key::Escape);
        },
        |ctx| assert_eq!(ctx.ui.top_screen(), None),
    ]);
}

#[test]
fn a_key_is_bound_anew_and_a_taken_one_can_be_swapped() {
    play(vec![
        open,
        |ctx| tab(ctx, "Controls"),
        |ctx| {
            assert!(seen(ctx).contains("Hop, Controller: South"), "{}", seen(ctx));
            let jump = control(ctx, "Hop, Keyboard: Space");
            ctx.ui.set_focus(jump);
            tap(ctx, Key::Enter);
        },
        |ctx| tap(ctx, Key::J),
        |ctx| {
            assert_eq!(using(ctx, Key::J), ["jump"]);
            let jump = control(ctx, "Hop, Keyboard: J");
            ctx.ui.set_focus(jump);
            tap(ctx, Key::Enter);
        },
        |ctx| tap(ctx, Key::K),
        |ctx| {
            assert!(seen(ctx).contains("K is already used for “Dash”"), "{}", seen(ctx));
            assert_eq!(using(ctx, Key::K), ["dash"]);
            tap(ctx, Key::Enter);
        },
        |ctx| {
            assert_eq!(using(ctx, Key::K), ["jump"]);
            assert_eq!(using(ctx, Key::J), ["dash"]);
            control(ctx, "Hop, Keyboard: K");
            control(ctx, "Dash, Keyboard: J");
            control(ctx, "Move: up, Keyboard: W");
        },
    ]);
}

#[test]
fn a_controller_goes_from_tab_to_tab_and_closes_the_page() {
    play(vec![
        open,
        |ctx| press(ctx, GamepadButton::RightBumper),
        |ctx| {
            control(ctx, "Music");
            press(ctx, GamepadButton::DPadDown);
        },
        |ctx| press(ctx, GamepadButton::DPadLeft),
        |ctx| {
            assert!(ctx.settings.volume("master") < 1.0, "{}", seen(ctx));
            // Nothing to the side of the tab is on the way back.
            press(ctx, GamepadButton::DPadUp);
        },
        |ctx| {
            assert_eq!(ctx.ui.focus(), Some(control(ctx, "Sound")));
            press(ctx, GamepadButton::East);
        },
        |ctx| assert_eq!(ctx.ui.top_screen(), None),
    ]);
}

#[test]
fn a_new_window_mode_goes_back_when_nobody_says_that_it_can_be_seen() {
    let mut frame = 0;
    game()
        .system(move |ctx: &mut Ctx| {
            match frame {
                0 => open(ctx),
                3 => tab(ctx, "Video"),
                6 => {
                    let mode = control(ctx, "Window");
                    ctx.ui.set_focus(mode);
                    tap(ctx, Key::Enter);
                }
                9 => tap(ctx, Key::Down),
                12 => tap(ctx, Key::Enter),
                15 => {
                    assert_ne!(ctx.window.settings().mode, WindowMode::Windowed);
                    assert!(seen(ctx).contains("Keep this picture?"), "{}", seen(ctx));
                    assert_eq!(ctx.ui.focus(), Some(control(ctx, "Go back")));
                }
                700 => {
                    assert_eq!(ctx.window.settings().mode, WindowMode::Windowed);
                    assert!(!seen(ctx).contains("Keep this picture?"));
                }
                _ => {}
            }
            frame += 1;
        })
        .run_headless(702);
}

#[test]
fn a_part_can_be_left_out() {
    let mut frame = 0;
    game()
        .system(move |ctx: &mut Ctx| {
            match frame {
                0 => drop(
                    ctx.open_options(
                        OptionsPage::default()
                            .without(OptionsTab::Video)
                            .without_volume("music"),
                    ),
                ),
                3 => {
                    let seen = seen(ctx);
                    assert!(seen.contains("\"Sound\"") && !seen.contains("\"Video\""), "{seen}");
                    assert!(
                        seen.contains("\"Sound effects\"") && !seen.contains("\"Music\""),
                        "{seen}"
                    );
                }
                _ => {}
            }
            frame += 1;
        })
        .run_headless(5);
}
