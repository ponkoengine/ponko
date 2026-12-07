//! Indexed joystick inputs, action bindings and directional force feedback.

use crate::actions::{PonkoActionMap, map_mut};
use crate::ctx::{ctx_access, out, text};
use crate::descriptors::{Versioned, read_desc, write_desc};
use crate::{Failure, PonkoCtx, PonkoStatus, boundary, invalid, write_text};
use ponko::actions::{Action, AxisBinding, ButtonBinding, HatDirection, JoystickAxisRange, JoystickSelector};
use ponko::input::{
    ForceFeedback, ForceFeedbackEffects, ForceRamp, ForceWaveform, Joystick, JoystickKind, PeriodicForce,
};
use std::ffi::c_char;

/// The category of an indexed joystick.
#[repr(u32)]
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy)]
pub enum PonkoJoystickKind {
    /// Unknown category.
    PONKO_JOYSTICK_UNKNOWN = 0,
    /// Steering wheel.
    PONKO_JOYSTICK_WHEEL = 1,
    /// Flight stick.
    PONKO_JOYSTICK_FLIGHT_STICK = 2,
    /// Throttle.
    PONKO_JOYSTICK_THROTTLE = 3,
    /// Arcade stick.
    PONKO_JOYSTICK_ARCADE_STICK = 4,
    /// Arcade pad.
    PONKO_JOYSTICK_ARCADE_PAD = 5,
    /// Dance pad.
    PONKO_JOYSTICK_DANCE_PAD = 6,
    /// Guitar.
    PONKO_JOYSTICK_GUITAR = 7,
    /// Drum kit.
    PONKO_JOYSTICK_DRUM_KIT = 8,
    /// Raw view of a gamepad.
    PONKO_JOYSTICK_GAMEPAD = 9,
}

/// A repeating directional force.
#[repr(u32)]
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy)]
pub enum PonkoForceWaveform {
    /// No repeating effect.
    PONKO_FORCE_WAVE_OFF = 0,
    /// Sine.
    PONKO_FORCE_WAVE_SINE = 1,
    /// Square.
    PONKO_FORCE_WAVE_SQUARE = 2,
    /// Triangle.
    PONKO_FORCE_WAVE_TRIANGLE = 3,
    /// Rising sawtooth.
    PONKO_FORCE_WAVE_SAW_UP = 4,
    /// Falling sawtooth.
    PONKO_FORCE_WAVE_SAW_DOWN = 5,
}

/// The raw joystick control a binding reads.
#[repr(u32)]
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy)]
pub enum PonkoJoystickBindingKind {
    /// A button.
    PONKO_JOYSTICK_BIND_BUTTON = 0,
    /// A hat direction.
    PONKO_JOYSTICK_BIND_HAT = 1,
    /// An axis.
    PONKO_JOYSTICK_BIND_AXIS = 2,
}

/// An axis range mapping.
#[repr(u32)]
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy)]
pub enum PonkoJoystickAxisRange {
    /// Signed travel.
    PONKO_JOYSTICK_AXIS_FULL = 0,
    /// Positive half.
    PONKO_JOYSTICK_AXIS_POSITIVE = 1,
    /// Negative half, returned as a magnitude.
    PONKO_JOYSTICK_AXIS_NEGATIVE = 2,
    /// Entire travel remapped to 0..1.
    PONKO_JOYSTICK_AXIS_UNIPOLAR = 3,
}

/// A digital hat direction.
#[repr(u32)]
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy)]
pub enum PonkoJoystickHatDirection {
    /// Up.
    PONKO_JOYSTICK_HAT_UP = 0,
    /// Right.
    PONKO_JOYSTICK_HAT_RIGHT = 1,
    /// Down.
    PONKO_JOYSTICK_HAT_DOWN = 2,
    /// Left.
    PONKO_JOYSTICK_HAT_LEFT = 3,
}

/// The version of `PonkoJoystickInfo` this header describes.
pub const PONKO_JOYSTICK_INFO_VERSION: u32 = 1;

