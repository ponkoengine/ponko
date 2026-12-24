//! Named actions and their serializable binding configuration.
use crate::ctx::{ctx_access, out};
use crate::keys::{button_from_c, gamepad_axis_from_c, gamepad_button_from_c, key_from_c};
use crate::touch::{gesture_axis_from_c, gesture_from_c, scale_from_c};
use crate::types::{PonkoVec2, to_c};
use crate::{Failure, PonkoCtx, PonkoStatus, boundary, engine_error, invalid, invalid_owned};
use ponko::actions::InputEvent;
use ponko::input::Gamepad;
use ponko::input::{GamepadStick, WheelAxis, WheelStep};
use ponko::prelude::{Action, ActionId, ActionMap, Axis2Binding, AxisBinding, ButtonBinding, GamepadSelector};
use std::ffi::{CStr, c_char};

/// Owned binding configuration. Install a copy with `ponko_ctx_set_actions`.
/// ```
/// let map = ponko_ffi::ponko_action_map_new();
/// unsafe { ponko_ffi::ponko_action_map_free(map); }
/// ```
pub struct PonkoActionMap(ActionMap);

impl PonkoActionMap {
    pub(crate) fn inner(&self) -> &ActionMap {
        &self.0
    }
}

/// Source kinds for `PonkoActionBinding::kind`.
/// ```
/// assert_eq!(ponko_ffi::PonkoActionSource::PONKO_ACTION_KEY as u32, 0);
/// ```
#[repr(u32)]
#[derive(Debug, Clone, Copy)]
#[allow(non_camel_case_types)]
pub enum PonkoActionSource {
    /// Digital key (`first` = PonkoKey).
    PONKO_ACTION_KEY = 0,
    /// Digital mouse button (`first` = PonkoMouseButton).
    PONKO_ACTION_MOUSE = 1,
    /// Digital gamepad button (`first` = PonkoGamepadButton).
    PONKO_ACTION_GAMEPAD_BUTTON = 2,
    /// Scalar key pair (`first` negative, `second` positive).
    PONKO_ACTION_KEYS = 3,
    /// Scalar gamepad axis (`first` = PonkoGamepadAxis).
    PONKO_ACTION_GAMEPAD_AXIS = 4,
    /// Vector keys (`first..fourth` = left, right, up, down).
    PONKO_ACTION_KEYS2 = 5,
    /// Vector gamepad stick (`first` = 0 left, 1 right).
    PONKO_ACTION_GAMEPAD_STICK = 6,
    /// Digital touch gesture (`first` = PonkoGesture).
    PONKO_ACTION_GESTURE = 7,
    /// Scalar gesture amount (`first` = PonkoGestureAxis, `deadzone` = scale, 0 means 1).
    PONKO_ACTION_GESTURE_AXIS = 8,
    /// Vector one-finger drag in window pixels (`deadzone` = scale, 0 means 1).
    PONKO_ACTION_DRAG = 9,
    /// Scalar gamepad button pair (`first` negative, `second` positive, PonkoGamepadButton).
    PONKO_ACTION_GAMEPAD_BUTTONS = 10,
    /// Vector gamepad buttons, such as the d-pad (`first..fourth` = left, right, up, down).
    PONKO_ACTION_GAMEPAD_BUTTONS2 = 11,
    /// Digital step of the mouse's wheel (`first` = 0 up, 1 down, 2 left, 3 right).
    PONKO_ACTION_WHEEL = 12,
    /// Scalar steps the wheel turned (`first` = 0 up and down, 1 across; `deadzone` = scale, 0 means 1).
    PONKO_ACTION_WHEEL_AXIS = 13,
    /// Vector mouse movement as a stick's speed (`first` = 1 to invert x, `second` = 1 to invert y;
    /// `deadzone` = scale, 0 means 1).
    PONKO_ACTION_MOUSE_MOTION = 14,
}

