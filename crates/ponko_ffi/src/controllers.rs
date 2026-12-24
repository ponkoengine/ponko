//! Controllers: identity and family, rumble, motion, hot-plug edges, the
//! last used device, local players, and button prompts (glyph lookup and
//! the drawn glyph atlas). The C side of `ponko::input`'s controller API.

use crate::ctx::{ctx_access, out, text};
use crate::keys::gamepad_button_from_c;
use crate::three::PonkoVec3;
use crate::types::{PonkoColor, PonkoRect, PonkoTexture, PonkoVec2, texture_to_c, to_c};
use crate::{Failure, PonkoCtx, PonkoStatus, boundary, invalid, write_text};
use ponko::input::{
    ControllerFamily, Gamepad, GamepadAxis, GamepadButton, GamepadMotion, GamepadStick, GamepadTouchpadFinger, Glyph,
    GlyphAtlas, Glyphs, InputDevice, Key, KeyboardHalf, MouseButton, Rumble, TriggerEffect,
};
use std::ffi::c_char;

/// Button-label families for prompts (Rust `ControllerFamily`), passed as
/// `uint32_t`.
/// ```
/// assert_eq!(ponko_ffi::PonkoControllerFamily::PONKO_FAMILY_XBOX as u32, 1);
/// ```
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum PonkoControllerFamily {
    /// Unknown make: positional prompts.
    PONKO_FAMILY_GENERIC = 0,
    /// A, B, X, Y; LB, RB, LT, RT.
    PONKO_FAMILY_XBOX = 1,
    /// Cross, circle, triangle, square; L1, R1, L2, R2.
    PONKO_FAMILY_PLAYSTATION = 2,
    /// B, A, X, Y; L, R, ZL, ZR.
    PONKO_FAMILY_NINTENDO = 3,
}

/// Device kinds (Rust `InputDevice`), passed as `uint32_t`: the last used
/// device and what a player holds.
/// ```
/// assert_eq!(ponko_ffi::PonkoDeviceKind::PONKO_DEVICE_GAMEPAD as u32, 1);
/// ```
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum PonkoDeviceKind {
    /// The keyboard and mouse.
    PONKO_DEVICE_KEYBOARD_MOUSE = 0,
    /// One gamepad; the slot is passed next to it.
    PONKO_DEVICE_GAMEPAD = 1,
    /// Half of the keyboard, for `ponko_ctx_assign_player`: slot 0 is the
    /// left half (W, A, S, D, Q, E, F, space, left Shift), slot 1 the right
    /// (the arrows, Enter, right Shift, right Control).
    PONKO_DEVICE_KEYBOARD_HALF = 2,
}

/// Glyph kinds for `PonkoGlyph::kind`, passed as `uint32_t`.
/// ```
/// assert_eq!(ponko_ffi::PonkoGlyphKind::PONKO_GLYPH_BUTTON as u32, 2);
/// ```
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum PonkoGlyphKind {
    /// A key (`code` = PonkoKey).
    PONKO_GLYPH_KEY = 0,
    /// A mouse button (`code` = PonkoMouseButton).
    PONKO_GLYPH_MOUSE = 1,
    /// A gamepad button (`code` = PonkoGamepadButton).
    PONKO_GLYPH_BUTTON = 2,
    /// A whole stick (`code` 0 left, 1 right).
    PONKO_GLYPH_STICK = 3,
    /// A stick direction or trigger travel (`code` = PonkoGamepadAxis).
    PONKO_GLYPH_AXIS = 4,
    /// A step of the mouse's wheel (`code` 0 up, 1 down, 2 left, 3 right).
    PONKO_GLYPH_WHEEL = 5,
    /// The mouse moved about.
    PONKO_GLYPH_MOUSE_MOTION = 6,
}

/// One button-prompt image (Rust `Glyph`): a key, mouse button, or a
/// gamepad button, stick or axis as `family` labels it.
/// ```
/// let a = ponko_ffi::PonkoGlyph { kind: 2, family: 1, code: 0 };
/// assert_eq!(a.code, 0);
/// ```
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PonkoGlyph {
    /// PonkoGlyphKind.
    pub kind: u32,
    /// PonkoControllerFamily, for the gamepad kinds (0 otherwise).
    pub family: u32,
    /// The key, mouse button, gamepad button, stick or axis (see PonkoGlyphKind).
    pub code: u32,
}

/// What a connected controller is (Rust `GamepadInfo`, without the name:
/// `ponko_ctx_gamepad_name`).
/// ```
/// let info = ponko_ffi::PonkoGamepadInfo::default();
/// assert!(!info.rumble);
/// ```
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PonkoGamepadInfo {
    /// PonkoControllerFamily.
    pub family: u32,
    /// USB vendor id, when `has_ids`.
    pub vendor_id: u16,
    /// USB product id, when `has_ids`.
    pub product_id: u16,
    /// Whether the backend reported the ids.
    pub has_ids: bool,
    /// The two body motors can be driven.
    pub rumble: bool,
    /// The trigger motors can be driven.
    pub trigger_rumble: bool,
    /// Gyro and accelerometer readings arrive.
    pub motion: bool,
}

