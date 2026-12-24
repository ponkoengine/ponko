//! Full-screen looks for 2D games from C (Rust `ctx.gfx.post2d`,
//! `d2::Post`): bloom, a vignette, a color table, an old television, and the
//! game's own effects (`d2::Effect`).

use std::ffi::c_char;

use ponko::d2::{Crt, Effect, Post, ScreenEffect};
use ponko::prelude::Vec4;

use crate::ctx::{ctx_access, out, text};
use crate::types::{SameLayout, same_layout, texture_from_c, texture_to_c, to_c};
use crate::{Failure, PONKO_HANDLE_NONE, PonkoCtx, PonkoStatus, PonkoTexture, boundary, invalid, invalid_owned};

/// A full-screen effect for 2D (Rust `d2::Effect`): WGSL with a
/// `fn effect(p: Pixel) -> vec4<f32>` hook. Free it with
/// `ponko_ctx_handle_free(ctx, PONKO_HANDLE_EFFECT2D, id)`.
/// ```
/// assert_eq!(ponko_ffi::PonkoEffect2D { id: 0 }.id, 0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PonkoEffect2D {
    /// Engine-internal id; `PONKO_HANDLE_NONE` for none.
    pub id: u32,
}
same_layout!(PonkoEffect2D, Effect);

/// One effect of `PonkoPost2D` with its settings (Rust `d2::ScreenEffect`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoScreenEffect2D {
    /// The shader.
    pub effect: PonkoEffect2D,
    /// What it reads as `material.params[0..4]`, four floats each.
    pub params: [f32; 16],
    /// Whether each of `textures` is used (else white).
    pub has_textures: [bool; 2],
    /// What `material_sample0` and `material_sample1` read.
    pub textures: [PonkoTexture; 2],
}

/// The look of an old television (Rust `d2::Crt`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoCrt {
    /// Bright lines from top to bottom. Default 240.
    pub lines: f32,
    /// How dark it is between the lines, 0 to 1. Default 0.45.
    pub scanlines: f32,
    /// How far the glass bulges, 0 (flat) to about 0.3. Default 0.05.
    pub curve: f32,
    /// How far red and blue land beside green toward the edges. Default 0.4.
    pub fringe: f32,
}

/// How the finished 2D world is shown (Rust `d2::Post`). Start from
/// `ponko_post2d_default()`, which changes nothing.
/// ```
/// let p = ponko_ffi::ponko_post2d_default();
/// assert_eq!((p.bloom, p.saturation, p.has_crt, p.crt.lines), (0.0, 1.0, false, 240.0));
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoPost2D {
    /// How strongly bright places glow. 0 is off, 0.5 a soft glow.
    pub bloom: f32,
    /// How bright a color has to be to glow, 0 to 1. Default 0.7.
    pub bloom_threshold: f32,
    /// How dark the corners get, 0 to 1.
    pub vignette: f32,
    /// 1 as drawn, 0 gray, above 1 more colorful.
    pub saturation: f32,
    /// Whether `lut` is used.
    pub has_lut: bool,
    /// A color table: a strip of `n` squares of `n` x `n` pixels.
    pub lut: PonkoTexture,
    /// Whether the picture looks like an old television's.
    pub has_crt: bool,
    /// How that looks.
    pub crt: PonkoCrt,
    /// The UI gets the look too.
    pub include_ui: bool,
    /// The game's own effects, run in this order before the looks above;
    /// null with a count of 0. Copied by `ponko_ctx_set_post2d`.
    pub effects: *const PonkoScreenEffect2D,
    /// How many `effects` there are.
    pub effect_count: usize,
}

/// Looks that change nothing, with the television's settings filled in.
/// ```
/// assert!(ponko_ffi::ponko_post2d_default().effects.is_null());
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_post2d_default() -> PonkoPost2D {
    to_c_look(&Post::default())
}

/// A screen effect with every setting zero.
/// ```
/// let e = ponko_ffi::ponko_screen_effect2d(ponko_ffi::PonkoEffect2D { id: 3 });
/// assert_eq!((e.effect.id, e.params, e.has_textures), (3, [0.0; 16], [false; 2]));
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_screen_effect2d(effect: PonkoEffect2D) -> PonkoScreenEffect2D {
    PonkoScreenEffect2D {
        effect,
        params: [0.0; 16],
        has_textures: [false; 2],
        textures: [NO_TEXTURE; 2],
    }
}

const NO_TEXTURE: PonkoTexture = PonkoTexture {
    id: PONKO_HANDLE_NONE,
    width: 0,
    height: 0,
};

