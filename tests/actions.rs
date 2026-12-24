#[allow(unused_imports)]
use ponko::actions::InputEvent;
#[allow(unused_imports)]
use ponko::input::{Gamepad, GamepadAxis, GamepadButton, GamepadStick};
use ponko::prelude::*;

fn bindings() -> ActionMap {
    let mut map = ActionMap::default();
    let pad = Gamepad::from_slot(0).unwrap().into();
    map.set(
        "jump",
        Action::Button(vec![
            ButtonBinding::Key(Key::Space),
            ButtonBinding::Mouse(MouseButton::Left),
            ButtonBinding::Gamepad {
                pad,
                button: GamepadButton::South,
            },
        ]),
    );
    map.set(
        "throttle",
        Action::Axis(vec![
            AxisBinding::Keys {
                negative: Key::S,
                positive: Key::W,
            },
            AxisBinding::Gamepad {
                pad,
                axis: GamepadAxis::RightTrigger,
                deadzone: 0.2,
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
                pad,
                stick: GamepadStick::Left,
                deadzone: 0.2,
            },
        ]),
    );
    map
}

#[test]
fn aggregate_edges_survive_taps_and_clear_between_headless_frames() {
    let mut frame = 0;
    Game::new("actions", 1, 1)
        .sim_system(move |ctx: &mut Ctx| {
            match frame {
                0 => {
                    ctx.input.feed(InputEvent::Key(Key::Space, true));
                    assert!(ctx.input.action_pressed("jump"));
                }
                1 => {
                    assert!(ctx.input.action_down("jump"));
                    assert!(!ctx.input.action_pressed("jump"));
                    ctx.input.feed(InputEvent::Mouse(MouseButton::Left, true));
                    ctx.input.feed(InputEvent::Key(Key::Space, false));
                    assert!(ctx.input.action_down("jump"));
                    assert!(!ctx.input.action_pressed("jump"));
                    assert!(!ctx.input.action_released("jump"));
                }
                2 => {
                    ctx.input.feed(InputEvent::Mouse(MouseButton::Left, false));
                    assert!(ctx.input.action_released("jump"));
                    ctx.input.feed(InputEvent::Key(Key::Space, true));
                    ctx.input.feed(InputEvent::Key(Key::Space, false));
                    assert!(ctx.input.action_pressed("jump"));
                    assert!(ctx.input.action_released("jump"));
                    assert!(!ctx.input.action_down("jump"));
                }
                3 => {
                    assert!(!ctx.input.action_pressed("jump"));
                    assert!(!ctx.input.action_released("jump"));
                    let pad = Gamepad::from_slot(0).unwrap();
                    ctx.input
                        .feed(InputEvent::GamepadButton(pad, GamepadButton::South, true));
                    assert!(ctx.input.action_pressed("jump"));
                    ctx.input.feed(InputEvent::GamepadDisconnected(pad));
                    assert!(ctx.input.action_released("jump"));
                    assert!(!ctx.input.action_down("jump"));
                }
                _ => unreachable!(),
            }
            frame += 1;
        })
        .run_headless_with(4, |ctx| ctx.input.set_actions(bindings()));
}