/// Metadata for a joystick slot, written by ponko_ctx_joystick_info. The name
/// is read separately. A versioned descriptor: set `struct_size` and `version`
/// before the call, which writes only the fields of that version.
///
/// Version 1: every field below.
/// ```
/// use ponko_ffi::*;
/// let mut info: PonkoJoystickInfo = unsafe { std::mem::zeroed() };
/// (info.struct_size, info.version) = (size_of::<PonkoJoystickInfo>() as u32, PONKO_JOYSTICK_INFO_VERSION);
/// ```
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct PonkoJoystickInfo {
    /// `sizeof(PonkoJoystickInfo)` as the caller compiled it.
    pub struct_size: u32,
    /// `PONKO_JOYSTICK_INFO_VERSION` as the caller compiled it.
    pub version: u32,
    /// Whether this slot is connected now.
    pub connected: bool,
    /// Whether this slot connected this frame.
    pub connected_this_frame: bool,
    /// Whether this slot disconnected this frame.
    pub disconnected_this_frame: bool,
    /// A `PonkoJoystickKind` value.
    pub kind: u32,
    /// USB vendor, or zero when unavailable.
    pub vendor_id: u16,
    /// USB product, or zero when unavailable.
    pub product_id: u16,
    /// Number of axes.
    pub axes: usize,
    /// Number of buttons.
    pub buttons: usize,
    /// Number of hats.
    pub hats: usize,
    /// Constant force is available.
    pub constant: bool,
    /// Spring is available.
    pub spring: bool,
    /// Damper is available.
    pub damper: bool,
    /// Friction is available.
    pub friction: bool,
    /// Device autocenter is available.
    pub autocenter: bool,
    /// Device gain is available.
    pub gain: bool,
    /// A finite ramp is available.
    pub ramp: bool,
    /// Supported waveforms as one bit per PonkoForceWaveform value.
    pub waveforms: u32,
}
const _: () = assert!(
    std::mem::offset_of!(PonkoJoystickInfo, struct_size) == 0 && std::mem::offset_of!(PonkoJoystickInfo, version) == 4
);

impl Versioned for PonkoJoystickInfo {
    const NAME: &'static str = "PonkoJoystickInfo";
    const VERSION: u32 = PONKO_JOYSTICK_INFO_VERSION;
    fn len_of(version: u32) -> Option<usize> {
        match version {
            1 => Some(std::mem::offset_of!(PonkoJoystickInfo, waveforms) + size_of::<u32>()),
            _ => None,
        }
    }
}

/// Indexed button state and edges.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct PonkoJoystickButtonState {
    /// Held.
    pub down: bool,
    /// Went down this frame.
    pub pressed: bool,
    /// Went up this frame.
    pub released: bool,
}

/// Indexed hat direction, each component -1, 0 or 1.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct PonkoJoystickHat {
    /// Positive right.
    pub x: i32,
    /// Positive down.
    pub y: i32,
}

/// The version of `PonkoJoystickBinding` this header describes.
pub const PONKO_JOYSTICK_BINDING_VERSION: u32 = 1;

/// One joystick source to append to an action with
/// ponko_action_map_add_joystick_binding. A versioned descriptor: set
/// `struct_size` and `version`, then fill it with
/// ponko_joystick_binding_defaults and change what you need.
///
/// Version 1: every field below.
/// ```
/// use ponko_ffi::*;
/// let mut binding: PonkoJoystickBinding = unsafe { std::mem::zeroed() };
/// (binding.struct_size, binding.version) = (size_of::<PonkoJoystickBinding>() as u32, PONKO_JOYSTICK_BINDING_VERSION);
/// assert_eq!(unsafe { ponko_joystick_binding_defaults(&mut binding) }, PonkoStatus::PONKO_OK);
/// assert_eq!((binding.deadzone, binding.saturation), (0.0, 1.0));
/// ```
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct PonkoJoystickBinding {
    /// `sizeof(PonkoJoystickBinding)` as the caller compiled it.
    pub struct_size: u32,
    /// `PONKO_JOYSTICK_BINDING_VERSION` as the caller compiled it.
    pub version: u32,
    /// A `PonkoJoystickBindingKind` value.
    pub source: u32,
    /// Select by the two USB IDs when true, device category otherwise.
    pub match_ids: bool,
    /// A `PonkoJoystickKind` value, used when match_ids is false.
    pub device_kind: u32,
    /// USB vendor ID.
    pub vendor_id: u16,
    /// USB product ID.
    pub product_id: u16,
    /// Zero-based control index.
    pub index: usize,
    /// A `PonkoJoystickHatDirection` value, for a hat binding.
    pub direction: u32,
    /// A `PonkoJoystickAxisRange` value, for an axis binding.
    pub range: u32,
    /// Reverse the raw axis before mapping its range.
    pub invert: bool,
    /// Dead zone after range mapping.
    pub deadzone: f32,
    /// Magnitude at which the axis reaches full scale. Must exceed deadzone.
    pub saturation: f32,
}
const _: () = assert!(
    std::mem::offset_of!(PonkoJoystickBinding, struct_size) == 0
        && std::mem::offset_of!(PonkoJoystickBinding, version) == 4
);

