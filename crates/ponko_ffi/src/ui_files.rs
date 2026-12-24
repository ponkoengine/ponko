//! Menus and HUDs from files (Rust's `Ui::open`, `Ui::open_hud`,
//! `Ui::add_file`, `Ui::close`, `Ui::set` and `Ui::find_in`), theme files and
//! named styles (`Ui::load_theme`, `Ui::set_style`), the sounds of menus
//! (`Ui::set_sounds`), and lists that the game
//! fills (`Ui::fill`, `Ui::action_row`), and the device that menus go by
//! (`Ui::device`).

use std::ffi::c_char;

use ponko::ui::{UiDevice, UiRow, UiSounds, UiVar};

use crate::audio3d::{PonkoAudioBus, bus_from_c};
use crate::ctx::{out, text};
use crate::media::{PonkoSound, sound_from_c};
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

/// The sounds of every menu, for `ponko_ctx_ui_set_sounds` (Rust `UiSounds`).
/// Start from `ponko_ui_sounds_default()`. A null pointer is no sound; one is
/// read during the call only.
/// ```
/// assert!(ponko_ffi::ponko_ui_sounds_default().confirm.is_null());
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoUiSounds {
    /// The focus moved, or the mouse came over something that can be used.
    pub focus: *const PonkoSound,
    /// Something was pressed, chosen or dropped.
    pub confirm: *const PonkoSound,
    /// A slider moved, or a value changed with the arrows; without, `focus`.
    pub change: *const PonkoSound,
    /// A screen, a window or a pop-up was closed; without, `confirm`.
    pub back: *const PonkoSound,
    /// Something that is disabled was pressed.
    pub refused: *const PonkoSound,
    /// The bus they play on.
    pub bus: PonkoAudioBus,
    /// 1 is as recorded.
    pub volume: f32,
    /// How far each one's pitch is off, up or down.
    pub pitch: f32,
    /// The least seconds between two of them.
    pub gap: f32,
}

/// No sounds, on the bus of sound effects.
/// ```
/// assert_eq!(ponko_ffi::ponko_ui_sounds_default().volume, 1.0);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_ui_sounds_default() -> PonkoUiSounds {
    let none = std::ptr::null();
    let s = UiSounds::default();
    PonkoUiSounds {
        focus: none,
        confirm: none,
        change: none,
        back: none,
        refused: none,
        bus: PonkoAudioBus::default(),
        volume: s.volume,
        pitch: s.pitch,
        gap: s.gap,
    }
}

/// Gives every widget its sounds. The engine plays them for what the player
/// does, with any device; what code does makes none (Rust `Ui::set_sounds`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_set_sounds(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, &ponko_ffi::ponko_ui_sounds_default()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `sounds` readable, and what it points to.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_set_sounds(
    ctx: *mut PonkoCtx,
    target: u64,
    sounds: *const PonkoUiSounds,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let s = sounds.as_ref().ok_or_else(|| invalid("sounds is null"))?;
        let sound = |s: *const PonkoSound| s.as_ref().map(|s| sound_from_c(*s));
        let sounds = UiSounds {
            focus: sound(s.focus),
            confirm: sound(s.confirm),
            change: sound(s.change),
            back: sound(s.back),
            refused: sound(s.refused),
            bus: bus_from_c(s.bus),
            volume: s.volume,
            pitch: s.pitch,
            gap: s.gap,
        };
        with_ui(ctx, target, |ui| {
            ui.set_sounds(sounds);
            Ok(())
        })
    })
}

/// Gives a widget a sound of its own for when it is used; null takes it back,
/// and `ponko_ctx_ui_set_silent` too (Rust `Ui::set_sound`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_set_sound(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, std::ptr::null()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `sound` null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_set_sound(
    ctx: *mut PonkoCtx,
    target: u64,
    node: u64,
    sound: *const PonkoSound,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let sound = sound.as_ref().map(|s| sound_from_c(*s));
        with_ui(ctx, target, |ui| {
            let node = existing(ui, node)?;
            ui.set_sound(node, sound);
            Ok(())
        })
    })
}

