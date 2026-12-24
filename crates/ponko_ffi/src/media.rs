//! Shapes, UI widgets, fonts, sound, screenshots and turns: the rest of `Ctx`.
use std::ffi::c_char;
use std::mem::{offset_of, size_of};

use ponko::prelude::{Font, Playing, Sound, SoundParams, TextParams};
use ponko::text::{TextOutline, TextShadow};
use ponko::ui::UiStyle;

use crate::ctx::{audio_access, ctx_access, gfx_access, out, text};
use crate::descriptors::{Versioned, read_desc, write_desc};
use crate::types::*;
use crate::{Failure, PonkoCtx, PonkoStatus, boundary, invalid};

/// A font from `ponko_ctx_load_font`; `{0}` is the built-in font.
/// ```
/// assert_eq!(ponko_ffi::PonkoFont::default().id, 0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PonkoFont {
    /// Engine-internal id; 0 is the built-in font.
    pub id: u32,
}

/// What is drawn under the letters of a text: an outline, a shadow, or the
/// thin soft halo that keeps plain text readable over a picture (Rust
/// `TextOutline`, `TextShadow` and `TextParams::halo`). Lengths are in the
/// units of the text's size. `ponko_text_params_defaults`,
/// `ponko_ui_paint_default` and the themes fill one in: nothing but the halo.
/// ```
/// let edges = ponko_ffi::ponko_ui_paint_default().edges;
/// assert!(edges.halo && edges.outline_width == 0.0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoTextEdges {
    /// Color of the line around the letters.
    pub outline_color: PonkoColor,
    /// How far the outline reaches out from the letters; 0: none.
    pub outline_width: f32,
    /// Color of the shadow; alpha 0: none.
    pub shadow_color: PonkoColor,
    /// How far right and down the shadow falls.
    pub shadow_offset: PonkoVec2,
    /// How far the shadow's edge fades out; 0: a hard edge.
    pub shadow_blur: f32,
    /// A soft edge around text without an outline or a shadow, dark around
    /// light text and light around dark text. UI text on a panel or a control
    /// has none.
    pub halo: bool,
}

pub(crate) fn edges_to_c(outline: TextOutline, shadow: TextShadow, halo: bool) -> PonkoTextEdges {
    PonkoTextEdges {
        outline_color: to_c(outline.color),
        outline_width: outline.width,
        shadow_color: to_c(shadow.color),
        shadow_offset: to_c(shadow.offset),
        shadow_blur: shadow.blur,
        halo,
    }
}

pub(crate) fn edges_from_c(e: &PonkoTextEdges) -> Result<(TextOutline, TextShadow, bool), Failure> {
    let lengths = [e.outline_width, e.shadow_blur];
    if lengths.iter().any(|v| !v.is_finite() || *v < 0.0) {
        return Err(invalid(
            "a text's outline width and shadow blur must be finite and not negative",
        ));
    }
    let shadow = TextShadow {
        blur: e.shadow_blur,
        ..TextShadow::new(to_c(e.shadow_offset), to_c(e.shadow_color))
    };
    Ok((TextOutline::new(to_c(e.outline_color), e.outline_width), shadow, e.halo))
}

/// The version of `PonkoTextParams` this header describes.
pub const PONKO_TEXT_PARAMS_VERSION: u32 = 1;

/// Options for `ponko_ctx_draw_text_ex`, in a layout that can grow. Set
/// `struct_size` and `version`, then `ponko_text_params_defaults`.
/// ```
/// use ponko_ffi::*;
/// let mut p: PonkoTextParams = unsafe { std::mem::zeroed() };
/// (p.struct_size, p.version) = (size_of::<PonkoTextParams>() as u32, PONKO_TEXT_PARAMS_VERSION);
/// assert_eq!(unsafe { ponko_text_params_defaults(&mut p) }, PonkoStatus::PONKO_OK);
/// assert_eq!(p.size, 16.0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoTextParams {
    /// `sizeof(PonkoTextParams)` as the caller compiled it.
    pub struct_size: u32,
    /// `PONKO_TEXT_PARAMS_VERSION` as the caller compiled it.
    pub version: u32,
    /// Which font. Default the built-in one.
    pub font: PonkoFont,
    /// Height of a line in window pixels. Default 16.
    pub size: f32,
    /// Default white.
    pub color: PonkoColor,
    /// Draw order among screen-space drawing; higher is on top. Default 0.
    pub z: f32,
    /// Outline, shadow and halo. Default the halo alone.
    pub edges: PonkoTextEdges,
}

