//! Typing without keys: a controller confirms a text field, the engine's
//! keyboard opens, and what it types reaches the field as from a real one.
use ponko::actions::InputEvent;
use ponko::input::{Gamepad, GamepadButton};
use ponko::locale::StringTable;
use ponko::prelude::*;
use ponko::ui::{OnscreenKeyboard, UiEvent};

const WINDOW: (u32, u32) = (960, 540);

/// A form with a name and a number, near the lower edge.
#[derive(Clone, Copy)]
struct Form {
    name: UiId,
    age: UiId,
}

/// What happened to the form.
#[derive(Default)]
struct Told(Vec<UiEvent>);

fn pad() -> Gamepad {
    Gamepad::from_slot(0).expect("the first slot")
}

/// Plays `steps`, one in each frame, and hands the end to `check`.
fn play(language: &'static str, steps: Vec<Step>, check: impl FnOnce(&mut Ctx, Form) + 'static) {
    let mut steps = steps.into_iter();
    let mut check = Some(check);
    let frames = steps.len() as u64 * 2 + 4;
    let mut frame = 0;
    Game::new("typing", WINDOW.0, WINDOW.1)
        .headless_frames(true)
        .system(move |ctx: &mut Ctx| {
            let events: Vec<_> = ctx.ui.events().collect();
            ctx.world.resource_mut::<Told>().0.extend(events);
            frame += 1;
            let form = *ctx.world.resource::<Form>();
            // Every second frame is without input: buttons are let go.
            if frame % 2 == 1 {
                return;
            }
            match steps.next() {
                Some(Step::Pad(button)) => {
                    ctx.input.feed(InputEvent::GamepadButton(pad(), button, true));
                    ctx.input.feed(InputEvent::GamepadButton(pad(), button, false));
                }
                Some(Step::Key(name)) => {
                    let key = key(ctx, name);
                    assert!(ctx.ui.set_focus(key), "{name} can't have the focus");
                    ctx.input
                        .feed(InputEvent::GamepadButton(pad(), GamepadButton::South, true));
                    ctx.input
                        .feed(InputEvent::GamepadButton(pad(), GamepadButton::South, false));
                }
                Some(Step::Do(act)) => act(ctx, form),
                None => {
                    if let Some(check) = check.take() {
                        check(ctx, form);
                    }
                }
            }
        })
        .run_headless_with(frames, move |ctx| {
            ctx.world.insert_resource(Told::default());
            let mut strings = ponko::locale::Strings::default();
            strings.insert(StringTable::new(language));
            ctx.world.insert_resource(strings);
            let ui = &mut ctx.ui;
            let root = ui.root().layout(UiLayout::fill().padding(20.0)).id();
            ui.panel(root).layout(UiLayout::row(400.0));
            let name = ui
                .text_input(root)
                .layout(UiLayout::fixed(300.0, 36.0))
                .max_length(8)
                .id();
            let age = ui.number_field(root, 0.0).id();
            ui.set_number_range(age, 0.0, 120.0, 1.0);
            ui.push_modeless(root);
            ui.set_focus(name);
            ctx.world.insert_resource(Form { name, age });
            ctx.input.feed(InputEvent::GamepadConnected(pad()));
        });
}