impl Versioned for PonkoJoystickBinding {
    const NAME: &'static str = "PonkoJoystickBinding";
    const VERSION: u32 = PONKO_JOYSTICK_BINDING_VERSION;
    fn len_of(version: u32) -> Option<usize> {
        match version {
            1 => Some(std::mem::offset_of!(PonkoJoystickBinding, saturation) + size_of::<f32>()),
            _ => None,
        }
    }
}

fn joystick_binding_defaults() -> PonkoJoystickBinding {
    PonkoJoystickBinding {
        struct_size: size_of::<PonkoJoystickBinding>() as u32,
        version: PONKO_JOYSTICK_BINDING_VERSION,
        source: PonkoJoystickBindingKind::PONKO_JOYSTICK_BIND_BUTTON as u32,
        match_ids: false,
        device_kind: PonkoJoystickKind::PONKO_JOYSTICK_UNKNOWN as u32,
        vendor_id: 0,
        product_id: 0,
        index: 0,
        direction: PonkoJoystickHatDirection::PONKO_JOYSTICK_HAT_UP as u32,
        range: PonkoJoystickAxisRange::PONKO_JOYSTICK_AXIS_FULL as u32,
        invert: false,
        deadzone: 0.0,
        saturation: 1.0,
    }
}

/// Fills the fields of `out_binding`'s version with the defaults for
/// ponko_action_map_add_joystick_binding: button 0 of any joystick of an
/// unknown kind, and for an axis the full range, no dead zone and a
/// saturation of 1. `struct_size` and `version` must be set first.
///
/// # Safety
/// `out_binding` null or a writable descriptor with its header set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_joystick_binding_defaults(out_binding: *mut PonkoJoystickBinding) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { write_desc(out_binding, &joystick_binding_defaults()) })
}

/// The version of `PonkoForceFeedback` this header describes.
pub const PONKO_FORCE_FEEDBACK_VERSION: u32 = 1;

/// One full force feedback request for ponko_ctx_set_force_feedback. A
/// versioned descriptor: set `struct_size` and `version`, then fill it with
/// ponko_force_feedback_defaults (every effect off) and set the effects you
/// want. Fields newer than the caller's version are off.
///
/// Version 1: every field below.
/// ```
/// use ponko_ffi::*;
/// let mut force: PonkoForceFeedback = unsafe { std::mem::zeroed() };
/// (force.struct_size, force.version) = (size_of::<PonkoForceFeedback>() as u32, PONKO_FORCE_FEEDBACK_VERSION);
/// assert_eq!(unsafe { ponko_force_feedback_defaults(&mut force) }, PonkoStatus::PONKO_OK);
/// assert_eq!((force.spring, force.waveform, force.set_gain), (0.0, 0, false));
/// ```
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct PonkoForceFeedback {
    /// `sizeof(PonkoForceFeedback)` as the caller compiled it.
    pub struct_size: u32,
    /// `PONKO_FORCE_FEEDBACK_VERSION` as the caller compiled it.
    pub version: u32,
    /// Signed constant force, -1..1.
    pub constant: f32,
    /// Spring strength, 0..1.
    pub spring: f32,
    /// Spring center, -1..1.
    pub spring_center: f32,
    /// Resistance proportional to motion, 0..1.
    pub damper: f32,
    /// Friction, 0..1.
    pub friction: f32,
    /// Device centering strength, 0..1.
    pub autocenter: f32,
    /// A `PonkoForceWaveform` value.
    pub waveform: u32,
    /// Repeating force amplitude, 0..1.
    pub strength: f32,
    /// Repeating force frequency in Hz.
    pub hz: f32,
    /// Initial ramp force, -1..1.
    pub ramp_start: f32,
    /// Final ramp force, -1..1.
    pub ramp_end: f32,
    /// Ramp duration in milliseconds, or zero to disable it.
    pub ramp_ms: u32,
    /// Whether to override the device's default gain.
    pub set_gain: bool,
    /// Gain, 0..1.
    pub gain: f32,
}
const _: () = assert!(
    std::mem::offset_of!(PonkoForceFeedback, struct_size) == 0
        && std::mem::offset_of!(PonkoForceFeedback, version) == 4
);