impl Versioned for PonkoTextParams {
    const NAME: &'static str = "PonkoTextParams";
    const VERSION: u32 = PONKO_TEXT_PARAMS_VERSION;
    fn len_of(version: u32) -> Option<usize> {
        match version {
            1 => Some(offset_of!(Self, edges) + size_of::<PonkoTextEdges>()),
            _ => None,
        }
    }
}

fn text_params_defaults() -> PonkoTextParams {
    let p = TextParams::default();
    PonkoTextParams {
        struct_size: size_of::<PonkoTextParams>() as u32,
        version: PONKO_TEXT_PARAMS_VERSION,
        font: font_to_c(p.font),
        size: p.size,
        color: to_c(p.color),
        z: p.z,
        edges: edges_to_c(p.outline, p.shadow, p.halo),
    }
}

/// Fills the fields of `params`' version with the default text options:
/// built-in font, 16 px, white. `struct_size` and `version` must be set
/// first.
/// # Safety
/// `params` null or a writable descriptor with its header set.
/// ```
/// let s = unsafe { ponko_ffi::ponko_text_params_defaults(std::ptr::null_mut()) };
/// assert_eq!(s, ponko_ffi::PonkoStatus::PONKO_INVALID_ARGUMENT);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_text_params_defaults(params: *mut PonkoTextParams) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { write_desc(params, &text_params_defaults()) })
}

/// Colors and sizes of the UI widgets (`ponko_ctx_ui_*`).
/// ```
/// assert_eq!(ponko_ffi::ponko_ui_style_default().text_size, 16.0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoUiStyle {
    /// Panel background.
    pub panel: PonkoColor,
    /// Button background.
    pub button: PonkoColor,
    /// Button under the mouse.
    pub button_hovered: PonkoColor,
    /// Button held down.
    pub button_pressed: PonkoColor,
    /// Highlights, such as a hovered button's outline.
    pub accent: PonkoColor,
    /// Label and button text.
    pub text: PonkoColor,
    /// Text height in pixels.
    pub text_size: f32,
    /// Space between a panel's edge and its contents, in pixels.
    pub padding: f32,
}

fn style_to_c(s: UiStyle) -> PonkoUiStyle {
    PonkoUiStyle {
        panel: to_c(s.panel),
        button: to_c(s.button),
        button_hovered: to_c(s.button_hovered),
        button_pressed: to_c(s.button_pressed),
        accent: to_c(s.accent),
        text: to_c(s.text),
        text_size: s.text_size,
        padding: s.padding,
    }
}

/// The engine's default UI style.
/// ```
/// assert_eq!(ponko_ffi::ponko_ui_style_default().padding, 10.0);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_ui_style_default() -> PonkoUiStyle {
    style_to_c(UiStyle::default())
}

/// A sound from `ponko_ctx_load_sound` or `ponko_ctx_create_sound`.
/// ```
/// assert_eq!(std::mem::size_of::<ponko_ffi::PonkoSound>(), 8);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoSound {
    /// Engine-internal id. Never make one up.
    pub id: u32,
    /// Length in seconds.
    pub seconds: f32,
}

/// One playback of a sound, for `ponko_ctx_stop_sound`.
/// ```
/// assert_eq!(std::mem::size_of::<ponko_ffi::PonkoPlaying>(), 8);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PonkoPlaying {
    /// Engine-internal id.
    pub id: u64,
}

/// Options for `ponko_ctx_play_sound`. Start from `ponko_sound_params_default()`.
/// ```
/// assert_eq!(ponko_ffi::ponko_sound_params_default().volume, 1.0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoSoundParams {
    /// 0 is silent, 1 (default) is as recorded.
    pub volume: f32,
    /// Playback speed, which also changes the pitch. Default 1.
    pub speed: f32,
    /// Start over at the end. Default false.
    pub looping: bool,
}

