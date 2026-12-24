//! Controllers through the fake gamepad backend: identity and families,
//! rumble, motion, hot-plug slots, players, the last used device and the
//! prompts that follow it. Everything runs headless; what reaches
//! `FakeGamepads` is what a real backend would be told.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use ponko::actions::InputEvent;
use ponko::input::{
    ControllerFamily, DeviceKey, FakeGamepads, Gamepad, GamepadAxis, GamepadButton, GamepadCapabilities, GamepadInfo,
    GamepadMotion, GamepadStick, Glyph, InputDevice, KeyboardHalf, MotorLevels, Rumble,
};
use ponko::prelude::*;
use ponko::scenario::InputScenario;

/// Runs `frames` headless frames reading pads from `fake`; `each`
/// runs in a simulation system with the frame number (0 first). What the
/// fake is told during frame `n` reaches `ctx.input` in frame `n + 1`.
fn run(fake: &FakeGamepads, frames: u64, mut each: impl FnMut(&mut Ctx, u64) + 'static) {
    let mut frame = 0;
    Game::new("controllers", 1, 1)
        .gamepad_backend(fake.clone())
        .sim_system(move |ctx: &mut Ctx| {
            each(ctx, frame);
            frame += 1;
        })
        .run_headless(frames);
}

fn pad(slot: usize) -> Gamepad {
    Gamepad::from_slot(slot).unwrap()
}

fn rumbling() -> GamepadInfo {
    GamepadInfo::new("Pad").capabilities(GamepadCapabilities {
        rumble: true,
        trigger_rumble: true,
        motion: true,
        ..Default::default()
    })
}

#[test]
fn a_connected_pad_reports_its_name_ids_family_and_capabilities() {
    let fake = FakeGamepads::new();
    fake.connect(rumbling().ids(0x054c, 0x0ce6));
    run(&fake, 1, |ctx, _| {
        assert_eq!(ctx.input.gamepads(), [pad(0)]);
        let info = ctx.input.gamepad_info(pad(0)).unwrap();
        assert_eq!(info.name, "Pad");
        assert_eq!((info.vendor_id, info.product_id), (Some(0x054c), Some(0x0ce6)));
        assert_eq!(info.family, ControllerFamily::PlayStation);
        assert!(info.capabilities.rumble && info.capabilities.motion);
        assert_eq!(ctx.input.gamepads_connected().collect::<Vec<_>>(), [pad(0)]);
    });
}

#[test]
fn families_are_detected_from_vendor_ids_and_names() {
    let detect = ControllerFamily::detect;
    assert_eq!(detect(Some(0x045e), Some(0x02ea), ""), ControllerFamily::Xbox);
    assert_eq!(
        detect(Some(0x054c), None, "Wireless Controller"),
        ControllerFamily::PlayStation
    );
    assert_eq!(detect(Some(0x057e), None, ""), ControllerFamily::Nintendo);
    assert_eq!(detect(None, None, "Xbox Controller"), ControllerFamily::Xbox);
    assert_eq!(detect(None, None, "PS4 Controller"), ControllerFamily::PlayStation);
    assert_eq!(detect(None, None, "Joy-Con (L/R)"), ControllerFamily::Nintendo);
    assert_eq!(detect(Some(0x1234), None, "USB Gamepad"), ControllerFamily::Generic);
}

#[test]
fn the_family_can_be_overridden_until_the_pad_leaves() {
    let fake = FakeGamepads::new();
    let device = fake.connect(GamepadInfo::new("Xbox Controller"));
    let script = fake.clone();
    run(&fake, 4, move |ctx, frame| match frame {
        0 => {
            assert_eq!(ctx.input.gamepad_family(pad(0)), ControllerFamily::Xbox);
            ctx.input.set_gamepad_family(pad(0), ControllerFamily::Nintendo);
            assert_eq!(ctx.input.gamepad_family(pad(0)), ControllerFamily::Nintendo);
            script.disconnect(device);
            script.reconnect(device);
        }
        1 => assert_eq!(
            ctx.input.gamepad_family(pad(0)),
            ControllerFamily::Xbox,
            "detected again"
        ),
        _ => {}
    });
}

#[test]
fn rumble_reaches_the_backend_and_stops_after_its_time() {
    let fake = FakeGamepads::new();
    let device = fake.connect(rumbling());
    let script = fake.clone();
    // 60 Hz frames: 0.1 s is six frames.
    run(&fake, 12, move |ctx, frame| {
        if frame == 0 {
            ctx.input.rumble(pad(0), Rumble::new(0.8, 0.4).seconds(0.1));
            assert_eq!(ctx.input.rumble_levels(pad(0)).strong, 0.8);
        }
        if frame == 2 {
            let sent = script.rumble(device);
            assert_eq!((sent.strong, sent.weak), (0.8, 0.4), "sent at the next frame's start");
        }
        if frame == 11 {
            assert!(ctx.input.rumble_levels(pad(0)).is_off());
            assert!(script.rumble(device).is_off(), "stopped after 0.1 s");
            assert_eq!(script.rumble_changes(device), 2, "one start, one stop: not every frame");
        }
    });
}

#[test]
fn trigger_motors_reach_the_backend_and_values_are_clamped() {
    let fake = FakeGamepads::new();
    let device = fake.connect(rumbling());
    run(&fake, 2, |ctx, frame| {
        if frame == 0 {
            ctx.input.rumble(
                pad(0),
                Rumble::new(2.0, f32::NAN).triggers(-1.0, 0.7).seconds(f32::INFINITY),
            );
        }
    });
    assert_eq!(fake.rumble(device), MotorLevels::new(1.0, 0.0).triggers(0.0, 0.7));
}

#[test]
fn stop_rumble_and_focus_loss_turn_the_motors_off() {
    let fake = FakeGamepads::new();
    let device = fake.connect(rumbling());
    let script = fake.clone();
    run(&fake, 6, move |ctx, frame| match frame {
        0 => ctx.input.rumble(pad(0), Rumble::new(1.0, 1.0).seconds(60.0)),
        2 => {
            assert!(!script.rumble(device).is_off());
            ctx.input.stop_rumble(pad(0));
        }
        3 => {
            assert!(script.rumble(device).is_off(), "stopped");
            ctx.input.rumble(pad(0), Rumble::new(1.0, 1.0).seconds(60.0));
        }
        4 => ctx.input.feed(InputEvent::FocusLost),
        5 => assert!(script.rumble(device).is_off(), "focus loss stops rumble"),
        _ => {}
    });
}