impl Versioned for PonkoForceFeedback {
    const NAME: &'static str = "PonkoForceFeedback";
    const VERSION: u32 = PONKO_FORCE_FEEDBACK_VERSION;
    fn len_of(version: u32) -> Option<usize> {
        match version {
            1 => Some(std::mem::offset_of!(PonkoForceFeedback, gain) + size_of::<f32>()),
            _ => None,
        }
    }
}

fn force_feedback_off() -> PonkoForceFeedback {
    PonkoForceFeedback {
        struct_size: size_of::<PonkoForceFeedback>() as u32,
        version: PONKO_FORCE_FEEDBACK_VERSION,
        constant: 0.0,
        spring: 0.0,
        spring_center: 0.0,
        damper: 0.0,
        friction: 0.0,
        autocenter: 0.0,
        waveform: PonkoForceWaveform::PONKO_FORCE_WAVE_OFF as u32,
        strength: 0.0,
        hz: 0.0,
        ramp_start: 0.0,
        ramp_end: 0.0,
        ramp_ms: 0,
        set_gain: false,
        gain: 1.0,
    }
}

/// Fills the fields of `out_request`'s version with a request that turns
/// every effect off (Rust `ForceFeedbackEffects::default()`). `struct_size`
/// and `version` must be set first.
///
/// # Safety
/// `out_request` null or a writable descriptor with its header set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_force_feedback_defaults(out_request: *mut PonkoForceFeedback) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { write_desc(out_request, &force_feedback_off()) })
}

/// The number of addressable joystick slots.
pub const PONKO_MAX_JOYSTICKS: u32 = 8;

const JOYSTICK_KINDS: [JoystickKind; 10] = [
    JoystickKind::Unknown,
    JoystickKind::Wheel,
    JoystickKind::FlightStick,
    JoystickKind::Throttle,
    JoystickKind::ArcadeStick,
    JoystickKind::ArcadePad,
    JoystickKind::DancePad,
    JoystickKind::Guitar,
    JoystickKind::DrumKit,
    JoystickKind::Gamepad,
];

const WAVEFORMS: [ForceWaveform; 5] = [
    ForceWaveform::Sine,
    ForceWaveform::Square,
    ForceWaveform::Triangle,
    ForceWaveform::SawtoothUp,
    ForceWaveform::SawtoothDown,
];

pub(crate) fn joystick(slot: u32) -> Result<Joystick, Failure> {
    Joystick::from_slot(slot as usize).ok_or_else(|| invalid("joystick slot out of range"))
}