/// Default playback: full volume, normal speed, once.
/// ```
/// assert!(!ponko_ffi::ponko_sound_params_default().looping);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_sound_params_default() -> PonkoSoundParams {
    let p = SoundParams::default();
    PonkoSoundParams {
        volume: p.volume,
        speed: p.speed,
        looping: p.looping,
    }
}

/// Which entities take their turn this tick, from `ponko_ctx_turns`:
/// entity `e` does when `e.index % every == now`. `dt` covers a whole round
/// (`every` ticks).
/// ```
/// let t = ponko_ffi::PonkoTurns { every: 4, now: 1, dt: 0.0 };
/// assert_eq!(5 % t.every, t.now);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoTurns {
    /// Ticks in a round.
    pub every: u32,
    /// This tick's place in the round.
    pub now: u32,
    /// Seconds a round covers.
    pub dt: f32,
}

// Font, Sound and Playing are repr(C)/repr(transparent) over these fields.
const _: () = {
    assert!(size_of::<PonkoFont>() == size_of::<Font>() && align_of::<PonkoFont>() == align_of::<Font>());
    assert!(size_of::<PonkoSound>() == size_of::<Sound>() && align_of::<PonkoSound>() == align_of::<Sound>());
    assert!(size_of::<PonkoPlaying>() == size_of::<Playing>() && align_of::<PonkoPlaying>() == align_of::<Playing>());
};
pub(crate) fn font_to_c(f: Font) -> PonkoFont {
    // SAFETY: Font is repr(transparent) over u32 (size checked above).
    unsafe { std::mem::transmute(f) }
}
pub(crate) fn font_from_c(f: PonkoFont) -> Font {
    // SAFETY: as above. Unknown ids make the call fail, they are not UB.
    unsafe { std::mem::transmute(f) }
}
pub(crate) fn sound_to_c(s: Sound) -> PonkoSound {
    // SAFETY: Sound is repr(C) { u32 id, f32 seconds }.
    unsafe { std::mem::transmute(s) }
}
pub(crate) fn sound_from_c(s: PonkoSound) -> Sound {
    // SAFETY: as above. Unknown ids make the call fail, they are not UB.
    unsafe { std::mem::transmute(s) }
}
pub(crate) fn playing_to_c(p: Playing) -> PonkoPlaying {
    // SAFETY: Playing is repr(transparent) over u64.
    unsafe { std::mem::transmute(p) }
}
pub(crate) fn playing_from_c(p: PonkoPlaying) -> Playing {
    // SAFETY: as above; stopping an unknown id does nothing.
    unsafe { std::mem::transmute(p) }
}

// ---- shapes ---------------------------------------------------------------------

/// Fills a rectangle in world space.
/// ```
/// use ponko_ffi::*;
/// let r = PonkoRect::default();
/// let white = PonkoColor { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
/// assert_eq!(unsafe { ponko_ctx_draw_rect(std::ptr::null_mut(), r, white) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_draw_rect(ctx: *mut PonkoCtx, rect: PonkoRect, color: PonkoColor) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        gfx_access(ctx, |g| {
            g.draw_rect(to_c(rect), to_c(color));
            Ok(())
        })
    })
}

/// Draws a line `width` world units thick from `a` to `b`.
/// ```
/// use ponko_ffi::*;
/// let v = PonkoVec2::default();
/// let white = PonkoColor { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
/// assert_eq!(unsafe { ponko_ctx_draw_line(std::ptr::null_mut(), v, v, 1.0, white) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_draw_line(
    ctx: *mut PonkoCtx,
    a: PonkoVec2,
    b: PonkoVec2,
    width: f32,
    color: PonkoColor,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        gfx_access(ctx, |g| {
            g.draw_line(to_c(a), to_c(b), width, to_c(color));
            Ok(())
        })
    })
}