/// Motor levels, each `0..=1` (Rust `MotorLevels`).
/// ```
/// let off = ponko_ffi::PonkoMotorLevels::default();
/// assert_eq!(off.strong, 0.0);
/// ```
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PonkoMotorLevels {
    /// The low-frequency body motor.
    pub strong: f32,
    /// The high-frequency body motor.
    pub weak: f32,
    /// The left trigger's motor.
    pub left_trigger: f32,
    /// The right trigger's motor.
    pub right_trigger: f32,
}

/// A drawn glyph atlas (Rust `GlyphAtlas`). Free with `ponko_glyph_atlas_free`.
/// ```
/// let atlas = ponko_ffi::ponko_glyph_atlas_new(16);
/// unsafe { ponko_ffi::ponko_glyph_atlas_free(atlas) };
/// ```
pub struct PonkoGlyphAtlas(GlyphAtlas);

fn pad(slot: u32) -> Result<Gamepad, Failure> {
    Gamepad::from_slot(slot as usize).ok_or_else(|| invalid("gamepad slot out of range"))
}

fn family_to_c(f: ControllerFamily) -> u32 {
    match f {
        ControllerFamily::Xbox => 1,
        ControllerFamily::PlayStation => 2,
        ControllerFamily::Nintendo => 3,
        _ => 0,
    }
}

fn family_from_c(f: u32) -> Result<ControllerFamily, Failure> {
    Ok(match f {
        0 => ControllerFamily::Generic,
        1 => ControllerFamily::Xbox,
        2 => ControllerFamily::PlayStation,
        3 => ControllerFamily::Nintendo,
        _ => return Err(invalid("unknown controller family")),
    })
}

fn device_to_c(device: InputDevice) -> (u32, u32) {
    match device {
        InputDevice::Gamepad(p) => (1, p.slot() as u32),
        InputDevice::KeyboardHalf(half) => (2, u32::from(half == KeyboardHalf::Right)),
        _ => (0, 0),
    }
}

fn device_from_c(kind: u32, slot: u32) -> Result<InputDevice, Failure> {
    match kind {
        0 => Ok(InputDevice::KeyboardMouse),
        1 => Ok(InputDevice::Gamepad(pad(slot)?)),
        2 if slot == 0 => Ok(InputDevice::KeyboardHalf(KeyboardHalf::Left)),
        2 if slot == 1 => Ok(InputDevice::KeyboardHalf(KeyboardHalf::Right)),
        2 => Err(invalid("a keyboard's half is 0 (left) or 1 (right)")),
        _ => Err(invalid("unknown device kind")),
    }
}

fn glyph_to_c(g: Glyph) -> PonkoGlyph {
    let (kind, family, code) = match g {
        Glyph::Key(k) => (0, 0, k as u32),
        Glyph::Mouse(b) => (1, 0, b as u32),
        Glyph::Button(f, b) => (2, family_to_c(f), b as u32),
        Glyph::Stick(f, s) => (3, family_to_c(f), u32::from(s == GamepadStick::Right)),
        Glyph::Axis(f, a) => (4, family_to_c(f), a as u32),
        Glyph::Wheel(step) => (5, 0, step as u32),
        Glyph::MouseMotion => (6, 0, 0),
        _ => (u32::MAX, 0, 0),
    };
    PonkoGlyph { kind, family, code }
}

pub(crate) fn glyph_from_c(g: PonkoGlyph) -> Result<Glyph, Failure> {
    let family = || family_from_c(g.family);
    let pick = |n: usize| (g.code as usize) < n;
    Ok(match g.kind {
        0 => Glyph::Key(crate::keys::key_from_c(g.code).ok_or_else(|| invalid("unknown key"))?),
        1 => Glyph::Mouse(crate::keys::button_from_c(g.code).ok_or_else(|| invalid("unknown mouse button"))?),
        2 => Glyph::Button(
            family()?,
            gamepad_button_from_c(g.code).ok_or_else(|| invalid("unknown gamepad button"))?,
        ),
        3 if pick(2) => Glyph::Stick(
            family()?,
            if g.code == 0 {
                GamepadStick::Left
            } else {
                GamepadStick::Right
            },
        ),
        4 => Glyph::Axis(
            family()?,
            crate::keys::gamepad_axis_from_c(g.code).ok_or_else(|| invalid("unknown gamepad axis"))?,
        ),
        5 => Glyph::Wheel(crate::actions::wheel_step(g.code)?),
        6 => Glyph::MouseMotion,
        _ => return Err(invalid("unknown glyph")),
    })
}

/// Writes `glyphs` to `(out, capacity, out_count)`.
unsafe fn write_glyphs(
    glyphs: Glyphs,
    out_glyphs: *mut PonkoGlyph,
    capacity: usize,
    out_count: *mut usize,
) -> Result<(), Failure> {
    if out_count.is_null() || (out_glyphs.is_null() && capacity != 0) {
        return Err(invalid("output is null"));
    }
    // SAFETY: checked non-null; the caller supplies `capacity` writable glyphs.
    unsafe {
        out_count.write(glyphs.len());
        for (i, g) in glyphs.iter().take(capacity).enumerate() {
            out_glyphs.add(i).write(glyph_to_c(g));
        }
    }
    Ok(())
}