/// One source: initialize unused fields to zero. `pad` is a controller slot.
/// ```
/// let dash = ponko_ffi::PonkoActionBinding {
///     first: ponko_ffi::PonkoKey::PONKO_KEY_D as u32,
///     press: ponko_ffi::PonkoPress::PONKO_PRESS_TWICE as u32,
///     ..Default::default()
/// };
/// assert_eq!((dash.kind, dash.together), (0, false));
/// ```
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct PonkoActionBinding {
    /// PonkoActionSource.
    pub kind: u32,
    /// Which gamepad, for gamepad sources: a slot, `PONKO_PAD_ANY`, or
    /// `PONKO_PAD_PLAYER` plus a player's number.
    pub pad: u32,
    /// First source parameter (see PonkoActionSource).
    pub first: u32,
    /// Second source parameter.
    pub second: u32,
    /// Third source parameter.
    pub third: u32,
    /// Fourth source parameter.
    pub fourth: u32,
    /// Gamepad deadzone in `0..1`; for gesture amounts, drags, the wheel and mouse movement, the scale.
    pub deadzone: f32,
    /// How a key, mouse button or gamepad button is pressed: a PonkoPress.
    pub press: u32,
    /// For `PONKO_PRESS_HELD`: how long it must be down, in seconds.
    pub press_seconds: f32,
    /// Whether it only counts while a second button is down, such as Ctrl
    /// for Ctrl and S. What is bound to the first alone is down too.
    pub together: bool,
    /// The second button's PonkoActionSource (a digital one).
    pub with_kind: u32,
    /// The second button's gamepad, as `pad`.
    pub with_pad: u32,
    /// The second button, as `first`.
    pub with_first: u32,
}

/// How the button of a `PonkoActionBinding` is pressed (Rust's
/// `ButtonBinding::Hold` and `DoubleTap`).
/// ```
/// assert_eq!(ponko_ffi::PonkoPress::PONKO_PRESS_ONCE as u32, 0);
/// ```
#[allow(non_camel_case_types)] // C names
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PonkoPress {
    /// Down while it is down.
    PONKO_PRESS_ONCE = 0,
    /// Down once it has been held for `press_seconds`, until it is let go.
    PONKO_PRESS_HELD = 1,
    /// Down at the second of two quick presses, until it is let go.
    PONKO_PRESS_TWICE = 2,
}

/// A digital source with no word on how it is pressed.
fn digital(kind: u32, pad: u32, first: u32) -> Result<ButtonBinding, Failure> {
    Ok(match kind {
        0 => ButtonBinding::Key(key(first)?),
        1 => ButtonBinding::Mouse(mouse(first)?),
        2 => ButtonBinding::Gamepad {
            pad: pads(pad)?,
            button: button(first)?,
        },
        7 => ButtonBinding::Gesture(gesture_from_c(first)?),
        12 => ButtonBinding::Wheel(wheel_step(first)?),
        _ => return Err(invalid("source does not match action kind")),
    })
}

/// The button `b` describes, with how it is pressed.
pub(crate) fn binding_button(b: &PonkoActionBinding) -> Result<ButtonBinding, Failure> {
    let button = digital(b.kind, b.pad, b.first)?;
    let button = match b.press {
        0 => button,
        1 if b.press_seconds.is_finite() && b.press_seconds >= 0.0 => ButtonBinding::Hold {
            button: Box::new(button),
            seconds: b.press_seconds,
        },
        1 => return Err(invalid("press_seconds must be finite and not negative")),
        2 => ButtonBinding::DoubleTap(Box::new(button)),
        _ => return Err(invalid("unknown PonkoPress")),
    };
    if !b.together {
        return Ok(button);
    }
    Ok(ButtonBinding::Together {
        hold: Box::new(digital(b.with_kind, b.with_pad, b.with_first)?),
        press: Box::new(button),
    })
}

/// `b` as a description, if one can say it: a button, held or pressed
/// twice, with one other held meanwhile.
pub(crate) fn button_to_c(b: &ButtonBinding) -> Option<PonkoActionBinding> {
    use PonkoActionSource::*;
    let source = |kind: PonkoActionSource, first: u32| PonkoActionBinding {
        kind: kind as u32,
        first,
        ..Default::default()
    };
    Some(match b {
        ButtonBinding::Key(k) => source(PONKO_ACTION_KEY, *k as u32),
        ButtonBinding::Mouse(m) => source(PONKO_ACTION_MOUSE, *m as u32),
        ButtonBinding::Gamepad { pad, button } => PonkoActionBinding {
            pad: pads_to_c(*pad)?,
            ..source(PONKO_ACTION_GAMEPAD_BUTTON, *button as u32)
        },
        ButtonBinding::Gesture(g) => source(PONKO_ACTION_GESTURE, crate::touch::gesture_to_c(*g)),
        ButtonBinding::Wheel(step) => source(PONKO_ACTION_WHEEL, *step as u32),
        ButtonBinding::Hold { button, seconds } => PonkoActionBinding {
            press: PonkoPress::PONKO_PRESS_HELD as u32,
            press_seconds: *seconds,
            ..button_to_c(button).filter(|b| b.press == 0 && !b.together)?
        },
        ButtonBinding::DoubleTap(button) => PonkoActionBinding {
            press: PonkoPress::PONKO_PRESS_TWICE as u32,
            ..button_to_c(button).filter(|b| b.press == 0 && !b.together)?
        },
        ButtonBinding::Together { hold, press } => {
            let with = button_to_c(hold).filter(|b| b.press == 0 && !b.together)?;
            PonkoActionBinding {
                together: true,
                with_kind: with.kind,
                with_pad: with.pad,
                with_first: with.first,
                ..button_to_c(press).filter(|b| !b.together)?
            }
        }
        _ => return None,
    })
}