#[test]
fn rumble_on_an_empty_slot_does_nothing() {
    let fake = FakeGamepads::new();
    run(&fake, 2, |ctx, _| {
        ctx.input.rumble(pad(3), Rumble::new(1.0, 1.0));
        assert!(ctx.input.rumble_levels(pad(3)).is_off());
    });
}

#[test]
fn a_reconnected_pad_gets_its_old_slot_back() {
    let fake = FakeGamepads::new();
    let a = fake.connect(GamepadInfo::new("A"));
    let _b = fake.connect(GamepadInfo::new("B"));
    let script = fake.clone();
    run(&fake, 4, move |ctx, frame| match frame {
        0 => {
            assert_eq!(ctx.input.gamepads(), [pad(0), pad(1)]);
            script.disconnect(a);
            script.connect(GamepadInfo::new("C"));
        }
        1 => {
            assert_eq!(ctx.input.gamepads_disconnected().collect::<Vec<_>>(), [pad(0)]);
            assert_eq!(ctx.input.gamepads_connected().collect::<Vec<_>>(), [pad(2)]);
            assert_eq!(ctx.input.gamepads(), [pad(1), pad(2)], "C skips the slot A left");
            script.reconnect(a);
        }
        2 => {
            assert_eq!(ctx.input.gamepads(), [pad(0), pad(1), pad(2)]);
            assert_eq!(ctx.input.gamepad_info(pad(0)).unwrap().name, "A", "A is back in slot 0");
        }
        _ => {}
    });
}

#[test]
fn a_new_pad_takes_a_waiting_slot_when_no_other_is_free() {
    let fake = FakeGamepads::new();
    let keys: Vec<DeviceKey> = (0..ponko::input::MAX_GAMEPADS)
        .map(|i| fake.connect(GamepadInfo::new(format!("{i}"))))
        .collect();
    let script = fake.clone();
    run(&fake, 3, move |ctx, frame| match frame {
        0 => {
            assert_eq!(ctx.input.gamepads().len(), ponko::input::MAX_GAMEPADS);
            script.disconnect(keys[3]);
            script.connect(GamepadInfo::new("new"));
        }
        1 => assert_eq!(ctx.input.gamepad_info(pad(3)).unwrap().name, "new"),
        _ => {}
    });
}

#[test]
fn unplugging_releases_held_buttons_this_frame() {
    let fake = FakeGamepads::new();
    let device = fake.connect(GamepadInfo::new("Pad"));
    let script = fake.clone();
    run(&fake, 3, move |ctx, frame| match frame {
        0 => script.press(device, GamepadButton::South),
        1 => {
            assert!(ctx.input.gamepad_down(pad(0), GamepadButton::South));
            script.disconnect(device);
        }
        2 => {
            assert!(ctx.input.gamepad_released(pad(0), GamepadButton::South));
            assert!(ctx.input.gamepads().is_empty());
            assert!(ctx.input.gamepad_info(pad(0)).is_none());
        }
        _ => {}
    });
}

#[test]
fn players_keep_their_pad_while_it_is_unplugged_and_back() {
    let fake = FakeGamepads::new();
    let first = fake.connect(GamepadInfo::new("One"));
    let second = fake.connect(GamepadInfo::new("Two"));
    let script = fake.clone();
    run(&fake, 5, move |ctx, frame| match frame {
        0 => {
            script.press(second, GamepadButton::Start);
        }
        1 => {
            let joined = ctx.input.join_pressed(GamepadButton::Start).unwrap();
            assert_eq!(joined, pad(1));
            let player = ctx.input.free_player().unwrap();
            assert_eq!(player, 0);
            assert!(ctx.input.assign_player(player, InputDevice::Gamepad(joined)));
            assert!(ctx.input.assign_player(1, InputDevice::KeyboardMouse));
            assert_eq!(ctx.input.join_pressed(GamepadButton::Start), None, "already a player");
            script.release(second, GamepadButton::Start);
            script.disconnect(second);
        }
        2 => {
            assert!(!ctx.input.player_connected(0), "its pad is unplugged");
            assert_eq!(ctx.input.player_device(0), Some(InputDevice::Gamepad(pad(1))));
            assert!(ctx.input.player_connected(1), "the keyboard is always there");
            script.reconnect(second);
        }
        3 => {
            assert!(ctx.input.player_connected(0), "back in its slot");
            let _ = first;
            ctx.input.unassign_player(0);
            assert_eq!(ctx.input.player_device(0), None);
            assert!(
                !ctx.input
                    .assign_player(ponko::input::MAX_PLAYERS, InputDevice::KeyboardMouse)
            );
        }
        _ => {}
    });
}

#[test]
fn motion_arrives_from_backends_that_read_it() {
    let fake = FakeGamepads::new();
    let device = fake.connect(rumbling());
    let script = fake.clone();
    let reading = GamepadMotion {
        gyro: vec3(0.0, -2.0, 0.0),
        accel: vec3(0.0, 9.81, 0.0),
    };
    run(&fake, 3, move |ctx, frame| match frame {
        0 => {
            assert_eq!(ctx.input.gamepad_motion(pad(0)), None, "none before the first reading");
            script.set_motion(device, reading);
        }
        1 => {
            let motion = ctx.input.gamepad_motion(pad(0)).unwrap();
            assert_eq!(motion, reading);
            assert!(motion.aim_delta(0.5).x > 0.0, "turning right aims right");
        }
        _ => {}
    });
}

#[test]
fn the_last_device_follows_presses_not_stick_drift() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let p = pad(0);
        assert_eq!(ctx.input.last_device(), InputDevice::KeyboardMouse);
        ctx.input.feed(InputEvent::GamepadAxis(p, GamepadAxis::LeftStickX, 0.2));
        assert_eq!(
            ctx.input.last_device(),
            InputDevice::KeyboardMouse,
            "drift under halfway"
        );
        ctx.input.feed(InputEvent::GamepadAxis(p, GamepadAxis::LeftStickX, 0.9));
        assert_eq!(ctx.input.last_device(), InputDevice::Gamepad(p));
        assert!(ctx.input.last_device_changed());
        ctx.input.feed(InputEvent::MouseMove(vec2(1.0, 1.0)));
        assert_eq!(ctx.input.last_device(), InputDevice::Gamepad(p), "a nudged mouse");
        ctx.input.feed(InputEvent::MouseMove(vec2(40.0, 1.0)));
        assert_eq!(ctx.input.last_device(), InputDevice::KeyboardMouse);
        ctx.input
            .feed(InputEvent::GamepadButton(pad(1), GamepadButton::North, true));
        assert_eq!(ctx.input.last_device(), InputDevice::Gamepad(pad(1)));
        ctx.input.feed(InputEvent::Mouse(MouseButton::Left, true));
        assert_eq!(ctx.input.last_device(), InputDevice::KeyboardMouse);
    });
}

