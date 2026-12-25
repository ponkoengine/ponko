//! How the player's devices drive a retained UI (Rust's
//! `UiNavigation`): the repeat of held keys and the gamepad's buttons.

use std::mem::{offset_of, size_of};

use ponko::ui::{UiDirection, UiNavigation};

use crate::ctx::out;
use crate::descriptors::{Versioned, read_desc, write_desc};
use crate::keys::{gamepad_button_from_c, gamepad_button_to_c};
use crate::ui_retained::{PONKO_UI_NONE, existing, id_to_c, with_ui};
use crate::{Failure, PonkoCtx, PonkoStatus, boundary, invalid};

/// The version of `PonkoUiNavigation` this header describes.
pub const PONKO_UI_NAVIGATION_VERSION: u32 = 2;

/// How the keyboard and gamepads drive a UI (Rust `UiNavigation`). Fill it
/// with `ponko_ctx_ui_navigation`, change what you like, then
/// `ponko_ctx_ui_set_navigation`.
///
/// Version 1: up to `left_stick`. Version 2: the drag distances.
/// ```
/// use ponko_ffi::*;
/// let mut n: PonkoUiNavigation = unsafe { std::mem::zeroed() };
/// (n.struct_size, n.version) = (size_of::<PonkoUiNavigation>() as u32, PONKO_UI_NAVIGATION_VERSION);
/// assert_eq!(unsafe { ponko_ui_navigation_default(&mut n) }, PonkoStatus::PONKO_OK);
/// assert!(n.repeat_rate > 0.0 && n.left_stick);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoUiNavigation {
    /// `sizeof(PonkoUiNavigation)` as the caller compiled it.
    pub struct_size: u32,
    /// `PONKO_UI_NAVIGATION_VERSION` as the caller compiled it.
    pub version: u32,
    /// Seconds an arrow key, d-pad direction, stick, Backspace or Delete is
    /// held before it repeats.
    pub repeat_delay: f32,
    /// Repeats per second after the delay; 0: held keys don't repeat.
    pub repeat_rate: f32,
    /// The button that activates the focused control, a
    /// `PonkoGamepadButton` (`PONKO_GAMEPAD_SOUTH` at first).
    pub confirm: u32,
    /// The button that closes the top screen (`PONKO_GAMEPAD_EAST` at first).
    pub cancel: u32,
    /// The button that opens the focused node's context menu
    /// (`PONKO_GAMEPAD_NORTH` at first).
    pub menu: u32,
    /// Whether the left stick moves the focus as the d-pad does.
    pub left_stick: bool,
    /// How far the mouse moves with its button held, in UI units, until it
    /// drags what is under it instead of clicking it.
    pub drag_distance: f32,
    /// The same for a finger.
    pub finger_drag_distance: f32,
}
const _: () = assert!(offset_of!(PonkoUiNavigation, struct_size) == 0 && offset_of!(PonkoUiNavigation, version) == 4);

impl Versioned for PonkoUiNavigation {
    const NAME: &'static str = "PonkoUiNavigation";
    const VERSION: u32 = PONKO_UI_NAVIGATION_VERSION;
    fn len_of(version: u32) -> Option<usize> {
        match version {
            1 => Some(offset_of!(Self, left_stick) + size_of::<bool>()),
            2 => Some(offset_of!(Self, finger_drag_distance) + size_of::<f32>()),
            _ => None,
        }
    }
}

fn navigation_to_c(n: &UiNavigation) -> PonkoUiNavigation {
    PonkoUiNavigation {
        struct_size: size_of::<PonkoUiNavigation>() as u32,
        version: PONKO_UI_NAVIGATION_VERSION,
        repeat_delay: n.repeat_delay,
        repeat_rate: n.repeat_rate,
        confirm: gamepad_button_to_c(n.confirm),
        cancel: gamepad_button_to_c(n.cancel),
        menu: gamepad_button_to_c(n.menu),
        left_stick: n.left_stick,
        drag_distance: n.drag_distance,
        finger_drag_distance: n.finger_drag_distance,
    }
}

fn navigation_from_c(n: &PonkoUiNavigation) -> Result<UiNavigation, Failure> {
    let numbers = [n.repeat_delay, n.repeat_rate, n.drag_distance, n.finger_drag_distance];
    if numbers.iter().any(|v| !v.is_finite() || *v < 0.0) {
        return Err(invalid(
            "the UI's repeat delay and rate and its drag distances must be finite and not negative",
        ));
    }
    let button = |b| gamepad_button_from_c(b).ok_or_else(|| invalid("unknown gamepad button"));
    Ok(UiNavigation::default()
        .with_repeat_delay(n.repeat_delay)
        .with_repeat_rate(n.repeat_rate)
        .with_confirm(button(n.confirm)?)
        .with_cancel(button(n.cancel)?)
        .with_menu(button(n.menu)?)
        .with_left_stick(n.left_stick)
        .with_drag_distances(n.drag_distance, n.finger_drag_distance))
}

/// Fills the fields of `out_navigation`'s version with the engine's
/// defaults.
/// # Safety
/// `out_navigation` null or a writable descriptor with its header set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ui_navigation_default(out_navigation: *mut PonkoUiNavigation) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { write_desc(out_navigation, &navigation_to_c(&UiNavigation::default())) })
}