unsafe fn text<'a>(ptr: *const c_char) -> Result<&'a str, Failure> {
    if ptr.is_null() {
        return Err(invalid("string is null"));
    }
    // SAFETY: caller supplies a NUL-terminated string, alive for the call.
    unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .map_err(|_| invalid("string is not UTF-8"))
}
pub(crate) unsafe fn map_mut<'a>(map: *mut PonkoActionMap) -> Result<&'a mut ActionMap, Failure> {
    // SAFETY: caller supplies a live, exclusively accessed handle.
    unsafe { map.as_mut() }
        .map(|m| &mut m.0)
        .ok_or_else(|| invalid("action map is null"))
}
pub(crate) fn pad(slot: u32) -> Result<Gamepad, Failure> {
    Gamepad::from_slot(slot as usize).ok_or_else(|| invalid("gamepad slot out of range"))
}
/// `PonkoActionBinding.pad`: every connected gamepad (Rust
/// `GamepadSelector::Any`), the form for single-player games.
/// ```
/// assert_eq!(ponko_ffi::PONKO_PAD_ANY, u32::MAX);
/// ```
pub const PONKO_PAD_ANY: u32 = u32::MAX;
/// `PonkoActionBinding.pad`: plus a player's number, the gamepad that player
/// holds (Rust `GamepadSelector::Player`, `ponko_ctx_assign_player`).
/// ```
/// assert!(ponko_ffi::PONKO_PAD_PLAYER > ponko::input::MAX_GAMEPADS as u32);
/// ```
pub const PONKO_PAD_PLAYER: u32 = 256;

/// The gamepads a binding's `pad` names.
pub(crate) fn pads(value: u32) -> Result<GamepadSelector, Failure> {
    match value.checked_sub(PONKO_PAD_PLAYER) {
        _ if value == PONKO_PAD_ANY => Ok(GamepadSelector::Any),
        Some(player) if (player as usize) < ponko::input::MAX_PLAYERS => Ok(GamepadSelector::Player(player as usize)),
        Some(_) => Err(invalid("player out of range")),
        None => pad(value).map(GamepadSelector::Slot),
    }
}
/// The reverse of [`pads`].
pub(crate) fn pads_to_c(pads: GamepadSelector) -> Option<u32> {
    match pads {
        GamepadSelector::Any => Some(PONKO_PAD_ANY),
        GamepadSelector::Player(player) => u32::try_from(player).ok()?.checked_add(PONKO_PAD_PLAYER),
        GamepadSelector::Slot(pad) => Some(pad.slot() as u32),
        _ => None,
    }
}
/// A step of the wheel, in Rust's order.
pub(crate) fn wheel_step(value: u32) -> Result<WheelStep, Failure> {
    Ok(match value {
        0 => WheelStep::Up,
        1 => WheelStep::Down,
        2 => WheelStep::Left,
        3 => WheelStep::Right,
        _ => return Err(invalid("unknown wheel step")),
    })
}
pub(crate) fn key(value: u32) -> Result<ponko::prelude::Key, Failure> {
    key_from_c(value).ok_or_else(|| invalid("unknown key"))
}
pub(crate) fn mouse(value: u32) -> Result<ponko::prelude::MouseButton, Failure> {
    button_from_c(value).ok_or_else(|| invalid("unknown mouse button"))
}
pub(crate) fn button(value: u32) -> Result<ponko::input::GamepadButton, Failure> {
    gamepad_button_from_c(value).ok_or_else(|| invalid("unknown gamepad button"))
}
fn axis(value: u32) -> Result<ponko::input::GamepadAxis, Failure> {
    gamepad_axis_from_c(value).ok_or_else(|| invalid("unknown gamepad axis"))
}