/// Fills a circle in world space.
/// ```
/// use ponko_ffi::*;
/// let white = PonkoColor { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
/// assert_eq!(unsafe { ponko_ctx_draw_circle(std::ptr::null_mut(), PonkoVec2::default(), 4.0, white) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_draw_circle(
    ctx: *mut PonkoCtx,
    center: PonkoVec2,
    radius: f32,
    color: PonkoColor,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        gfx_access(ctx, |g| {
            g.draw_circle(to_c(center), radius, to_c(color));
            Ok(())
        })
    })
}

// ---- UI ---------------------------------------------------------------------------

/// Reads the UI style.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_style(std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live; `out_style` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_style(ctx: *mut PonkoCtx, out_style: *mut PonkoUiStyle) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { ctx_access(ctx, |c| out(out_style, style_to_c(c.ui.immediate.style))) })
}

/// Changes the UI style for widgets drawn after this call.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_ui_style(std::ptr::null_mut(), std::ptr::null()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live; `style` must be readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_ui_style(ctx: *mut PonkoCtx, style: *const PonkoUiStyle) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            if style.is_null() {
                return Err(invalid("style is null"));
            }
            let s = *style;
            c.ui.immediate.style = UiStyle {
                panel: to_c(s.panel),
                button: to_c(s.button),
                button_hovered: to_c(s.button_hovered),
                button_pressed: to_c(s.button_pressed),
                accent: to_c(s.accent),
                text: to_c(s.text),
                text_size: s.text_size,
                padding: s.padding,
            };
            Ok(())
        })
    })
}

/// Whether the mouse is over UI drawn this frame or the last, so clicks on
/// a panel don't also act on the world behind it.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_mouse_over_ui(std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live; `out_over` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_mouse_over_ui(ctx: *mut PonkoCtx, out_over: *mut bool) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { ctx_access(ctx, |c| out(out_over, c.ui.wants_pointer())) })
}

/// Draws a panel background in screen space (window pixels).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_panel(std::ptr::null_mut(), Default::default()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_panel(ctx: *mut PonkoCtx, rect: PonkoRect) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.immediate_ui().panel(to_c(rect));
            Ok(())
        })
    })
}

/// Draws text in the UI style at `pos` (screen space); writes its size to
/// `out_size` unless that is null.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_label(std::ptr::null_mut(), Default::default(), c"hi".as_ptr(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live; `string` NUL-terminated; `out_size` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_label(
    ctx: *mut PonkoCtx,
    pos: PonkoVec2,
    string: *const c_char,
    out_size: *mut PonkoVec2,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let size = c.immediate_ui().label(to_c(pos), text(string)?);
            if !out_size.is_null() {
                out_size.write(to_c(size));
            }
            Ok(())
        })
    })
}

/// Draws a button in screen space; `out_clicked` is true on the frame it was clicked.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_button(std::ptr::null_mut(), Default::default(), c"ok".as_ptr(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live; `label` NUL-terminated; `out_clicked` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_button(
    ctx: *mut PonkoCtx,
    rect: PonkoRect,
    label: *const c_char,
    out_clicked: *mut bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let label = text(label)?;
            if out_clicked.is_null() {
                return Err(invalid("output is null"));
            }
            out(out_clicked, c.immediate_ui().button(to_c(rect), label))
        })
    })
}

// ---- fonts --------------------------------------------------------------------------

/// Loads a TTF or OTF font from the assets folder.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_load_font(std::ptr::null_mut(), c"a.ttf".as_ptr(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live; `path` NUL-terminated; `out_font` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_load_font(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    out_font: *mut PonkoFont,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let path = text(path)?;
            if out_font.is_null() {
                return Err(invalid("output is null"));
            }
            out(out_font, font_to_c(c.gfx.load_font(path)))
        })
    })
}