/// Starts rumble on gamepad `pad` (Rust `Input::rumble`): the body motors
/// `strong` (low frequency) and `weak` (high frequency) and the trigger
/// motors, each `0..=1` (clamped), for `seconds` of real time (`INFINITY`
/// until `ponko_ctx_gamepad_stop_rumble`). Replaces what it was playing; an
/// empty slot does nothing; motors the pad or backend lacks stay still.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_gamepad_rumble(std::ptr::null_mut(), 0, 1.0, 0.5, 0.0, 0.0, 0.2) } as u32, 0);
/// ```
/// # Safety
/// Context must be live in its callback, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_gamepad_rumble(
    ctx: *mut PonkoCtx,
    pad_slot: u32,
    strong: f32,
    weak: f32,
    left_trigger: f32,
    right_trigger: f32,
    seconds: f32,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let rumble = Rumble::new(strong, weak)
                .triggers(left_trigger, right_trigger)
                .seconds(seconds);
            c.input.rumble(pad(pad_slot)?, rumble);
            Ok(())
        })
    })
}

/// Stops gamepad `pad`'s rumble now.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_gamepad_stop_rumble(std::ptr::null_mut(), 0) } as u32, 0);
/// ```
/// # Safety
/// Context must be live in its callback, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_gamepad_stop_rumble(ctx: *mut PonkoCtx, pad_slot: u32) -> PonkoStatus {
    // SAFETY: caller supplies callback context.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.input.stop_rumble(pad(pad_slot)?);
            Ok(())
        })
    })
}

/// The motor levels gamepad `pad` is asked to play now (all zero when
/// nothing plays).
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_gamepad_rumble_levels(std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null; `out_levels` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_gamepad_rumble_levels(
    ctx: *mut PonkoCtx,
    pad_slot: u32,
    out_levels: *mut PonkoMotorLevels,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context and writable output.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let l = c.input.rumble_levels(pad(pad_slot)?);
            out(
                out_levels,
                PonkoMotorLevels {
                    strong: l.strong,
                    weak: l.weak,
                    left_trigger: l.left_trigger,
                    right_trigger: l.right_trigger,
                },
            )
        })
    })
}

/// What gamepad `pad` is (family, USB ids, capabilities). `*out_connected`
/// is false (and `*out_info` zeroed) for a slot with no described pad.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_gamepad_info(std::ptr::null_mut(), 0, std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null; outputs writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_gamepad_info(
    ctx: *mut PonkoCtx,
    pad_slot: u32,
    out_info: *mut PonkoGamepadInfo,
    out_connected: *mut bool,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context and writable outputs.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let info = c.input.gamepad_info(pad(pad_slot)?);
            let value = info.map_or_else(PonkoGamepadInfo::default, |i| PonkoGamepadInfo {
                family: family_to_c(i.family),
                vendor_id: i.vendor_id.unwrap_or(0),
                product_id: i.product_id.unwrap_or(0),
                has_ids: i.vendor_id.is_some() && i.product_id.is_some(),
                rumble: i.capabilities.rumble,
                trigger_rumble: i.capabilities.trigger_rumble,
                motion: i.capabilities.motion,
            });
            out(out_connected, info.is_some())?;
            out(out_info, value)
        })
    })
}

/// The name the system gives gamepad `pad`, as `(buffer, capacity,
/// out_len)` text (empty for a slot with no described pad).
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_gamepad_name(std::ptr::null_mut(), 0, std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null; `buffer` holds `capacity` bytes (or is
/// null with 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_gamepad_name(
    ctx: *mut PonkoCtx,
    pad_slot: u32,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context and the text output.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let name = c.input.gamepad_info(pad(pad_slot)?).map_or("", |i| i.name.as_str());
            write_text(buffer, capacity, out_len, name)
        })
    })
}

/// Overrides gamepad `pad`'s prompt family (`PonkoControllerFamily`) until
/// it disconnects; an empty slot does nothing.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_set_gamepad_family(std::ptr::null_mut(), 0, 1) } as u32, 0);
/// ```
/// # Safety
/// Context must be live in its callback, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_gamepad_family(ctx: *mut PonkoCtx, pad_slot: u32, family: u32) -> PonkoStatus {
    // SAFETY: caller supplies callback context.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.input.set_gamepad_family(pad(pad_slot)?, family_from_c(family)?);
            Ok(())
        })
    })
}

/// The latest gyro (rad/s) and accelerometer (m/s²) reading of gamepad
/// `pad`; `*out_has` is false (outputs zeroed) when it sent none.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_gamepad_motion(std::ptr::null_mut(), 0, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null; outputs writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_gamepad_motion(
    ctx: *mut PonkoCtx,
    pad_slot: u32,
    out_gyro: *mut PonkoVec3,
    out_accel: *mut PonkoVec3,
    out_has: *mut bool,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context and writable outputs.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let m = c.input.gamepad_motion(pad(pad_slot)?);
            let v = |v: ponko::prelude::Vec3| PonkoVec3 { x: v.x, y: v.y, z: v.z };
            let m2 = m.unwrap_or_default();
            out(out_gyro, v(m2.gyro))?;
            out(out_accel, v(m2.accel))?;
            out(out_has, m.is_some())
        })
    })
}