/// Create an empty map. Free once with `ponko_action_map_free`.
///
/// Ownership: the returned action map is the caller's (null on failure); free
/// it with ponko_action_map_free.
///
/// ```
/// let m = ponko_ffi::ponko_action_map_new();
/// unsafe { ponko_ffi::ponko_action_map_free(m); }
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_action_map_new() -> *mut PonkoActionMap {
    let mut result = std::ptr::null_mut();
    boundary(|| {
        result = Box::into_raw(Box::new(PonkoActionMap(ActionMap::default())));
        Ok(())
    });
    result
}

/// Free a map; null is ignored.
/// ```
/// unsafe { ponko_ffi::ponko_action_map_free(std::ptr::null_mut()); }
/// ```
/// # Safety
/// Handle must be null or owned, live, and not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_action_map_free(map: *mut PonkoActionMap) {
    if !map.is_null() {
        // SAFETY: caller transfers the owned handle exactly once.
        drop(unsafe { Box::from_raw(map) });
    }
}

/// Replace a named action. `kind`: 0 button, 1 scalar, 2 vector.
/// Sources must match the action kind. Invalid configuration leaves the map unchanged.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_action_map_set(std::ptr::null_mut(), c"jump".as_ptr(), 0, std::ptr::null(), 0) } as u32, 0);
/// ```
/// # Safety
/// Handle must be live or null, name NUL-terminated, bindings readable for count
/// elements (or null with count 0); pointers must not alias the handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_action_map_set(
    map: *mut PonkoActionMap,
    name: *const c_char,
    kind: u32,
    bindings: *const PonkoActionBinding,
    count: usize,
) -> PonkoStatus {
    boundary(|| {
        // SAFETY: caller supplies live non-overlapping handles and strings.
        let (map, name) = unsafe { (map_mut(map)?, text(name)?) };
        // SAFETY: caller supplies `count` readable descriptions.
        let action = unsafe { action_from_c(kind, bindings, count)? };
        map.set(name, action);
        Ok(())
    })
}

/// The action `count` C descriptions describe, for action kind `kind`.
/// # Safety
/// `bindings` readable for `count` elements (or null with count 0).
pub(crate) unsafe fn action_from_c(
    kind: u32,
    bindings: *const PonkoActionBinding,
    count: usize,
) -> Result<Action, Failure> {
    if bindings.is_null() && count != 0 {
        return Err(invalid("bindings is null"));
    }
    let bindings = if count == 0 {
        &[]
    } else {
        // SAFETY: caller supplies count readable descriptions.
        unsafe { std::slice::from_raw_parts(bindings, count) }
    };
    let mut buttons = Vec::new();
    let mut axes = Vec::new();
    let mut vectors = Vec::new();
    for b in bindings {
        match (kind, b.kind) {
            (0, _) => buttons.push(binding_button(b)?),
            (1 | 2, _) if b.press != 0 || b.together => {
                return Err(invalid("only buttons can be held, pressed twice or together"));
            }
            (1, 3) => axes.push(AxisBinding::Keys {
                negative: key(b.first)?,
                positive: key(b.second)?,
            }),
            (1, 4) => axes.push(AxisBinding::Gamepad {
                pad: pads(b.pad)?,
                axis: axis(b.first)?,
                deadzone: b.deadzone,
            }),
            (2, 5) => vectors.push(Axis2Binding::Keys {
                left: key(b.first)?,
                right: key(b.second)?,
                up: key(b.third)?,
                down: key(b.fourth)?,
            }),
            (2, 6) => vectors.push(Axis2Binding::Gamepad {
                pad: pads(b.pad)?,
                stick: match b.first {
                    0 => GamepadStick::Left,
                    1 => GamepadStick::Right,
                    _ => return Err(invalid("unknown stick")),
                },
                deadzone: b.deadzone,
            }),
            (1, 8) => axes.push(AxisBinding::Gesture {
                axis: gesture_axis_from_c(b.first)?,
                scale: scale_from_c(b.deadzone)?,
            }),
            (2, 9) => vectors.push(Axis2Binding::Drag {
                scale: scale_from_c(b.deadzone)?,
            }),
            (1, 10) => axes.push(AxisBinding::Buttons {
                pad: pads(b.pad)?,
                negative: button(b.first)?,
                positive: button(b.second)?,
            }),
            (2, 11) => vectors.push(Axis2Binding::Buttons {
                pad: pads(b.pad)?,
                left: button(b.first)?,
                right: button(b.second)?,
                up: button(b.third)?,
                down: button(b.fourth)?,
            }),
            (1, 13) => axes.push(AxisBinding::Wheel {
                axis: match b.first {
                    0 => WheelAxis::Vertical,
                    1 => WheelAxis::Horizontal,
                    _ => return Err(invalid("unknown wheel axis")),
                },
                scale: scale_from_c(b.deadzone)?,
            }),
            (2, 14) => vectors.push(Axis2Binding::Mouse {
                scale: scale_from_c(b.deadzone)?,
                invert_x: b.first != 0,
                invert_y: b.second != 0,
            }),
            _ => return Err(invalid("source does not match action kind")),
        }
    }
    let action = match kind {
        0 => Action::Button(buttons),
        1 => Action::Axis(axes),
        2 => Action::Axis2(vectors),
        _ => return Err(invalid("unknown action kind")),
    };
    Ok(action)
}

