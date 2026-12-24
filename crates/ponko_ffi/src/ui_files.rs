//! Menus and HUDs from files (Rust's `Ui::open`, `Ui::open_hud`,
//! `Ui::add_file`, `Ui::close`, `Ui::set` and `Ui::find_in`), theme files and
//! named styles (`Ui::load_theme`, `Ui::set_style`).

use std::ffi::c_char;

use ponko::ui::UiVar;

use crate::ctx::{out, text};
use crate::types::{PonkoColor, PonkoTexture, texture_from_c};
use crate::ui_retained::{existing, id_to_c, screen_mode, with_ui};
use crate::{PonkoCtx, PonkoStatus, boundary, invalid};

/// Gives a value to a screen; one that is closed and gone is no error, as in
/// Rust.
///
/// # Safety
/// `ctx` null or live; `name` NUL-terminated.
unsafe fn set(ctx: *mut PonkoCtx, target: u64, screen: u64, name: *const c_char, value: UiVar<'_>) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let name = text(name)?;
        with_ui(ctx, target, |ui| {
            if let Ok(screen) = existing(ui, screen) {
                ui.set(screen, name, value);
            }
            Ok(())
        })
    })
}

/// Opens a menu from UI file `path` and gives it the input: makes its nodes
/// and pushes them as a screen in `mode` (a `PonkoUiScreenMode`). Writes the
/// screen's root to `out_screen`. Its nodes are removed some frames after it
/// is closed. A file that is missing or broken is no failure: the screen says
/// what is wrong, as the log does, and follows the file once it is right
/// (Rust `Ui::open`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_open(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, c"ui/shop.json".as_ptr(), 0, &mut 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `path` NUL-terminated; `out_screen` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_open(
    ctx: *mut PonkoCtx,
    target: u64,
    path: *const c_char,
    mode: u32,
    out_screen: *mut u64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let path = text(path)?;
        let mode = screen_mode(mode).ok_or_else(|| invalid("unknown PonkoUiScreenMode"))?;
        with_ui(ctx, target, |ui| out(out_screen, id_to_c(Some(ui.open(path, mode)))))
    })
}

/// Opens a UI file as a HUD, below every screen and without the input, and
/// writes its root to `out_screen` (Rust `Ui::open_hud`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_open_hud(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, c"ui/hud.json".as_ptr(), &mut 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `path` NUL-terminated; `out_screen` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_open_hud(
    ctx: *mut PonkoCtx,
    target: u64,
    path: *const c_char,
    out_screen: *mut u64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let path = text(path)?;
        with_ui(ctx, target, |ui| out(out_screen, id_to_c(Some(ui.open_hud(path)))))
    })
}

/// Makes the nodes of a UI file under node `parent`, in its flow, and writes
/// their root to `out_screen`; with `PONKO_UI_NONE` they are a detached root,
/// to push or show as a HUD later (Rust `Ui::add_file` and `Ui::load`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_add_file(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, c"ui/quests.json".as_ptr(), &mut 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `path` NUL-terminated; `out_screen` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_add_file(
    ctx: *mut PonkoCtx,
    target: u64,
    parent: u64,
    path: *const c_char,
    out_screen: *mut u64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let path = text(path)?;
        with_ui(ctx, target, |ui| {
            let root = if parent == crate::ui_retained::PONKO_UI_NONE {
                ui.load(path)
            } else {
                let parent = existing(ui, parent)?;
                ui.add_file(parent, path)
            };
            out(out_screen, id_to_c(Some(root)))
        })
    })
}

/// Writes the screen that UI file `path` was last opened as to `out_screen`,
/// or `PONKO_UI_NONE` when there is none (Rust `Ui::file_screen`): for a system
/// that drives a menu another one opened. One that was just closed is still
/// given for half a second, for its last action.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_file_screen(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, c"ui/pause.json".as_ptr(), &mut 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `path` NUL-terminated; `out_screen` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_file_screen(
    ctx: *mut PonkoCtx,
    target: u64,
    path: *const c_char,
    out_screen: *mut u64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let path = text(path)?;
        with_ui(ctx, target, |ui| out(out_screen, id_to_c(ui.file_screen(path))))
    })
}

/// Closes screen `screen` or takes away that HUD, wherever in the stack it
/// is. One from `ponko_ctx_ui_open` or `ponko_ctx_ui_open_hud` is then
/// removed; the nodes of others stay (Rust `Ui::close`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_close(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_close(ctx: *mut PonkoCtx, target: u64, screen: u64) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        with_ui(ctx, target, |ui| {
            if let Ok(screen) = existing(ui, screen) {
                ui.close(screen);
            }
            Ok(())
        })
    })
}