/// Feeds a gyro and accelerometer reading of gamepad `pad` (Rust
/// `InputEvent::GamepadMotion`), for tests and replays. Not finite:
/// `PONKO_INVALID_ARGUMENT`.
/// ```
/// let zero = ponko_ffi::PonkoVec3::default();
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_feed_gamepad_motion(std::ptr::null_mut(), 0, zero, zero) } as u32, 0);
/// ```
/// # Safety
/// Context must be live in its callback, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_feed_gamepad_motion(
    ctx: *mut PonkoCtx,
    pad_slot: u32,
    gyro: PonkoVec3,
    accel: PonkoVec3,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let g = ponko::prelude::vec3(gyro.x, gyro.y, gyro.z);
            let a = ponko::prelude::vec3(accel.x, accel.y, accel.z);
            if !g.is_finite() || !a.is_finite() {
                return Err(invalid("a motion reading must be finite"));
            }
            let motion = GamepadMotion { gyro: g, accel: a };
            c.input
                .feed(ponko::actions::InputEvent::GamepadMotion(pad(pad_slot)?, motion));
            Ok(())
        })
    })
}

/// The device used last (Rust `Input::last_device`): `*out_kind` is a
/// `PonkoDeviceKind`, `*out_pad` the slot for a gamepad (0 otherwise).
/// `out_changed` (may be null) receives whether it changed this frame.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_last_device(std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null; `out_kind` and `out_pad` writable;
/// `out_changed` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_last_device(
    ctx: *mut PonkoCtx,
    out_kind: *mut u32,
    out_pad: *mut u32,
    out_changed: *mut bool,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context and writable outputs.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let (kind, slot) = device_to_c(c.input.last_device());
            out(out_kind, kind)?;
            out(out_pad, slot)?;
            if !out_changed.is_null() {
                out(out_changed, c.input.last_device_changed())?;
            }
            Ok(())
        })
    })
}

/// The gamepads that connected (`disconnected` false) or disconnected
/// (`true`) this frame, as slots: `*out_count` receives how many, at most
/// `capacity` are written to `out_pads` (null with 0 to count).
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_gamepads_changed(std::ptr::null_mut(), false, std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null; `out_pads` holds `capacity` slots (or is
/// null with 0); `out_count` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_gamepads_changed(
    ctx: *mut PonkoCtx,
    disconnected: bool,
    out_pads: *mut u32,
    capacity: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context and the outputs.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            if out_count.is_null() || (out_pads.is_null() && capacity != 0) {
                return Err(invalid("output is null"));
            }
            let mut n = 0;
            let mut write = |p: Gamepad| {
                if n < capacity {
                    out_pads.add(n).write(p.slot() as u32);
                }
                n += 1;
            };
            if disconnected {
                c.input.gamepads_disconnected().for_each(&mut write);
            } else {
                c.input.gamepads_connected().for_each(&mut write);
            }
            out(out_count, n)
        })
    })
}

/// Gives `player` the device `kind` (`PonkoDeviceKind`) / `pad`, taking it
/// from any other player (Rust `Input::assign_player`). A player number
/// out of range is `PONKO_INVALID_ARGUMENT`.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_assign_player(std::ptr::null_mut(), 0, 1, 0) } as u32, 0);
/// ```
/// # Safety
/// Context must be live in its callback, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_assign_player(
    ctx: *mut PonkoCtx,
    player: u32,
    kind: u32,
    pad_slot: u32,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let device = device_from_c(kind, pad_slot)?;
            if !c.input.assign_player(player as usize, device) {
                return Err(invalid("player number out of range"));
            }
            Ok(())
        })
    })
}

/// Takes `player`'s device away. Out of range does nothing.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_unassign_player(std::ptr::null_mut(), 0) } as u32, 0);
/// ```
/// # Safety
/// Context must be live in its callback, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_unassign_player(ctx: *mut PonkoCtx, player: u32) -> PonkoStatus {
    // SAFETY: caller supplies callback context.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.input.unassign_player(player as usize);
            Ok(())
        })
    })
}

/// The device `player` holds: `*out_has` false when none; otherwise
/// `*out_kind` (`PonkoDeviceKind`), `*out_pad` and `*out_connected` (the
/// device is there now: a pad while plugged in).
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_player_device(std::ptr::null_mut(), 0, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null; outputs writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_player_device(
    ctx: *mut PonkoCtx,
    player: u32,
    out_kind: *mut u32,
    out_pad: *mut u32,
    out_connected: *mut bool,
    out_has: *mut bool,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context and writable outputs.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let device = c.input.player_device(player as usize);
            let (kind, slot) = device.map_or((0, 0), device_to_c);
            out(out_kind, kind)?;
            out(out_pad, slot)?;
            out(out_connected, c.input.player_connected(player as usize))?;
            out(out_has, device.is_some())
        })
    })
}

/// The lowest player number with no device (`*out_has` false when all
/// have one).
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_free_player(std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null; outputs writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_free_player(
    ctx: *mut PonkoCtx,
    out_player: *mut u32,
    out_has: *mut bool,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context and writable outputs.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let p = c.input.free_player();
            out(out_player, p.unwrap_or(0) as u32)?;
            out(out_has, p.is_some())
        })
    })
}