/// Remove a named action.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_action_map_remove(std::ptr::null_mut(), c"jump".as_ptr()) } as u32, 0);
/// ```
/// # Safety
/// Handle must be live or null, name readable NUL-terminated and non-overlapping.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_action_map_remove(map: *mut PonkoActionMap, name: *const c_char) -> PonkoStatus {
    // SAFETY: requirements are forwarded to the helpers.
    boundary(|| unsafe {
        map_mut(map)?.remove(text(name)?);
        Ok(())
    })
}

/// Load Rust-compatible JSON. Errors leave the map unchanged.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_action_map_load(std::ptr::null_mut(), c"{}".as_ptr()) } as u32, 0);
/// ```
/// # Safety
/// Handle must be live or null, JSON readable NUL-terminated and non-overlapping.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_action_map_load(map: *mut PonkoActionMap, json: *const c_char) -> PonkoStatus {
    boundary(|| {
        // SAFETY: caller supplies live, non-overlapping handle and string.
        let (map, json) = unsafe { (map_mut(map)?, text(json)?) };
        *map = ActionMap::from_json(json).map_err(|e| invalid_owned(e.to_string()))?;
        Ok(())
    })
}

/// Save JSON. `out_len` excludes NUL. With capacity <= length, writes an empty
/// string (if capacity > 0); allocate length+1 and call again. Null buffer is
/// accepted only with capacity 0.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_action_map_save(std::ptr::null_mut(), std::ptr::null_mut(), 0, &mut 0) } as u32, 0);
/// ```
/// # Safety
/// Handle must be live or null; buffer writable for capacity bytes and out_len
/// writable, with no overlapping pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_action_map_save(
    map: *mut PonkoActionMap,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    boundary(|| {
        if out_len.is_null() || (buffer.is_null() && capacity != 0) {
            return Err(invalid("output is null"));
        }
        // SAFETY: caller supplies live handle.
        let json = unsafe { map_mut(map)? }
            .to_json()
            .map_err(|e| invalid_owned(e.to_string()))?;
        // SAFETY: validated non-null outputs; caller supplies stated capacity.
        unsafe {
            out_len.write(json.len());
            if json.len() < capacity {
                std::ptr::copy_nonoverlapping(json.as_ptr(), buffer.cast(), json.len());
                buffer.add(json.len()).write(0);
            } else if capacity != 0 {
                buffer.write(0);
            }
        }
        Ok(())
    })
}

/// Install a copy of the bindings; rebinding generates no edges. Map remains owned by caller.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_set_actions(std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null, map live, exclusively accessed and non-overlapping.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_actions(ctx: *mut PonkoCtx, map: *mut PonkoActionMap) -> PonkoStatus {
    // SAFETY: caller supplies callback context and independent map.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.input.set_actions(map_mut(map)?.clone());
            Ok(())
        })
    })
}

/// Copy current bindings into a map.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_actions(std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 0);
/// ```
/// # Safety
/// Context and destination must be live or null, exclusively accessed, non-overlapping.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_actions(ctx: *mut PonkoCtx, map: *mut PonkoActionMap) -> PonkoStatus {
    // SAFETY: caller supplies callback context and independent map.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            *map_mut(map)? = c.input.actions().clone();
            Ok(())
        })
    })
}

