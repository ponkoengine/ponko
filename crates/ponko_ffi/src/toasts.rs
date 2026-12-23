//! Short messages over everything else (Rust `Ui::toast`).

use std::ffi::c_char;

use ponko::ui::{ToastBuilder, ToastKind, ToastPlace};

use crate::ctx::{ctx_access, text};
use crate::locale::{PonkoStringArg, args_from_c};
use crate::types::{PonkoTexture, texture_from_c};
use crate::{PonkoCtx, PonkoStatus, boundary, invalid};

/// What kind of message it is: the color at its side (Rust `ToastKind`).
/// Pass it as a `uint32_t`.
/// ```
/// assert_eq!(ponko_ffi::PonkoToastKind::PONKO_TOAST_WARNING as u32, 2);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum PonkoToastKind {
    /// Anything: the theme's accent color.
    PONKO_TOAST_INFO = 0,
    /// Something worked: green.
    PONKO_TOAST_SUCCESS = 1,
    /// Something to mind: amber.
    PONKO_TOAST_WARNING = 2,
    /// Something went wrong: red. A screen reader says it at once.
    PONKO_TOAST_ERROR = 3,
}

/// Where messages stand in the window (Rust `ToastPlace`). Pass it as a
/// `uint32_t`.
/// ```
/// assert_eq!(ponko_ffi::PonkoToastPlace::PONKO_TOASTS_BOTTOM as u32, 4);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum PonkoToastPlace {
    /// Top left corner.
    PONKO_TOASTS_TOP_LEFT = 0,
    /// Middle of the top edge.
    PONKO_TOASTS_TOP = 1,
    /// Top right corner.
    PONKO_TOASTS_TOP_RIGHT = 2,
    /// Bottom left corner.
    PONKO_TOASTS_BOTTOM_LEFT = 3,
    /// Middle of the bottom edge: the default.
    PONKO_TOASTS_BOTTOM = 4,
    /// Bottom right corner.
    PONKO_TOASTS_BOTTOM_RIGHT = 5,
}

/// More about a message. All zero is a plain one for 2.5 seconds.
/// ```
/// assert!(ponko_ffi::ponko_toast_defaults().name.is_null());
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoToast {
    /// A `PonkoToastKind`.
    pub kind: u32,
    /// Seconds it stays; 0 is the usual 2.5.
    pub seconds: f32,
    /// A picture before the text; used with `has_icon`.
    pub icon: PonkoTexture,
    /// Whether it has a picture.
    pub has_icon: bool,
    /// Null, or a name: it takes the place of the message with the same
    /// name, if that is still there. Copied.
    pub name: *const c_char,
}

/// A plain message for 2.5 seconds.
/// ```
/// assert_eq!(ponko_ffi::ponko_toast_defaults().seconds, 0.0);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_toast_defaults() -> PonkoToast {
    PonkoToast {
        kind: PonkoToastKind::PONKO_TOAST_INFO as u32,
        seconds: 0.0,
        icon: PonkoTexture {
            id: 0,
            width: 0,
            height: 0,
        },
        has_icon: false,
        name: std::ptr::null(),
    }
}

fn kind(raw: u32) -> Result<ToastKind, crate::Failure> {
    use PonkoToastKind::*;
    Ok(match raw {
        x if x == PONKO_TOAST_INFO as u32 => ToastKind::Info,
        x if x == PONKO_TOAST_SUCCESS as u32 => ToastKind::Success,
        x if x == PONKO_TOAST_WARNING as u32 => ToastKind::Warning,
        x if x == PONKO_TOAST_ERROR as u32 => ToastKind::Error,
        _ => return Err(invalid("kind is no PonkoToastKind")),
    })
}

fn place(raw: u32) -> Result<ToastPlace, crate::Failure> {
    use PonkoToastPlace::*;
    Ok(match raw {
        x if x == PONKO_TOASTS_TOP_LEFT as u32 => ToastPlace::TopLeft,
        x if x == PONKO_TOASTS_TOP as u32 => ToastPlace::Top,
        x if x == PONKO_TOASTS_TOP_RIGHT as u32 => ToastPlace::TopRight,
        x if x == PONKO_TOASTS_BOTTOM_LEFT as u32 => ToastPlace::BottomLeft,
        x if x == PONKO_TOASTS_BOTTOM as u32 => ToastPlace::Bottom,
        x if x == PONKO_TOASTS_BOTTOM_RIGHT as u32 => ToastPlace::BottomRight,
        _ => return Err(invalid("place is no PonkoToastPlace")),
    })
}

