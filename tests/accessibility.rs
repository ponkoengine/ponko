//! What players need to be able to play at all: captions, less movement, and
//! actions that a press starts and stops. Headless.

use ponko::actions::InputEvent;
use ponko::captions::Caption;
use ponko::options::OptionsPage;
use ponko::prelude::*;

fn game() -> Game {
    Game::new("accessibility", 1280, 720)
        .headless_frames(true)
        .player_settings::<()>()
}

/// What is on the screen, as a screen reader has it.
fn seen(ctx: &Ctx) -> String {
    ctx.ui.accessibility_tree().to_string()
}

fn sound(ctx: &mut Ctx, seconds: f32) -> Sound {
    ctx.audio.create(8000, &vec![0.1; (seconds * 8000.0) as usize])
}

/// Runs `step` with the number of each frame, for `frames` frames.
fn play(frames: u64, mut step: impl FnMut(&mut Ctx, u64) + 'static) {
    let ran = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = ran.clone();
    game()
        .system(move |ctx: &mut Ctx| {
            step(ctx, count.get());
            count.set(count.get() + 1);
        })
        .run_headless(frames);
    assert!(ran.get() >= frames);
}

#[test]
fn a_caption_names_the_speaker_and_points_at_them_until_it_was_read() {
    play(200, |ctx, frame| match frame {
        0 => {
            let voice = sound(ctx, 0.1);
            let line = ctx.audio.play(voice);
            let place = vec2(-900.0, 300.0);
            ctx.caption(line, Caption::new("The bridge is out!").speaker("Captain").at(place));
        }
        2 => {
            let seen = seen(ctx);
            for part in ["Captain:", "The bridge is out!", "←"] {
                assert!(seen.contains(part), "no {part:?} in\n{seen}");
            }
        }
        // 1.72 seconds are enough to read it, and the sound is over.
        199 => {
            assert_eq!(ctx.captions().count(), 0);
            assert!(!seen(ctx).contains("The bridge is out!"));
        }
        _ => {}
    });
}

#[test]
fn a_caption_stays_as_long_as_its_sound() {
    play(200, |ctx, frame| match frame {
        0 => {
            let rain = sound(ctx, 60.0);
            let playing = ctx.audio.play(rain);
            ctx.caption(playing, "[Rain]");
        }
        199 => assert_eq!(ctx.captions().collect::<Vec<_>>(), ["[Rain]"]),
        _ => {}
    });
}

#[test]
fn a_caption_goes_while_a_paused_game_is_stepped() {
    play(200, |ctx, frame| {
        if frame == 0 {
            let voice = sound(ctx, 0.1);
            let line = ctx.audio.play(voice);
            ctx.caption(line, "[Thunder]");
            ctx.time.pause();
        }
        ctx.time.step();
        if frame == 199 {
            assert_eq!(ctx.captions().count(), 0);
        }
    });
}

#[test]
fn what_a_skipped_scene_would_still_say_is_not_shown() {
    play(20, |ctx, frame| {
        let say = |text: &'static str| {
            move |ctx: &mut Ctx| {
                let voice = sound(ctx, 5.0);
                let line = ctx.audio.play(voice);
                ctx.caption(line, text);
            }
        };
        match frame {
            0 => {
                let scene = Sequence::new()
                    .call(say("Who is there?"))
                    .wait(9.0)
                    .call(say("Nobody."));
                ctx.sequences.play("scene", &scene);
            }
            10 => {
                assert_eq!(ctx.captions().collect::<Vec<_>>(), ["Who is there?"]);
                ctx.sequences.skip("scene");
                ctx.clear_captions();
            }
            15 => {
                assert_eq!(ctx.captions().count(), 0);
                say("Hello?")(ctx);
                assert_eq!(
                    ctx.captions().collect::<Vec<_>>(),
                    ["Hello?"],
                    "after the scene all is as before"
                );
            }
            _ => {}
        }
    });
}