/// Feed manual input: kind 0 key, 1 mouse, 2 gamepad button, 3 gamepad axis,
/// 4 focus lost, 5 gamepad disconnected, 8 gamepad connected (into `slot`,
/// generic family), 9 joystick connected, 10 joystick disconnected, 11 joystick
/// axis, 12 joystick button, 13 joystick hat (SDL bit mask: up 1, right 2,
/// down 4, left 8). Digital value is 0 released, nonzero held.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_feed_input(std::ptr::null_mut(), 0, 0, 0, 1.0) } as u32, 0);
/// ```
/// # Safety
/// Context must be live in its callback, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_feed_input(
    ctx: *mut PonkoCtx,
    kind: u32,
    slot: u32,
    input: u32,
    value: f32,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.input.feed(input_event(kind, slot, input, value)?);
            Ok(())
        })
    })
}

/// Moves the pointer to `position`, in window pixels from the top-left
/// corner, as if the mouse moved there (Rust `InputEvent::MouseMove`):
/// `ponko_ctx_mouse_pos`, `ponko_ctx_mouse_world` and the UI's hover follow
/// it. A headless run's pointer rests at (0, 0) until this moves it. Not a
/// finite point: `PONKO_INVALID_ARGUMENT`.
/// ```
/// let at = ponko_ffi::PonkoVec2 { x: 10.0, y: 20.0 };
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_feed_mouse_move(std::ptr::null_mut(), at) } as u32, 0);
/// ```
/// # Safety
/// Context must be live in its callback, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_feed_mouse_move(ctx: *mut PonkoCtx, position: PonkoVec2) -> PonkoStatus {
    // SAFETY: caller supplies callback context.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.input.feed(pointer_event(true, position)?);
            Ok(())
        })
    })
}

/// Turns the wheel by `lines` (notches; y > 0 is away from the user) for
/// this frame, as if the mouse sent it (Rust `InputEvent::MouseWheel`):
/// `ponko_ctx_mouse_wheel` reads it until the frame ends. Not finite:
/// `PONKO_INVALID_ARGUMENT`.
/// ```
/// let notch = ponko_ffi::PonkoVec2 { x: 0.0, y: 1.0 };
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_feed_mouse_wheel(std::ptr::null_mut(), notch) } as u32, 0);
/// ```
/// # Safety
/// Context must be live in its callback, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_feed_mouse_wheel(ctx: *mut PonkoCtx, lines: PonkoVec2) -> PonkoStatus {
    // SAFETY: caller supplies callback context.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.input.feed(pointer_event(false, lines)?);
            Ok(())
        })
    })
}

/// Moves the mouse by `delta` raw device units (+y is down) for this frame,
/// as if the mouse sent it (Rust `InputEvent::MouseMotion`): what
/// `ponko_ctx_mouse_motion` and the camera rigs' `look_input` read. The
/// pointer stays where it is. Not finite: `PONKO_INVALID_ARGUMENT`.
/// ```
/// let left = ponko_ffi::PonkoVec2 { x: -20.0, y: 0.0 };
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_feed_mouse_motion(std::ptr::null_mut(), left) } as u32, 0);
/// ```
/// # Safety
/// Context must be live in its callback, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_feed_mouse_motion(ctx: *mut PonkoCtx, delta: PonkoVec2) -> PonkoStatus {
    // SAFETY: caller supplies callback context.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.input.feed(motion_event(delta)?);
            Ok(())
        })
    })
}

/// How far the mouse moved, checked to be finite.
pub(crate) fn motion_event(delta: PonkoVec2) -> Result<InputEvent, Failure> {
    let delta: ponko::prelude::Vec2 = to_c(delta);
    if !delta.is_finite() {
        return Err(invalid("the mouse's motion must be finite"));
    }
    Ok(InputEvent::MouseMotion(delta))
}

/// A pointer move (`movement`) or a wheel turn, checked to be finite.
pub(crate) fn pointer_event(movement: bool, v: PonkoVec2) -> Result<InputEvent, Failure> {
    let v: ponko::prelude::Vec2 = to_c(v);
    if !v.is_finite() {
        return Err(invalid("a pointer position or wheel turn must be finite"));
    }
    Ok(if movement {
        InputEvent::MouseMove(v)
    } else {
        InputEvent::MouseWheel(v)
    })
}

