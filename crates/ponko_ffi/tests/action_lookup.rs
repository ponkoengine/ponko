//! Reading an action map back from C (`ActionMap::get`, `ActionMap::iter`)
//! and changing one installed action (`Input::set_action`).
mod common;

use PonkoStatus::*;
use common::run_ctx;
use ponko_ffi::*;
use std::ffi::CStr;
use std::ptr::{null, null_mut};

fn binding(kind: PonkoActionSource, first: u32) -> PonkoActionBinding {
    PonkoActionBinding {
        kind: kind as u32,
        pad: 0,
        first,
        second: 0,
        third: 0,
        fourth: 0,
        deadzone: 0.0,
        ..Default::default()
    }
}

fn key(k: PonkoKey) -> u32 {
    k as u32
}

/// The bindings of `name`, with its kind.
unsafe fn get(map: *const PonkoActionMap, name: &CStr) -> (u32, Vec<PonkoActionBinding>) {
    unsafe {
        let (mut kind, mut n) = (9, 0);
        assert_eq!(
            ponko_action_map_get(map, name.as_ptr(), &mut kind, null_mut(), 0, &mut n),
            PONKO_OK
        );
        let mut list = vec![binding(PonkoActionSource::PONKO_ACTION_KEY, 0); n];
        assert_eq!(
            ponko_action_map_get(map, name.as_ptr(), &mut kind, list.as_mut_ptr(), list.len(), &mut n),
            PONKO_OK
        );
        (kind, list)
    }
}

unsafe fn name_at(map: *const PonkoActionMap, index: usize) -> String {
    unsafe {
        let mut len = 0;
        assert_eq!(ponko_action_map_name(map, index, null_mut(), 0, &mut len), PONKO_OK);
        let mut buffer = vec![0 as std::ffi::c_char; len + 1];
        assert_eq!(
            ponko_action_map_name(map, index, buffer.as_mut_ptr(), buffer.len(), &mut len),
            PONKO_OK
        );
        CStr::from_ptr(buffer.as_ptr()).to_str().unwrap().to_owned()
    }
}

#[test]
fn a_map_reads_back_every_action_and_source_it_was_given() {
    use PonkoActionSource::*;
    unsafe {
        let map = ponko_action_map_new();
        let jump = [
            binding(PONKO_ACTION_KEY, key(PonkoKey::PONKO_KEY_SPACE)),
            binding(PONKO_ACTION_MOUSE, PonkoMouseButton::PONKO_MOUSE_RIGHT as u32),
            PonkoActionBinding {
                pad: 1,
                ..binding(
                    PONKO_ACTION_GAMEPAD_BUTTON,
                    PonkoGamepadButton::PONKO_GAMEPAD_SOUTH as u32,
                )
            },
        ];
        let throttle = [
            PonkoActionBinding {
                second: key(PonkoKey::PONKO_KEY_W),
                ..binding(PONKO_ACTION_KEYS, key(PonkoKey::PONKO_KEY_S))
            },
            PonkoActionBinding {
                deadzone: 0.25,
                ..binding(
                    PONKO_ACTION_GAMEPAD_AXIS,
                    PonkoGamepadAxis::PONKO_GAMEPAD_RIGHT_TRIGGER_AXIS as u32,
                )
            },
        ];
        let movement = [
            PonkoActionBinding {
                second: key(PonkoKey::PONKO_KEY_D),
                third: key(PonkoKey::PONKO_KEY_W),
                fourth: key(PonkoKey::PONKO_KEY_S),
                ..binding(PONKO_ACTION_KEYS2, key(PonkoKey::PONKO_KEY_A))
            },
            PonkoActionBinding {
                deadzone: 0.1,
                ..binding(PONKO_ACTION_GAMEPAD_STICK, 1)
            },
        ];
        // Set out of name order: reading back is by name.
        assert_eq!(
            ponko_action_map_set(map, c"throttle".as_ptr(), 1, throttle.as_ptr(), 2),
            PONKO_OK
        );
        assert_eq!(
            ponko_action_map_set(map, c"jump".as_ptr(), 0, jump.as_ptr(), 3),
            PONKO_OK
        );
        assert_eq!(
            ponko_action_map_set(map, c"move".as_ptr(), 2, movement.as_ptr(), 2),
            PONKO_OK
        );

        let mut n = 0;
        assert_eq!(ponko_action_map_count(map, &mut n), PONKO_OK);
        assert_eq!(n, 3);
        let names: Vec<String> = (0..n).map(|i| name_at(map, i)).collect();
        assert_eq!(names, ["jump", "move", "throttle"]);

        let as_tuple = |b: &PonkoActionBinding| (b.kind, b.pad, b.first, b.second, b.third, b.fourth, b.deadzone);
        for (name, kind, given) in [
            (c"jump", 0, &jump[..]),
            (c"throttle", 1, &throttle[..]),
            (c"move", 2, &movement[..]),
        ] {
            let (got_kind, got) = get(map, name);
            assert_eq!(got_kind, kind, "{name:?}");
            assert_eq!(
                got.iter().map(as_tuple).collect::<Vec<_>>(),
                given.iter().map(as_tuple).collect::<Vec<_>>(),
                "{name:?}"
            );
        }

        // A short buffer gets the first sources and the full count.
        let (mut kind, mut count) = (0, 0);
        let mut one = [binding(PONKO_ACTION_KEY, 0)];
        assert_eq!(
            ponko_action_map_get(map, c"jump".as_ptr(), &mut kind, one.as_mut_ptr(), 1, &mut count),
            PONKO_OK
        );
        assert_eq!((count, one[0].first), (3, key(PonkoKey::PONKO_KEY_SPACE)));

        // Unknown names and indexes are not found; missing outputs are invalid.
        assert_eq!(
            ponko_action_map_get(map, c"fire".as_ptr(), &mut kind, null_mut(), 0, &mut count),
            PONKO_NOT_FOUND
        );
        assert_eq!(
            ponko_action_map_name(map, 3, null_mut(), 0, &mut count),
            PONKO_NOT_FOUND
        );
        assert_eq!(
            ponko_action_map_get(map, c"jump".as_ptr(), null_mut(), null_mut(), 0, &mut count),
            PONKO_INVALID_ARGUMENT
        );
        assert_eq!(ponko_action_map_count(null(), &mut count), PONKO_INVALID_ARGUMENT);
        ponko_action_map_free(map);
    }
}