/// Reads joystick metadata and connection edges into `info`, whose header
/// (`struct_size`, `version`) the caller sets; only the fields of that
/// version are written. Iterate slots from zero to PONKO_MAX_JOYSTICKS.
/// An unset, newer or too small header fails with PONKO_INVALID_ARGUMENT.
///
/// # Safety
/// Context must be live or null and `info` null or writable for its `struct_size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_joystick_info(
    ctx: *mut PonkoCtx,
    slot: u32,
    info: *mut PonkoJoystickInfo,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context and the writable output.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let j = joystick(slot)?;
            let mut value = PonkoJoystickInfo {
                struct_size: size_of::<PonkoJoystickInfo>() as u32,
                version: PONKO_JOYSTICK_INFO_VERSION,
                connected: false,
                connected_this_frame: c.input.joysticks_connected().any(|slot| slot == j),
                disconnected_this_frame: c.input.joysticks_disconnected().any(|slot| slot == j),
                kind: 0,
                vendor_id: 0,
                product_id: 0,
                axes: 0,
                buttons: 0,
                hats: 0,
                constant: false,
                spring: false,
                damper: false,
                friction: false,
                autocenter: false,
                gain: false,
                ramp: false,
                waveforms: 0,
            };
            if let Some(i) = c.input.joystick_info(j) {
                let extended = c.input.extended_force_feedback_support(j);
                value.connected = true;
                value.kind = JOYSTICK_KINDS.iter().position(|kind| *kind == i.kind).unwrap_or(0) as u32;
                value.vendor_id = i.vendor_id.unwrap_or(0);
                value.product_id = i.product_id.unwrap_or(0);
                value.axes = i.axes;
                value.buttons = i.buttons;
                value.hats = i.hats;
                value.constant = i.force_feedback.constant;
                value.spring = i.force_feedback.spring;
                value.damper = i.force_feedback.damper;
                value.friction = i.force_feedback.friction;
                value.autocenter = i.force_feedback.autocenter;
                value.gain = extended.gain;
                value.ramp = extended.ramp;
                for (i, wave) in WAVEFORMS.into_iter().enumerate() {
                    if extended.supports_waveform(wave) {
                        value.waveforms |= 1 << (i + 1);
                    }
                }
            }
            write_desc(info, &value)
        })
    })
}

/// Reads the device name. A null buffer with zero capacity queries its length.
///
/// # Safety
/// Context must be live or null; buffer must have the given writable capacity and out_len must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_joystick_name(
    ctx: *mut PonkoCtx,
    slot: u32,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context and valid text outputs.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let name = c
                .input
                .joystick_info(joystick(slot)?)
                .map_or("", |info| info.name.as_str());
            write_text(buffer, capacity, out_len, name)
        })
    })
}

/// Reads an indexed raw axis, or zero when absent.
///
/// # Safety
/// Context must be live or null and value writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_joystick_axis(
    ctx: *mut PonkoCtx,
    slot: u32,
    index: usize,
    value: *mut f32,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context and a writable output.
    boundary(|| unsafe { ctx_access(ctx, |c| out(value, c.input.joystick_axis(joystick(slot)?, index))) })
}

/// Reads an indexed button and its edges.
///
/// # Safety
/// Context must be live or null and value writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_joystick_button(
    ctx: *mut PonkoCtx,
    slot: u32,
    index: usize,
    value: *mut PonkoJoystickButtonState,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context and a writable output.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let j = joystick(slot)?;
            out(
                value,
                PonkoJoystickButtonState {
                    down: c.input.joystick_down(j, index),
                    pressed: c.input.joystick_pressed(j, index),
                    released: c.input.joystick_released(j, index),
                },
            )
        })
    })
}

/// Reads an indexed hat, with positive y down.
///
/// # Safety
/// Context must be live or null and value writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_joystick_hat(
    ctx: *mut PonkoCtx,
    slot: u32,
    index: usize,
    value: *mut PonkoJoystickHat,
) -> PonkoStatus {
    // SAFETY: caller supplies callback context and a writable output.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let direction = c.input.joystick_hat(joystick(slot)?, index);
            out(
                value,
                PonkoJoystickHat {
                    x: direction.x,
                    y: direction.y,
                },
            )
        })
    })
}

