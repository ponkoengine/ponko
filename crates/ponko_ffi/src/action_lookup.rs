//! Reading an action map back (Rust `ActionMap::get` and `ActionMap::iter`)
//! and changing one installed action (`Input::set_action`).
use crate::actions::{PonkoActionBinding, PonkoActionMap, PonkoActionSource, action_from_c, map_mut, pads_to_c};
use crate::ctx::{ctx_access, out, text};
use crate::perf::write_text;
use crate::touch::{gesture_axis_to_c, gesture_to_c};
use crate::{Failure, PonkoCtx, PonkoStatus, boundary, error, invalid};
use ponko::input::GamepadStick;
use ponko::prelude::{Action, ActionMap, Axis2Binding, AxisBinding, ButtonBinding, PressedInput};
use std::ffi::c_char;

/// # Safety
/// Null or a live map handle.
unsafe fn map_ref<'a>(map: *const PonkoActionMap) -> Result<&'a ActionMap, Failure> {
    // SAFETY: caller supplies a live handle or null.
    unsafe { map.as_ref() }
        .map(PonkoActionMap::inner)
        .ok_or_else(|| invalid("action map is null"))
}

/// `action`'s kind (0 button, 1 scalar, 2 vector) and its sources as the
/// descriptions `ponko_action_map_set` takes.
pub(crate) fn action_to_c(action: &Action) -> Result<(u32, Vec<PonkoActionBinding>), Failure> {
    let blank = PonkoActionBinding {
        kind: 0,
        pad: 0,
        first: 0,
        second: 0,
        third: 0,
        fourth: 0,
        deadzone: 0.0,
    };
    let source = |kind: PonkoActionSource| PonkoActionBinding {
        kind: kind as u32,
        ..blank
    };
    use PonkoActionSource::*;
    Ok(match action {
        Action::Button(list) => (
            0,
            list.iter()
                .map(|b| {
                    Ok(match *b {
                        ButtonBinding::Key(k) => PonkoActionBinding {
                            first: k as u32,
                            ..source(PONKO_ACTION_KEY)
                        },
                        ButtonBinding::Mouse(m) => PonkoActionBinding {
                            first: m as u32,
                            ..source(PONKO_ACTION_MOUSE)
                        },
                        ButtonBinding::Gamepad { pad, button } => PonkoActionBinding {
                            pad: pads_to_c(pad).ok_or_else(|| invalid("action source is not supported by this ABI"))?,
                            first: button as u32,
                            ..source(PONKO_ACTION_GAMEPAD_BUTTON)
                        },
                        ButtonBinding::Gesture(g) => PonkoActionBinding {
                            first: gesture_to_c(g),
                            ..source(PONKO_ACTION_GESTURE)
                        },
                        ButtonBinding::Wheel(step) => PonkoActionBinding {
                            first: step as u32,
                            ..source(PONKO_ACTION_WHEEL)
                        },
                        _ => return Err(invalid("action source is not supported by this ABI")),
                    })
                })
                .collect::<Result<_, _>>()?,
        ),
        Action::Axis(list) => (
            1,
            list.iter()
                .map(|b| {
                    Ok(match *b {
                        AxisBinding::Keys { negative, positive } => PonkoActionBinding {
                            first: negative as u32,
                            second: positive as u32,
                            ..source(PONKO_ACTION_KEYS)
                        },
                        AxisBinding::Gamepad { pad, axis, deadzone } => PonkoActionBinding {
                            pad: pads_to_c(pad).ok_or_else(|| invalid("action source is not supported by this ABI"))?,
                            first: axis as u32,
                            deadzone,
                            ..source(PONKO_ACTION_GAMEPAD_AXIS)
                        },
                        AxisBinding::Buttons {
                            pad,
                            negative,
                            positive,
                        } => PonkoActionBinding {
                            pad: pads_to_c(pad).ok_or_else(|| invalid("action source is not supported by this ABI"))?,
                            first: negative as u32,
                            second: positive as u32,
                            ..source(PONKO_ACTION_GAMEPAD_BUTTONS)
                        },
                        AxisBinding::Gesture { axis, scale } => PonkoActionBinding {
                            first: gesture_axis_to_c(axis)
                                .ok_or_else(|| invalid("action source is not supported by this ABI"))?,
                            deadzone: scale,
                            ..source(PONKO_ACTION_GESTURE_AXIS)
                        },
                        AxisBinding::Wheel { axis, scale } => PonkoActionBinding {
                            first: axis as u32,
                            deadzone: scale,
                            ..source(PONKO_ACTION_WHEEL_AXIS)
                        },
                        _ => return Err(invalid("action source is not supported by this ABI")),
                    })
                })
                .collect::<Result<_, _>>()?,
        ),
        Action::Axis2(list) => (
            2,
            list.iter()
                .map(|b| {
                    Ok(match *b {
                        Axis2Binding::Keys { left, right, up, down } => PonkoActionBinding {
                            first: left as u32,
                            second: right as u32,
                            third: up as u32,
                            fourth: down as u32,
                            ..source(PONKO_ACTION_KEYS2)
                        },
                        Axis2Binding::Gamepad { pad, stick, deadzone } => PonkoActionBinding {
                            pad: pads_to_c(pad).ok_or_else(|| invalid("action source is not supported by this ABI"))?,
                            first: match stick {
                                GamepadStick::Left => 0,
                                GamepadStick::Right => 1,
                            },
                            deadzone,
                            ..source(PONKO_ACTION_GAMEPAD_STICK)
                        },
                        Axis2Binding::Buttons {
                            pad,
                            left,
                            right,
                            up,
                            down,
                        } => PonkoActionBinding {
                            pad: pads_to_c(pad).ok_or_else(|| invalid("action source is not supported by this ABI"))?,
                            first: left as u32,
                            second: right as u32,
                            third: up as u32,
                            fourth: down as u32,
                            ..source(PONKO_ACTION_GAMEPAD_BUTTONS2)
                        },
                        Axis2Binding::Drag { scale } => PonkoActionBinding {
                            deadzone: scale,
                            ..source(PONKO_ACTION_DRAG)
                        },
                        Axis2Binding::Mouse {
                            scale,
                            invert_x,
                            invert_y,
                        } => PonkoActionBinding {
                            first: u32::from(invert_x),
                            second: u32::from(invert_y),
                            deadzone: scale,
                            ..source(PONKO_ACTION_MOUSE_MOTION)
                        },
                        _ => return Err(invalid("action source is not supported by this ABI")),
                    })
                })
                .collect::<Result<_, _>>()?,
        ),
        _ => return Err(invalid("action kind is not supported by this ABI")),
    })
}