/// # Safety
/// `more` null or valid with a null or NUL-terminated name.
unsafe fn dress(mut toast: ToastBuilder<'_>, more: *const PonkoToast) -> Result<(), crate::Failure> {
    // SAFETY: forwarded caller contract.
    let Some(more) = (unsafe { more.as_ref() }) else {
        return Ok(());
    };
    toast = toast.kind(kind(more.kind)?);
    if more.seconds > 0.0 {
        toast = toast.seconds(more.seconds);
    }
    if more.has_icon {
        toast = toast.icon(texture_from_c(more.icon));
    }
    if !more.name.is_null() {
        // SAFETY: forwarded caller contract.
        toast.replacing(unsafe { text(more.name)? });
    }
    Ok(())
}

/// Refuses what [`dress`] would, before the message is said.
///
/// # Safety
/// As [`dress`].
unsafe fn check(more: *const PonkoToast) -> Result<(), crate::Failure> {
    // SAFETY: forwarded caller contract.
    let Some(more) = (unsafe { more.as_ref() }) else {
        return Ok(());
    };
    kind(more.kind)?;
    if !more.name.is_null() {
        // SAFETY: forwarded caller contract.
        unsafe { text(more.name)? };
    }
    Ok(())
}

/// Shows a short message over everything, in the theme's look: "Saved"
/// (Rust `ctx.ui.toast("Saved")`). `more` may be null for a plain one.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_toast(std::ptr::null_mut(), c"Saved".as_ptr(), std::ptr::null()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `message` NUL-terminated; `more` null or valid, its
/// name null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_toast(
    ctx: *mut PonkoCtx,
    message: *const c_char,
    more: *const PonkoToast,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let message = text(message)?;
        check(more)?;
        ctx_access(ctx, |c| dress(c.ui.toast(message), more))
    })
}

/// The same with a text of the string tables, with `count` arguments from
/// `args` (Rust `ctx.ui.toast_key("shop.no_money")`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_toast_key(std::ptr::null_mut(), c"a".as_ptr(), std::ptr::null(), 0, std::ptr::null()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `key` NUL-terminated; `args` readable for `count`
/// arguments (or null with 0); `more` as in `ponko_ctx_ui_toast`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_toast_key(
    ctx: *mut PonkoCtx,
    key: *const c_char,
    args: *const PonkoStringArg,
    count: usize,
    more: *const PonkoToast,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let key = text(key)?;
        let args = args_from_c(args, count)?;
        check(more)?;
        ctx_access(ctx, |c| {
            let mut toast = c.ui.toast_key(key);
            for (name, value) in args {
                toast = toast.arg(name, value);
            }
            dress(toast, more)
        })
    })
}

/// Where messages stand, and how many are up at once; the rest waits (Rust
/// `ctx.ui.set_toasts`).
/// ```
/// use ponko_ffi::*;
/// assert_eq!(unsafe { ponko_ctx_ui_set_toasts(std::ptr::null_mut(), PonkoToastPlace::PONKO_TOASTS_TOP as u32, 3) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_set_toasts(
    ctx: *mut PonkoCtx,
    place: u32,
    at_once: u32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let place = self::place(place)?;
        ctx_access(ctx, |c| {
            c.ui.set_toasts(place, at_once as usize);
            Ok(())
        })
    })
}

/// Takes all messages away at once (Rust `ctx.ui.clear_toasts()`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_clear_toasts(std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_clear_toasts(ctx: *mut PonkoCtx) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.ui.clear_toasts();
            Ok(())
        })
    })
}

/// How many messages are up or wait, for a test (Rust `ctx.ui.toasts()`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_toast_count(std::ptr::null_mut(), &mut 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `out_count` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_toast_count(ctx: *mut PonkoCtx, out_count: *mut usize) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        if out_count.is_null() {
            return Err(invalid("output is null"));
        }
        let count = ctx_access(ctx, |c| Ok(c.ui.toasts().count()))?;
        crate::ctx::out(out_count, count)
    })
}