/// Writes the node named `name` in a screen from a file to `out_id`, or
/// `PONKO_UI_NONE` when it has none (Rust `Ui::find_in`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_find_in(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, c"goods".as_ptr(), &mut 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `name` NUL-terminated; `out_id` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_find_in(
    ctx: *mut PonkoCtx,
    target: u64,
    screen: u64,
    name: *const c_char,
    out_id: *mut u64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let name = text(name)?;
        with_ui(ctx, target, |ui| {
            let screen = existing(ui, screen)?;
            out(out_id, id_to_c(ui.find_in(screen, name)))
        })
    })
}

/// Gives a text to a screen from a file: every place in the file that says
/// `{name}` shows it. The same value again costs nothing, so call it every
/// frame. A screen that is closed and gone is no failure (Rust `Ui::set`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_set_value_text(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, c"name".as_ptr(), c"Ada".as_ptr()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `name` and `value` NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_set_value_text(
    ctx: *mut PonkoCtx,
    target: u64,
    screen: u64,
    name: *const c_char,
    value: *const c_char,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract; the text lives for the call.
    let value = match unsafe { text(value) } {
        Ok(value) => value,
        Err(failure) => return boundary(|| Err(failure)),
    };
    // SAFETY: as above.
    unsafe { set(ctx, target, screen, name, value.into()) }
}

/// Gives a whole number to a screen from a file: every place in the file that says
/// `{name}` shows it. The same value again costs nothing, so call it every
/// frame. A screen that is closed and gone is no failure (Rust `Ui::set`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_set_value_int(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, c"name".as_ptr(), 3) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `name` NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_set_value_int(
    ctx: *mut PonkoCtx,
    target: u64,
    screen: u64,
    name: *const c_char,
    value: i64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { set(ctx, target, screen, name, value.into()) }
}

/// Gives a number to a screen from a file: every place in the file that says
/// `{name}` shows it. The same value again costs nothing, so call it every
/// frame. A screen that is closed and gone is no failure (Rust `Ui::set`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_set_value_number(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, c"name".as_ptr(), 0.5) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `name` NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_set_value_number(
    ctx: *mut PonkoCtx,
    target: u64,
    screen: u64,
    name: *const c_char,
    value: f64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { set(ctx, target, screen, name, value.into()) }
}

/// Gives yes or no to a screen from a file: every place in the file that says
/// `{name}` shows it. The same value again costs nothing, so call it every
/// frame. A screen that is closed and gone is no failure (Rust `Ui::set`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_set_value_flag(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, c"name".as_ptr(), true) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `name` NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_set_value_flag(
    ctx: *mut PonkoCtx,
    target: u64,
    screen: u64,
    name: *const c_char,
    value: bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { set(ctx, target, screen, name, value.into()) }
}

/// Gives a colour to a screen from a file: every place in the file that says
/// `{name}` shows it. The same value again costs nothing, so call it every
/// frame. A screen that is closed and gone is no failure (Rust `Ui::set`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_set_value_color(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, c"name".as_ptr(), ponko_ffi::PonkoColor { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `name` NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_set_value_color(
    ctx: *mut PonkoCtx,
    target: u64,
    screen: u64,
    name: *const c_char,
    value: PonkoColor,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe {
        set(
            ctx,
            target,
            screen,
            name,
            ponko::prelude::Color::rgba(value.r, value.g, value.b, value.a).into(),
        )
    }
}

/// Gives a picture to a screen from a file: every place in the file that says
/// `{name}` shows it. The same value again costs nothing, so call it every
/// frame. A screen that is closed and gone is no failure (Rust `Ui::set`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_set_value_texture(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, c"name".as_ptr(), ponko_ffi::PonkoTexture { id: 0, width: 1, height: 1 }) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `name` NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_set_value_texture(
    ctx: *mut PonkoCtx,
    target: u64,
    screen: u64,
    name: *const c_char,
    value: PonkoTexture,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { set(ctx, target, screen, name, texture_from_c(value).into()) }
}

/// Gives a UI the theme of file `path`: its colours, its font and its named
/// styles. A saved file changes the open screens; one that is missing or
/// broken leaves the look as it is, and the log says why (Rust
/// `Ui::load_theme`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_load_theme(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, c"ui/main.theme.json".as_ptr()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `path` NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_load_theme(ctx: *mut PonkoCtx, target: u64, path: *const c_char) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let path = text(path)?;
        with_ui(ctx, target, |ui| {
            ui.load_theme(path);
            Ok(())
        })
    })
}

/// Gives a node the look of a named style: one of the theme file's, or
/// `primary` or `title`, which every theme has. An empty name takes it back
/// (Rust `Ui::set_style`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_set_style(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, c"danger".as_ptr()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `style` NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_set_style(
    ctx: *mut PonkoCtx,
    target: u64,
    node: u64,
    style: *const c_char,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let style = text(style)?;
        with_ui(ctx, target, |ui| {
            let node = existing(ui, node)?;
            ui.set_style(node, style);
            Ok(())
        })
    })
}