/// The number of actions in `map` (Rust `ActionMap::len`).
/// ```
/// let mut n = 9;
/// assert_eq!(unsafe { ponko_ffi::ponko_action_map_count(std::ptr::null(), &mut n) } as u32, 1);
/// ```
/// # Safety
/// `map` null or live; `out_count` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_action_map_count(map: *const PonkoActionMap, out_count: *mut usize) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let map = map_ref(map)?;
        out(out_count, map.len())
    })
}

/// The name of action `index` of `map`, in name order (Rust
/// `ActionMap::iter`): together with `ponko_action_map_count` and
/// `ponko_action_map_get`, how a rebinding screen lists every action.
/// Writes the name to `buffer` (NUL-terminated when it fits in `capacity`)
/// and its length to `*out_len`; call with a null buffer and capacity 0 to
/// learn the length. An index past the end is `PONKO_NOT_FOUND`.
/// ```
/// let mut n = 0;
/// assert_eq!(unsafe { ponko_ffi::ponko_action_map_name(std::ptr::null(), 0, std::ptr::null_mut(), 0, &mut n) } as u32, 1);
/// ```
/// # Safety
/// `map` null or live; `buffer` writable for `capacity` bytes (or null with
/// capacity 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_action_map_name(
    map: *const PonkoActionMap,
    index: usize,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let map = map_ref(map)?;
        if out_len.is_null() || (buffer.is_null() && capacity > 0) {
            return Err(invalid("buffer or out_len is null"));
        }
        let (name, _) = map
            .iter()
            .nth(index)
            .ok_or_else(|| error(PonkoStatus::PONKO_NOT_FOUND, "no action at that index"))?;
        write_text(buffer, capacity, out_len, name);
        Ok(())
    })
}

/// The bindings of action `name` (Rust `ActionMap::get`): its kind (0
/// button, 1 scalar, 2 vector) to `*out_kind`, the number of sources to
/// `*out_count`, and up to `capacity` of them to `out_bindings`, as the
/// descriptions `ponko_action_map_set` takes. Call with a null
/// `out_bindings` and capacity 0 to learn the count. An unknown name is
/// `PONKO_NOT_FOUND`.
/// ```
/// let (mut kind, mut n) = (0, 0);
/// assert_eq!(unsafe { ponko_ffi::ponko_action_map_get(std::ptr::null(), c"jump".as_ptr(), &mut kind, std::ptr::null_mut(), 0, &mut n) } as u32, 1);
/// ```
/// # Safety
/// `map` null or live; `name` NUL-terminated; `out_kind` and `out_count`
/// writable; `out_bindings` writable for `capacity` values (or null with
/// capacity 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_action_map_get(
    map: *const PonkoActionMap,
    name: *const c_char,
    out_kind: *mut u32,
    out_bindings: *mut PonkoActionBinding,
    capacity: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let map = map_ref(map)?;
        let name = text(name)?;
        if out_kind.is_null() || out_count.is_null() || (out_bindings.is_null() && capacity > 0) {
            return Err(invalid("output is null"));
        }
        let action = map
            .get(name)
            .ok_or_else(|| error(PonkoStatus::PONKO_NOT_FOUND, "no action of that name"))?;
        let (kind, bindings) = action_to_c(action)?;
        for (i, b) in bindings.iter().take(capacity).enumerate() {
            out_bindings.add(i).write(*b);
        }
        out_kind.write(kind);
        out_count.write(bindings.len());
        Ok(())
    })
}