/// Draws text in screen space with a font, size, color and z. An unknown or
/// freed font is an invalid argument.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_draw_text_ex(std::ptr::null_mut(), c"hi".as_ptr(), Default::default(), std::ptr::null()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live; `string` NUL-terminated; `params` readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_draw_text_ex(
    ctx: *mut PonkoCtx,
    string: *const c_char,
    pos: PonkoVec2,
    params: *const PonkoTextParams,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let string = text(string)?;
            let p = read_desc(params, text_params_defaults())?;
            if !c.gfx.is_live(font_from_c(p.font)) {
                return Err(invalid("unknown or freed font"));
            }
            let mut params = TextParams::default()
                .with_font(font_from_c(p.font))
                .with_size(p.size)
                .with_color(to_c(p.color))
                .with_z(p.z);
            (params.outline, params.shadow, params.halo) = edges_from_c(&p.edges)?;
            c.gfx.draw_text_ex(string, to_c(pos), params);
            Ok(())
        })
    })
}

/// Size in pixels that `ponko_ctx_draw_text_ex` would cover with `font` and
/// `size`. An unknown or freed font is an invalid argument.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_measure_text_ex(std::ptr::null_mut(), c"hi".as_ptr(), Default::default(), 16.0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live; `string` NUL-terminated; `out_size` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_measure_text_ex(
    ctx: *mut PonkoCtx,
    string: *const c_char,
    font: PonkoFont,
    size: f32,
    out_size: *mut PonkoVec2,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let string = text(string)?;
            if out_size.is_null() {
                return Err(invalid("output is null"));
            }
            if !c.gfx.is_live(font_from_c(font)) {
                return Err(invalid("unknown or freed font"));
            }
            out(out_size, to_c(c.gfx.measure_text_ex(string, font_from_c(font), size)))
        })
    })
}

/// How far from the left edge of the one-line `string` the place before its
/// byte `index` is, in pixels: where a text field that the game draws itself
/// puts its caret (Rust `Graphics::text_caret`). An index inside a character
/// counts as its start, and one past the end as the end.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_text_caret(std::ptr::null_mut(), c"hi".as_ptr(), Default::default(), 16.0, 1, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live; `string` NUL-terminated; `out_x` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_text_caret(
    ctx: *mut PonkoCtx,
    string: *const c_char,
    font: PonkoFont,
    size: f32,
    index: usize,
    out_x: *mut f32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let string = text(string)?;
            if !c.gfx.is_live(font_from_c(font)) {
                return Err(invalid("unknown or freed font"));
            }
            out(out_x, c.gfx.text_caret(string, font_from_c(font), size, index))
        })
    })
}

/// The byte index of the place between two characters of the one-line
/// `string` nearest to `x` pixels from its left edge: where a click puts the
/// caret (Rust `Graphics::text_index_at`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_text_index_at(std::ptr::null_mut(), c"hi".as_ptr(), Default::default(), 16.0, 3.0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live; `string` NUL-terminated; `out_index` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_text_index_at(
    ctx: *mut PonkoCtx,
    string: *const c_char,
    font: PonkoFont,
    size: f32,
    x: f32,
    out_index: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let string = text(string)?;
            if !c.gfx.is_live(font_from_c(font)) {
                return Err(invalid("unknown or freed font"));
            }
            out(out_index, c.gfx.text_index_at(string, font_from_c(font), size, x))
        })
    })
}

// ---- sound --------------------------------------------------------------------------

/// Loads a sound (OGG Vorbis, MP3, FLAC, WAV with PCM or IMA ADPCM, AIFF) from the assets folder.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_load_sound(std::ptr::null_mut(), c"a.ogg".as_ptr(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live; `path` NUL-terminated; `out_sound` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_load_sound(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    out_sound: *mut PonkoSound,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let path = text(path)?;
            if out_sound.is_null() {
                return Err(invalid("output is null"));
            }
            out(out_sound, sound_to_c(c.audio.load_sound(path)))
        })
    })
}

/// Makes a mono sound from `len` samples in -1..1 at `sample_rate` per second.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_create_sound(std::ptr::null_mut(), 44100, std::ptr::null(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live; `samples` must hold `len` floats; `out_sound` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_create_sound(
    ctx: *mut PonkoCtx,
    sample_rate: u32,
    samples: *const f32,
    len: usize,
    out_sound: *mut PonkoSound,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            if samples.is_null() && len > 0 {
                return Err(invalid("samples is null"));
            }
            if sample_rate == 0 {
                return Err(invalid("the sample rate must not be zero"));
            }
            if out_sound.is_null() {
                return Err(invalid("output is null"));
            }
            let samples = if len == 0 {
                &[][..]
            } else {
                std::slice::from_raw_parts(samples, len)
            };
            out(out_sound, sound_to_c(c.audio.create(sample_rate, samples)))
        })
    })
}