/// The event `ponko_ctx_feed_input` (and a scenario's input step) describes.
pub(crate) fn input_event(kind: u32, slot: u32, input: u32, value: f32) -> Result<InputEvent, Failure> {
    Ok(match kind {
        0 => InputEvent::Key(key(input)?, value != 0.0),
        1 => InputEvent::Mouse(mouse(input)?, value != 0.0),
        2 => InputEvent::GamepadButton(pad(slot)?, button(input)?, value != 0.0),
        3 => InputEvent::GamepadAxis(pad(slot)?, axis(input)?, value),
        4 => InputEvent::FocusLost,
        5 => InputEvent::GamepadDisconnected(pad(slot)?),
        8 => InputEvent::GamepadConnected(pad(slot)?),
        9 => InputEvent::JoystickConnected(crate::joysticks::joystick(slot)?),
        10 => InputEvent::JoystickDisconnected(crate::joysticks::joystick(slot)?),
        11 => InputEvent::JoystickAxis(crate::joysticks::joystick(slot)?, input as usize, value),
        12 => InputEvent::JoystickButton(crate::joysticks::joystick(slot)?, input as usize, value != 0.0),
        13 if (0.0..=15.0).contains(&value) && value.fract() == 0.0 => InputEvent::JoystickHat(
            crate::joysticks::joystick(slot)?,
            input as usize,
            ponko::input::hat_from_bits(value as u8),
        ),
        _ => return Err(invalid("unknown input event kind")),
    })
}

/// Query a named action's down. Unknown/wrong-kind actions read zero.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_action_down(std::ptr::null_mut(), c"move".as_ptr(), &mut false) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null, name NUL-terminated, output writable and non-overlapping.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_action_down(
    ctx: *mut PonkoCtx,
    name: *const c_char,
    value: *mut bool,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context, string and independent output.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let name = text(name)?;
            out(value, c.input.action_down(name))
        })
    })
}

/// Query a named action's pressed. Unknown/wrong-kind actions read zero.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_action_pressed(std::ptr::null_mut(), c"move".as_ptr(), &mut false) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null, name NUL-terminated, output writable and non-overlapping.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_action_pressed(
    ctx: *mut PonkoCtx,
    name: *const c_char,
    value: *mut bool,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context, string and independent output.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let name = text(name)?;
            out(value, c.input.action_pressed(name))
        })
    })
}

/// Query a named action's released. Unknown/wrong-kind actions read zero.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_action_released(std::ptr::null_mut(), c"move".as_ptr(), &mut false) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null, name NUL-terminated, output writable and non-overlapping.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_action_released(
    ctx: *mut PonkoCtx,
    name: *const c_char,
    value: *mut bool,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context, string and independent output.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let name = text(name)?;
            out(value, c.input.action_released(name))
        })
    })
}

/// Query a named action's axis. Unknown/wrong-kind actions read zero.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_action_axis(std::ptr::null_mut(), c"move".as_ptr(), &mut 0.0) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null, name NUL-terminated, output writable and non-overlapping.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_action_axis(
    ctx: *mut PonkoCtx,
    name: *const c_char,
    value: *mut f32,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context, string and independent output.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let name = text(name)?;
            out(value, c.input.action_axis(name))
        })
    })
}

/// Query a named action's axis2. Unknown/wrong-kind actions read zero.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_action_axis2(std::ptr::null_mut(), c"move".as_ptr(), &mut ponko_ffi::PonkoVec2 { x: 0.0, y: 0.0 }) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null, name NUL-terminated, output writable and non-overlapping.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_action_axis2(
    ctx: *mut PonkoCtx,
    name: *const c_char,
    value: *mut PonkoVec2,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context, string and independent output.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let name = text(name)?;
            out(value, to_c(c.input.action_axis2(name)))
        })
    })
}

/// An unknown action name: `PONKO_NOT_FOUND`, naming the known actions.
fn unknown_action(e: &ponko::actions::UnknownAction) -> Failure {
    engine_error(ponko::prelude::Error::new(
        ponko::prelude::ErrorKind::NotFound,
        e.to_string(),
    ))
}

/// The action id of no action (Rust's `ActionId::NONE`): queries with it read
/// false/zero. `ponko_ctx_action_id` gives it for an unknown name.
pub const PONKO_ACTION_NONE: u32 = u32::MAX;

/// Resolves action `name` once into an id for the `ponko_ctx_action_*_id`
/// queries, which then skip the name lookup (Rust's `ctx.input.action_id`).
/// Resolve in setup, after `ponko_ctx_set_actions`; rebinding later keeps the
/// id valid. An id belongs to the game it came from. An unknown name writes
/// `PONKO_ACTION_NONE` and returns `PONKO_NOT_FOUND`, with the known names in
/// `ponko_last_error()`.
/// ```
/// let mut id = 0u32;
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_action_id(std::ptr::null_mut(), c"jump".as_ptr(), &mut id) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null, name NUL-terminated, output writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_action_id(ctx: *mut PonkoCtx, name: *const c_char, out_id: *mut u32) -> PonkoStatus {
    // SAFETY: caller supplies callback context, string and independent output.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let name = text(name)?;
            if out_id.is_null() {
                return Err(invalid("output is null"));
            }
            match c.input.try_action_id(name) {
                Ok(id) => out(out_id, id.to_bits()),
                Err(e) => {
                    out(out_id, PONKO_ACTION_NONE)?;
                    Err(unknown_action(&e))
                }
            }
        })
    })
}

