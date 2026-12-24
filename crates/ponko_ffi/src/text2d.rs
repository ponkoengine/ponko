//! Texts in the 2D world from C (Rust `d2::Text`). The text is copied, never
//! a query column.
use crate::ctx::{ctx_access, out, text};
use crate::media::{font_from_c, font_to_c};
use crate::types::to_c;
use crate::{PonkoColor, PonkoCtx, PonkoFont, PonkoStatus, PonkoVec2, boundary, error, invalid};
use ponko::d2::Text;
use ponko::prelude::Entity;
use ponko::text::{TextAlign, TextOutline, TextShadow};
use std::ffi::c_char;

/// How a text in the 2D world looks (Rust `d2::Text`). Start with
/// `ponko_text2d_default`. The entity needs a 2D transform, whose place is
/// the middle of the text.
/// ```
/// assert_eq!(ponko_ffi::ponko_text2d_default().size, 24.0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoText2D {
    /// Loaded font, or id 0 for the built-in font.
    pub font: PonkoFont,
    /// Line height in world units (default 24).
    pub size: f32,
    /// The letters' color (default white).
    pub color: PonkoColor,
    /// Draw order, among the sprites: higher is in front (default 0).
    pub z: f32,
    /// A `PonkoTextAlign3D` as uint32_t: how lines line up (default centered).
    pub align: u32,
    /// The color of the line around the letters.
    pub outline: PonkoColor,
    /// How wide that line is; 0 (default) is none.
    pub outline_width: f32,
    /// The shadow's color; see-through (default) is none.
    pub shadow: PonkoColor,
    /// How far right and down the shadow falls.
    pub shadow_offset: PonkoVec2,
    /// How soft the shadow's edge is.
    pub shadow_blur: f32,
    /// A thin soft edge that keeps the letters readable over any picture,
    /// unless they have an outline or a shadow (default on).
    pub halo: bool,
}

fn settings(t: &Text) -> PonkoText2D {
    PonkoText2D {
        font: font_to_c(t.font),
        size: t.size,
        color: to_c(t.color),
        z: t.z,
        align: match t.align {
            TextAlign::Start => 0,
            TextAlign::Center => 1,
            TextAlign::End => 2,
        },
        outline: to_c(t.outline.color),
        outline_width: t.outline.width,
        shadow: to_c(t.shadow.color),
        shadow_offset: to_c(t.shadow.offset),
        shadow_blur: t.shadow.blur,
        halo: t.halo,
    }
}

/// White, centered, lines 24 high, in the built-in font.
/// ```
/// assert!(ponko_ffi::ponko_text2d_default().halo);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_text2d_default() -> PonkoText2D {
    settings(&Text::new(""))
}

/// Shows `string` (UTF-8, copied; newlines start lines) where `entity` is, or
/// changes what it shows (Rust `d2::Text`). `value` may be null for the
/// defaults. An unknown font, a wrong alignment, or a size or width that is
/// negative or not finite is `PONKO_INVALID_ARGUMENT` and changes nothing.
/// # Safety
/// `ctx` null or live; `value` null or readable; `string` null or a C string.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_text2d(std::ptr::null_mut(), 0, c"Hi".as_ptr(), std::ptr::null()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_text2d(
    ctx: *mut PonkoCtx,
    entity: u64,
    string: *const c_char,
    value: *const PonkoText2D,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let e = Entity::from_bits(entity);
            if !c.world.is_alive(e) {
                return Err(invalid("no such entity"));
            }
            let v = value.as_ref().copied().unwrap_or_else(|| ponko_text2d_default());
            let string = text(string)?;
            let font = font_from_c(v.font);
            if !c.gfx.is_live(font) {
                return Err(invalid("unknown font"));
            }
            let align = match v.align {
                0 => TextAlign::Start,
                1 => TextAlign::Center,
                2 => TextAlign::End,
                _ => return Err(invalid("alignment must be 0 to 2")),
            };
            if [v.size, v.outline_width, v.shadow_blur]
                .iter()
                .any(|x| !x.is_finite() || *x < 0.0)
            {
                return Err(invalid("size and widths must be finite and nonnegative"));
            }
            let new = Text {
                text: string.to_owned(),
                font,
                size: v.size,
                color: to_c(v.color),
                z: v.z,
                align,
                outline: TextOutline::new(to_c(v.outline), v.outline_width),
                shadow: TextShadow {
                    offset: to_c(v.shadow_offset),
                    color: to_c(v.shadow),
                    blur: v.shadow_blur,
                },
                halo: v.halo,
            };
            c.world.insert(e, new);
            Ok(())
        })
    })
}

/// How the text of `entity` looks. `PONKO_NOT_FOUND` if a live entity has
/// none.
/// # Safety
/// `ctx` null or live; `output` null or writable.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_text2d(std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_text2d(ctx: *mut PonkoCtx, entity: u64, output: *mut PonkoText2D) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let e = Entity::from_bits(entity);
            if !c.world.is_alive(e) {
                return Err(invalid("no such entity"));
            }
            let t = c
                .world
                .get::<Text>(e)
                .ok_or_else(|| error(PonkoStatus::PONKO_NOT_FOUND, "entity has no text"))?;
            out(output, settings(t))
        })
    })
}

/// Copies what the text of `entity` says into a NUL-terminated buffer, as
/// `ponko_ctx_text3d_text` does.
/// # Safety
/// `ctx` null or live; `buffer` writable for `capacity` bytes (null only with
/// capacity 0); `length` null or writable. Outputs must not overlap.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_text2d_text(std::ptr::null_mut(), 0, std::ptr::null_mut(), 0, &mut 0) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_text2d_text(
    ctx: *mut PonkoCtx,
    entity: u64,
    buffer: *mut c_char,
    capacity: usize,
    length: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract; outputs validated before writes.
    boundary(|| unsafe {
        crate::ui_retained::check_output(buffer, capacity, length)?;
        ctx_access(ctx, |c| {
            let e = Entity::from_bits(entity);
            if !c.world.is_alive(e) {
                return Err(invalid("no such entity"));
            }
            let t = c
                .world
                .get::<Text>(e)
                .ok_or_else(|| error(PonkoStatus::PONKO_NOT_FOUND, "entity has no text"))?;
            crate::ui_retained::copy_string(&t.text, buffer, capacity, length)
        })
    })
}

/// Takes the text off `entity`. A live entity without one is unchanged.
/// # Safety
/// `ctx` null or live.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_remove_text2d(std::ptr::null_mut(), 0) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_remove_text2d(ctx: *mut PonkoCtx, entity: u64) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let e = Entity::from_bits(entity);
            if !c.world.is_alive(e) {
                return Err(invalid("no such entity"));
            }
            c.world.remove::<Text>(e);
            Ok(())
        })
    })
}