#[test]
fn axes_cancel_normalize_select_strongest_and_apply_deadzones() {
    Game::new("axes", 1, 1).run_headless_with(0, |ctx| {
        ctx.input.set_actions(bindings());
        ctx.input.feed(InputEvent::Key(Key::W, true));
        ctx.input.feed(InputEvent::Key(Key::D, true));
        let movement = ctx.input.action_axis2("move");
        assert!((movement.length() - 1.0).abs() < 1e-6);
        assert!(movement.x > 0.0 && movement.y < 0.0);
        assert_eq!(ctx.input.action_axis("throttle"), 1.0);
        ctx.input.feed(InputEvent::Key(Key::S, true));
        assert_eq!(ctx.input.action_axis("throttle"), 0.0);
        ctx.input.feed(InputEvent::FocusLost);
        assert_eq!(ctx.input.action_axis2("move"), Vec2::ZERO);
        let pad = Gamepad::from_slot(0).unwrap();
        ctx.input
            .feed(InputEvent::GamepadAxis(pad, GamepadAxis::RightTrigger, 0.1));
        assert_eq!(ctx.input.action_axis("throttle"), 0.0);
        ctx.input
            .feed(InputEvent::GamepadAxis(pad, GamepadAxis::RightTrigger, 0.6));
        assert!((ctx.input.action_axis("throttle") - 0.5).abs() < 1e-6);
        ctx.input
            .feed(InputEvent::GamepadAxis(pad, GamepadAxis::LeftStickX, 0.6));
        ctx.input
            .feed(InputEvent::GamepadAxis(pad, GamepadAxis::LeftStickY, 0.8));
        assert!((ctx.input.action_axis2("move") - Vec2::new(0.6, 0.8)).length() < 1e-6);
        ctx.input
            .feed(InputEvent::GamepadAxis(pad, GamepadAxis::LeftStickX, f32::NAN));
        assert_eq!(ctx.input.action_axis2("move"), Vec2::ZERO);
        ctx.input.feed(InputEvent::GamepadDisconnected(pad));
        assert_eq!(ctx.input.action_axis("throttle"), 0.0);
        assert_eq!(ctx.input.action_axis2("move"), Vec2::ZERO);
        assert!(!ctx.input.action_down("absent"));
        assert_eq!(ctx.input.action_axis("move"), 0.0);
        assert_eq!(ctx.input.action_axis2("jump"), Vec2::ZERO);
    });
}

#[test]
fn json_round_trip_and_rebinding_reset_edges_without_releasing_held_sources() {
    let json = bindings().to_json().unwrap();
    let map = ActionMap::from_json(&json).unwrap();
    assert_eq!(map.to_json().unwrap(), json);
    assert!(ActionMap::from_json("bad").is_err());
    assert!(
        ActionMap::from_json(r#"{"bindings":{"bad":{"Button":[{"Gamepad":{"pad":8,"button":"South"}}]}}}"#).is_err()
    );
    Game::new("rebind", 1, 1).run_headless_with(0, |ctx| {
        ctx.input.feed(InputEvent::Key(Key::Space, true));
        ctx.input.set_actions(map);
        assert!(ctx.input.action_down("jump"));
        assert!(!ctx.input.action_pressed("jump"));
        let mut changed = ctx.input.actions().clone();
        changed.set("jump", Action::Button(vec![ButtonBinding::Key(Key::Enter)]));
        changed.remove("move");
        ctx.input.set_actions(changed);
        assert!(!ctx.input.action_down("jump"));
        assert!(!ctx.input.action_released("jump"));
        ctx.input.feed(InputEvent::Key(Key::Enter, true));
        assert!(ctx.input.action_pressed("jump"));
        ctx.input.feed(InputEvent::FocusLost);
        assert!(ctx.input.action_released("jump"));
        assert_eq!(ctx.input.action_axis2("move"), Vec2::ZERO);
    });
}

#[test]
fn a_map_built_in_code_and_one_loaded_from_json_read_back_the_same_bindings() {
    let built = bindings();
    let loaded = ActionMap::from_json(&built.to_json().unwrap()).unwrap();
    assert_eq!(built.len(), 3);
    assert!(!built.is_empty() && ActionMap::default().is_empty());
    // Ordered by name, whatever order they were set in.
    let names: Vec<&str> = built.iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["jump", "move", "throttle"]);
    assert!(built.iter().eq(loaded.iter()));
    for (name, action) in built.iter() {
        assert_eq!(loaded.get(name), Some(action), "{name}");
    }
    assert_eq!(built.get("nope"), None);

    let jump = loaded.get("jump").unwrap();
    assert_eq!(jump.buttons()[0], ButtonBinding::Key(Key::Space));
    assert_eq!(jump.buttons()[1], ButtonBinding::Mouse(MouseButton::Left));
    assert!(jump.axes().is_empty() && jump.axes2().is_empty());
    let pad = Gamepad::from_slot(0).unwrap().into();
    assert_eq!(
        loaded.get("throttle").unwrap().axes()[1],
        AxisBinding::Gamepad {
            pad,
            axis: GamepadAxis::RightTrigger,
            deadzone: 0.2
        }
    );
    assert!(matches!(
        loaded.get("move").unwrap().axes2()[0],
        Axis2Binding::Keys { left: Key::A, .. }
    ));
    assert!(loaded.get("move").unwrap().buttons().is_empty());
}