/// Plays a sound; `params` may be null for the defaults. Writes the playback
/// to `out_playing` unless that is null. Silent in headless runs.
/// ```
/// let s = ponko_ffi::PonkoSound { id: 0, seconds: 0.0 };
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_play_sound(std::ptr::null_mut(), s, std::ptr::null(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live; `params` null or readable; `out_playing` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_play_sound(
    ctx: *mut PonkoCtx,
    sound: PonkoSound,
    params: *const PonkoSoundParams,
    out_playing: *mut PonkoPlaying,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        audio_access(ctx, |a| {
            let p = if params.is_null() {
                ponko_sound_params_default()
            } else {
                *params
            };
            let playing = a.play_ex(
                sound_from_c(sound),
                SoundParams::default()
                    .with_volume(p.volume)
                    .with_speed(p.speed)
                    .with_looping(p.looping),
            );
            if !out_playing.is_null() {
                out_playing.write(playing_to_c(playing));
            }
            Ok(())
        })
    })
}

/// Stops a playback. Stopping one that already ended does nothing.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_stop_sound(std::ptr::null_mut(), Default::default()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_stop_sound(ctx: *mut PonkoCtx, playing: PonkoPlaying) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.audio.stop(playing_from_c(playing));
            Ok(())
        })
    })
}

// ---- screenshots and turns ---------------------------------------------------------------

/// Saves this frame as a PNG once it is drawn. Does nothing in headless runs.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_save_screenshot(std::ptr::null_mut(), c"a.png".as_ptr()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live; `path` NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_save_screenshot(ctx: *mut PonkoCtx, path: *const c_char) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.gfx.save_screenshot(text(path)?);
            Ok(())
        })
    })
}

/// Textures whose files changed and were reloaded at the start of this frame
/// (hot reload, see `ponko_game_hot_reload`): `*out_textures` points at
/// `*out_count` of them, valid until the system returns. They keep their
/// handles; use this to redo anything computed from an image.
///
/// Ownership: `out_textures` receives a view of an array the engine owns, valid
/// until the system returns; never free it.
///
/// ```
/// let (mut p, mut n) = (std::ptr::null(), 0);
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_reloaded_textures(std::ptr::null(), &mut p, &mut n) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live; outputs writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_reloaded_textures(
    ctx: *const PonkoCtx,
    out_textures: *mut *const PonkoTexture,
    out_count: *mut usize,
) -> PonkoStatus {
    boundary(|| {
        if out_textures.is_null() || out_count.is_null() {
            return Err(invalid("output is null"));
        }
        // SAFETY: forwarded caller contract; outputs checked non-null.
        unsafe {
            ctx_access(ctx, |c| {
                let list = c.assets.reloaded_textures();
                // Texture and PonkoTexture have the same layout (types.rs).
                out_textures.write(list.as_ptr().cast());
                out_count.write(list.len());
                Ok(())
            })
        }
    })
}

/// Spreads work over `every` ticks: see `PonkoTurns`. `every` must be at least 1.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_turns(std::ptr::null(), 4, std::ptr::null_mut()) } as u32, 1);
/// ```
/// Reads only clock values, so it is safe from any thread during the callback.
/// # Safety
/// `ctx` must be null or live; `out_turns` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_turns(ctx: *const PonkoCtx, every: u32, out_turns: *mut PonkoTurns) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        if ctx.is_null() {
            return Err(invalid("ctx is null"));
        }
        if every == 0 {
            return Err(invalid("`every` must be at least 1"));
        }
        let (tick, dt) = (crate::ponko_ctx_sim_tick(ctx), crate::ponko_ctx_dt(ctx));
        out(
            out_turns,
            PonkoTurns {
                every,
                now: (tick % u64::from(every)) as u32,
                dt: dt * every as f32,
            },
        )
    })
}