fn prompt_map(ctx: &mut Ctx) {
    let p = pad(0).into();
    let mut map = ActionMap::default();
    map.set(
        "jump",
        Action::Button(vec![
            ButtonBinding::Key(Key::Space),
            ButtonBinding::Gamepad {
                pad: p,
                button: GamepadButton::South,
            },
        ]),
    );
    map.set(
        "fire",
        Action::Button(vec![
            ButtonBinding::Mouse(MouseButton::Left),
            ButtonBinding::Gamepad {
                pad: p,
                button: GamepadButton::RightTrigger,
            },
        ]),
    );
    map.set(
        "move",
        Action::Axis2(vec![
            Axis2Binding::Keys {
                left: Key::A,
                right: Key::D,
                up: Key::W,
                down: Key::S,
            },
            Axis2Binding::Gamepad {
                pad: p,
                stick: GamepadStick::Left,
                deadzone: 0.2,
            },
        ]),
    );
    map.set(
        "steer",
        Action::Axis(vec![AxisBinding::Gamepad {
            pad: p,
            axis: GamepadAxis::LeftStickX,
            deadzone: 0.2,
        }]),
    );
    ctx.input.set_actions(map);
}

#[test]
fn prompts_follow_the_last_used_device_and_its_family() {
    let fake = FakeGamepads::new();
    let xbox = fake.connect(GamepadInfo::new("Xbox Wireless Controller"));
    let ps = fake.connect(GamepadInfo::new("DualSense Wireless Controller"));
    let script = fake.clone();
    run(&fake, 4, move |ctx, frame| match frame {
        0 => {
            prompt_map(ctx);
            assert_eq!(ctx.input.action_glyphs("jump").to_string(), "Space");
            assert_eq!(ctx.input.action_glyphs("fire").to_string(), "Left Mouse");
            assert_eq!(ctx.input.action_glyphs("move").to_string(), "W/A/S/D");
            assert!(ctx.input.action_glyphs("steer").is_empty(), "no keyboard binding");
            assert!(ctx.input.action_glyphs("nope").is_empty());
            script.press(xbox, GamepadButton::Start);
        }
        1 => {
            assert!(ctx.input.last_device_changed());
            let jump = ctx.input.action_glyphs("jump");
            assert_eq!(
                jump.first(),
                Some(Glyph::Button(ControllerFamily::Xbox, GamepadButton::South))
            );
            assert_eq!(jump.to_string(), "A");
            assert_eq!(ctx.input.action_glyphs("fire").to_string(), "RT");
            assert_eq!(
                ctx.input.action_glyphs("move").first(),
                Some(Glyph::Stick(ControllerFamily::Xbox, GamepadStick::Left))
            );
            assert_eq!(ctx.input.action_glyphs("steer").to_string(), "Left Stick X");
            script.press(ps, GamepadButton::Start);
        }
        2 => {
            // The map binds slot 0 only; the PlayStation pad in slot 1 still
            // gets its own labels for those buttons.
            assert_eq!(ctx.input.last_device(), InputDevice::Gamepad(pad(1)));
            assert_eq!(ctx.input.action_glyphs("jump").to_string(), "Cross");
            assert_eq!(ctx.input.action_glyphs("fire").to_string(), "R2");
            let for_xbox = ctx.input.action_glyphs_for("jump", InputDevice::Gamepad(pad(0)));
            assert_eq!(for_xbox.to_string(), "A", "a player's own prompts");
        }
        _ => {}
    });
}

#[test]
fn key_prompts_follow_the_keyboard_layout_in_text_atlas_caps_and_inline_images() {
    use ponko::input::{GlyphAtlas, KeyLabels};
    // A French (AZERTY) keyboard: the keys in W and A's places read Z and Q.
    let azerty = KeyLabels::from_layout(|key| match key {
        Key::W => Some('z'),
        Key::A => Some('q'),
        Key::Q => Some('a'),
        Key::Z => Some('w'),
        _ => None,
    });
    let us_atlas = GlyphAtlas::new(32);
    let world = Game::new("t", 1, 1)
        .sim_system(move |ctx: &mut Ctx| {
            let mut atlas = GlyphAtlas::new(32);
            match ctx.time.sim_tick() {
                0 => {
                    prompt_map(ctx);
                    let wasd = ctx.input.action_glyphs("move");
                    assert_eq!(
                        ctx.input.key_labels().text(&wasd),
                        "W/A/S/D",
                        "a US keyboard until told"
                    );
                    ctx.input.set_key_labels(azerty.clone());
                    assert!(ctx.input.key_labels_changed());
                }
                1 => {
                    assert!(!ctx.input.key_labels_changed(), "an edge, for one frame");
                    let wasd = ctx.input.action_glyphs("move");
                    assert_eq!(
                        wasd.first(),
                        Some(Glyph::Key(Key::W)),
                        "bindings stay physical: the same key"
                    );
                    assert_eq!(ctx.input.key_labels().text(&wasd), "Z/Q/S/D");
                    assert_eq!(wasd.to_string(), "W/A/S/D", "Glyph::label is the US position's");
                    assert_eq!(ctx.input.key_labels().text(&ctx.input.action_glyphs("jump")), "Space");
                    atlas.set_key_labels(ctx.input.key_labels());
                    assert_eq!(atlas.key_labels(), ctx.input.key_labels());
                    let cap = |a: &GlyphAtlas, k| a.glyph_rgba(Glyph::Key(k));
                    assert_ne!(cap(&atlas, Key::W), cap(&us_atlas, Key::W), "W's cap reads Z");
                    assert_eq!(cap(&atlas, Key::W), cap(&us_atlas, Key::Z), "drawn as the US Z cap");
                    assert_eq!(cap(&atlas, Key::S), cap(&us_atlas, Key::S), "S is S on both");
                    let markup = atlas.inline_image(&mut ctx.gfx, &mut ctx.ui, Glyph::Key(Key::W));
                    assert_eq!(markup, "[img=key.w alt=Z]");
                    ctx.world.insert_resource(true);
                }
                _ => {}
            }
        })
        .run_headless(2);
    assert!(world.get_resource::<bool>().is_some(), "the checks ran");
}