#[test]
fn set_action_changes_one_action_in_place_keeping_ids_and_the_others_state() {
    Game::new("set_action", 1, 1).run_headless_with(0, |ctx| {
        ctx.input.set_actions(bindings());
        let [jump, throttle, mv] = ctx.input.action_ids(&["jump", "throttle", "move"]);
        ctx.input.feed(InputEvent::Key(Key::W, true));
        ctx.input.feed(InputEvent::Key(Key::Space, true));
        assert!(ctx.input.action_pressed(jump));

        // Rebind one source of "move": read it back, change it, put it back.
        let mut walk = ctx.input.actions().get("move").unwrap().clone();
        let Action::Axis2(sources) = &mut walk else {
            unreachable!()
        };
        sources[0] = Axis2Binding::Keys {
            left: Key::J,
            right: Key::L,
            up: Key::I,
            down: Key::K,
        };
        ctx.input.set_action("move", walk.clone());
        assert_eq!(ctx.input.actions().get("move"), Some(&walk));
        assert_eq!(ctx.input.action_id("move"), mv, "the name keeps its slot");
        assert_eq!(ctx.input.action_axis2(mv), Vec2::ZERO, "W no longer moves");
        ctx.input.feed(InputEvent::Key(Key::I, true));
        assert_eq!(ctx.input.action_axis2(mv), Vec2::new(0.0, -1.0), "I does");

        // The others are untouched: still held, this frame's edge still there.
        assert!(ctx.input.action_down(jump) && ctx.input.action_pressed(jump));
        assert_eq!(ctx.input.action_axis(throttle), 1.0);

        // A held source becomes the baseline: no edge from rebinding itself.
        ctx.input
            .set_action("jump", Action::Button(vec![ButtonBinding::Key(Key::Space)]));
        assert!(ctx.input.action_down(jump));
        assert!(!ctx.input.action_pressed(jump) && !ctx.input.action_released(jump));
        ctx.input
            .set_action("jump", Action::Button(vec![ButtonBinding::Key(Key::Enter)]));
        assert!(!ctx.input.action_down(jump));
        assert!(!ctx.input.action_released(jump), "rebinding releases nothing");

        // A new name gets a new slot; ids resolved before stay valid.
        ctx.input
            .set_action("fire", Action::Button(vec![ButtonBinding::Key(Key::F)]));
        let fire = ctx.input.action_id("fire");
        assert!(fire != jump && fire != throttle && fire != mv);
        ctx.input.feed(InputEvent::Key(Key::F, true));
        assert!(ctx.input.action_pressed(fire));
        assert_eq!(ctx.input.action_axis(throttle), 1.0);
    });
}

#[test]
fn named_button_constructors_preserve_legacy_events_and_float_equality() {
    use ponko::actions::ButtonState::{Held, Released};
    let pad = Gamepad::from_slot(0).unwrap();
    for (state, down) in [(Held, true), (Released, false)] {
        assert_eq!(InputEvent::key(Key::Space, state), InputEvent::Key(Key::Space, down));
        assert_eq!(
            InputEvent::mouse(MouseButton::Left, state),
            InputEvent::Mouse(MouseButton::Left, down)
        );
        assert_eq!(
            InputEvent::gamepad_button(pad, GamepadButton::South, state),
            InputEvent::GamepadButton(pad, GamepadButton::South, down)
        );
    }
    let axis = InputEvent::GamepadAxis(pad, GamepadAxis::LeftStickX, 0.5);
    assert_eq!(axis, axis);
    let nan = InputEvent::GamepadAxis(pad, GamepadAxis::LeftStickX, f32::NAN);
    assert_ne!(nan, nan);
    assert_ne!(InputEvent::FocusLost, InputEvent::GamepadDisconnected(pad));
}