/// Writes how the keyboard and gamepads drive the UI `target` into the
/// fields of `out_navigation`'s version (Rust `Ui::navigation`).
/// # Safety
/// `ctx` null or live; `out_navigation` null or a writable descriptor with
/// its header set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_navigation(
    ctx: *mut PonkoCtx,
    target: u64,
    out_navigation: *mut PonkoUiNavigation,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        if out_navigation.is_null() {
            return Err(invalid("PonkoUiNavigation output is null"));
        }
        with_ui(ctx, target, |ui| {
            write_desc(out_navigation, &navigation_to_c(ui.navigation()))
        })
    })
}

/// Sets how the keyboard and gamepads drive the UI `target` (Rust
/// `Ui::set_navigation`): the delay and rate of held keys, and the gamepad's
/// confirm, cancel and menu buttons. World panels follow the screen's UI.
/// # Safety
/// `ctx` null or live; `navigation` null or a readable descriptor with its
/// header set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_set_navigation(
    ctx: *mut PonkoCtx,
    target: u64,
    navigation: *const PonkoUiNavigation,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let navigation = navigation_from_c(&read_desc(navigation, navigation_to_c(&UiNavigation::default()))?)?;
        with_ui(ctx, target, |ui| {
            ui.set_navigation(navigation);
            Ok(())
        })
    })
}

/// Which way the focus moves (Rust `UiDirection`), for
/// `ponko_ctx_ui_set_neighbor`.
/// ```
/// assert_eq!(ponko_ffi::PonkoUiDirection::PONKO_UI_DIRECTION_RIGHT as u32, 3);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum PonkoUiDirection {
    /// Up: the Up arrow, d-pad up, the stick pushed up.
    PONKO_UI_DIRECTION_UP,
    /// Down.
    PONKO_UI_DIRECTION_DOWN,
    /// Left.
    PONKO_UI_DIRECTION_LEFT,
    /// Right.
    PONKO_UI_DIRECTION_RIGHT,
}

fn direction_from_c(d: PonkoUiDirection) -> UiDirection {
    match d {
        PonkoUiDirection::PONKO_UI_DIRECTION_UP => UiDirection::Up,
        PonkoUiDirection::PONKO_UI_DIRECTION_DOWN => UiDirection::Down,
        PonkoUiDirection::PONKO_UI_DIRECTION_LEFT => UiDirection::Left,
        PonkoUiDirection::PONKO_UI_DIRECTION_RIGHT => UiDirection::Right,
    }
}

/// Names the node the focus goes to from `id` in `direction`
/// (`PONKO_UI_NONE`: the choice is by position again), for a layout where
/// the nearest control isn't the one the player expects (Rust
/// `Ui::set_neighbor`). One way only. `PONKO_NOT_FOUND` for a node that
/// doesn't exist.
/// ```
/// use ponko_ffi::*;
/// let s = unsafe {
///     ponko_ctx_ui_set_neighbor(std::ptr::null_mut(), PONKO_UI_SCREEN, 0, PonkoUiDirection::PONKO_UI_DIRECTION_UP, 0)
/// };
/// assert_eq!(s as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_set_neighbor(
    ctx: *mut PonkoCtx,
    target: u64,
    id: u64,
    direction: PonkoUiDirection,
    neighbor: u64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        with_ui(ctx, target, |ui| {
            let id = existing(ui, id)?;
            let neighbor = (neighbor != PONKO_UI_NONE)
                .then(|| existing(ui, neighbor))
                .transpose()?;
            ui.set_neighbor(id, direction_from_c(direction), neighbor);
            Ok(())
        })
    })
}

/// Writes the node named as `id`'s neighbour in `direction` to
/// `out_neighbor` (`PONKO_UI_NONE` for none).
/// ```
/// use ponko_ffi::*;
/// let s = unsafe {
///     ponko_ctx_ui_neighbor(std::ptr::null_mut(), PONKO_UI_SCREEN, 0, PonkoUiDirection::PONKO_UI_DIRECTION_UP, &mut 0)
/// };
/// assert_eq!(s as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `out_neighbor` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_neighbor(
    ctx: *mut PonkoCtx,
    target: u64,
    id: u64,
    direction: PonkoUiDirection,
    out_neighbor: *mut u64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        with_ui(ctx, target, |ui| {
            let id = existing(ui, id)?;
            out(out_neighbor, id_to_c(ui.neighbor(id, direction_from_c(direction))))
        })
    })
}

/// Sets whether scroll area `id` takes the keyboard and gamepad focus, so the
/// arrows and the d-pad scroll it (Rust `Ui::set_scroll_focus`). Unset, it
/// does while nothing in it can take the focus. `PONKO_NOT_FOUND` for a node
/// that doesn't exist.
/// ```
/// use ponko_ffi::*;
/// let s = unsafe { ponko_ctx_ui_set_scroll_focus(std::ptr::null_mut(), PONKO_UI_SCREEN, 0, true) };
/// assert_eq!(s as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_set_scroll_focus(
    ctx: *mut PonkoCtx,
    target: u64,
    id: u64,
    on: bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        with_ui(ctx, target, |ui| {
            let id = existing(ui, id)?;
            ui.set_scroll_focus(id, on);
            Ok(())
        })
    })
}