#[test]
fn one_action_map_does_for_two_players_with_a_controller_each() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        shared_map(ctx);
        ctx.input.assign_player(0, InputDevice::Gamepad(pad(0)));
        ctx.input.assign_player(1, InputDevice::Gamepad(pad(1)));
        ctx.input
            .feed(InputEvent::GamepadButton(pad(1), GamepadButton::South, true));
        assert!(ctx.input.player(1).action_pressed("jump"));
        assert!(!ctx.input.player(0).action_down("jump"));
        assert!(!ctx.input.player(2).action_down("jump"), "nobody plays as the third");
        assert!(!ctx.input.player(99).action_down("jump"), "there is no such player");
        assert!(ctx.input.action_pressed("jump"), "anybody");
        // Unplugged: let go once.
        ctx.input.feed(InputEvent::GamepadDisconnected(pad(1)));
        assert!(ctx.input.player(1).action_released("jump") && !ctx.input.player(1).connected());
    });
}

/// The bindings of a game for one player.
fn shared_map(ctx: &mut Ctx) {
    let mut map = ActionMap::default();
    map.button("jump", (Key::Space, Key::Enter, GamepadButton::South));
    map.move2d("move");
    ctx.input.set_actions(map);
}

#[test]
fn two_players_share_a_keyboard_and_see_their_own_keys() {
    let (left, right) = (
        InputDevice::KeyboardHalf(KeyboardHalf::Left),
        InputDevice::KeyboardHalf(KeyboardHalf::Right),
    );
    Game::new("t", 1, 1)
        .system(move |ctx: &mut Ctx| match ctx.time.frame() {
            0 => {
                ctx.input.feed(InputEvent::Key(Key::Space, true));
                assert_eq!(ctx.input.join(2), Some(0));
                assert!(
                    !ctx.input.player(0).action_pressed("jump"),
                    "the press that joins doesn't jump"
                );
            }
            _ => {
                ctx.input.feed(InputEvent::Key(Key::Enter, true));
                assert_eq!(ctx.input.join(2), Some(1));
                assert_eq!(ctx.input.join(2), None, "both halves are taken");
                assert_eq!(
                    (ctx.input.player_device(0), ctx.input.player_device(1)),
                    (Some(left), Some(right))
                );
                ctx.input.feed(InputEvent::Key(Key::D, true));
                ctx.input.feed(InputEvent::Key(Key::Up, true));
                let walk = |n| ctx.input.player(n).action_axis2("move");
                assert_eq!((walk(0), walk(1)), (vec2(1.0, 0.0), vec2(0.0, -1.0)));
                let keys = |n: usize, action| ctx.input.player(n).action_glyphs(action).to_string();
                assert_eq!((keys(0, "jump"), keys(1, "jump")), ("Space".into(), "Enter".into()));
                assert_eq!(keys(0, "move"), "W/A/S/D");
                assert!(keys(1, "move").starts_with("Up"), "{}", keys(1, "move"));
                ctx.world.insert_resource(true);
            }
        })
        .setup(shared_map)
        .run_headless(2);
}

#[test]
fn who_has_the_whole_keyboard_keeps_half_when_another_takes_half() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        ctx.input.assign_player(0, InputDevice::KeyboardMouse);
        ctx.input
            .assign_player(1, InputDevice::KeyboardHalf(KeyboardHalf::Right));
        let left = InputDevice::KeyboardHalf(KeyboardHalf::Left);
        assert_eq!(ctx.input.player_device(0), Some(left));
        ctx.input.assign_player(2, InputDevice::KeyboardMouse);
        assert_eq!((ctx.input.player_device(0), ctx.input.player_device(1)), (None, None));
    });
}

#[test]
fn one_player_can_have_other_buttons_and_they_are_saved() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        shared_map(ctx);
        ctx.input.assign_player(0, InputDevice::Gamepad(pad(0)));
        ctx.input.assign_player(1, InputDevice::Gamepad(pad(1)));
        ctx.input
            .set_player_action(1, "jump", Action::button(GamepadButton::East));
        let saved = ctx.input.actions().to_json().unwrap();
        ctx.input.set_actions(ActionMap::from_json(&saved).unwrap());
        for p in [pad(0), pad(1)] {
            ctx.input.feed(InputEvent::GamepadButton(p, GamepadButton::East, true));
        }
        assert!(ctx.input.player(1).action_down("jump") && !ctx.input.player(0).action_down("jump"));
        assert_eq!(ctx.input.player(1).action_glyphs("jump").to_string(), "East");
        assert_eq!(ctx.input.player(0).action_glyphs("jump").to_string(), "South");
    });
}

#[test]
fn a_screen_for_one_player_listens_to_their_controller_only() {
    use ponko::ui::{UiLayout, UiWidget};
    let mut game = Game::new("t", 200, 200).headless_frames(true);
    game = game.system(|ctx: &mut Ctx| {
        let &[first, second] = ctx.world.resource::<[ponko::ui::UiId; 2]>();
        let down = |p| InputEvent::GamepadButton(p, GamepadButton::DPadDown, true);
        match ctx.time.frame() {
            1 => ctx.input.feed(down(pad(0))),
            3 => {
                assert_eq!(ctx.ui.focus(), Some(first), "not their controller");
                ctx.input.feed(down(pad(1)));
            }
            5 => {
                assert_eq!(ctx.ui.focus(), Some(second));
                ctx.world.insert_resource(true);
            }
            _ => {}
        }
    });
    let world = game.run_headless_with(8, |ctx| {
        for (player, p) in [pad(0), pad(1)].into_iter().enumerate() {
            ctx.input.feed(InputEvent::GamepadConnected(p));
            ctx.input.assign_player(player, InputDevice::Gamepad(p));
        }
        let ui = &mut ctx.ui;
        let root = ui.add(UiWidget::Panel, UiLayout::fill().vertical());
        let buttons = ["One", "Two"].map(|text| {
            let button = ui.add_child(root, UiWidget::Button, UiLayout::fixed(80.0, 30.0));
            ui.set_text(button, text);
            button
        });
        ui.set_initial_focus(buttons[0], true);
        ui.set_screen_player(root, 1);
        ui.push_modal(root);
        ctx.world.insert_resource(buttons);
    });
    assert!(world.get_resource::<bool>().is_some(), "the checks ran");
}

fn south(pad: impl Into<GamepadSelector>) -> Action {
    let button = GamepadButton::South;
    Action::Button(vec![ButtonBinding::Gamepad {
        pad: pad.into(),
        button,
    }])
}