#[test]
fn repeated_held_events_do_not_repeat_edges_for_any_button_source() {
    use ponko::actions::ButtonState::{Held, Released};
    let pad = Gamepad::from_slot(0).unwrap();
    let events = [
        (InputEvent::key(Key::Space, Held), InputEvent::key(Key::Space, Released)),
        (
            InputEvent::mouse(MouseButton::Left, Held),
            InputEvent::mouse(MouseButton::Left, Released),
        ),
        (
            InputEvent::gamepad_button(pad, GamepadButton::South, Held),
            InputEvent::gamepad_button(pad, GamepadButton::South, Released),
        ),
    ];
    for (held, released) in events {
        let mut frame = 0;
        Game::new("named states", 1, 1)
            .sim_system(move |ctx: &mut Ctx| {
                ctx.input.feed(held);
                assert!(ctx.input.action_down("jump"));
                assert_eq!(ctx.input.action_pressed("jump"), frame == 0);
                if frame == 1 {
                    ctx.input.feed(released);
                    assert!(ctx.input.action_released("jump"));
                    assert!(!ctx.input.action_down("jump"));
                }
                frame += 1;
            })
            .run_headless_with(2, |ctx| ctx.input.set_actions(bindings()));
    }
}

#[test]
fn json_errors_use_engine_kind_and_keep_decode_location_and_context() {
    fn round_trip(map: &ActionMap) -> Result<ActionMap, Error> {
        ActionMap::from_json(&map.to_json()?)
    }
    assert_eq!(round_trip(&bindings()).unwrap(), bindings());
    let err = ActionMap::from_json("{\n  invalid\n}").unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Json);
    assert!(err.message().contains("decoding action map"));
    assert!(err.message().contains("line 2 column"));
}

#[test]
fn map_equality_compares_bindings_ignoring_runtime_edges_and_slot_history() {
    let map = bindings();
    let mut changed = map.clone();
    changed.remove("jump");
    assert_ne!(map, changed);
    changed.set("temporary", Action::Button(vec![]));
    changed.remove("temporary");
    changed.set("jump", map.get("jump").unwrap().clone());
    assert_eq!(map, changed);
    Game::new("equality", 1, 1).run_headless_with(0, |ctx| {
        ctx.input.set_actions(map.clone());
        ctx.input.feed(InputEvent::Key(Key::Space, true));
        assert_eq!(*ctx.input.actions(), map);
        assert_eq!(ActionMap::from_json(&map.to_json().unwrap()).unwrap(), map);
    });
}

#[test]
fn short_bindings_read_any_controller_and_save_like_the_long_ones() {
    let mut short = ActionMap::default();
    short.button("jump", (Key::Space, MouseButton::Left, GamepadButton::South));
    short.axis("walk", ([Key::A, Key::D], GamepadAxis::LeftStickX));
    let mut long = ActionMap::default();
    let pad = GamepadSelector::Any;
    long.set(
        "jump",
        Action::Button(vec![
            ButtonBinding::Key(Key::Space),
            ButtonBinding::Mouse(MouseButton::Left),
            ButtonBinding::Gamepad {
                pad,
                button: GamepadButton::South,
            },
        ]),
    );
    long.set(
        "walk",
        Action::Axis(vec![
            AxisBinding::Keys {
                negative: Key::A,
                positive: Key::D,
            },
            AxisBinding::Gamepad {
                pad,
                axis: GamepadAxis::LeftStickX,
                deadzone: ponko::actions::DEFAULT_DEADZONE,
            },
        ]),
    );
    assert_eq!(short.to_json().unwrap(), long.to_json().unwrap());
    short.move2d("move");
    assert_eq!(ActionMap::from_json(&short.to_json().unwrap()).unwrap(), short);

    Game::new("move2d", 1, 1).run_headless_with(0, |ctx| {
        ctx.input.set_actions(short);
        let pad = Gamepad::from_slot(1).unwrap();
        let mut feed = |event| {
            ctx.input.feed(event);
            ctx.input.action_axis2("move")
        };
        assert_eq!(
            feed(InputEvent::GamepadButton(pad, GamepadButton::DPadUp, true)),
            Vec2::NEG_Y
        );
        let diagonal = feed(InputEvent::GamepadButton(pad, GamepadButton::DPadRight, true));
        assert!((diagonal.length() - 1.0).abs() < 1e-6 && diagonal.x > 0.0 && diagonal.y < 0.0);
        feed(InputEvent::FocusLost);
        assert_eq!(feed(InputEvent::Key(Key::Left, true)), Vec2::NEG_X);
    });
}