/// A connected pad no player holds that pressed `button`
/// (`PonkoGamepadButton`) this frame: "press Start to join". `*out_has`
/// false when none did.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_join_pressed(std::ptr::null_mut(), 9, std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null; outputs writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_join_pressed(
    ctx: *mut PonkoCtx,
    button: u32,
    out_pad: *mut u32,
    out_has: *mut bool,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context and writable outputs.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let button: GamepadButton =
                gamepad_button_from_c(button).ok_or_else(|| invalid("unknown gamepad button"))?;
            let p = c.input.join_pressed(button);
            out(out_pad, p.map_or(0, |p| p.slot() as u32))?;
            out(out_has, p.is_some())
        })
    })
}

/// The glyphs that show action `name`'s binding (Rust
/// `Input::action_glyphs_for`): on the device used last when `kind` is
/// `UINT32_MAX`, else on device `kind` (`PonkoDeviceKind`) / `pad`.
/// `*out_count` receives how many (at most 4; 0 when the action has no
/// binding on that device or doesn't exist); at most `capacity` are written.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_action_glyphs(std::ptr::null_mut(), c"jump".as_ptr(), u32::MAX, 0, std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null; `name` NUL-terminated; `out_glyphs` holds
/// `capacity` glyphs (or is null with 0); `out_count` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_action_glyphs(
    ctx: *mut PonkoCtx,
    name: *const c_char,
    kind: u32,
    pad_slot: u32,
    out_glyphs: *mut PonkoGlyph,
    capacity: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context, string and outputs.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let name = text(name)?;
            let device = if kind == u32::MAX {
                c.input.last_device()
            } else {
                device_from_c(kind, pad_slot)?
            };
            write_glyphs(c.input.action_glyphs_for(name, device), out_glyphs, capacity, out_count)
        })
    })
}

/// An action as one player of a shared screen has it
/// (`ponko_ctx_player_action`): the fields for its kind, the others 0.
/// ```
/// let a = ponko_ffi::PonkoPlayerAction::default();
/// assert!(!a.down && a.axis == 0.0);
/// ```
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct PonkoPlayerAction {
    /// The stick or the four keys, y down.
    pub axis2: PonkoVec2,
    /// From -1 to 1.
    pub axis: f32,
    /// Held.
    pub down: bool,
    /// Went down since this kind of system last ran.
    pub pressed: bool,
    /// Came up since then.
    pub released: bool,
}

/// Action `name` for `player` (from 0), read on their own device only (Rust
/// `Input::player`). Nothing is down for a player without one, for a number
/// no player can have, and for an unknown name.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_player_action(std::ptr::null_mut(), 0, c"jump".as_ptr(), std::ptr::null_mut()) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null; `name` NUL-terminated; `value` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_player_action(
    ctx: *mut PonkoCtx,
    player: u32,
    name: *const c_char,
    value: *mut PonkoPlayerAction,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context, string and output.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let name = text(name)?;
            let input = c.input.player(player as usize);
            out(
                value,
                PonkoPlayerAction {
                    axis2: to_c(input.action_axis2(name)),
                    axis: input.action_axis(name),
                    down: input.action_down(name),
                    pressed: input.action_pressed(name),
                    released: input.action_released(name),
                },
            )
        })
    })
}

/// The glyphs that show action `name`'s binding to `player`, on their own
/// device (Rust `PlayerInput::action_glyphs`); otherwise as
/// `ponko_ctx_action_glyphs`.
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_ctx_player_action_glyphs(std::ptr::null_mut(), 0, c"jump".as_ptr(), std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 0);
/// ```
/// # Safety
/// Context must be live or null; `name` NUL-terminated; `out_glyphs` holds
/// `capacity` glyphs (or is null with 0); `out_count` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_player_action_glyphs(
    ctx: *mut PonkoCtx,
    player: u32,
    name: *const c_char,
    out_glyphs: *mut PonkoGlyph,
    capacity: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context, string and outputs.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let glyphs = c.input.player(player as usize).action_glyphs(text(name)?);
            write_glyphs(glyphs, out_glyphs, capacity, out_count)
        })
    })
}

/// The name a player reads for `glyph` ("A", "Cross", "Space"), as
/// `(buffer, capacity, out_len)` text.
/// ```
/// let a = ponko_ffi::PonkoGlyph { kind: 2, family: 1, code: 0 };
/// let mut buf = [0 as std::ffi::c_char; 8];
/// let mut len = 0;
/// assert_eq!(unsafe { ponko_ffi::ponko_glyph_label(a, buf.as_mut_ptr(), 8, &mut len) } as u32, 0);
/// assert_eq!(len, 1);
/// ```
/// # Safety
/// `buffer` holds `capacity` bytes (or is null with 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_glyph_label(
    glyph: PonkoGlyph,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    boundary(|| {
        let g = glyph_from_c(glyph)?;
        // SAFETY: forwarded caller contract.
        unsafe { write_text(buffer, capacity, out_len, g.label()) }
    })
}

