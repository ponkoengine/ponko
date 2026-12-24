//! Rich text in the retained UI from C (Rust `Ui::set_rich`, `set_italic`,
//! `set_inline_image`, `set_inline_font` and `link`): colours, bold, italics,
//! sizes, fonts, small pictures and links inside one text that wraps.
use std::ffi::c_char;

use crate::ctx::{PonkoCtx, ctx_access, text};
use crate::media::{PonkoFont, font_from_c};
use crate::types::{PonkoTexture, texture_from_c};
use crate::ui_retained::{check_font, check_output, copy_string, existing, ui_of, with_ui};
use crate::{PonkoStatus, boundary, error, invalid};

/// Reads a node's text as markup, or as plain text again (Rust
/// `Ui::set_rich`): `[color=#ffcc00]`, `[b]`, `[i]`, `[u]`, `[size=24]`,
/// `[font=name]`, `[link=target]`, each closed with `[/name]`, and
/// `[img=name]`; `[[` is a `[`. For labels, buttons and toggles; a text
/// input stays plain. A click on a link is a `PONKO_UI_EVENT_LINK_CLICKED`.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_set_rich(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, true) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_set_rich(ctx: *mut PonkoCtx, target: u64, id: u64, on: bool) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        with_ui(ctx, target, |ui| {
            let id = existing(ui, id)?;
            ui.set_rich(id, on);
            Ok(())
        })
    })
}

/// Shows a node's whole text in italics (Rust `Ui::set_italic`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_set_italic(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, true) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_set_italic(ctx: *mut PonkoCtx, target: u64, id: u64, on: bool) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        with_ui(ctx, target, |ui| {
            let id = existing(ui, id)?;
            ui.set_italic(id, on);
            Ok(())
        })
    })
}

/// Names a texture for `[img=name]` in rich texts (Rust
/// `Ui::set_inline_image`): a button's glyph, an icon, as tall as the text.
/// ```
/// let t = ponko_ffi::PonkoTexture { id: 0, width: 1, height: 1 };
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_set_inline_image(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, c"coin".as_ptr(), t) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `name` NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_set_inline_image(
    ctx: *mut PonkoCtx,
    target: u64,
    name: *const c_char,
    texture: PonkoTexture,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let name = text(name)?;
        ctx_access(ctx, |c| {
            let texture = texture_from_c(texture);
            if !c.gfx.is_live(texture) {
                return Err(invalid("unknown texture"));
            }
            ui_of(c, target)?.set_inline_image(name, texture);
            Ok(())
        })
    })
}

/// Names a font for `[font=name]` in rich texts (Rust `Ui::set_inline_font`);
/// `bold` and `italic` are the ones `[b]` and `[i]` use.
/// ```
/// let f = ponko_ffi::PonkoFont { id: 0 };
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_set_inline_font(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, c"bold".as_ptr(), f) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `name` NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_set_inline_font(
    ctx: *mut PonkoCtx,
    target: u64,
    name: *const c_char,
    font: PonkoFont,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let name = text(name)?;
        ctx_access(ctx, |c| {
            let font = font_from_c(font);
            check_font(c, font)?;
            ui_of(c, target)?.set_inline_font(name, font);
            Ok(())
        })
    })
}

/// The target of link `index` of a rich text (`[link=target]`), as
/// `PonkoUiEventEx::index` names it (Rust `Ui::link`). Written as
/// `ponko_ctx_ui_text` writes text; `PONKO_NOT_FOUND` if there is no such
/// link.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_link(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, 0, std::ptr::null_mut(), 0, &mut 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `buffer` writable for `capacity` bytes (or null with
/// capacity 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_link(
    ctx: *mut PonkoCtx,
    target: u64,
    id: u64,
    index: u64,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        check_output(buffer, capacity, out_len)?;
        with_ui(ctx, target, |ui| {
            let id = existing(ui, id)?;
            let link = u32::try_from(index).ok().and_then(|i| ui.link(id, i));
            let link = link.ok_or_else(|| error(PonkoStatus::PONKO_NOT_FOUND, "the text has no such link"))?;
            copy_string(link, buffer, capacity, out_len)
        })
    })
}