/// A tester with these bindings, before its first frame.
fn tester(map: ActionMap) -> ponko::input::InputTester {
    let mut tester = ponko::input::InputTester::new();
    tester.input().set_actions(map);
    tester.begin_frame(0.0);
    tester
}

/// Without a game, for a tool that shows what bindings do.
#[test]
fn a_tester_reads_the_mouse_and_a_wheel_step_with_a_key() {
    let mut map = ActionMap::default();
    map.axis2("look", MouseMotion);
    let faster = ButtonBinding::Together {
        hold: Box::new(Key::LeftCtrl.into()),
        press: Box::new(WheelStep::Up.into()),
    };
    map.button("faster", faster);
    let mut tester = tester(map);
    tester.begin_frame(0.1);
    tester.input().feed(InputEvent::MouseMotion(vec2(50.0, 0.0)));
    assert!((tester.input().action_axis2("look") - vec2(0.5, 0.0)).length() < 1e-5);
    tester.input().feed(InputEvent::MouseWheel(vec2(0.0, 1.0)));
    assert!(!tester.input().action_pressed("faster"));
    tester.begin_frame(0.2);
    assert_eq!(tester.input().action_axis2("look"), Vec2::ZERO);
    tester.input().feed(InputEvent::Key(Key::LeftCtrl, true));
    tester.input().feed(InputEvent::MouseWheel(vec2(0.0, 1.0)));
    assert!(tester.input().action_pressed("faster"));
    tester.begin_frame(0.3);
    assert!(!tester.input().action_down("faster"));
}

#[test]
fn a_key_can_be_held_tapped_twice_or_pressed_with_another() {
    let mut map = ActionMap::default();
    let hold = ButtonBinding::Hold {
        button: Box::new(Key::E.into()),
        seconds: 0.5,
    };
    let save = ButtonBinding::Together {
        hold: Box::new(Key::LeftCtrl.into()),
        press: Box::new(Key::S.into()),
    };
    map.button("open", hold);
    map.button("dash", ButtonBinding::DoubleTap(Box::new(Key::D.into())));
    map.button("save", save);
    let mut tester = tester(ActionMap::from_json(&map.to_json().unwrap()).unwrap());
    let mut at = |now: f64, events: &[(Key, bool)]| {
        tester.begin_frame(now);
        for &(key, down) in events {
            tester.input().feed(InputEvent::Key(key, down));
        }
        let input = tester.input();
        ["open", "dash", "save"].map(|name| (input.action_down(name), input.action_pressed(name)))
    };
    let (no, held, new) = ((false, false), (true, false), (true, true));
    assert_eq!(at(1.0, &[(Key::E, true), (Key::D, true), (Key::S, true)]), [no; 3]);
    assert_eq!(at(1.1, &[(Key::D, false), (Key::S, false)]), [no; 3]);
    assert_eq!(at(1.2, &[(Key::D, true), (Key::LeftCtrl, true)]), [no, new, no]);
    assert_eq!(at(1.4, &[(Key::S, true)]), [no, held, new]);
    assert_eq!(at(1.6, &[(Key::D, false), (Key::LeftCtrl, false)]), [new, no, no]);
    assert_eq!(at(1.7, &[(Key::E, false)]), [no; 3]);
    assert_eq!(at(3.0, &[(Key::D, true)]), [no; 3], "much later");
}