/// Whether a widget, and what is in it, makes no sound (Rust
/// `Ui::set_silent`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_set_silent(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, true) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_set_silent(
    ctx: *mut PonkoCtx,
    target: u64,
    node: u64,
    silent: bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        with_ui(ctx, target, |ui| {
            let node = existing(ui, node)?;
            ui.set_silent(node, silent);
            Ok(())
        })
    })
}

/// What a `PonkoUiCell` holds. Passed as a `uint32_t`: another value fails
/// with `PONKO_INVALID_ARGUMENT`. More kinds may be added.
/// ```
/// assert_eq!(ponko_ffi::PonkoUiCellKind::PONKO_UI_CELL_TEXT as u32, 1);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum PonkoUiCellKind {
    /// Nothing: the row doesn't say this value.
    PONKO_UI_CELL_NONE,
    /// `text`.
    PONKO_UI_CELL_TEXT,
    /// `whole`.
    PONKO_UI_CELL_WHOLE,
    /// `number`.
    PONKO_UI_CELL_NUMBER,
    /// Yes or no: `whole` is not 0.
    PONKO_UI_CELL_FLAG,
    /// `color`.
    PONKO_UI_CELL_COLOR,
    /// `texture`.
    PONKO_UI_CELL_TEXTURE,
    /// `rows`: the rows of a list in this row. Its column is the list's name.
    PONKO_UI_CELL_ROWS,
}

/// One value of one row of `ponko_ctx_ui_fill`: the field that `kind` says.
/// ```
/// assert_eq!(std::mem::offset_of!(ponko_ffi::PonkoUiCell, text), 8);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoUiCell {
    /// A `PonkoUiCellKind`.
    pub kind: u32,
    /// NUL-terminated; read during the call only.
    pub text: *const c_char,
    /// A whole number, or yes or no.
    pub whole: i64,
    /// A number.
    pub number: f64,
    /// A colour.
    pub color: PonkoColor,
    /// A picture.
    pub texture: PonkoTexture,
    /// The rows of a list in this row; read during the call only.
    pub rows: *const PonkoUiRows,
}

/// The rows of a list, as `ponko_ctx_ui_fill` takes them: for a list in the
/// row of another one (Rust `UiRow::fill`).
/// ```
/// assert_eq!(std::mem::offset_of!(ponko_ffi::PonkoUiRows, columns), 0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoUiRows {
    /// The names of the values that its row's file has.
    pub columns: *const *const c_char,
    /// How many there are.
    pub column_count: usize,
    /// One for each column, row after row.
    pub cells: *const PonkoUiCell,
    /// Null, or one id for each row.
    pub keys: *const u64,
    /// How many rows there are.
    pub row_count: usize,
}

/// Rows read from C, before they change anything.
struct Rows<'a> {
    columns: Vec<&'a str>,
    cells: Vec<Cell<'a>>,
    keys: Option<&'a [u64]>,
    count: usize,
}