/// Draws every glyph at `cell` pixels square (clamped to 16..=256): free
/// with `ponko_glyph_atlas_free`. Make it once.
///
/// Ownership: the returned atlas is the caller's (null on failure); free it
/// with ponko_glyph_atlas_free.
///
/// ```
/// let atlas = ponko_ffi::ponko_glyph_atlas_new(32);
/// assert!(!atlas.is_null());
/// unsafe { ponko_ffi::ponko_glyph_atlas_free(atlas) };
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_glyph_atlas_new(cell: u32) -> *mut PonkoGlyphAtlas {
    Box::into_raw(Box::new(PonkoGlyphAtlas(GlyphAtlas::new(cell))))
}

/// Frees an atlas from `ponko_glyph_atlas_new` (null does nothing). Its
/// texture stays until the game ends.
/// ```
/// unsafe { ponko_ffi::ponko_glyph_atlas_free(std::ptr::null_mut()) };
/// ```
/// # Safety
/// `atlas` null or live, freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_glyph_atlas_free(atlas: *mut PonkoGlyphAtlas) {
    if !atlas.is_null() {
        // SAFETY: caller passes an atlas from ponko_glyph_atlas_new, once.
        drop(unsafe { Box::from_raw(atlas) });
    }
}

unsafe fn atlas_mut<'a>(atlas: *mut PonkoGlyphAtlas) -> Result<&'a mut GlyphAtlas, Failure> {
    // SAFETY: caller supplies a live, exclusively accessed atlas.
    unsafe { atlas.as_mut() }
        .map(|a| &mut a.0)
        .ok_or_else(|| invalid("glyph atlas is null"))
}

/// The atlas image: `*out_pixels` points at `width * height * 4` RGBA8
/// bytes owned by the atlas (valid until it is freed).
///
/// Ownership: `out_pixels` receives a view of bytes the atlas owns, valid until
/// the atlas is freed; never free it.
///
/// ```
/// let atlas = ponko_ffi::ponko_glyph_atlas_new(16);
/// let (mut p, mut w, mut h) = (std::ptr::null(), 0, 0);
/// assert_eq!(unsafe { ponko_ffi::ponko_glyph_atlas_pixels(atlas, &mut p, &mut w, &mut h) } as u32, 0);
/// assert_eq!(w, 16 * 16);
/// unsafe { ponko_ffi::ponko_glyph_atlas_free(atlas) };
/// ```
/// # Safety
/// `atlas` null or live; outputs writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_glyph_atlas_pixels(
    atlas: *mut PonkoGlyphAtlas,
    out_pixels: *mut *const u8,
    out_width: *mut u32,
    out_height: *mut u32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let a = atlas_mut(atlas)?;
        let (w, h) = a.size();
        out(out_pixels, a.rgba().as_ptr())?;
        out(out_width, w)?;
        out(out_height, h)
    })
}

/// Where `glyph` is in the atlas image, in pixels: a draw region.
/// ```
/// let atlas = ponko_ffi::ponko_glyph_atlas_new(16);
/// let mut r = ponko_ffi::PonkoRect::default();
/// let a = ponko_ffi::PonkoGlyph { kind: 0, family: 0, code: 0 };
/// assert_eq!(unsafe { ponko_ffi::ponko_glyph_atlas_region(atlas, a, &mut r) } as u32, 0);
/// assert_eq!(r.max.x, 16.0);
/// unsafe { ponko_ffi::ponko_glyph_atlas_free(atlas) };
/// ```
/// # Safety
/// `atlas` null or live; `out_rect` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_glyph_atlas_region(
    atlas: *mut PonkoGlyphAtlas,
    glyph: PonkoGlyph,
    out_rect: *mut PonkoRect,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let a = atlas_mut(atlas)?;
        out(out_rect, to_c(a.region(glyph_from_c(glyph)?)))
    })
}

/// The atlas as a texture of `ctx`, uploaded on the first call, its key
/// caps labelled for the player's keyboard layout (Rust
/// `GlyphAtlas::set_key_labels` with `Input::key_labels`).
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_glyph_atlas_texture(std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 0);
/// ```
/// # Safety
/// `atlas` and context live or null; `out_texture` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_glyph_atlas_texture(
    atlas: *mut PonkoGlyphAtlas,
    ctx: *mut PonkoCtx,
    out_texture: *mut PonkoTexture,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let a = atlas_mut(atlas)?;
        ctx_access(ctx, |c| {
            a.set_key_labels(c.input.key_labels());
            out(out_texture, texture_to_c(a.texture(&mut c.gfx)))
        })
    })
}