#[test]
fn a_different_controller_keeps_a_single_player_game_playable() {
    let fake = FakeGamepads::new();
    let first = fake.connect(GamepadInfo::new("Pad A"));
    let script = fake.clone();
    run(&fake, 4, move |ctx, frame| match frame {
        0 => {
            ctx.input.set_action("jump", south(GamepadSelector::Any));
            ctx.input.set_action("slot 0", south(pad(0)));
            script.disconnect(first);
        }
        1 => {
            let second = script.connect(GamepadInfo::new("Pad B"));
            script.press(second, GamepadButton::South);
        }
        2 => {
            assert_eq!(ctx.input.gamepads(), [pad(1)], "a new device gets its own slot");
            assert!(ctx.input.action_down("jump") && ctx.input.action_pressed("jump"));
            assert!(!ctx.input.action_down("slot 0"));
        }
        _ => assert!(ctx.input.action_down("jump") && !ctx.input.action_pressed("jump")),
    });
}

#[test]
fn a_players_binding_follows_the_pad_the_player_holds() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        ctx.input.set_action("jump", south(GamepadSelector::Player(0)));
        ctx.input
            .feed(InputEvent::GamepadButton(pad(1), GamepadButton::South, true));
        assert!(!ctx.input.action_down("jump"), "nobody holds the pad yet");
        ctx.input.assign_player(0, InputDevice::Gamepad(pad(1)));
        assert!(ctx.input.action_down("jump"));
        assert!(!ctx.input.action_pressed("jump"), "the press that joined isn't a jump");
        ctx.input.unassign_player(0);
        assert!(!ctx.input.action_down("jump"));
    });
}

#[test]
fn saved_bindings_of_a_slot_still_load() {
    let binding = |json: &str| serde_json::from_str::<ButtonBinding>(json).unwrap();
    let old = r#"{"Gamepad":{"pad":1,"button":"South"}}"#;
    assert_eq!(binding(old), south(pad(1)).buttons()[0]);
    assert_eq!(serde_json::to_string(&binding(old)).unwrap(), old);
    for pads in [GamepadSelector::Any, GamepadSelector::Player(2)] {
        let new = south(pads).buttons()[0].clone();
        assert_eq!(binding(&serde_json::to_string(&new).unwrap()), new);
    }
}

#[test]
fn feeding_connects_and_motion_drive_a_game_without_a_backend() {
    let scenario = InputScenario::from_json(
        r#"{"version":1,"duration":3,"steps":[
            {"tick":0,"type":"gamepad_connected","pad":1},
            {"tick":1,"type":"gamepad_motion","pad":1,"gyro":[0.0,1.0,0.0],"accel":[0.0,9.81,0.0]}
        ]}"#,
    )
    .unwrap();
    let mut frame = 0;
    let (_, report) = Game::new("t", 1, 1)
        .sim_system(move |ctx: &mut Ctx| {
            if frame >= 1 {
                assert_eq!(ctx.input.gamepads(), [pad(1)]);
                assert_eq!(ctx.input.gamepad_family(pad(1)), ControllerFamily::Generic);
            }
            if frame == 1 {
                assert_eq!(ctx.input.gamepad_motion(pad(1)).unwrap().gyro, vec3(0.0, 1.0, 0.0));
            }
            frame += 1;
        })
        .run_headless_scenario(scenario);
    report.assert_passed();
}

// ------------------------------------------------- steady state allocates nothing

struct CountingAllocator;
thread_local! {
    static TRACK: Cell<bool> = const { Cell::new(false) };
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}
fn record_allocation() {
    if TRACK.try_with(Cell::get).unwrap_or(false) {
        let _ = ALLOCS.try_with(|n| n.set(n.get() + 1));
    }
}
// SAFETY: all allocation and deallocation operations delegate unchanged to System.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record_allocation();
        // SAFETY: the allocator caller supplies a valid layout.
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record_allocation();
        // SAFETY: the allocator caller supplies a valid layout.
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        record_allocation();
        // SAFETY: the allocation and layout come from the allocator caller.
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the allocation and layout come from the allocator caller.
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

#[test]
fn polling_rumble_motion_and_prompts_allocate_nothing_per_frame() {
    let fake = FakeGamepads::new();
    fake.connect(rumbling());
    run(&fake, 6, |ctx, frame| {
        if frame == 0 {
            prompt_map(ctx);
            ctx.input.rumble(pad(0), Rumble::new(0.5, 0.5).seconds(60.0));
        }
        if frame == 2 {
            ALLOCS.set(0);
            TRACK.set(true);
        }
        // Tracking stays on across the frame start, where the backend is polled.
        for _ in 0..16 {
            std::hint::black_box(ctx.input.action_glyphs("jump"));
            std::hint::black_box(ctx.input.action_glyphs_for("move", InputDevice::Gamepad(pad(0))));
            std::hint::black_box(ctx.input.gamepad_motion(pad(0)));
            std::hint::black_box(ctx.input.rumble_levels(pad(0)));
            std::hint::black_box(ctx.input.last_device());
            std::hint::black_box(ctx.input.join_pressed(GamepadButton::Start));
        }
        if frame == 5 {
            TRACK.set(false);
            assert_eq!(ALLOCS.get(), 0);
        }
    });
}

// Joysticks: wheels, pedals and flight sticks, read by number.

fn wheel() -> ponko::input::JoystickInfo {
    use ponko::input::{ForceFeedbackSupport, JoystickInfo, JoystickKind};
    JoystickInfo::new("Wheel")
        .kind(JoystickKind::Wheel)
        .layout(3, 12, 1)
        .force_feedback(ForceFeedbackSupport::default().with_spring().with_damper())
}

#[test]
fn a_wheel_reads_its_buttons_and_hat_by_number_and_edges_last_one_frame() {
    use ponko::input::{Joystick, MAX_JOYSTICK_BUTTONS, MAX_JOYSTICK_HATS, hat_from_bits};
    let fake = FakeGamepads::new();
    let device = fake.connect_joystick(wheel());
    let script = fake.clone();
    run(&fake, 5, move |ctx, frame| {
        let wheel = Joystick::from_slot(0).unwrap();
        match frame {
            0 => {
                assert_eq!(ctx.input.joysticks(), [wheel]);
                script.set_joystick_button(device, 3, true);
                script.set_joystick_hat(device, 0, hat_from_bits(0b0011));
                script.set_joystick_axis(device, 0, 0.5);
                // Past the limits: ignored, not a panic.
                script.set_joystick_button(device, MAX_JOYSTICK_BUTTONS, true);
                script.set_joystick_hat(device, MAX_JOYSTICK_HATS, glam::IVec2::ONE);
            }
            1 => {
                assert!(ctx.input.joystick_pressed(wheel, 3) && ctx.input.joystick_down(wheel, 3));
                assert_eq!(
                    ctx.input.joystick_hat(wheel, 0),
                    glam::IVec2::new(1, -1),
                    "up and right"
                );
                assert_eq!(ctx.input.joystick_axis(wheel, 0), 0.5);
                assert!(!ctx.input.joystick_down(wheel, MAX_JOYSTICK_BUTTONS));
                assert_eq!(ctx.input.joystick_hat(wheel, MAX_JOYSTICK_HATS), glam::IVec2::ZERO);
            }
            2 => {
                assert!(!ctx.input.joystick_pressed(wheel, 3), "a press is one frame");
                assert!(ctx.input.joystick_down(wheel, 3));
                script.set_joystick_button(device, 3, false);
            }
            3 => {
                assert!(ctx.input.joystick_released(wheel, 3) && !ctx.input.joystick_down(wheel, 3));
                script.disconnect(device);
            }
            _ => {
                assert!(ctx.input.joysticks().is_empty());
                assert_eq!(
                    ctx.input.joystick_hat(wheel, 0),
                    glam::IVec2::ZERO,
                    "rests when unplugged"
                );
            }
        }
    });
    assert!(Joystick::from_slot(ponko::input::MAX_JOYSTICKS).is_none());
}