#[test]
fn set_action_changes_one_action_and_keeps_its_id_and_held_state_without_an_edge() {
    use PonkoActionSource::*;
    run_ctx(|ctx| unsafe {
        let map = ponko_action_map_new();
        let space = [binding(PONKO_ACTION_KEY, key(PonkoKey::PONKO_KEY_SPACE))];
        let k = [binding(PONKO_ACTION_KEY, key(PonkoKey::PONKO_KEY_K))];
        assert_eq!(
            ponko_action_map_set(map, c"jump".as_ptr(), 0, space.as_ptr(), 1),
            PONKO_OK
        );
        assert_eq!(ponko_action_map_set(map, c"fire".as_ptr(), 0, k.as_ptr(), 1), PONKO_OK);
        assert_eq!(ponko_ctx_set_actions(ctx, map), PONKO_OK);
        let mut before = 0;
        assert_eq!(ponko_ctx_action_id(ctx, c"jump".as_ptr(), &mut before), PONKO_OK);

        // J is held before it is bound to jump.
        assert_eq!(
            ponko_ctx_feed_input(ctx, 0, 0, key(PonkoKey::PONKO_KEY_J), 1.0),
            PONKO_OK
        );
        let both = [space[0], binding(PONKO_ACTION_KEY, key(PonkoKey::PONKO_KEY_J))];
        assert_eq!(
            ponko_ctx_set_action(ctx, c"jump".as_ptr(), 0, both.as_ptr(), 2),
            PONKO_OK
        );

        let mut after = 0;
        assert_eq!(ponko_ctx_action_id(ctx, c"jump".as_ptr(), &mut after), PONKO_OK);
        assert_eq!(after, before, "the name keeps its id");
        let (mut down, mut pressed) = (false, true);
        assert_eq!(ponko_ctx_action_down(ctx, c"jump".as_ptr(), &mut down), PONKO_OK);
        assert_eq!(ponko_ctx_action_pressed(ctx, c"jump".as_ptr(), &mut pressed), PONKO_OK);
        assert!(down, "the held key now holds jump");
        assert!(!pressed, "rebinding fires no pressed edge");

        // The installed map has the new jump and the old fire.
        let installed = ponko_action_map_new();
        assert_eq!(ponko_ctx_actions(ctx, installed), PONKO_OK);
        assert_eq!(get(installed, c"jump").1.len(), 2);
        assert_eq!(get(installed, c"fire").1[0].first, key(PonkoKey::PONKO_KEY_K));

        // Invalid bindings change nothing.
        let wrong = [binding(PONKO_ACTION_KEYS, 0)];
        assert_eq!(
            ponko_ctx_set_action(ctx, c"jump".as_ptr(), 0, wrong.as_ptr(), 1),
            PONKO_INVALID_ARGUMENT
        );
        assert_eq!(ponko_ctx_actions(ctx, installed), PONKO_OK);
        assert_eq!(get(installed, c"jump").1.len(), 2);
        ponko_action_map_free(installed);
        ponko_action_map_free(map);
    });
}