/// Draws a prompt row in window pixels (Rust `GlyphAtlas::draw_prompt`):
/// `count` glyphs as `height`-pixel squares from `pos` (top-left), then
/// `label` (may be null) in `color`. `out_width` (may be null) receives the
/// row's width. Key caps are labelled for the player's keyboard layout (a
/// French player's `PONKO_KEY_W` cap reads Z).
/// ```
/// assert_ne!(unsafe { ponko_ffi::ponko_glyph_atlas_draw_prompt(std::ptr::null_mut(), std::ptr::null_mut(), Default::default(), 32.0, std::ptr::null(), 0, std::ptr::null(), ponko_ffi::PonkoColor { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }, std::ptr::null_mut()) } as u32, 0);
/// ```
/// # Safety
/// `atlas` and context live or null; `glyphs` holds `count` glyphs (at most
/// 4 are drawn); `label` null or NUL-terminated; `out_width` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_glyph_atlas_draw_prompt(
    atlas: *mut PonkoGlyphAtlas,
    ctx: *mut PonkoCtx,
    pos: PonkoVec2,
    height: f32,
    glyphs: *const PonkoGlyph,
    count: usize,
    label: *const c_char,
    color: PonkoColor,
    out_width: *mut f32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let a = atlas_mut(atlas)?;
        if glyphs.is_null() && count != 0 {
            return Err(invalid("glyphs is null"));
        }
        let list: Vec<Glyph> = (0..count.min(4))
            .map(|i| glyph_from_c(glyphs.add(i).read()))
            .collect::<Result<_, _>>()?;
        let label = if label.is_null() { "" } else { text(label)? };
        ctx_access(ctx, |c| {
            a.set_key_labels(c.input.key_labels());
            let width = a.draw_prompt(
                &mut c.gfx,
                to_c(pos),
                height,
                &Glyphs::from_slice(&list),
                label,
                to_c(color),
            );
            if !out_width.is_null() {
                out(out_width, width)?;
            }
            Ok(())
        })
    })
}

// Keep the enums' discriminants in step with the Rust ones they name.
const _: () = {
    assert!(Key::A as u32 == 0);
    assert!(MouseButton::Left as u32 == 0);
    assert!(GamepadAxis::LeftStickX as u32 == 0);
};

/// Additional capabilities outside the stable `PonkoGamepadInfo` layout.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PonkoGamepadExtras {
    /// The RGB light bar can be set.
    pub light: bool,
    /// Player indicator LEDs can be set.
    pub player_leds: bool,
    /// The controller reports touchpad contacts.
    pub touchpad: bool,
    /// The controller accepts adaptive trigger effects.
    pub adaptive_triggers: bool,
}

/// An adaptive trigger effect's kind. Passed as a `uint32_t`.
#[repr(u32)]
#[allow(non_camel_case_types)]
pub enum PonkoTriggerEffectKind {
    /// Free trigger travel.
    PONKO_TRIGGER_EFFECT_OFF = 0,
    /// Constant resistance from `start`.
    PONKO_TRIGGER_EFFECT_RESISTANCE = 1,
    /// A break between `start` and `end`.
    PONKO_TRIGGER_EFFECT_WEAPON = 2,
    /// Vibration with the given `frequency` in Hz and amplitude in `strength`.
    PONKO_TRIGGER_EFFECT_VIBRATION = 3,
    /// Independent strengths in `profile`.
    PONKO_TRIGGER_EFFECT_RESISTANCE_PROFILE = 4,
}

/// An adaptive trigger effect. A zeroed value means off. Zone positions
/// are 0–9 and strengths are 0–8. Weapon start is 2–7 and end is start+1–8.
/// Parameters outside those ranges are clamped.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct PonkoTriggerEffect {
    /// One of `PonkoTriggerEffectKind`.
    pub kind: u32,
    /// First active zone, when used by this effect.
    pub start: u8,
    /// Break position for the weapon effect.
    pub end: u8,
    /// Resistance or vibration amplitude.
    pub strength: u8,
    /// Frequency in Hz for vibration. Zero switches vibration off.
    pub frequency: u8,
    /// Strength per zone for the resistance profile.
    pub profile: [u8; 10],
}

impl PonkoTriggerEffect {
    fn to_rust(self) -> Result<TriggerEffect, Failure> {
        use TriggerEffect as Effect;
        let effect = self;
        use PonkoTriggerEffectKind::*;
        let PonkoTriggerEffect {
            kind,
            start,
            end,
            strength,
            frequency,
            profile,
        } = effect;
        match kind {
            k if k == PONKO_TRIGGER_EFFECT_OFF as u32 => Ok(Effect::Off),
            k if k == PONKO_TRIGGER_EFFECT_RESISTANCE as u32 => Ok(Effect::Resistance { start, strength }),
            k if k == PONKO_TRIGGER_EFFECT_WEAPON as u32 => Ok(Effect::Weapon { start, end, strength }),
            k if k == PONKO_TRIGGER_EFFECT_VIBRATION as u32 => Ok(Effect::Vibration {
                start,
                amplitude: strength,
                frequency,
            }),
            k if k == PONKO_TRIGGER_EFFECT_RESISTANCE_PROFILE as u32 => Ok(Effect::ResistanceProfile(profile)),
            _ => Err(invalid("invalid adaptive trigger effect kind")),
        }
    }
}

/// A finger slot on a gamepad's first touchpad.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PonkoGamepadTouchpadFinger {
    /// Horizontal position from 0 (left) to 1 (right).
    pub x: f32,
    /// Vertical position from 0 (top) to 1 (bottom).
    pub y: f32,
    /// Pressure from 0 to 1.
    pub pressure: f32,
    /// Whether a finger is on the surface.
    pub down: bool,
}