enum Cell<'a> {
    Empty,
    Value(UiVar<'a>),
    Rows(Rows<'a>),
}

impl<'a> Rows<'a> {
    /// # Safety
    /// As `ponko_ctx_ui_fill`; what they point to outlives `'a`.
    unsafe fn read(from: &PonkoUiRows) -> Result<Self, crate::Failure> {
        let count = from
            .column_count
            .checked_mul(from.row_count)
            .ok_or_else(|| invalid("too many cells"))?;
        if (from.columns.is_null() && from.column_count > 0) || (from.cells.is_null() && count > 0) {
            return Err(invalid("columns and cells must not be null"));
        }
        // SAFETY: caller contract, for all of them.
        unsafe {
            Ok(Rows {
                columns: (0..from.column_count)
                    .map(|i| text(*from.columns.add(i)))
                    .collect::<Result<_, _>>()?,
                cells: (0..count)
                    .map(|i| cell(&*from.cells.add(i)))
                    .collect::<Result<_, _>>()?,
                keys: (!from.keys.is_null()).then(|| std::slice::from_raw_parts(from.keys, from.row_count)),
                count: from.row_count,
            })
        }
    }

    fn give(&self, i: usize, row: &mut UiRow<'_>) {
        if let Some(keys) = self.keys {
            row.key(keys[i]);
        }
        for (name, cell) in self.columns.iter().zip(&self.cells[i * self.columns.len()..]) {
            match cell {
                Cell::Empty => {}
                Cell::Value(value) => {
                    row.set(name, value.clone());
                }
                Cell::Rows(inner) => {
                    row.fill(name, 0..inner.count, |i, row| inner.give(i, row));
                }
            }
        }
    }
}

/// Fills list `name` of a screen from a file, whose `row` names the file that
/// draws one row. `columns` are the names of that file's values, and `cells`
/// has one cell for each of them, row after row. `keys` may be null, or have
/// one id for each row: the focus then stays on its item when the order
/// changes. Call it when the items change; with the same ones nothing happens
/// (Rust `Ui::fill`). A cell can have the rows of a list in its row, to any
/// depth: the quests of a day.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_fill(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, c"goods".as_ptr(), std::ptr::null(), 0, std::ptr::null(), std::ptr::null(), 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `name` and every text NUL-terminated; `columns` has
/// `column_count` names, `cells` `column_count * row_count` cells, and `keys`
/// is null or has `row_count` ids.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn ponko_ctx_ui_fill(
    ctx: *mut PonkoCtx,
    target: u64,
    screen: u64,
    name: *const c_char,
    columns: *const *const c_char,
    column_count: usize,
    cells: *const PonkoUiCell,
    keys: *const u64,
    row_count: usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let name = text(name)?;
        // Read first: a cell that is wrong changes nothing.
        let rows = Rows::read(&PonkoUiRows {
            columns,
            column_count,
            cells,
            keys,
            row_count,
        })?;
        with_ui(ctx, target, |ui| {
            if let Ok(screen) = existing(ui, screen) {
                ui.fill(screen, name, 0..rows.count, |i, row| rows.give(i, row));
            }
            Ok(())
        })
    })
}

/// What a cell says.
///
/// # Safety
/// A text is NUL-terminated, rows are as `ponko_ctx_ui_fill` takes them, and
/// both outlive `'a`.
unsafe fn cell<'a>(c: &PonkoUiCell) -> Result<Cell<'a>, crate::Failure> {
    use PonkoUiCellKind::*;
    Ok(Cell::Value(match c.kind {
        k if k == PONKO_UI_CELL_NONE as u32 => return Ok(Cell::Empty),
        // SAFETY: forwarded caller contract.
        k if k == PONKO_UI_CELL_TEXT as u32 => unsafe { text(c.text)? }.into(),
        k if k == PONKO_UI_CELL_WHOLE as u32 => c.whole.into(),
        k if k == PONKO_UI_CELL_NUMBER as u32 => c.number.into(),
        k if k == PONKO_UI_CELL_FLAG as u32 => (c.whole != 0).into(),
        k if k == PONKO_UI_CELL_COLOR as u32 => {
            ponko::prelude::Color::rgba(c.color.r, c.color.g, c.color.b, c.color.a).into()
        }
        k if k == PONKO_UI_CELL_TEXTURE as u32 => texture_from_c(c.texture).into(),
        k if k == PONKO_UI_CELL_ROWS as u32 => {
            // SAFETY: forwarded caller contract.
            let rows = unsafe { c.rows.as_ref() }.ok_or_else(|| invalid("a cell's rows are null"))?;
            // SAFETY: the same.
            return unsafe { Rows::read(rows) }.map(Cell::Rows);
        }
        _ => return Err(invalid("unknown PonkoUiCellKind")),
    }))
}

/// In which row of a list the player used something with the action `name`,
/// such as `goods/buy`, since this system last ran: writes its place to
/// `out_row`, or -1 (Rust `Ui::action_row`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_action_row(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, c"goods/buy".as_ptr(), &mut 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `name` NUL-terminated; `out_row` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_action_row(
    ctx: *mut PonkoCtx,
    target: u64,
    screen: u64,
    name: *const c_char,
    out_row: *mut i64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let name = text(name)?;
        with_ui(ctx, target, |ui| {
            let row = existing(ui, screen).ok().and_then(|screen| ui.action_row(screen, name));
            out(out_row, row.map_or(-1, |row| row as i64))
        })
    })
}