/// Lays the bindings a player saved over `map`, the game's defaults (Rust
/// `ActionMap::apply_saved`): actions the save doesn't have keep their
/// default, one the player unbound stays unbound. `*out_left_out` (may be
/// null) is how many saved actions were left out, because the game no longer
/// has them or they are of another kind now.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_action_map_apply_saved(std::ptr::null_mut(), std::ptr::null(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `map` and `saved` null or live, and not the same map; `out_left_out` null
/// or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_action_map_apply_saved(
    map: *mut PonkoActionMap,
    saved: *const PonkoActionMap,
    out_left_out: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        if std::ptr::eq(map, saved) {
            return Err(invalid("the saved bindings are the map itself"));
        }
        let left_out = map_mut(map)?.apply_saved(map_ref(saved)?).len();
        if !out_left_out.is_null() {
            out_left_out.write(left_out);
        }
        Ok(())
    })
}

/// Takes the actions that are bound as in `defaults` out of `map`, so only
/// what the player changed is left to save (Rust `ActionMap::changes_from`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_action_map_keep_changes(std::ptr::null_mut(), std::ptr::null()) } as u32, 1);
/// ```
/// # Safety
/// `map` and `defaults` null or live, and not the same map.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_action_map_keep_changes(
    map: *mut PonkoActionMap,
    defaults: *const PonkoActionMap,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        if std::ptr::eq(map, defaults) {
            return Err(invalid("the defaults are the map itself"));
        }
        let map = map_mut(map)?;
        *map = map.changes_from(map_ref(defaults)?);
        Ok(())
    })
}

/// The name of the `index`th action of `map` that uses `binding`, a button
/// source or a gamepad axis (Rust `ActionMap::actions_using`): what a
/// rebinding page says before it gives a key to another action. Written as
/// `ponko_action_map_name` does; past the last one it is `PONKO_NOT_FOUND`.
/// ```
/// let mut n = 0;
/// assert_eq!(unsafe { ponko_ffi::ponko_action_map_using(std::ptr::null(), std::ptr::null(), 0, std::ptr::null_mut(), 0, &mut n) } as u32, 1);
/// ```
/// # Safety
/// `map` null or live; `binding` null or readable; `buffer` writable for
/// `capacity` bytes (or null with capacity 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_action_map_using(
    map: *const PonkoActionMap,
    binding: *const PonkoActionBinding,
    index: usize,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let map = map_ref(map)?;
        if binding.is_null() || out_len.is_null() || (buffer.is_null() && capacity > 0) {
            return Err(invalid("binding, buffer or out_len is null"));
        }
        let scalar = (*binding).kind == PonkoActionSource::PONKO_ACTION_GAMEPAD_AXIS as u32;
        let input = match action_from_c(u32::from(scalar), binding, 1)? {
            Action::Axis(list) => list.into_iter().next().map(PressedInput::Axis),
            other => other.buttons().first().cloned().map(PressedInput::Button),
        };
        let input = input.ok_or_else(|| invalid("no source"))?;
        let using = map.actions_using(input);
        let name = using
            .get(index)
            .ok_or_else(|| error(PonkoStatus::PONKO_NOT_FOUND, "no further action uses it"))?;
        write_text(buffer, capacity, out_len, name);
        Ok(())
    })
}

/// Adds or replaces one installed action, leaving the others alone (Rust
/// `Input::set_action`): `kind` and `bindings` as for
/// `ponko_action_map_set`. The name keeps its id, the other actions keep
/// their state, and sources already held fire no pressed edge. Invalid
/// bindings leave the actions unchanged.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_action(std::ptr::null_mut(), c"jump".as_ptr(), 0, std::ptr::null(), 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `name` NUL-terminated; `bindings` readable for
/// `count` values (or null with count 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_action(
    ctx: *mut PonkoCtx,
    name: *const c_char,
    kind: u32,
    bindings: *const PonkoActionBinding,
    count: usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let name = text(name)?;
        let action = action_from_c(kind, bindings, count)?;
        ctx_access(ctx, |c| {
            c.input.set_action(name, action);
            Ok(())
        })
    })
}

/// `ponko_ctx_set_action` for `player` (from 0) only: the others keep their
/// bindings (Rust `Input::set_player_action`). Saved with the rest.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_player_action(std::ptr::null_mut(), 1, c"jump".as_ptr(), 0, std::ptr::null(), 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `name` NUL-terminated; `bindings` readable for
/// `count` values (or null with count 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_player_action(
    ctx: *mut PonkoCtx,
    player: u32,
    name: *const c_char,
    kind: u32,
    bindings: *const PonkoActionBinding,
    count: usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let name = text(name)?;
        let action = action_from_c(kind, bindings, count)?;
        if player as usize >= ponko::input::MAX_PLAYERS {
            return Err(invalid("player number out of range"));
        }
        ctx_access(ctx, |c| {
            c.input.set_player_action(player as usize, name, action);
            Ok(())
        })
    })
}