impl From<GamepadTouchpadFinger> for PonkoGamepadTouchpadFinger {
    fn from(value: GamepadTouchpadFinger) -> Self {
        Self {
            x: value.x,
            y: value.y,
            pressure: value.pressure,
            down: value.down,
        }
    }
}

/// Both finger slots on the first touchpad.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PonkoGamepadTouchpad {
    /// Slots 0 and 1. Inspect `down` before using a position.
    pub fingers: [PonkoGamepadTouchpadFinger; 2],
}

/// A change to a touchpad finger this frame.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PonkoGamepadTouchpadEvent {
    /// Gamepad slot.
    pub pad: u32,
    /// Finger slot, 0 or 1.
    pub finger: u8,
    /// The finger state after the change.
    pub contact: PonkoGamepadTouchpadFinger,
}

/// Reads the extra controller capabilities. All fields are false for an
/// empty slot or on a backend without these features.
/// # Safety
/// Context must be live or null. `out_extras` must be writable by the
/// caller. No pointer is retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_gamepad_extras(
    ctx: *mut PonkoCtx,
    pad_slot: u32,
    out_extras: *mut PonkoGamepadExtras,
) -> PonkoStatus {
    // SAFETY: caller supplies the callback context and writable output.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let caps = c
                .input
                .gamepad_info(pad(pad_slot)?)
                .map_or_else(Default::default, |i| i.capabilities);
            out(
                out_extras,
                PonkoGamepadExtras {
                    light: caps.light,
                    player_leds: caps.player_leds,
                    touchpad: caps.touchpad,
                    adaptive_triggers: caps.adaptive_triggers,
                },
            )
        })
    })
}

/// Sets the light bar RGB. Alpha is ignored. Black turns the light off.
/// Unsupported or empty slots within range are ignored.
/// # Safety
/// Context must be live or null. No pointer is retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_gamepad_light(
    ctx: *mut PonkoCtx,
    pad_slot: u32,
    color: PonkoColor,
) -> PonkoStatus {
    // SAFETY: caller supplies the callback context.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.input.set_gamepad_light(pad(pad_slot)?, to_c(color));
            Ok(())
        })
    })
}

/// Sets the player indicator (0 is player one). Pass -1 to switch it off.
/// Unsupported or empty slots within range are ignored.
/// # Safety
/// Context must be live or null. No pointer is retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_gamepad_player_leds(
    ctx: *mut PonkoCtx,
    pad_slot: u32,
    player: i32,
) -> PonkoStatus {
    // SAFETY: caller supplies the callback context.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let player = if player == -1 {
                None
            } else {
                Some(u8::try_from(player).map_err(|_| invalid("player LED index must be -1 or 0..=255"))?)
            };
            c.input.set_gamepad_player_leds(pad(pad_slot)?, player);
            Ok(())
        })
    })
}

/// Sets both adaptive triggers. Unsupported or empty slots within range are ignored.
/// # Safety
/// Context must be live or null. No pointer is retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_gamepad_trigger_effects(
    ctx: *mut PonkoCtx,
    pad_slot: u32,
    left: PonkoTriggerEffect,
    right: PonkoTriggerEffect,
) -> PonkoStatus {
    // SAFETY: caller supplies the callback context.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.input
                .set_gamepad_trigger_effects(pad(pad_slot)?, left.to_rust()?, right.to_rust()?);
            Ok(())
        })
    })
}

/// Reads the first touchpad's slots. `out_has` is false and `out_touchpad`
/// is zeroed if the backend cannot read a touchpad for this gamepad.
/// # Safety
/// Context must be live or null. Outputs must be writable by the caller.
/// No pointer is retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_gamepad_touchpad(
    ctx: *mut PonkoCtx,
    pad_slot: u32,
    out_touchpad: *mut PonkoGamepadTouchpad,
    out_has: *mut bool,
) -> PonkoStatus {
    // SAFETY: caller supplies the callback context and writable outputs.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let touchpad = c.input.gamepad_touchpad(pad(pad_slot)?);
            out(out_has, touchpad.is_some())?;
            out(
                out_touchpad,
                PonkoGamepadTouchpad {
                    fingers: touchpad.unwrap_or_default().map(Into::into),
                },
            )
        })
    })
}

/// Reads the change at `index` from this frame's touchpad events. Start at
/// index zero. At the end, `out_has` is false and `out_event` is zeroed.
/// # Safety
/// Context must be live or null. Outputs must be writable by the caller.
/// No pointer is retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_gamepad_touchpad_event(
    ctx: *mut PonkoCtx,
    index: usize,
    out_event: *mut PonkoGamepadTouchpadEvent,
    out_has: *mut bool,
) -> PonkoStatus {
    // SAFETY: caller supplies the callback context and writable outputs.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let event = c.input.gamepad_touchpad_events().get(index);
            out(out_has, event.is_some())?;
            out(
                out_event,
                event.map_or_else(PonkoGamepadTouchpadEvent::default, |&(pad, finger, contact)| {
                    PonkoGamepadTouchpadEvent {
                        pad: pad.slot() as u32,
                        finger,
                        contact: contact.into(),
                    }
                }),
            )
        })
    })
}