enum Step {
    /// A button of the controller.
    Pad(GamepadButton),
    /// The key of the keyboard that is called so, confirmed.
    Key(&'static str),
    Do(fn(&mut Ctx, Form)),
}

use GamepadButton::{East, North, South, Start, West};
use Step::{Do, Key, Pad};

/// The key that a screen reader calls `name`.
fn key(ctx: &Ctx, name: &str) -> UiId {
    let tree = ctx.ui.accessibility_tree();
    let node = tree.nodes().iter().find(|n| n.name == name && ctx.ui.is_shown(n.id));
    node.unwrap_or_else(|| panic!("no key is called {name}")).id
}

fn told(ctx: &Ctx, what: UiEvent) -> usize {
    ctx.world.resource::<Told>().0.iter().filter(|e| **e == what).count()
}

#[test]
fn a_name_is_typed_with_a_controller_alone() {
    let steps = vec![
        Pad(South),
        Do(|ctx, form| {
            assert_eq!(ctx.ui.onscreen_keyboard_field(), Some(form.name));
            assert_eq!(told(ctx, UiEvent::Submitted(form.name)), 0);
            // The field is above the keyboard now.
            let covered = ctx.window.keyboard_inset();
            let field = ctx.ui.rect(form.name).expect("it is laid out");
            assert!(covered > 100.0, "{covered}");
            assert!(
                field.max.y < WINDOW.1 as f32 - covered && field.min.y >= 0.0,
                "{field:?}"
            );
        }),
        // An empty field starts with a capital.
        Key("A"),
        Key("n"),
        Key("x"),
        Pad(West),
        Key("n"),
        Pad(North),
        Key("Shift"),
        Key("B"),
        Pad(Start),
    ];
    play("en", steps, |ctx, form| {
        assert_eq!(ctx.ui.text(form.name), Some("Ann B"));
        assert_eq!(told(ctx, UiEvent::Submitted(form.name)), 1);
        assert_eq!(told(ctx, UiEvent::Changed(form.name)), 7);
        assert_eq!(
            ctx.world.resource::<Told>().0.len(),
            8,
            "its own keys tell the game nothing"
        );
        assert_eq!(ctx.ui.onscreen_keyboard_field(), None);
        assert_eq!(ctx.ui.focus(), Some(form.name));
        assert_eq!(ctx.window.keyboard_inset(), 0.0);
    });
}

#[test]
fn it_has_the_letters_of_the_language_and_east_closes_it() {
    let steps = vec![
        Pad(South),
        Key("Ä"),
        Key("ß"),
        Key("?#+"),
        Key("@"),
        Key("ABC"),
        Key("z"),
        Pad(East),
    ];
    play("de", steps, |ctx, form| {
        assert_eq!(ctx.ui.text(form.name), Some("Äß@z"), "what was typed stays");
        assert_eq!(told(ctx, UiEvent::Submitted(form.name)), 0);
        assert_eq!(ctx.ui.onscreen_keyboard_field(), None);
        assert!(ctx.ui.top_screen().is_some(), "only the keyboard closed");
    });
    play(
        "ru",
        vec![Pad(South), Key("Ж"), Key("ABC"), Key("q"), Pad(Start)],
        |ctx, form| {
            assert_eq!(ctx.ui.text(form.name), Some("Жq"));
        },
    );
}

#[test]
fn a_held_key_offers_its_accents() {
    let steps = vec![
        Pad(South),
        Key("R"),
        Do(|ctx, _| {
            let e = key(ctx, "e");
            ctx.ui.set_focus(e);
            ctx.input.feed(InputEvent::GamepadButton(pad(), South, true));
        }),
    ];
    let wait = (0..40).map(|_| Do(|_, _| {}));
    let then = [
        Do(|ctx, form| {
            assert_eq!(ctx.ui.text(form.name), Some("Re"), "typed when it was pressed");
            ctx.input.feed(InputEvent::GamepadButton(pad(), South, false));
        }),
        Key("é"),
        Key("e"),
        Pad(Start),
    ];
    play(
        "en",
        steps.into_iter().chain(wait).chain(then).collect(),
        |ctx, form| {
            assert_eq!(ctx.ui.text(form.name), Some("Rée"));
        },
    );
}

#[test]
fn a_number_field_gets_digits() {
    let steps = vec![
        Do(|ctx, form| {
            ctx.ui.set_focus(form.age);
        }),
        Pad(South),
        Do(|ctx, _| {
            assert!(
                !ctx.ui
                    .accessibility_tree()
                    .nodes()
                    .iter()
                    .any(|n| n.name == "a" || n.name == "-")
            )
        }),
        Key("4"),
        Key("2"),
        Pad(Start),
    ];
    play("en", steps, |ctx, form| {
        assert_eq!(ctx.ui.number(form.age), Some(42.0));
        assert_eq!(told(ctx, UiEvent::Changed(form.age)), 1);
    });
}

#[test]
fn never_leaves_the_field_to_the_game_and_real_keys_close_it() {
    let steps = vec![
        Do(|ctx, _| ctx.ui.set_onscreen_keyboard(OnscreenKeyboard::Never)),
        Pad(South),
        Do(|ctx, form| {
            assert_eq!(ctx.ui.onscreen_keyboard_field(), None);
            assert_eq!(told(ctx, UiEvent::Submitted(form.name)), 1);
            ctx.ui.set_onscreen_keyboard(OnscreenKeyboard::Auto);
        }),
        Pad(South),
        Key("H"),
        Do(|ctx, _| ctx.input.feed_text("i")),
    ];
    play("en", steps, |ctx, form| {
        assert_eq!(ctx.ui.text(form.name), Some("Hi"));
        assert_eq!(ctx.ui.onscreen_keyboard_field(), None);
    });
}

/// On a Deck a controller that confirms a text field gets Steam's keyboard,
/// and the engine's own stays away; elsewhere it is the other way round.
#[cfg(feature = "steam")]
#[test]
fn a_deck_opens_steams_keyboard_for_a_text_field() {
    for deck in [true, false] {
        let (steam, fake) = ponko::steam::Steam::fake();
        fake.set_steam_deck(deck);
        let pad = pad();
        Game::new("deck", 1280, 800)
            .headless_frames(true)
            .system(move |ctx: &mut Ctx| {
                if ctx.time.frame() == 2 {
                    ctx.input
                        .feed(InputEvent::GamepadButton(pad, GamepadButton::South, true));
                }
                if ctx.time.frame() == 5 {
                    assert_eq!(ctx.ui.onscreen_keyboard_field().is_some(), !deck);
                }
            })
            .run_headless_with(6, move |ctx| {
                let root = ctx.ui.root().layout(UiLayout::fill()).id();
                let name = ctx.ui.text_input(root).layout(UiLayout::fixed(300.0, 40.0)).id();
                ctx.ui.push_modeless(root);
                ctx.ui.set_focus(name);
                ctx.input.feed(InputEvent::GamepadConnected(pad));
                ctx.world.insert_resource(steam);
            });
        assert_eq!(fake.keyboard_open(), deck);
    }
}