#[test]
fn force_feedback_reaches_the_wheel_once_per_change() {
    use ponko::input::{ForceFeedback, Joystick};
    let fake = FakeGamepads::new();
    let device = fake.connect_joystick(wheel());
    let script = fake.clone();
    let effects = ForceFeedback::OFF.spring(0.5, 0.0).damper(0.2);
    run(&fake, 5, move |ctx, frame| {
        let wheel = Joystick::from_slot(0).unwrap();
        match frame {
            0 => {
                assert!(ctx.input.joystick_info(wheel).unwrap().force_feedback.spring);
                ctx.input.set_force_feedback(wheel, effects);
                assert_eq!(ctx.input.force_feedback(wheel), effects);
            }
            1 | 2 => ctx.input.set_force_feedback(wheel, effects),
            3 => {
                assert_eq!(script.force_feedback(device), effects);
                assert_eq!(
                    script.force_feedback_changes(device),
                    1,
                    "the same effects again aren't resent"
                );
                ctx.input.set_force_feedback(wheel, ForceFeedback::OFF);
            }
            _ => {
                assert!(script.force_feedback(device).is_off());
                assert_eq!(script.force_feedback_changes(device), 2);
            }
        }
    });
}

#[test]
fn a_pad_axis_from_the_backend_moves_the_stick() {
    let fake = FakeGamepads::new();
    let device = fake.connect(GamepadInfo::new("Pad"));
    fake.set_axis(device, GamepadAxis::LeftStickX, -0.75);
    run(&fake, 1, |ctx, _| {
        assert_eq!(ctx.input.gamepad_axis(pad(0), GamepadAxis::LeftStickX), -0.75);
        assert!(ctx.input.rumble_levels(pad(0)) == MotorLevels::OFF);
    });
}

/// A backend of its own: one pad and one flight stick, told about through
/// `GamepadEvents`, and the motor and force-feedback levels it was sent.
struct Scripted {
    frame: u32,
    rumble: std::sync::Arc<std::sync::Mutex<Vec<MotorLevels>>>,
}

impl ponko::input::GamepadBackend for Scripted {
    fn poll(&mut self, events: &mut ponko::input::GamepadEvents<'_>) {
        use ponko::input::{JoystickInfo, JoystickKind};
        match self.frame {
            0 => {
                events.connected(DeviceKey(1), rumbling());
                let stick =
                    events.joystick_connected(DeviceKey(2), JoystickInfo::new("Stick").kind(JoystickKind::FlightStick));
                assert!(stick.is_some());
            }
            1 => {
                events.joystick_button(DeviceKey(2), 0, true);
                events.joystick_hat(DeviceKey(2), 0, glam::IVec2::new(-1, 0));
                events.joystick_axis(DeviceKey(2), 1, -1.0);
            }
            2 => {
                events.joystick_disconnected(DeviceKey(2));
                events.disconnected(DeviceKey(1));
            }
            _ => {}
        }
        self.frame += 1;
    }

    fn set_rumble(&mut self, _device: DeviceKey, levels: MotorLevels) {
        self.rumble.lock().unwrap().push(levels);
    }
}

#[test]
fn a_backend_of_its_own_reports_pads_and_joysticks_through_its_events() {
    use ponko::input::Joystick;
    let rumble = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let backend = Scripted {
        frame: 0,
        rumble: rumble.clone(),
    };
    // What each frame saw: pads, joysticks, button 0 pressed, hat 0, axis 1.
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    Game::new("controllers", 1, 1)
        .gamepad_backend(backend)
        .sim_system(move |ctx: &mut Ctx| {
            let stick = Joystick::from_slot(0).unwrap();
            if ctx.input.gamepads().len() == 1 && ctx.input.rumble_levels(pad(0)).is_off() {
                ctx.input.rumble(pad(0), Rumble::new(0.5, 0.5).seconds(10.0));
            }
            log.lock().unwrap().push((
                ctx.input.gamepads().len(),
                ctx.input.joysticks().len(),
                ctx.input.joystick_pressed(stick, 0),
                ctx.input.joystick_hat(stick, 0),
                ctx.input.joystick_axis(stick, 1),
            ));
        })
        .run_headless(4);
    let seen = seen.lock().unwrap();
    assert_eq!((seen[0].0, seen[0].1), (1, 1), "connected: {seen:?}");
    assert!(
        seen.iter()
            .any(|&(_, _, pressed, hat, axis)| pressed && hat == glam::IVec2::new(-1, 0) && axis == -1.0),
        "{seen:?}"
    );
    assert_eq!(
        (seen.last().unwrap().0, seen.last().unwrap().1),
        (0, 0),
        "both gone: {seen:?}"
    );
    let sent = rumble.lock().unwrap();
    assert!(
        sent.iter().any(|l| l.strong == 0.5),
        "rumble went to the backend: {sent:?}"
    );
}

/// One pad whose first finger is down for the first two polls (the engine polls
/// once before setup), then lifted.
struct Touched(u32);

impl ponko::input::GamepadBackend for Touched {
    fn poll(&mut self, events: &mut ponko::input::GamepadEvents<'_>) {
        if self.0 == 0 {
            let touchpad = GamepadCapabilities {
                touchpad: true,
                ..Default::default()
            };
            events.connected(DeviceKey(1), GamepadInfo::new("Pad").capabilities(touchpad));
        }
        let contact = ponko::input::GamepadTouchpadFinger {
            x: 0.25,
            y: 0.75,
            pressure: 1.0,
            down: self.0 < 2,
        };
        events.touchpad_finger(DeviceKey(1), 0, contact);
        self.0 += 1;
    }

