//! The player's settings: kept from one start to the next, applied before the
//! game's first frame, and read whatever the files look like.

use ponko::input::LookSettings;
use ponko::prelude::*;
use ponko::settings::{BindingDevice, BindingPart, RebindError};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Own {
    shake: bool,
    speed: f32,
}

impl Default for Own {
    fn default() -> Self {
        Self {
            shake: true,
            speed: 1.0,
        }
    }
}

/// An empty folder for one test's files.
fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("ponko-player-settings-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn keys(ctx: &mut Ctx) {
    let mut keys = ActionMap::default();
    keys.button("jump", (Key::Space, GamepadButton::South));
    keys.button("dash", Key::K);
    keys.axis2("move", ([Key::A, Key::D, Key::W, Key::S], GamepadStick::Left));
    ctx.input.set_actions(keys);
}

fn game(folder: &Path) -> Game {
    Game::new("t", 800, 600)
        .data_dir(folder)
        .player_settings::<Own>()
        .setup(keys)
}

fn read(folder: &Path, file: &str) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(folder.join(file)).unwrap()).unwrap()
}

#[test]
fn what_the_player_chose_is_there_at_the_next_start() {
    let folder = folder("kept");
    game(&folder).run_headless_with(1, |ctx| {
        assert!(ctx.settings.is_kept());
        let settings = &mut ctx.settings;
        settings.set_volume("music", 0.25);
        settings.set_volume("master", 0.5);
        settings.set_language("hr");
        settings.set_text_size(1.5);
        settings.set_reduced_motion(Some(true));
        settings.set_look(LookSettings {
            mouse: 1.5,
            ..LookSettings::default()
        });
        settings.set_vsync(false);
        settings.set_frame_limit(Some(30.0));
        settings.rebind("jump", Key::J).unwrap();
        settings.get_mut::<Own>().shake = false;
    });
    // What belongs to the computer isn't in the player's file.
    let (player, device) = (read(&folder, "settings.json"), read(&folder, "device.json"));
    assert!(player.get("vsync").is_none() && player.get("window").is_none());
    assert_eq!(device["vsync"], false);

    let seen = std::rc::Rc::new(std::cell::Cell::new(false));
    let saw = seen.clone();
    game(&folder)
        .setup(move |ctx: &mut Ctx| {
            saw.set(true);
            // Already in a setup, before the first frame.
            assert_eq!(ctx.ui.scale(), 1.5);
            assert_eq!(ctx.input.look.mouse, 1.5);
            assert!(!ctx.gfx.vsync());
            assert_eq!(ctx.gfx.frame_limit(), Some(30.0));
            assert_eq!(ctx.settings.volume("music"), 0.25);
            assert_eq!(ctx.settings.volume("sfx"), 1.0);
            assert_eq!(ctx.settings.reduced_motion(), Some(true));
            assert_eq!(ctx.settings.language(), Some("hr"));
            let own = ctx.settings.get::<Own>();
            assert_eq!((own.shake, own.speed), (false, 1.0));
        })
        .run_headless_with(1, |ctx| {
            let jump = Action::button((Key::J, GamepadButton::South));
            assert_eq!(ctx.input.actions().get("jump"), Some(&jump));
            assert_eq!(ctx.input.actions().get("dash"), Some(&Action::button(Key::K)));
        });
    assert!(seen.get());
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_field_that_is_missing_or_wrong_is_the_default_and_the_others_stay() {
    let folder = folder("older");
    let file = r#"{"volume": {"music": 0.5}, "text_size": "huge", "game": {"speed": 2.0, "gone": 1, "shake": "yes"},
        "bindings": {"version": 1, "bindings": {"dash": {"kind": "nonsense"}}}}"#;
    std::fs::write(folder.join("settings.json"), file).unwrap();
    std::fs::write(folder.join("device.json"), "{ not a file").unwrap();
    game(&folder).run_headless_with(1, |ctx| {
        assert_eq!(ctx.settings.volume("music"), 0.5);
        assert_eq!(ctx.settings.text_size(), 1.0);
        let own = Own {
            shake: true,
            speed: 2.0,
        };
        assert_eq!(ctx.settings.get::<Own>(), &own);
        assert_eq!(ctx.input.actions().get("dash"), Some(&Action::button(Key::K)));
        assert_eq!(ctx.settings.vsync(), None);
    });
    // Broken from end to end.
    std::fs::write(folder.join("settings.json"), [0xff, 0x00, 0x12]).unwrap();
    let _ = std::fs::remove_file(folder.join("settings.json.bak"));
    game(&folder).run_headless_with(1, |ctx| {
        assert_eq!(ctx.settings.volume("music"), 1.0);
        assert_eq!(ctx.settings.get::<Own>(), &Own::default());
    });
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_change_is_saved_a_moment_later_while_the_game_runs() {
    let folder = folder("later");
    let file = folder.join("settings.json");
    let (there, mut tick) = (file.clone(), 0);
    game(&folder)
        .sim_system(move |ctx: &mut Ctx| {
            tick += 1;
            // Asking for them in every tick doesn't put it off.
            ctx.settings.get_mut::<Own>().speed = 3.0;
            match tick {
                20 => assert!(!there.exists()),
                100 => assert!(there.exists()),
                _ => {}
            }
        })
        .run_headless(110);
    assert_eq!(read(&folder, "settings.json")["game"]["speed"], 3.0);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_taken_key_is_refused_or_swapped_and_the_games_own_come_back() {
    Game::new("t", 1, 1).setup(keys).run_headless_with(1, |ctx| {
        ctx.settings.reserve(Key::F5);
        let taken = ctx.settings.rebind("jump", Key::K).unwrap_err();
        assert_eq!(taken.to_string(), "K is already \"dash\"");
        assert!(matches!(
            ctx.settings.rebind("jump", Key::F5),
            Err(RebindError::Reserved(_))
        ));
        assert!(matches!(
            ctx.settings.rebind("fly", Key::F),
            Err(RebindError::NoSuchAction(_))
        ));
        // A direction can't be on a mouse button.
        let mouse = ctx.settings.rebind_part("move", BindingPart::Up, MouseButton::Left);
        assert!(matches!(mouse, Err(RebindError::WrongKind(_))));
        assert!(!ctx.settings.is_rebound("jump") && !ctx.settings.is_rebound("move"));

        ctx.settings
            .rebind_and_swap("jump", BindingPart::Whole, Key::K)
            .unwrap();
        let now = ctx.settings.bindings();
        assert_eq!(now.get("dash"), Some(&Action::button(Key::Space)));
        assert_eq!(now.get("jump"), Some(&Action::button((Key::K, GamepadButton::South))));

        // Two directions of one movement change places.
        ctx.settings.rebind_part("move", BindingPart::Up, Key::S).unwrap();
        let at = |ctx: &Ctx, part| ctx.settings.binding("move", part, BindingDevice::Keyboard);
        assert_eq!(at(ctx, BindingPart::Up), Some(Key::S.into()));
        assert_eq!(at(ctx, BindingPart::Down), Some(Key::W.into()));

        ctx.settings.reset_bindings();
        assert_eq!(at(ctx, BindingPart::Up), Some(Key::W.into()));
        assert!(!ctx.settings.is_rebound("jump") && !ctx.settings.is_rebound("dash"));
    });
}

/// A key is free for an action of another group, and an action that is held
/// for a while stays so on its new key.
#[test]
fn a_new_key_counts_in_its_group_and_keeps_how_it_is_pressed() {
    let hold = |key: Key| ButtonBinding::Hold {
        button: Box::new(key.into()),
        seconds: 0.5,
    };
    let setup = move |ctx: &mut Ctx| {
        let mut map = ActionMap::default();
        map.button("open", hold(Key::E));
        map.button("jump", Key::Space);
        map.button("confirm", Key::Enter);
        map.group("Menu", ["confirm"]);
        ctx.input.set_actions(map);
    };
    Game::new("groups", 1, 1).setup(setup).run_headless_with(0, move |ctx| {
        assert!(
            ctx.settings.rebind("jump", Key::E).is_err(),
            "held or not, it is the same key"
        );
        ctx.settings.rebind("confirm", Key::E).unwrap();
        ctx.settings.rebind("open", Key::F).unwrap();
        assert_eq!(ctx.settings.bindings().get("open"), Some(&Action::button(hold(Key::F))));
        ctx.settings
            .rebind_and_swap("jump", BindingPart::Whole, Key::F)
            .unwrap();
        assert_eq!(
            ctx.settings.bindings().get("open"),
            Some(&Action::button(hold(Key::Space)))
        );
    });
}

#[test]
fn the_players_keys_lie_over_bindings_the_game_sets_later() {
    let mut tick = 0;
    Game::new("t", 1, 1)
        .setup(keys)
        .sim_system(move |ctx: &mut Ctx| {
            tick += 1;
            match tick {
                1 => ctx.settings.rebind("jump", Key::J).unwrap(),
                2 => {
                    assert_eq!(
                        ctx.input.actions().get("jump"),
                        Some(&Action::button((Key::J, GamepadButton::South)))
                    );
                    // The game's bindings again, with a new action.
                    keys(ctx);
                    ctx.input.set_action("map", Action::button(Key::M));
                }
                3 => {
                    let now = ctx.input.actions();
                    assert_eq!(now.get("jump"), Some(&Action::button((Key::J, GamepadButton::South))));
                    assert_eq!(now.get("map"), Some(&Action::button(Key::M)));
                    ctx.settings.reset_binding("jump");
                }
                4 => {
                    let jump = Action::button((Key::Space, GamepadButton::South));
                    assert_eq!(ctx.input.actions().get("jump"), Some(&jump));
                }
                _ => {}
            }
        })
        .run_headless(5);
}

#[test]
fn a_headless_run_without_its_own_folder_leaves_the_players_files_alone() {
    Game::new("t", 1, 1)
        .app_id("ponko-player-settings-test")
        .player_settings::<Own>()
        .run_headless_with(1, |ctx| {
            assert!(!ctx.settings.is_kept());
            ctx.settings.set_volume("music", 0.1);
            assert_eq!(ctx.settings.volume("music"), 0.1);
        });
}

#[test]
#[should_panic(expected = "add `.player_settings::<")]
fn asking_for_settings_the_game_never_named_says_what_to_add() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        ctx.settings.get::<Own>();
    });
}