#[test]
fn what_a_player_changed_survives_an_update_and_what_they_unbound_stays_so() {
    let mut old = ActionMap::default();
    old.button("jump", Key::Space);
    old.button("wave", Key::V);
    old.axis("walk", [Key::A, Key::D]);
    let mut tester = tester(old);
    tester.input().set_action("jump", Action::button(Key::K));
    tester.input().set_action("wave", Action::Button(vec![]));
    let saved = tester.input().changed_actions();
    assert_eq!(saved.len(), 2, "only the difference");
    // The update: a new action, one more key for jumping, and walking is a stick's now.
    let mut new = ActionMap::default();
    new.button("jump", (Key::Space, GamepadButton::South));
    new.button("wave", Key::B);
    new.button("dash", Key::X);
    new.axis2("walk", GamepadStick::Left);
    let input = tester.input();
    input.set_actions(new.clone());
    let mut whole = saved;
    whole.button("fly", Key::F);
    whole.axis("walk", [Key::A, Key::D]);
    assert_eq!(input.change_actions(&whole), ["fly", "walk"]);
    assert_eq!(input.actions().get("jump"), Some(&Action::button(Key::K)));
    assert_eq!(input.actions().get("wave"), Some(&Action::Button(vec![])));
    assert_eq!(input.actions().get("dash"), new.get("dash"));
    assert_eq!(input.actions().get("walk"), new.get("walk"));
    assert_eq!(input.changed_actions().len(), 2);
    input.change_actions(&ActionMap::default());
    assert_eq!(*input.actions(), new, "all as it was");
}

#[test]
fn a_shared_key_is_one_of_the_same_group() {
    let mut map = ActionMap::default();
    map.axis2("move", (GamepadStick::Left, [Key::A, Key::D, Key::W, Key::S]));
    map.button("attack", (Key::E, GamepadButton::South));
    let first = ButtonBinding::Gamepad {
        pad: Gamepad::from_slot(0).unwrap().into(),
        button: GamepadButton::South,
    };
    map.button("use", (Key::E, first));
    map.button("aim", Key::W);
    map.button("confirm", (Key::E, GamepadButton::South));
    map.group("Menu", ["confirm"]);
    let shared = map.shared_bindings();
    let named: Vec<_> = shared.iter().map(|shared| shared.actions.join(" ")).collect();
    assert_eq!(map.actions_using(Key::E), ["attack", "confirm", "use"]);
    assert_eq!(named, ["aim move", "attack use", "attack use"]);
    map.remove("confirm");
    assert!(map.groups().is_empty(), "no group without actions");
}

#[test]
fn saved_bindings_lie_over_the_defaults_and_new_actions_keep_theirs() {
    let mut defaults = ActionMap::default();
    defaults.button("jump", (Key::Space, GamepadButton::South));
    defaults.button("taunt", Key::T);
    defaults.move2d("move");
    let mut map = defaults.clone();
    map.button("jump", Key::K);
    map.button("taunt", ());
    map.for_player(1).button("jump", GamepadButton::East);
    let saved = map.changes_from(&defaults).to_json().unwrap();
    let names = |map: &ActionMap| map.iter().map(|(name, _)| name.to_string()).collect::<Vec<_>>();
    let mut saved = ActionMap::from_json(&saved).unwrap();
    assert_eq!(names(&saved), ["jump", "taunt"], "`move` is as it was");

    // The update: a new action, on the key the player chose for another.
    saved.axis("fly", [Key::Q, Key::E]);
    saved.axis("dash", [Key::Q, Key::E]);
    defaults.button("dash", (Key::K, GamepadButton::RightTrigger));
    defaults.axis("throttle", GamepadAxis::RightTrigger);
    assert_eq!(defaults.apply_saved(&saved), ["dash", "fly"], "another kind, and gone");
    assert_eq!(defaults.get("jump"), Some(&Action::button(Key::K)));
    assert_eq!(
        defaults.player_action(1, "jump"),
        Some(&Action::button(GamepadButton::East))
    );
    assert_eq!(
        defaults.get("taunt"),
        Some(&Action::button(())),
        "unbound stays unbound"
    );
    assert_eq!(defaults.get("dash").unwrap().buttons().len(), 2);

    let shared = defaults.shared_bindings();
    let shared: Vec<_> = shared.iter().map(|s| (&s.input, s.actions.join(" "))).collect();
    let trigger = PressedInput::from(GamepadButton::RightTrigger);
    assert_eq!(
        shared,
        [(&Key::K.into(), "dash jump".into()), (&trigger, "dash throttle".into())]
    );
    assert_eq!(defaults.actions_using(Key::Up), ["move"]);
}