    fn set_rumble(&mut self, _device: DeviceKey, _levels: MotorLevels) {}
}

#[test]
fn a_touchpad_finger_from_the_backend_is_down_where_it_touches_until_it_lifts() {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    Game::new("controllers", 1, 1)
        .gamepad_backend(Touched(0))
        .sim_system(move |ctx: &mut Ctx| {
            let [first, second] = ctx.input.gamepad_touchpad(pad(0)).expect("the pad is connected");
            log.lock().unwrap().push((first.x, first.y, first.down, second.down));
        })
        .run_headless(3);
    let seen = seen.lock().unwrap();
    assert_eq!(seen[0], (0.25, 0.75, true, false), "{seen:?}");
    assert!(!seen.last().unwrap().2, "lifted: {seen:?}");
}

#[test]
fn every_controller_family_has_glyphs_in_the_atlas_grid() {
    use ponko::input::GlyphAtlas;
    let atlas = GlyphAtlas::new(16);
    assert_eq!(atlas.size().0, GlyphAtlas::COLUMNS * 16, "a row is COLUMNS cells wide");
    for family in ControllerFamily::ALL {
        let south = atlas.region(Glyph::Button(family, GamepadButton::South));
        assert_eq!(south.size(), glam::vec2(16.0, 16.0), "{family:?}");
    }
    assert_eq!(ControllerFamily::ALL.len(), 4);
}

#[test]
fn input_injection_is_off_unless_the_game_allows_it() {
    Game::new("t", 1, 1).run_headless_with(1, |ctx| assert!(!ctx.input.injection_allowed()));
    Game::new("t", 1, 1)
        .input_injection(true)
        .run_headless_with(1, |ctx| assert!(ctx.input.injection_allowed()));
}

#[test]
fn force_feedback_types_are_built_with_constructors_and_hold_every_effect() {
    use ponko::input::{
        ForceFeedback, ForceFeedbackSupport, ForceRamp, ForceWaveform, GamepadInfo, JoystickInfo, MotorLevels,
        PeriodicForce, Rumble, Vibration,
    };
    let effects = ForceFeedback::OFF
        .constant(-0.1)
        .spring(0.3, 0.2)
        .damper(0.4)
        .friction(0.5)
        .autocenter(0.6)
        .vibration(0.7, 30.0)
        .periodic(PeriodicForce::new(ForceWaveform::Square, 0.2, 8.0))
        .ramp(ForceRamp::new(-0.5, 0.5, 1.5))
        .gain(0.25);
    assert_eq!(
        (
            effects.constant,
            effects.spring,
            effects.spring_center,
            effects.damper,
            effects.friction,
            effects.autocenter
        ),
        (-0.1, 0.3, 0.2, 0.4, 0.5, 0.6)
    );
    assert_eq!(effects.vibration, Vibration::new(0.7, 30.0));
    let periodic = effects.periodic.unwrap();
    assert_eq!(
        (periodic.waveform, periodic.strength, periodic.hz),
        (ForceWaveform::Square, 0.2, 8.0)
    );
    let ramp = effects.ramp.unwrap();
    assert_eq!(
        (ramp.start, ramp.end, ramp.seconds),
        (-0.5, 0.5, 1.5),
        "a ramp's length is in seconds"
    );
    assert_eq!(effects.gain, Some(0.25));
    assert_eq!(ForceFeedback::default(), ForceFeedback::OFF);
    assert_eq!(effects.clamped(), effects, "already in range");

    let support = ForceFeedbackSupport::default()
        .with_constant()
        .with_spring()
        .with_damper()
        .with_friction()
        .with_vibration()
        .with_autocenter()
        .with_waveform(ForceWaveform::Triangle)
        .with_ramp();
    assert!(support.constant && support.spring && support.damper && support.friction);
    assert!(support.vibration && support.autocenter && support.ramp);
    assert!(support.supports_waveform(ForceWaveform::Triangle));
    assert!(!support.supports_waveform(ForceWaveform::Sine) && !support.gain);
    assert!(
        !ForceFeedbackSupport::default().with_gain().any(),
        "a gain setting alone plays nothing"
    );
    assert!(ForceFeedbackSupport::default().with_ramp().any());
    let info = JoystickInfo::new("Wheel").force_feedback(support);
    assert_eq!(info.force_feedback, support);

    assert_eq!(GamepadInfo::new("Pad").name, "Pad");
    let rumble = Rumble::new(0.5, 0.25).triggers(0.1, 0.2).seconds(1.0);
    assert_eq!(
        (rumble.strong, rumble.weak, rumble.left_trigger, rumble.right_trigger),
        (0.5, 0.25, 0.1, 0.2)
    );
    let levels = MotorLevels::new(0.5, 0.25).triggers(0.1, 0.2);
    assert_eq!(
        (levels.strong, levels.weak, levels.left_trigger, levels.right_trigger),
        (0.5, 0.25, 0.1, 0.2)
    );
    assert_eq!(MotorLevels::new(0.0, 0.0), MotorLevels::OFF);
}

#[test]
fn the_extended_effects_reach_the_backend_through_set_force_feedback() {
    use ponko::input::{ForceFeedback, ForceFeedbackSupport, ForceRamp, ForceWaveform, Joystick, PeriodicForce};
    let fake = FakeGamepads::new();
    let device = fake.connect_joystick(
        wheel().force_feedback(
            ForceFeedbackSupport::default()
                .with_spring()
                .with_waveform(ForceWaveform::Sine)
                .with_ramp()
                .with_gain(),
        ),
    );
    let script = fake.clone();
    let kerb = ForceFeedback::OFF
        .spring(0.5, 0.0)
        .periodic(PeriodicForce::new(ForceWaveform::Sine, 2.0, 10.0))
        .ramp(ForceRamp::new(-0.5, 0.5, 0.25))
        .gain(0.5);
    run(&fake, 3, move |ctx, frame| {
        let wheel = Joystick::from_slot(0).unwrap();
        match frame {
            0 => {
                let support = ctx.input.joystick_info(wheel).unwrap().force_feedback;
                assert!(support.sine && support.ramp && support.gain && !support.square);
                ctx.input.set_force_feedback(wheel, kerb);
            }
            1 => {
                let sent = script.force_feedback(device);
                assert_eq!(sent, kerb.clamped());
                assert_eq!(sent.periodic.unwrap().strength, 1.0, "clamped before it is sent");
                assert_eq!(sent.gain, Some(0.5));
                ctx.input.set_force_feedback(wheel, ForceFeedback::OFF);
            }
            _ => assert!(script.force_feedback(device).is_off(), "OFF also resets the gain"),
        }
    });
}