#[test]
fn at_most_three_captions_are_up_and_the_same_text_is_one() {
    play(4, |ctx, frame| match frame {
        0 => {
            let step = sound(ctx, 1.0);
            for text in ["one", "two", "three", "three", "four"] {
                let playing = ctx.audio.play(step);
                ctx.caption(playing, text);
            }
            assert_eq!(ctx.captions().collect::<Vec<_>>(), ["two", "three", "four"]);
        }
        2 => {
            let seen = seen(ctx);
            assert!(seen.contains("four") && !seen.contains("one"), "{seen}");
            ctx.clear_captions();
        }
        3 => assert!(!seen(ctx).contains("four")),
        _ => {}
    });
}

#[test]
fn a_player_without_captions_sees_none() {
    play(4, |ctx, frame| match frame {
        0 => {
            ctx.settings.set_captions(false);
            let door = sound(ctx, 5.0);
            let playing = ctx.audio.play(door);
            ctx.caption(playing, "[A door creaks]");
        }
        2 => {
            assert!(!seen(ctx).contains("[A door creaks]"));
            ctx.settings.set_captions(true);
        }
        3 => assert!(!ctx.settings.captions() || ctx.captions().count() == 1),
        _ => {}
    });
}

fn key(ctx: &mut Ctx, key: Key, down: bool) {
    ctx.input.feed(InputEvent::Key(key, down));
}

#[test]
fn one_press_starts_an_action_and_the_next_one_stops_it() {
    play(16, |ctx, frame| {
        let run = ctx.input.action_down("run");
        match frame {
            0 => {
                ctx.input.set_action("run", Action::button(Key::LeftShift));
                ctx.settings.set_press_once("run", true);
            }
            2 => key(ctx, Key::LeftShift, true),
            4 => {
                assert!(run);
                key(ctx, Key::LeftShift, false);
            }
            6 => {
                assert!(run, "it goes on without the finger");
                key(ctx, Key::LeftShift, true);
            }
            8 => {
                assert!(!run, "the second press stops it");
                key(ctx, Key::LeftShift, false);
                ctx.settings.set_press_once("run", false);
            }
            10 => key(ctx, Key::LeftShift, true),
            12 => {
                assert!(run);
                key(ctx, Key::LeftShift, false);
            }
            14 => assert!(!run, "held, as every action is at first"),
            _ => {}
        }
    });
}

#[test]
fn the_players_choice_of_less_movement_goes_before_the_games() {
    play(6, |ctx, frame| match frame {
        0 => {
            ctx.ui.set_reduced_motion(true);
            ctx.settings.set_reduced_motion(Some(false));
        }
        2 => {
            assert!(!ctx.ui.reduced_motion());
            ctx.settings.set_reduced_motion(None);
        }
        4 => assert!(ctx.ui.reduced_motion(), "the game's own choice is back"),
        _ => {}
    });
}

/// Presses the tab called `name`.
fn tab(ctx: &mut Ctx, name: &str) {
    let tree = ctx.ui.accessibility_tree();
    let tab = tree.nodes().iter().find(|node| node.focusable && node.name == name);
    let tab = tab.unwrap_or_else(|| panic!("no tab {name:?} in\n{tree}")).id;
    assert!(ctx.ui.set_focus(tab));
    key(ctx, Key::Enter, true);
    key(ctx, Key::Enter, false);
}

#[test]
fn the_options_page_has_captions_and_hold_or_press() {
    play(12, |ctx, frame| match frame {
        0 => {
            ctx.input.set_action("run", Action::button(Key::LeftShift));
            ctx.settings.set_press_once("run", true);
            ctx.open_options(OptionsPage::default().captions().hold_or_press("run"));
        }
        3 => tab(ctx, "Controls"),
        6 => {
            let seen = seen(ctx);
            assert!(seen.contains("Press to start, press to stop"), "{seen}");
            tab(ctx, "Accessibility");
        }
        9 => {
            let seen = seen(ctx);
            assert!(seen.contains("Captions for sounds"), "{seen}");
        }
        _ => {}
    });
}