#[test]
fn saved_bindings_lie_over_the_defaults() {
    use PonkoActionSource::*;
    let one = |code| [binding(PONKO_ACTION_KEY, key(code))];
    let (space, k, j) = (
        one(PonkoKey::PONKO_KEY_SPACE),
        one(PonkoKey::PONKO_KEY_K),
        one(PonkoKey::PONKO_KEY_J),
    );
    unsafe {
        let (map, saved, defaults) = (ponko_action_map_new(), ponko_action_map_new(), ponko_action_map_new());
        for m in [map, defaults] {
            assert_eq!(
                ponko_action_map_set(m, c"jump".as_ptr(), 0, space.as_ptr(), 1),
                PONKO_OK
            );
            assert_eq!(ponko_action_map_set(m, c"dash".as_ptr(), 0, k.as_ptr(), 1), PONKO_OK);
        }
        assert_eq!(
            ponko_action_map_set(saved, c"jump".as_ptr(), 0, j.as_ptr(), 1),
            PONKO_OK
        );
        assert_eq!(ponko_action_map_set(saved, c"fly".as_ptr(), 0, j.as_ptr(), 1), PONKO_OK);
        let mut n = 9;
        assert_eq!(ponko_action_map_apply_saved(map, saved, &mut n), PONKO_OK);
        assert_eq!(n, 1, "`fly` is gone");
        assert_eq!(
            ponko_action_map_using(map, k.as_ptr(), 0, null_mut(), 0, &mut n),
            PONKO_OK
        );
        assert_eq!(n, "dash".len());
        assert_eq!(
            ponko_action_map_using(map, k.as_ptr(), 1, null_mut(), 0, &mut n),
            PONKO_NOT_FOUND
        );
        assert_eq!(
            ponko_action_map_using(map, space.as_ptr(), 0, null_mut(), 0, &mut n),
            PONKO_NOT_FOUND
        );
        assert_eq!(ponko_action_map_keep_changes(map, defaults), PONKO_OK);
        assert_eq!(ponko_action_map_count(map, &mut n), PONKO_OK);
        assert_eq!(n, 1, "only `jump` is changed");
        assert_eq!(ponko_action_map_apply_saved(map, map, &mut n), PONKO_INVALID_ARGUMENT);
        for m in [map, saved, defaults] {
            ponko_action_map_free(m);
        }
    }
}

#[test]
fn the_wheel_and_the_mouses_movement_go_in_and_out() {
    use PonkoActionSource::*;
    unsafe {
        let map = ponko_action_map_new();
        let next = [binding(PONKO_ACTION_WHEEL, 0), binding(PONKO_ACTION_WHEEL, 3)];
        let zoom = [PonkoActionBinding {
            deadzone: -2.0,
            ..binding(PONKO_ACTION_WHEEL_AXIS, 1)
        }];
        let aim = [PonkoActionBinding {
            second: 1,
            deadzone: 1.5,
            ..binding(PONKO_ACTION_MOUSE_MOTION, 0)
        }];
        for (name, kind, sources) in [(c"next", 0, &next[..]), (c"zoom", 1, &zoom), (c"aim", 2, &aim)] {
            let set = ponko_action_map_set(map, name.as_ptr(), kind, sources.as_ptr(), sources.len());
            assert_eq!(set, PONKO_OK);
            let (got_kind, got) = get(map, name);
            assert_eq!(got_kind, kind);
            assert_eq!(format!("{got:?}"), format!("{sources:?}"));
        }
        let unknown = [binding(PONKO_ACTION_WHEEL, 4)];
        assert_ne!(
            ponko_action_map_set(map, c"next".as_ptr(), 0, unknown.as_ptr(), 1),
            PONKO_OK
        );
        ponko_action_map_free(map);
    }
}

#[test]
fn held_twice_and_together_go_in_and_out() {
    use PonkoActionSource::*;
    let key = |k: PonkoKey| binding(PONKO_ACTION_KEY, k as u32);
    let sources = [
        PonkoActionBinding {
            press: PonkoPress::PONKO_PRESS_HELD as u32,
            press_seconds: 0.5,
            ..key(PonkoKey::PONKO_KEY_E)
        },
        PonkoActionBinding {
            press: PonkoPress::PONKO_PRESS_TWICE as u32,
            ..binding(PONKO_ACTION_GAMEPAD_BUTTON, 1)
        },
        PonkoActionBinding {
            together: true,
            with_kind: PONKO_ACTION_KEY as u32,
            with_first: PonkoKey::PONKO_KEY_LEFT_CTRL as u32,
            ..key(PonkoKey::PONKO_KEY_S)
        },
    ];
    unsafe {
        let map = ponko_action_map_new();
        assert_eq!(
            ponko_action_map_set(map, c"act".as_ptr(), 0, sources.as_ptr(), 3),
            PONKO_OK
        );
        let (_, got) = get(map, c"act");
        assert_eq!(format!("{got:?}"), format!("{sources:?}"));
        // Not on an axis, and no unknown words.
        let refused = |kind, source| {
            assert_ne!(ponko_action_map_set(map, c"act".as_ptr(), kind, &source, 1), PONKO_OK);
        };
        refused(
            0,
            PonkoActionBinding {
                press: 3,
                ..key(PonkoKey::PONKO_KEY_E)
            },
        );
        refused(
            0,
            PonkoActionBinding {
                press_seconds: f32::NAN,
                ..sources[0]
            },
        );
        refused(
            1,
            PonkoActionBinding {
                together: true,
                ..binding(PONKO_ACTION_GAMEPAD_AXIS, 0)
            },
        );
        ponko_action_map_free(map);
    }
}