// Joystick action bindings: calibration and device selection.

fn joystick_axis(
    device: ponko::actions::JoystickSelector,
    axis: usize,
    range: ponko::actions::JoystickAxisRange,
    invert: bool,
    deadzone: f32,
    saturation: f32,
) -> Action {
    Action::Axis(vec![AxisBinding::Joystick {
        device,
        axis,
        range,
        invert,
        deadzone,
        saturation,
    }])
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

#[test]
fn joystick_axis_bindings_map_pedals_halves_inversion_dead_zone_and_saturation() {
    use ponko::actions::{JoystickAxisRange as Range, JoystickSelector};
    use ponko::input::JoystickKind;
    let fake = FakeGamepads::new();
    let device = fake.connect_joystick(wheel());
    let script = fake.clone();
    let any_wheel = JoystickSelector::Kind(JoystickKind::Wheel);
    let mut map = ActionMap::default();
    map.set("steer", joystick_axis(any_wheel, 0, Range::Full, false, 0.0, 1.0));
    map.set(
        "steer right",
        joystick_axis(any_wheel, 0, Range::Positive, false, 0.0, 1.0),
    );
    map.set(
        "steer left",
        joystick_axis(any_wheel, 0, Range::Negative, false, 0.0, 1.0),
    );
    map.set(
        "throttle",
        joystick_axis(any_wheel, 1, Range::Unipolar, false, 0.0, 1.0),
    );
    map.set(
        "reversed pedal",
        joystick_axis(any_wheel, 1, Range::Unipolar, true, 0.0, 1.0),
    );
    map.set("clutch", joystick_axis(any_wheel, 2, Range::Unipolar, false, 0.1, 0.9));
    // A dead zone that reaches the saturation is invalid and reads zero.
    map.set("invalid", joystick_axis(any_wheel, 0, Range::Full, false, 0.5, 0.5));
    let mut map = Some(map);
    run(&fake, 4, move |ctx, frame| {
        if let Some(map) = map.take() {
            ctx.input.set_actions(map);
        }
        let read = |name: &str| ctx.input.action_axis(name);
        match frame {
            0 => {
                // The pedals rest at -1; the wheel is turned half left.
                script.set_joystick_axis(device, 0, -0.5);
                script.set_joystick_axis(device, 1, -1.0);
                script.set_joystick_axis(device, 2, -0.9);
            }
            1 => {
                assert!(close(read("steer"), -0.5), "full range keeps the sign");
                assert_eq!(read("steer right"), 0.0, "the positive half ignores a left turn");
                assert!(close(read("steer left"), 0.5), "the negative half reads as a magnitude");
                assert_eq!(read("throttle"), 0.0, "a pedal at rest reads zero");
                assert!(close(read("reversed pedal"), 1.0), "inverted, the rest reads full");
                assert_eq!(read("clutch"), 0.0, "inside the dead zone");
                assert_eq!(read("invalid"), 0.0);
                script.set_joystick_axis(device, 0, 1.0);
                script.set_joystick_axis(device, 1, 1.0);
                script.set_joystick_axis(device, 2, 0.0);
            }
            2 => {
                assert!(close(read("steer"), 1.0));
                assert!(close(read("steer right"), 1.0));
                assert_eq!(read("steer left"), 0.0);
                assert!(close(read("throttle"), 1.0), "a pedal pressed fully reads one");
                assert_eq!(read("reversed pedal"), 0.0);
                // Half the travel (0.5) rescaled between the dead zone and saturation.
                assert!(close(read("clutch"), 0.5), "clutch read {}", read("clutch"));
                assert_eq!(read("invalid"), 0.0, "an invalid dead zone reads zero at full lock too");
                script.set_joystick_axis(device, 2, 0.9);
            }
            _ => assert!(close(read("clutch"), 1.0), "past the saturation reads full scale"),
        }
    });
}

#[test]
fn joystick_bindings_read_only_the_devices_their_selector_matches() {
    use ponko::actions::{HatDirection, JoystickAxisRange as Range, JoystickSelector};
    use ponko::input::{JoystickInfo, JoystickKind};
    let fake = FakeGamepads::new();
    let stick = fake.connect_joystick(
        JoystickInfo::new("Stick")
            .kind(JoystickKind::FlightStick)
            .ids(0x10, 0x20)
            .layout(4, 8, 1),
    );
    let first_wheel = fake.connect_joystick(wheel());
    let second_wheel = fake.connect_joystick(wheel());
    let script = fake.clone();
    let wheels = JoystickSelector::Kind(JoystickKind::Wheel);
    let by_ids = JoystickSelector::Usb {
        vendor_id: 0x10,
        product_id: 0x20,
    };
    let mut map = ActionMap::default();
    map.set("steer", joystick_axis(wheels, 0, Range::Full, false, 0.0, 1.0));
    map.set("pitch", joystick_axis(by_ids, 0, Range::Full, false, 0.0, 1.0));
    map.set(
        "horn",
        Action::Button(vec![ButtonBinding::Joystick {
            device: wheels,
            button: 2,
        }]),
    );
    map.set(
        "look left",
        Action::Button(vec![ButtonBinding::JoystickHat {
            device: by_ids,
            hat: 0,
            direction: HatDirection::Left,
        }]),
    );
    let mut map = Some(map);
    run(&fake, 3, move |ctx, frame| {
        if let Some(map) = map.take() {
            ctx.input.set_actions(map);
        }
        match frame {
            0 => {
                script.set_joystick_axis(stick, 0, 0.8);
                script.set_joystick_button(stick, 2, true);
                script.set_joystick_hat(stick, 0, glam::IVec2::new(-1, 1));
                script.set_joystick_axis(first_wheel, 0, -0.25);
                script.set_joystick_axis(second_wheel, 0, 0.5);
            }
            1 => {
                assert!(
                    close(ctx.input.action_axis("steer"), 0.5),
                    "the strongest matching wheel wins, the stick is ignored"
                );
                assert!(close(ctx.input.action_axis("pitch"), 0.8), "USB ids pick the stick");
                assert!(!ctx.input.action_down("horn"), "the stick's button is not a wheel's");
                assert!(
                    ctx.input.action_down("look left"),
                    "a diagonal hat holds both directions"
                );
                script.set_joystick_button(second_wheel, 2, true);
                script.disconnect(stick);
            }
            _ => {
                assert!(ctx.input.action_down("horn"));
                assert_eq!(ctx.input.action_axis("pitch"), 0.0, "an unplugged device reads at rest");
                assert!(!ctx.input.action_down("look left"));
            }
        }
    });
}