/// The wheel presses a button once a step and turns an axis by its steps; the
/// mouse's movement reads like a stick's, the same angle at every frame rate.
#[test]
fn the_wheel_and_the_mouse_are_sources_of_actions() {
    let mut map = ActionMap::default();
    map.button("next", (WheelStep::Up, Key::E));
    map.button("tilt", WheelStep::Left);
    map.axis(
        "zoom",
        AxisBinding::Wheel {
            axis: WheelAxis::Vertical,
            scale: -0.5,
        },
    );
    let mouse = Axis2Binding::Mouse {
        scale: 2.0,
        invert_x: false,
        invert_y: true,
    };
    map.axis2("aim", (mouse, GamepadStick::Right));
    assert_eq!(ActionMap::from_json(&map.to_json().unwrap()).unwrap(), map);
    assert_eq!(map.actions_using(WheelStep::Up), ["next"]);
    let (mut frame, mut turned) = (0, Vec2::ZERO);
    Game::new("wheel", 320, 240)
        .headless_frames(true)
        .setup(move |ctx: &mut Ctx| {
            ctx.world.insert_resource(Presses::default());
            ctx.input.set_actions(map.clone());
        })
        .sim_system(|ctx: &mut Ctx| {
            if ctx.input.action_pressed("next") {
                ctx.world.resource_mut::<Presses>().0 += 1;
            }
        })
        .system(move |ctx: &mut Ctx| {
            turned += ctx.input.action_axis2("aim") * ctx.time.dt();
            let presses = ctx.world.resource::<Presses>().0;
            let wheel = |ctx: &mut Ctx, x, y| ctx.input.feed(InputEvent::MouseWheel(vec2(x, y)));
            match frame {
                1 => {
                    // A notch in two halves, and another whole one.
                    wheel(ctx, 0.0, 0.5);
                    wheel(ctx, 0.0, 0.5);
                    assert!(ctx.input.action_pressed("next"));
                    assert_eq!(ctx.input.action_axis("zoom"), -0.5);
                    let pressed: Vec<_> = ctx.input.pressed_this_frame().collect();
                    assert_eq!(pressed, [WheelStep::Up.into()]);
                    assert_eq!(ctx.input.action_glyphs("next").to_string(), "Wheel Up");
                }
                2 => {
                    assert!(!ctx.input.action_pressed("next") && !ctx.input.action_down("next"));
                    assert_eq!(ctx.input.action_axis("zoom"), 0.0);
                }
                4 => {
                    assert_eq!(presses, 1, "one step is one press in the simulation");
                    wheel(ctx, 1.0, 0.0);
                    assert!(ctx.input.action_pressed("tilt") && !ctx.input.action_pressed("next"));
                }
                6 => {
                    ctx.input.feed(InputEvent::MouseMotion(vec2(30.0, 10.0)));
                    let speed = ctx.input.action_axis2("aim");
                    assert!((speed * ctx.time.dt() - vec2(0.06, -0.02)).length() < 1e-4, "{speed}");
                }
                7 => assert_eq!(ctx.input.action_axis2("aim"), Vec2::ZERO),
                _ => {}
            }
            frame += 1;
        })
        .run_headless(10);
}

#[derive(Default)]
struct Presses(u32);