fn to_c_look(p: &Post) -> PonkoPost2D {
    let crt = p.crt.unwrap_or_default();
    PonkoPost2D {
        bloom: p.bloom,
        bloom_threshold: p.bloom_threshold,
        vignette: p.vignette,
        saturation: p.saturation,
        has_lut: p.lut.is_some(),
        lut: p.lut.map_or(NO_TEXTURE, texture_to_c),
        has_crt: p.crt.is_some(),
        crt: PonkoCrt {
            lines: crt.lines,
            scanlines: crt.scanlines,
            curve: crt.curve,
            fringe: crt.fringe,
        },
        include_ui: p.include_ui,
        effects: std::ptr::null(),
        effect_count: 0,
    }
}

fn effect_from_c(e: &PonkoScreenEffect2D) -> ScreenEffect {
    let mut effect = ScreenEffect::new(to_c(e.effect));
    for (i, p) in e.params.as_chunks::<4>().0.iter().enumerate() {
        effect = effect.with_param(i, Vec4::from_array(*p));
    }
    for i in 0..2 {
        if e.has_textures[i] {
            effect = effect.with_texture(i, texture_from_c(e.textures[i]));
        }
    }
    effect
}

/// Sets how the finished 2D world is shown (Rust `ctx.gfx.post2d = ...`),
/// from the next frame drawn.
/// # Safety
/// `ctx` null or live; `look` readable, with `effect_count` readable
/// `effects`.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_post2d(std::ptr::null_mut(), std::ptr::null()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_post2d(ctx: *mut PonkoCtx, look: *const PonkoPost2D) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let look = look.as_ref().ok_or_else(|| invalid("look is null"))?;
            let effects = crate::replication::slice(look.effects, look.effect_count, "effects")?;
            let numbers = [look.bloom, look.bloom_threshold, look.vignette, look.saturation];
            let tube = [look.crt.lines, look.crt.scanlines, look.crt.curve, look.crt.fringe];
            if !numbers.iter().chain(&tube).all(|v| v.is_finite()) {
                return Err(invalid("the numbers of a look must be finite"));
            }
            c.gfx.post2d = Post {
                bloom: look.bloom,
                bloom_threshold: look.bloom_threshold,
                vignette: look.vignette,
                saturation: look.saturation,
                lut: look.has_lut.then_some(look.lut).map(texture_from_c),
                crt: look.has_crt.then_some(Crt {
                    lines: look.crt.lines,
                    scanlines: look.crt.scanlines,
                    curve: look.crt.curve,
                    fringe: look.crt.fringe,
                }),
                effects: effects.iter().map(effect_from_c).collect(),
                include_ui: look.include_ui,
            };
            Ok(())
        })
    })
}

/// How the 2D world is shown now, without the game's own effects
/// (`effects` is null).
/// # Safety
/// `ctx` null or live; output writable.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_post2d(std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_post2d(ctx: *mut PonkoCtx, out_look: *mut PonkoPost2D) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { ctx_access(ctx, |c| out(out_look, to_c_look(&c.gfx.post2d))) })
}

/// Loads a full-screen effect for 2D from a WGSL file (Rust
/// `Graphics::try_load_effect2d`); with hot reload on, saving the file
/// changes the running game.
/// # Safety
/// `ctx` null or live; `path` a C string; output writable.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_load_effect2d(std::ptr::null_mut(), std::ptr::null(), std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_load_effect2d(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    out_effect: *mut PonkoEffect2D,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let path = text(path)?;
            writable(out_effect)?;
            let effect = c.gfx.try_load_effect2d(path).map_err(invalid_owned)?;
            out(out_effect, to_c(effect))
        })
    })
}

/// Makes a full-screen effect for 2D from WGSL source (Rust
/// `Graphics::try_create_effect2d`); `name` is for error messages. Source
/// that doesn't compile is an error; `ponko_last_error` says where.
/// # Safety
/// `ctx` null or live; `name` and `source` C strings; output writable.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_create_effect2d(std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_create_effect2d(
    ctx: *mut PonkoCtx,
    name: *const c_char,
    source: *const c_char,
    out_effect: *mut PonkoEffect2D,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let (name, source) = (text(name)?, text(source)?);
            writable(out_effect)?;
            let effect = c.gfx.try_create_effect2d(name, source).map_err(invalid_owned)?;
            out(out_effect, to_c(effect))
        })
    })
}

fn writable<T>(to: *mut T) -> Result<(), Failure> {
    if to.is_null() {
        return Err(invalid("output is null"));
    }
    Ok(())
}