/// Resolves `count` names at once into `out_ids` (Rust's
/// `ctx.input.action_ids`): every unknown one becomes `PONKO_ACTION_NONE`,
/// and the call returns `PONKO_NOT_FOUND` naming the first.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_action_ids(std::ptr::null_mut(), std::ptr::null(), 0, std::ptr::null_mut()) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null; `names` holds `count` NUL-terminated
/// strings and `out_ids` room for `count` ids (either may be null with count 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_action_ids(
    ctx: *mut PonkoCtx,
    names: *const *const c_char,
    count: usize,
    out_ids: *mut u32,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context, string array and output array.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            if count != 0 && (names.is_null() || out_ids.is_null()) {
                return Err(invalid("names or output is null"));
            }
            let mut first_unknown = None;
            for i in 0..count {
                let name = text(*names.add(i))?;
                let id = match c.input.try_action_id(name) {
                    Ok(id) => id.to_bits(),
                    Err(e) => {
                        first_unknown.get_or_insert(e);
                        PONKO_ACTION_NONE
                    }
                };
                out_ids.add(i).write(id);
            }
            match first_unknown {
                None => Ok(()),
                Some(e) => Err(unknown_action(&e)),
            }
        })
    })
}

/// `ponko_ctx_action_down` by an id from `ponko_ctx_action_id`. An id that
/// names no action (`PONKO_ACTION_NONE`) reads zero.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_action_down_id(std::ptr::null_mut(), 0, &mut false) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null, output writable and non-overlapping.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_action_down_id(ctx: *mut PonkoCtx, action: u32, value: *mut bool) -> PonkoStatus {
    // SAFETY: caller supplies callback context and independent output.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let id = ActionId::from_bits(action);
            out(value, c.input.action_down(id))
        })
    })
}

/// `ponko_ctx_action_pressed` by an id from `ponko_ctx_action_id`. An id that
/// names no action (`PONKO_ACTION_NONE`) reads zero.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_action_pressed_id(std::ptr::null_mut(), 0, &mut false) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null, output writable and non-overlapping.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_action_pressed_id(ctx: *mut PonkoCtx, action: u32, value: *mut bool) -> PonkoStatus {
    // SAFETY: caller supplies callback context and independent output.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let id = ActionId::from_bits(action);
            out(value, c.input.action_pressed(id))
        })
    })
}

/// `ponko_ctx_action_released` by an id from `ponko_ctx_action_id`. An id that
/// names no action (`PONKO_ACTION_NONE`) reads zero.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_action_released_id(std::ptr::null_mut(), 0, &mut false) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null, output writable and non-overlapping.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_action_released_id(
    ctx: *mut PonkoCtx,
    action: u32,
    value: *mut bool,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context and independent output.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let id = ActionId::from_bits(action);
            out(value, c.input.action_released(id))
        })
    })
}

/// `ponko_ctx_action_axis` by an id from `ponko_ctx_action_id`. An id that
/// names no action (`PONKO_ACTION_NONE`) reads zero.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_action_axis_id(std::ptr::null_mut(), 0, &mut 0.0) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null, output writable and non-overlapping.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_action_axis_id(ctx: *mut PonkoCtx, action: u32, value: *mut f32) -> PonkoStatus {
    // SAFETY: caller supplies callback context and independent output.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let id = ActionId::from_bits(action);
            out(value, c.input.action_axis(id))
        })
    })
}

/// `ponko_ctx_action_axis2` by an id from `ponko_ctx_action_id`. An id that
/// names no action (`PONKO_ACTION_NONE`) reads zero.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_action_axis2_id(std::ptr::null_mut(), 0, &mut ponko_ffi::PonkoVec2 { x: 0.0, y: 0.0 }) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null, output writable and non-overlapping.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_action_axis2_id(
    ctx: *mut PonkoCtx,
    action: u32,
    value: *mut PonkoVec2,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context and independent output.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let id = ActionId::from_bits(action);
            out(value, to_c(c.input.action_axis2(id)))
        })
    })
}