/// Replaces the complete directional force feedback request for the given
/// slot. Fields newer than the request's version are off. An unset, newer or
/// too small header, or null, fails with PONKO_INVALID_ARGUMENT.
///
/// # Safety
/// Context must be live or null; `request` null or readable for its `struct_size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_force_feedback(
    ctx: *mut PonkoCtx,
    slot: u32,
    request: *const PonkoForceFeedback,
) -> PonkoStatus {
    // SAFETY: caller supplies a callback context and a readable request.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let request = read_desc(request, force_feedback_off())?;
            let periodic = match request.waveform {
                0 => None,
                1..=5 => Some(PeriodicForce {
                    waveform: WAVEFORMS[(request.waveform - 1) as usize],
                    strength: request.strength,
                    hz: request.hz,
                }),
                _ => return Err(invalid("unknown force waveform")),
            };
            c.input.set_force_feedback_effects(
                joystick(slot)?,
                ForceFeedbackEffects {
                    base: ForceFeedback {
                        constant: request.constant,
                        spring: request.spring,
                        spring_center: request.spring_center,
                        damper: request.damper,
                        friction: request.friction,
                        autocenter: request.autocenter,
                        ..ForceFeedback::OFF
                    },
                    periodic,
                    ramp: (request.ramp_ms != 0).then_some(ForceRamp {
                        start: request.ramp_start,
                        end: request.ramp_end,
                        duration_ms: request.ramp_ms,
                    }),
                    gain: request.set_gain.then_some(request.gain),
                },
            );
            Ok(())
        })
    })
}

/// Adds a joystick source to a named action, creating a matching action if
/// absent. Fields newer than the binding's version take the defaults of
/// ponko_joystick_binding_defaults. An unset, newer or too small header, or
/// null, fails with PONKO_INVALID_ARGUMENT.
///
/// # Safety
/// Map must be live or null, name must be readable, NUL-terminated and
/// independent of map, and `binding` null or readable for its `struct_size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_action_map_add_joystick_binding(
    map: *mut PonkoActionMap,
    name: *const c_char,
    binding: *const PonkoJoystickBinding,
) -> PonkoStatus {
    boundary(|| {
        // SAFETY: caller supplies a live non-overlapping map, string and binding.
        let (map, name, binding) = unsafe {
            (
                map_mut(map)?,
                text(name)?,
                read_desc(binding, joystick_binding_defaults())?,
            )
        };
        let device = if binding.match_ids {
            JoystickSelector::Usb {
                vendor_id: binding.vendor_id,
                product_id: binding.product_id,
            }
        } else {
            JoystickSelector::Kind(
                *JOYSTICK_KINDS
                    .get(binding.device_kind as usize)
                    .ok_or_else(|| invalid("unknown joystick kind"))?,
            )
        };
        let index = binding.index;
        let existing = map.get(name);
        let action = match (binding.source, existing) {
            (0 | 1, None | Some(Action::Button(_))) => {
                let mut buttons = match existing {
                    Some(Action::Button(buttons)) => buttons.clone(),
                    _ => Vec::new(),
                };
                let source = if binding.source == 0 {
                    ButtonBinding::Joystick { device, button: index }
                } else {
                    let direction = match binding.direction {
                        0 => HatDirection::Up,
                        1 => HatDirection::Right,
                        2 => HatDirection::Down,
                        3 => HatDirection::Left,
                        _ => return Err(invalid("unknown joystick hat direction")),
                    };
                    ButtonBinding::JoystickHat {
                        device,
                        hat: index,
                        direction,
                    }
                };
                buttons.push(source);
                Action::Button(buttons)
            }
            (2, None | Some(Action::Axis(_))) => {
                let mut axes = match existing {
                    Some(Action::Axis(axes)) => axes.clone(),
                    _ => Vec::new(),
                };
                let range = match binding.range {
                    0 => JoystickAxisRange::Full,
                    1 => JoystickAxisRange::Positive,
                    2 => JoystickAxisRange::Negative,
                    3 => JoystickAxisRange::Unipolar,
                    _ => return Err(invalid("unknown joystick axis range")),
                };
                if !(0.0..binding.saturation).contains(&binding.deadzone) || binding.saturation > 1.0 {
                    return Err(invalid("joystick calibration requires 0 <= deadzone < saturation <= 1"));
                }
                axes.push(AxisBinding::Joystick {
                    device,
                    axis: index,
                    range,
                    invert: binding.invert,
                    deadzone: binding.deadzone,
                    saturation: binding.saturation,
                });
                Action::Axis(axes)
            }
            _ => return Err(invalid("joystick source does not match the action kind")),
        };
        map.set(name, action);
        Ok(())
    })
}