/// `ponko_ctx_ui_action_row` for a list in the row of another one, such as
/// `days/quests/claim`: writes the rows from the outer list's to the one it was
/// in, up to `capacity` of them, and how many there are to `out_count`; 0 when
/// nothing was used (Rust `Ui::action_rows`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_action_rows(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, c"days/quests/claim".as_ptr(), std::ptr::null_mut(), 0, &mut 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `name` NUL-terminated; `out_rows` writable for
/// `capacity` rows, or null with 0; `out_count` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_action_rows(
    ctx: *mut PonkoCtx,
    target: u64,
    screen: u64,
    name: *const c_char,
    out_rows: *mut usize,
    capacity: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        if out_count.is_null() || (out_rows.is_null() && capacity > 0) {
            return Err(invalid("output is null"));
        }
        let name = text(name)?;
        with_ui(ctx, target, |ui| {
            let screen = existing(ui, screen).ok();
            let rows = screen
                .and_then(|screen| ui.action_rows(screen, name))
                .unwrap_or_default();
            for (i, &row) in rows.iter().take(capacity).enumerate() {
                out_rows.add(i).write(row);
            }
            out(out_count, rows.len())
        })
    })
}

/// What the player uses, for the rules of UI files (Rust `UiDevice`).
/// ```
/// assert_eq!(ponko_ffi::PonkoUiDevice::PONKO_UI_DEVICE_CONTROLLER as u32, 3);
/// ```
#[allow(non_camel_case_types)] // C names
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PonkoUiDevice {
    /// For `ponko_ctx_ui_set_device`: whatever the player uses.
    PONKO_UI_DEVICE_IN_USE = 0,
    /// A mouse and a keyboard.
    PONKO_UI_DEVICE_POINTER,
    /// Fingers on the screen.
    PONKO_UI_DEVICE_TOUCH,
    /// A gamepad.
    PONKO_UI_DEVICE_CONTROLLER,
}

/// Which `PonkoUiDevice` the rules of UI files (`"touch"` and `"controller"`
/// in `"when"`) go by now; never `PONKO_UI_DEVICE_IN_USE` (Rust `Ui::device`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_device(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, &mut 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `out_device` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_device(ctx: *mut PonkoCtx, target: u64, out_device: *mut u32) -> PonkoStatus {
    use PonkoUiDevice::*;
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        with_ui(ctx, target, |ui| {
            let device = match ui.device() {
                UiDevice::Pointer => PONKO_UI_DEVICE_POINTER,
                UiDevice::Touch => PONKO_UI_DEVICE_TOUCH,
                UiDevice::Controller => PONKO_UI_DEVICE_CONTROLLER,
            };
            out(out_device, device as u32)
        })
    })
}

/// Has the rules of UI files go by this `PonkoUiDevice`, whatever the player
/// uses: a setting for a game that is played on a television.
/// `PONKO_UI_DEVICE_IN_USE` goes by the player again (Rust `Ui::set_device`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_set_device(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 3) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_set_device(ctx: *mut PonkoCtx, target: u64, device: u32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let device = match device {
            0 => None,
            1 => Some(UiDevice::Pointer),
            2 => Some(UiDevice::Touch),
            3 => Some(UiDevice::Controller),
            _ => return Err(invalid("unknown PonkoUiDevice")),
        };
        with_ui(ctx, target, |ui| {
            ui.set_device(device);
            Ok(())
        })
    })
}

/// From which row to which the player dragged something since this system
/// last ran, out of list `from` and onto a row of list `to`, which can be the
/// same one: writes their places, or -1 to both (Rust `Ui::dropped_row`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_dropped_row(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, c"bag".as_ptr(), c"bag".as_ptr(), &mut 0, &mut 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `from` and `to` NUL-terminated; `out_from` and
/// `out_to` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_dropped_row(
    ctx: *mut PonkoCtx,
    target: u64,
    screen: u64,
    from: *const c_char,
    to: *const c_char,
    out_from: *mut i64,
    out_to: *mut i64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let (from, to) = (text(from)?, text(to)?);
        with_ui(ctx, target, |ui| {
            let screen = existing(ui, screen).ok();
            let rows = screen.and_then(|screen| ui.dropped_row(screen, from, to));
            let (from, to) = rows.map_or((-1, -1), |(from, to)| (from as i64, to as i64));
            out(out_from, from)?;
            out(out_to, to)
        })
    })
}
