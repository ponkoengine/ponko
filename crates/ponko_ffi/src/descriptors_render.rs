//! Versioned descriptors for the 3D picture: post-processing, particle
//! emitters and cameras (STABILITY.md, "Versioned descriptors"; the header
//! rules are in `descriptors.rs`).
//!
//! `PonkoPost`, `PonkoParticleSettings3D`, `PonkoCamera3D` and
//! `PonkoTargetCamera` have fixed layouts, so the fields their Rust structs
//! gained later (split toning, depth of field, soft particles, whether a
//! camera draws particles) live in the `...Ex` forms here. Each holds its
//! base struct first, then the fields added since.

use std::mem::{offset_of, size_of};

use ponko::d3::Post;
use ponko::prelude::{Color, Vec3};
use ponko::render::{AutoExposure, DepthOfField, PostVolume, SplitToning, Upscaler};

use crate::ctx::ctx_access;
use crate::descriptors::{Versioned, read_desc, write_desc};
use crate::particles::{entity, settings_from_c};
use crate::three::{
    PonkoCamera3D, PonkoPost, PonkoTargetCamera, PonkoVec3, camera_from_c, camera_to_c, post_from_c, post_to_c,
    set_target_cameras, target_camera_to_c,
};
use crate::types::{PonkoColor, PonkoTexture, texture_from_c, texture_to_c, to_c};
use crate::{Failure, PonkoCtx, PonkoParticleSettings3D, PonkoStatus, boundary, invalid};

/// The end of field `$f` of `$t` (its offset plus its size).
macro_rules! end_of {
    ($t:ty, $f:ident: $ft:ty) => {
        offset_of!($t, $f) + size_of::<$ft>()
    };
}

/// The header both fields of which every descriptor starts with.
macro_rules! assert_header {
    ($t:ty) => {
        const _: () = assert!(offset_of!($t, struct_size) == 0 && offset_of!($t, version) == 4);
    };
}

// ---- post-processing --------------------------------------------------------

/// The version of `PonkoPostEx` this header describes.
pub const PONKO_POST_EX_VERSION: u32 = 7;

/// What happens to the lit 3D frame on its way to the screen, in a layout
/// that can grow (Rust `ctx.scene3d.post`): `PonkoPost` plus the fields it
/// couldn't hold, split toning, depth of field, the sample count, thin
/// objects in reflections, the upscaler, auto exposure and reflections on
/// transparent surfaces. Read it
/// with `ponko_ctx_post_ex` (set `struct_size` and `version` first), change
/// it, and give it back with `ponko_ctx_set_post_ex`.
///
/// Version 1: `post`, `split_toning_*`, `dof_*`, `msaa`. Version 2 adds
/// `ssr_thin_objects`; a version 1 caller leaves it as it is (off, unless
/// Rust or a newer caller turned it on). Version 3 adds `upscaler` (a
/// `PonkoUpscaler`); an older caller leaves it as it is. Version 4 adds
/// `auto_exposure` and its `auto_exposure_*` settings; an older caller
/// leaves them as they are (off, unless Rust or a newer caller turned it
/// on). Version 5 adds `ssr_transparent`; an older caller leaves it as it is.
/// Version 6 adds `auto_exposure_neutral_band`, `auto_exposure_correction`
/// and `auto_exposure_proportional` (Rust `Post::auto_exposure_response`); an
/// older caller leaves them as they are. Version 7 adds `motion_blur`,
/// `film_grain` and `film_grain_response`; an older caller leaves them as
/// they are.
/// ```
/// use ponko_ffi::*;
/// let mut p: PonkoPostEx = unsafe { std::mem::zeroed() };
/// (p.struct_size, p.version) = (size_of::<PonkoPostEx>() as u32, PONKO_POST_EX_VERSION);
/// assert_eq!(unsafe { ponko_post_ex_defaults(&mut p) }, PonkoStatus::PONKO_OK);
/// assert_eq!((p.dof_enabled, p.dof_focus_distance, p.msaa), (false, 10.0, 4));
/// assert!(!p.ssr_thin_objects);
/// assert_eq!(p.upscaler, PonkoUpscaler::PONKO_UPSCALER_BILINEAR as u32);
/// assert!(!p.auto_exposure);
/// assert_eq!((p.auto_exposure_min, p.auto_exposure_max), (-4.0, 4.0));
/// assert!(!p.ssr_transparent);
/// assert_eq!((p.auto_exposure_neutral_band, p.auto_exposure_correction), (0.0, 1.0));
/// assert!(!p.auto_exposure_proportional);
/// assert_eq!((p.motion_blur, p.film_grain, p.film_grain_response), (0.0, 0.0, 0.8));
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoPostEx {
    /// `sizeof(PonkoPostEx)` as the caller compiled it.
    pub struct_size: u32,
    /// `PONKO_POST_EX_VERSION` as the caller compiled it.
    pub version: u32,
    /// The base settings (`PonkoPost`).
    pub post: PonkoPost,
    /// Split toning: the tint of the dark parts, blended in with soft light:
    /// grey (0.5, 0.5, 0.5) changes nothing, a brighter or more colorful one
    /// tints more. Alpha is ignored. Default grey.
    pub split_toning_shadows: PonkoColor,
    /// The tint of the bright parts, the same way. Default grey.
    pub split_toning_highlights: PonkoColor,
    /// Where the shadows end and the highlights begin, -1 to 1: above 0 more
    /// of the picture counts as highlights, below 0 as shadows. Default 0.
    pub split_toning_balance: f32,
    /// Depth of field: blur what is out of focus. Default false.
    pub dof_enabled: bool,
    /// How far from the camera, in world units along its view direction,
    /// things are sharp (0 or more). Default 10.
    pub dof_focus_distance: f32,
    /// How far in front of and behind the focus distance things stay fully
    /// sharp, in world units (0 or more). Default 0.
    pub dof_focus_range: f32,
    /// The largest blur: the radius of a blurred spot as a fraction of the
    /// scene's height, 0 to 0.05. Default 0.01.
    pub dof_blur: f32,
    /// Samples per pixel of the 3D frame (multisampling): 2 or 4. Default 4.
    /// `ponko_game_msaa` sets it at startup; this changes it while the game
    /// runs (the 3D targets and pipelines are made again).
    pub msaa: u32,
    /// Version 2. Screen-space reflections keep thin things (rails, cables,
    /// poles) whole without temporal antialiasing: the trace walks a coarse
    /// depth instead of its long steps, for about 0.2 ms more at 2560x1440
    /// on a fast GPU (Rust `Post::ssr_thin_objects`). Default false; the
    /// high and ultra presets turn it on. Only matters where
    /// `post.ssr` is above 0.
    pub ssr_thin_objects: bool,
    /// Version 3. How a `post.render_scale` below 1 is brought up to the
    /// window's size, a `PonkoUpscaler` (Rust `Post::upscaler`): stretched
    /// (`PONKO_UPSCALER_BILINEAR`, the default) or rebuilt over frames from
    /// the jittered frame and its motion (`PONKO_UPSCALER_TEMPORAL`, which
    /// needs `post.anti_aliasing` 3, TAA; otherwise it stretches), or
    /// scaled by Apple's MetalFX spatial scaler
    /// (`PONKO_UPSCALER_METALFX_SPATIAL`, macOS on a supported GPU;
    /// elsewhere it stretches) or temporal scaler
    /// (`PONKO_UPSCALER_METALFX_TEMPORAL`, which antialiases too; elsewhere
    /// the engine's temporal upscaler), or AMD FSR 3.1
    /// (`PONKO_UPSCALER_FSR`, any GPU with compute shaders, antialiasing
    /// too; elsewhere the engine's temporal upscaler). Another value fails with
    /// `PONKO_INVALID_ARGUMENT`.
    pub upscaler: u32,
    /// Version 4. Auto exposure (Rust `Post::auto_exposure`): the
    /// picture's exposure follows its brightness, as eyes adapt, on top of
    /// `post.exposure`. Each frame the lit frame's average brightness is
    /// metered, and the exposure that brings it to middle grey (moved by
    /// the compensation, held between min and max) is approached at the
    /// speeds below. Default false. Off it costs nothing; on, a few small
    /// passes, on every GPU tier.
    pub auto_exposure: bool,
    /// The most it darkens the picture, in stops (0 or below). Default -4.
    pub auto_exposure_min: f32,
    /// The most it brightens the picture, in stops (0 or above, not below
    /// `auto_exposure_min`). Default 4.
    pub auto_exposure_max: f32,
    /// Where it settles, in stops from middle grey (+1: a stop brighter).
    /// Default 0.
    pub auto_exposure_compensation: f32,
    /// How fast the picture brightens, in stops a second (0 or more; 0
    /// holds, `INFINITY` jumps). Default 1.
    pub auto_exposure_brighten_speed: f32,
    /// How fast the picture darkens, in stops a second (0 or more; 0 holds,
    /// `INFINITY` jumps). Default 3.
    pub auto_exposure_darken_speed: f32,
    /// How much more the middle of the picture counts than its edges, 0 to
    /// 1 (1 leaves the corners out). Default 0.5.
    pub auto_exposure_center_weight: f32,
    /// Whether `auto_exposure_mask` is used.
    pub auto_exposure_has_mask: bool,
    /// A metering mask stretched over the picture: its red channel says how
    /// much each part counts (white fully, black not at all).
    pub auto_exposure_mask: PonkoTexture,
    /// Version 5. Screen-space reflections on transparent surfaces too:
    /// glossy water and glass reflect the opaque scene on screen, each pixel
    /// marching its ray in its own shader (Rust `Post::ssr_transparent`).
    /// Default false, in every preset too. Only matters where `post.ssr` is
    /// above 0.
    pub ssr_transparent: bool,
    /// Version 6. How far, in stops, the picture may be from auto
    /// exposure's target before the exposure moves at all: within it the
    /// picture keeps its authored brightness, past it only the excess is
    /// corrected (0 or more). Default 0.
    pub auto_exposure_neutral_band: f32,
    /// Version 6. The share of the excess past the neutral band that auto
    /// exposure corrects, 0 to 1. Default 1.
    pub auto_exposure_correction: f32,
    /// Version 6. Auto exposure eases in: its speeds are stops a second per
    /// stop it still has to go, fast after a big change and slow as it
    /// settles. Default false: a steady speed.
    pub auto_exposure_proportional: bool,
    /// Version 7. Camera motion blur, 0 (the default, off) to 1: the share
    /// of the frame a camera's shutter is open (Rust `Post::motion_blur`;
    /// 0.5 is a typical shutter). One full-screen pass while it is on.
    pub motion_blur: f32,
    /// Version 7. Film grain, animated noise over the picture, 0 (the
    /// default, off) to 1 (Rust `Post::film_grain`).
    pub film_grain: f32,
    /// Version 7. How much less grain the bright parts get, 0 (as much as
    /// the dark ones) to 1 (none on white) (Rust
    /// `Post::film_grain_response`). Default 0.8.
    pub film_grain_response: f32,
}
assert_header!(PonkoPostEx);

/// How a 3D frame drawn below the window's size is brought up to it (the
/// `upscaler` of `PonkoPostEx`, Rust `Upscaler`). Passed as a `uint32_t`.
/// ```
/// assert_eq!(ponko_ffi::PonkoUpscaler::PONKO_UPSCALER_TEMPORAL as u32, 1);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum PonkoUpscaler {
    /// One pass stretches the finished frame, sharpened by `post.sharpen`.
    PONKO_UPSCALER_BILINEAR = 0,
    /// Temporal upscaling on TAA's history and motion vectors.
    PONKO_UPSCALER_TEMPORAL = 1,
    /// Apple's MetalFX spatial scaler (macOS; elsewhere a stretch).
    PONKO_UPSCALER_METALFX_SPATIAL = 2,
    /// Apple's MetalFX temporal scaler (macOS; elsewhere the temporal upscaler).
    PONKO_UPSCALER_METALFX_TEMPORAL = 3,
    /// AMD FSR 3.1's temporal upscaler (compute shaders; elsewhere the temporal upscaler).
    PONKO_UPSCALER_FSR = 4,
    /// NVIDIA DLSS (experimental, feature `dlss`, Vulkan on an RTX GPU; elsewhere FSR).
    PONKO_UPSCALER_DLSS = 5,
}

fn upscaler_to_c(u: Upscaler) -> u32 {
    (match u {
        Upscaler::Temporal => PonkoUpscaler::PONKO_UPSCALER_TEMPORAL,
        Upscaler::MetalFxSpatial => PonkoUpscaler::PONKO_UPSCALER_METALFX_SPATIAL,
        Upscaler::MetalFxTemporal => PonkoUpscaler::PONKO_UPSCALER_METALFX_TEMPORAL,
        Upscaler::Fsr => PonkoUpscaler::PONKO_UPSCALER_FSR,
        Upscaler::Dlss => PonkoUpscaler::PONKO_UPSCALER_DLSS,
        _ => PonkoUpscaler::PONKO_UPSCALER_BILINEAR,
    }) as u32
}

fn upscaler_from_c(u: u32) -> Result<Upscaler, Failure> {
    match u {
        u if u == PonkoUpscaler::PONKO_UPSCALER_BILINEAR as u32 => Ok(Upscaler::Bilinear),
        u if u == PonkoUpscaler::PONKO_UPSCALER_TEMPORAL as u32 => Ok(Upscaler::Temporal),
        u if u == PonkoUpscaler::PONKO_UPSCALER_METALFX_SPATIAL as u32 => Ok(Upscaler::MetalFxSpatial),
        u if u == PonkoUpscaler::PONKO_UPSCALER_METALFX_TEMPORAL as u32 => Ok(Upscaler::MetalFxTemporal),
        u if u == PonkoUpscaler::PONKO_UPSCALER_FSR as u32 => Ok(Upscaler::Fsr),
        u if u == PonkoUpscaler::PONKO_UPSCALER_DLSS as u32 => Ok(Upscaler::Dlss),
        _ => Err(invalid("upscaler is not a PonkoUpscaler")),
    }
}

impl Versioned for PonkoPostEx {
    const NAME: &'static str = "PonkoPostEx";
    const VERSION: u32 = PONKO_POST_EX_VERSION;
    fn len_of(version: u32) -> Option<usize> {
        match version {
            1 => Some(end_of!(Self, msaa: u32)),
            2 => Some(end_of!(Self, ssr_thin_objects: bool)),
            3 => Some(end_of!(Self, upscaler: u32)),
            4 => Some(end_of!(Self, auto_exposure_mask: PonkoTexture)),
            5 => Some(end_of!(Self, ssr_transparent: bool)),
            6 => Some(end_of!(Self, auto_exposure_proportional: bool)),
            7 => Some(end_of!(Self, film_grain_response: f32)),
            _ => None,
        }
    }
}

/// The versioned form of Rust post settings.
fn post_ex_of(p: &Post) -> PonkoPostEx {
    PonkoPostEx {
        struct_size: size_of::<PonkoPostEx>() as u32,
        version: PONKO_POST_EX_VERSION,
        post: post_to_c(p),
        split_toning_shadows: to_c(p.split_toning.shadows),
        split_toning_highlights: to_c(p.split_toning.highlights),
        split_toning_balance: p.split_toning.balance,
        dof_enabled: p.depth_of_field.enabled,
        dof_focus_distance: p.depth_of_field.focus_distance,
        dof_focus_range: p.depth_of_field.focus_range,
        dof_blur: p.depth_of_field.blur,
        msaa: p.msaa,
        ssr_thin_objects: p.ssr_thin_objects,
        upscaler: upscaler_to_c(p.upscaler),
        auto_exposure: p.auto_exposure.enabled,
        auto_exposure_min: p.auto_exposure.min,
        auto_exposure_max: p.auto_exposure.max,
        auto_exposure_compensation: p.auto_exposure.compensation,
        auto_exposure_brighten_speed: p.auto_exposure.brighten_speed,
        auto_exposure_darken_speed: p.auto_exposure.darken_speed,
        auto_exposure_center_weight: p.auto_exposure.center_weight,
        auto_exposure_has_mask: p.auto_exposure.mask.is_some(),
        auto_exposure_mask: p.auto_exposure.mask.map(texture_to_c).unwrap_or(PonkoTexture {
            id: 0,
            width: 0,
            height: 0,
        }),
        ssr_transparent: p.ssr_transparent,
        auto_exposure_neutral_band: p.auto_exposure_response.neutral_band,
        auto_exposure_correction: p.auto_exposure_response.correction,
        auto_exposure_proportional: p.auto_exposure_response.proportional,
        motion_blur: p.motion_blur,
        film_grain: p.film_grain,
        film_grain_response: p.film_grain_response,
    }
}

/// `base` with the settings of `ex` over it, checked: the checks of
/// `ponko_ctx_set_post_ex`, plus the ranges of the fields added since.
fn post_of_ex(base: Post, ex: &PonkoPostEx) -> Result<Post, Failure> {
    let mut post = base;
    post_from_c(&mut post, &ex.post)?;
    let (shadows, highlights): (Color, Color) = (to_c(ex.split_toning_shadows), to_c(ex.split_toning_highlights));
    let tints = [
        shadows.r,
        shadows.g,
        shadows.b,
        highlights.r,
        highlights.g,
        highlights.b,
    ];
    if !tints.iter().all(|v| v.is_finite()) || !(-1.0..=1.0).contains(&ex.split_toning_balance) {
        return Err(invalid(
            "split toning tints must be finite and split_toning_balance -1 to 1",
        ));
    }
    let non_negative = |v: f32| v.is_finite() && v >= 0.0;
    if !non_negative(ex.dof_focus_distance)
        || !non_negative(ex.dof_focus_range)
        || !(0.0..=DepthOfField::MAX_BLUR).contains(&ex.dof_blur)
    {
        return Err(invalid(
            "dof_focus_distance and dof_focus_range can't be negative, dof_blur is 0 to 0.05",
        ));
    }
    if !matches!(ex.msaa, 1 | 2 | 4 | 8) {
        return Err(invalid("msaa takes 1, 2, 4 or 8 samples"));
    }
    let upscaler = upscaler_from_c(ex.upscaler)?;
    let finite = [
        ex.auto_exposure_min,
        ex.auto_exposure_max,
        ex.auto_exposure_compensation,
    ];
    let speed = |v: f32| v >= 0.0; // INFINITY jumps; a NaN fails
    if !finite.iter().all(|v| v.is_finite())
        || ex.auto_exposure_min > ex.auto_exposure_max
        || !speed(ex.auto_exposure_brighten_speed)
        || !speed(ex.auto_exposure_darken_speed)
        || !(0.0..=1.0).contains(&ex.auto_exposure_center_weight)
    {
        return Err(invalid(
            "auto_exposure_min and auto_exposure_max must be finite with min not above max, \
             auto_exposure_compensation finite, the speeds 0 or more and auto_exposure_center_weight 0 to 1",
        ));
    }
    post.auto_exposure = AutoExposure {
        enabled: ex.auto_exposure,
        min: ex.auto_exposure_min,
        max: ex.auto_exposure_max,
        compensation: ex.auto_exposure_compensation,
        brighten_speed: ex.auto_exposure_brighten_speed,
        darken_speed: ex.auto_exposure_darken_speed,
        center_weight: ex.auto_exposure_center_weight,
        mask: ex.auto_exposure_has_mask.then(|| texture_from_c(ex.auto_exposure_mask)),
    };
    if ex.version >= 6 {
        if !non_negative(ex.auto_exposure_neutral_band) || !(0.0..=1.0).contains(&ex.auto_exposure_correction) {
            return Err(invalid(
                "auto_exposure_neutral_band must be finite and non-negative and auto_exposure_correction 0 to 1",
            ));
        }
        post.auto_exposure_response.neutral_band = ex.auto_exposure_neutral_band;
        post.auto_exposure_response.correction = ex.auto_exposure_correction;
        post.auto_exposure_response.proportional = ex.auto_exposure_proportional;
    }
    let share = |v: f32| (0.0..=1.0).contains(&v);
    if !share(ex.motion_blur) || !share(ex.film_grain) || !share(ex.film_grain_response) {
        return Err(invalid(
            "motion_blur, film_grain and film_grain_response must be 0 to 1",
        ));
    }
    post.motion_blur = ex.motion_blur;
    post.film_grain = ex.film_grain;
    post.film_grain_response = ex.film_grain_response;
    post.split_toning = SplitToning {
        shadows,
        highlights,
        balance: ex.split_toning_balance,
    };
    post.depth_of_field = DepthOfField {
        enabled: ex.dof_enabled,
        focus_distance: ex.dof_focus_distance,
        focus_range: ex.dof_focus_range,
        blur: ex.dof_blur,
    };
    post.msaa = ex.msaa;
    post.ssr_thin_objects = ex.ssr_thin_objects;
    post.upscaler = upscaler;
    post.ssr_transparent = ex.ssr_transparent;
    Ok(post)
}

/// Fills the fields of `post`'s version with the engine's default settings
/// (what a new game starts with). `struct_size` and `version` must be set
/// first.
/// # Safety
/// `post` null or a writable descriptor with its header set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_post_ex_defaults(post: *mut PonkoPostEx) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { write_desc(post, &post_ex_of(&Post::default())) })
}

/// Reads the 3D post-processing settings into the fields of `out_post`'s
/// version (set its `struct_size` and `version` first).
/// # Safety
/// `ctx` null or live; `out_post` null or a writable descriptor with its
/// header set.
/// ```
/// let s = unsafe { ponko_ffi::ponko_ctx_post_ex(std::ptr::null_mut(), std::ptr::null_mut()) };
/// assert_eq!(s, ponko_ffi::PonkoStatus::PONKO_INVALID_ARGUMENT);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_post_ex(ctx: *mut PonkoCtx, out_post: *mut PonkoPostEx) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { ctx_access(ctx, |c| write_desc(out_post, &post_ex_of(&c.scene3d.post))) })
}

/// Changes the 3D post-processing settings from their versioned form.
/// `tonemap` must be 0 to 4; bloom, its threshold, contrast and saturation
/// can't be negative; `render_scale` is 0.25 to 2 and `sharpen` 0 to 1;
/// `contact_shadows` can't be negative; `ssr` is 0 to 1 and
/// `ssr_max_distance` above zero; `chromatic_aberration` is 0 to 1,
/// `lens_distortion` -1 to 1 and `lens_scale` above zero. The split toning
/// tints must be finite and its balance -1 to 1, `dof_focus_distance` and `dof_focus_range` not negative,
/// `dof_blur` 0 to 0.05, `msaa` 2 or 4, `upscaler` a `PonkoUpscaler`, and
/// auto exposure's min finite and not above its max, its compensation
/// finite, its speeds 0 or more, its center weight and correction 0 to 1,
/// its neutral band finite and non-negative, and `motion_blur`, `film_grain`
/// and `film_grain_response` 0 to 1. Fields newer than the
/// caller's version keep their current values. Nothing changes when it fails.
/// # Safety
/// `ctx` null or live; `post` null or a readable descriptor.
/// ```
/// let s = unsafe { ponko_ffi::ponko_ctx_set_post_ex(std::ptr::null_mut(), std::ptr::null()) };
/// assert_eq!(s, ponko_ffi::PonkoStatus::PONKO_INVALID_ARGUMENT);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_post_ex(ctx: *mut PonkoCtx, post: *const PonkoPostEx) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            // Fields past the caller's version keep the current values.
            let read = read_desc(post, post_ex_of(&c.scene3d.post))?;
            c.scene3d.post = post_of_ex(c.scene3d.post, &read)?;
            Ok(())
        })
    })
}

/// The settings `t` of the way from `a` to `b` (Rust `Post::lerp`): `a` at
/// 0, `b` at 1, `t` clamped to 0 to 1 (a NaN counts as 0). Amounts and
/// colors blend; an effect on at one end and off at the other fades its
/// strength to nothing at the end where it's off; choices that can't mix
/// (the tone map, the lookup table, antialiasing, the sample count, the
/// render scale, the upscaler, ambient occlusion's quality) switch halfway. Both inputs are
/// checked like `ponko_ctx_set_post_ex`'s. The result is written to
/// `out_post` (set its `struct_size` and `version` first), which may be `a`
/// or `b`.
/// # Safety
/// `a` and `b` null or readable descriptors; `out_post` null or a writable
/// descriptor with its header set.
/// ```
/// let s = unsafe { ponko_ffi::ponko_post_ex_lerp(std::ptr::null(), std::ptr::null(), 0.5, std::ptr::null_mut()) };
/// assert_eq!(s, ponko_ffi::PonkoStatus::PONKO_INVALID_ARGUMENT);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_post_ex_lerp(
    a: *const PonkoPostEx,
    b: *const PonkoPostEx,
    t: f32,
    out_post: *mut PonkoPostEx,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let defaults = post_ex_of(&Post::default());
        let (from, to) = (read_desc(a, defaults)?, read_desc(b, defaults)?);
        let (from, to) = (post_of_ex(Post::default(), &from)?, post_of_ex(Post::default(), &to)?);
        write_desc(out_post, &post_ex_of(&from.lerp(&to, t)))
    })
}

/// A box in the world with post settings of its own (Rust `PostVolume`): the
/// camera inside it sees them, and over `blend_distance` outside it they fade
/// back into what is around it. A plain box that points at its settings;
/// nothing keeps the pointer past the call.
/// ```
/// let v = ponko_ffi::PonkoPostVolume {
///     min: Default::default(),
///     max: Default::default(),
///     blend_distance: 2.0,
///     post: std::ptr::null(),
/// };
/// assert_eq!(v.blend_distance, 2.0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoPostVolume {
    /// The box's corner with the smallest coordinates.
    pub min: PonkoVec3,
    /// The box's corner with the largest coordinates.
    pub max: PonkoVec3,
    /// How far outside the box, in world units, its settings fade out,
    /// smoothly (0 or more). 0 switches at the box's faces.
    pub blend_distance: f32,
    /// The settings inside the box; not null.
    pub post: *const PonkoPostEx,
}

/// `base` with `count` volumes blended over it by where `at` (the camera's
/// position) is, in order: where volumes overlap, the later one wins (Rust
/// `PostVolume::blend`). The result is written to `out_post` (set its
/// `struct_size` and `version` first); give it to `ponko_ctx_set_post_ex`
/// every frame after the camera moved. A volume's `min` must not pass its
/// `max`, and its `blend_distance` is 0 or more; every setting is checked
/// like `ponko_ctx_set_post_ex`'s.
/// # Safety
/// `base` null or a readable descriptor; `volumes` holds `count` values (may
/// be null when 0), each pointing at a readable descriptor; `out_post` null or
/// a writable descriptor with its header set.
/// ```
/// let at = ponko_ffi::PonkoVec3::default();
/// let s = unsafe { ponko_ffi::ponko_post_blend_volumes(std::ptr::null(), std::ptr::null(), 0, at, std::ptr::null_mut()) };
/// assert_eq!(s, ponko_ffi::PonkoStatus::PONKO_INVALID_ARGUMENT);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_post_blend_volumes(
    base: *const PonkoPostEx,
    volumes: *const PonkoPostVolume,
    count: usize,
    at: PonkoVec3,
    out_post: *mut PonkoPostEx,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let defaults = post_ex_of(&Post::default());
        let base = post_of_ex(Post::default(), &read_desc(base, defaults)?)?;
        if volumes.is_null() && count > 0 {
            return Err(invalid("volumes is null"));
        }
        let given = if count == 0 {
            &[][..]
        } else {
            std::slice::from_raw_parts(volumes, count)
        };
        let at: Vec3 = to_c(at);
        if !at.is_finite() {
            return Err(invalid("at must be finite"));
        }
        let mut list = Vec::with_capacity(count);
        for v in given {
            let (min, max): (Vec3, Vec3) = (to_c(v.min), to_c(v.max));
            if !(min.is_finite() && max.is_finite() && min.cmple(max).all()) {
                return Err(invalid("a post volume needs finite corners with min not past max"));
            }
            if !(v.blend_distance.is_finite() && v.blend_distance >= 0.0) {
                return Err(invalid("a post volume's blend_distance must be 0 or more"));
            }
            list.push(PostVolume {
                min,
                max,
                blend_distance: v.blend_distance,
                post: post_of_ex(Post::default(), &read_desc(v.post, defaults)?)?,
            });
        }
        write_desc(out_post, &post_ex_of(&PostVolume::blend(&base, &list, at)))
    })
}

// ---- particles --------------------------------------------------------------

/// The version of `PonkoParticleSettings3DEx` this header describes.
pub const PONKO_PARTICLE_SETTINGS3D_EX_VERSION: u32 = 2;

/// A 3D emitter's settings, in a layout that can grow (Rust
/// `ParticleSettings3D`): `PonkoParticleSettings3D` plus the fields added
/// since. Set `struct_size` and `version`, then
/// `ponko_particle_settings3d_ex_defaults`, and give it to an entity with
/// `ponko_ctx_set_particle_emitter3d_ex`. The key pointers inside `settings`
/// are only read during that call.
///
/// Version 1: `settings`, `softness`. Version 2 adds the start direction
/// (`direction`, `direction_axis`) and the turbulence (`turbulence_strength`,
/// `turbulence_frequency`, `turbulence_scroll`).
/// ```
/// use ponko_ffi::*;
/// let mut s: PonkoParticleSettings3DEx = unsafe { std::mem::zeroed() };
/// (s.struct_size, s.version) = (size_of::<PonkoParticleSettings3DEx>() as u32, PONKO_PARTICLE_SETTINGS3D_EX_VERSION);
/// assert_eq!(unsafe { ponko_particle_settings3d_ex_defaults(&mut s) }, PonkoStatus::PONKO_OK);
/// assert_eq!((s.settings.max_particles, s.softness), (1024, 0.0));
/// assert_eq!((s.direction, s.turbulence_strength, s.turbulence_frequency), (0, 0.0, 1.0));
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoParticleSettings3DEx {
    /// `sizeof(PonkoParticleSettings3DEx)` as the caller compiled it.
    pub struct_size: u32,
    /// `PONKO_PARTICLE_SETTINGS3D_EX_VERSION` as the caller compiled it.
    pub version: u32,
    /// The base settings (`PonkoParticleSettings3D`).
    pub settings: PonkoParticleSettings3D,
    /// Soft particles: over this many world units in front of the scene
    /// behind them, particles fade out, so smoke meets a wall or the ground
    /// without a hard edge (0 or more). Default 0: off, drawn hard. It reads
    /// the scene's depth, which costs a copy of the frame. Target cameras
    /// draw particles without it.
    pub softness: f32,
    /// Version 2. Which way particles start, apart from where: a
    /// `PonkoParticleDirection3D` (Rust `ParticleSettings3D::direction`).
    /// Default `PONKO_PARTICLE_DIRECTION_SHAPE`, the shape's own. Another
    /// value fails with `PONKO_INVALID_ARGUMENT`.
    pub direction: u32,
    /// Version 2. The axis of `PONKO_PARTICLE_DIRECTION_AXIS`: finite, not
    /// zero, any length (it is normalized). Default (0, 1, 0). Ignored for
    /// the other directions.
    pub direction_axis: PonkoVec3,
    /// Version 2. Turbulence (Rust `ParticleSettings3D::turbulence`): the
    /// fastest the noise moves a particle, in units per second along each
    /// axis. Default 0: off. Finite, not negative.
    pub turbulence_strength: f32,
    /// Version 2. How finely the turbulence varies, in features per world
    /// unit (1: over about a unit). Default 1. Finite, not negative.
    pub turbulence_frequency: f32,
    /// Version 2. How fast the turbulence pattern drifts, in world units per
    /// second. Default (0, 0, 0). Finite.
    pub turbulence_scroll: PonkoVec3,
}
assert_header!(PonkoParticleSettings3DEx);

/// Which way particles start (`PonkoParticleSettings3DEx::direction`, Rust
/// `ParticleDirection`). Passed as a `uint32_t`.
/// ```
/// assert_eq!(ponko_ffi::PonkoParticleDirection3D::PONKO_PARTICLE_DIRECTION_RANDOM as u32, 2);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum PonkoParticleDirection3D {
    /// The shape's own direction (the default): +Y for a point or box,
    /// outward for a sphere, inside the cone for a cone.
    PONKO_PARTICLE_DIRECTION_SHAPE = 0,
    /// Every particle along `direction_axis`.
    PONKO_PARTICLE_DIRECTION_AXIS = 1,
    /// Any direction, every one equally likely.
    PONKO_PARTICLE_DIRECTION_RANDOM = 2,
    /// Away from the entity's origin through the spawn point (the shape's
    /// direction for a particle that spawns at the origin).
    PONKO_PARTICLE_DIRECTION_OUTWARD = 3,
}

impl Versioned for PonkoParticleSettings3DEx {
    const NAME: &'static str = "PonkoParticleSettings3DEx";
    const VERSION: u32 = PONKO_PARTICLE_SETTINGS3D_EX_VERSION;
    fn len_of(version: u32) -> Option<usize> {
        match version {
            1 => Some(end_of!(Self, softness: f32)),
            2 => Some(end_of!(Self, turbulence_scroll: PonkoVec3)),
            _ => None,
        }
    }
}

fn particles_defaults() -> PonkoParticleSettings3DEx {
    PonkoParticleSettings3DEx {
        struct_size: size_of::<PonkoParticleSettings3DEx>() as u32,
        version: PONKO_PARTICLE_SETTINGS3D_EX_VERSION,
        settings: crate::ponko_particle_settings3d_default(),
        softness: 0.0,
        direction: PonkoParticleDirection3D::PONKO_PARTICLE_DIRECTION_SHAPE as u32,
        direction_axis: PonkoVec3 { x: 0.0, y: 1.0, z: 0.0 },
        turbulence_strength: 0.0,
        turbulence_frequency: 1.0,
        turbulence_scroll: PonkoVec3 { x: 0.0, y: 0.0, z: 0.0 },
    }
}

/// Fills the fields of `settings`' version with the default emitter (as
/// `ponko_particle_settings3d_default`, soft particles off, the shape's own
/// direction, no turbulence). `struct_size` and `version` must be set first.
/// # Safety
/// `settings` null or a writable descriptor with its header set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_particle_settings3d_ex_defaults(
    settings: *mut PonkoParticleSettings3DEx,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { write_desc(settings, &particles_defaults()) })
}

/// Gives `entity` (which needs a 3D transform to draw) a new particle
/// emitter from versioned settings, replacing any it had along with its
/// living particles. `softness` is 0 or more; version 2 adds the start
/// direction and the turbulence. A caller of version 1 gets the shape's direction and no
/// turbulence.
/// # Safety
/// `ctx` null or live; `settings` null or a readable descriptor, its key
/// pointers as documented.
/// ```
/// let s = unsafe { ponko_ffi::ponko_ctx_set_particle_emitter3d_ex(std::ptr::null_mut(), 0, std::ptr::null()) };
/// assert_eq!(s, ponko_ffi::PonkoStatus::PONKO_INVALID_ARGUMENT);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_particle_emitter3d_ex(
    ctx: *mut PonkoCtx,
    entity_bits: u64,
    settings: *const PonkoParticleSettings3DEx,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let e = entity(c, entity_bits)?;
            c.world
                .insert(e, ponko::d3::ParticleEmitter::new(particles_from_c(settings)?));
            Ok(())
        })
    })
}

/// The 3D emitter's settings, checked.
///
/// # Safety
/// As `ponko_ctx_set_particle_emitter3d_ex`.
unsafe fn particles_from_c(settings: *const PonkoParticleSettings3DEx) -> Result<ponko::d3::ParticleSettings, Failure> {
    // SAFETY: caller contract.
    let d = unsafe { read_desc(settings, particles_defaults())? };
    if !(d.softness.is_finite() && d.softness >= 0.0) {
        return Err(invalid("particle softness must be 0 or more"));
    }
    let direction = match d.direction {
        0 => ponko::d3::ParticleDirection::Shape,
        1 => {
            let axis: Vec3 = to_c(d.direction_axis);
            if !(axis.is_finite() && axis != Vec3::ZERO) {
                return Err(invalid("particle direction axis must be finite and not zero"));
            }
            ponko::d3::ParticleDirection::Axis(axis)
        }
        2 => ponko::d3::ParticleDirection::Random,
        3 => ponko::d3::ParticleDirection::Outward,
        _ => return Err(invalid("particle direction is not a PonkoParticleDirection3D")),
    };
    let scroll: Vec3 = to_c(d.turbulence_scroll);
    let (strength, frequency) = (d.turbulence_strength, d.turbulence_frequency);
    if !(strength.is_finite() && strength >= 0.0 && frequency.is_finite() && frequency >= 0.0 && scroll.is_finite()) {
        return Err(invalid(
            "particle turbulence must be finite, with strength and frequency not negative",
        ));
    }
    // SAFETY: caller contract.
    let s = unsafe { settings_from_c(&d.settings)? };
    Ok(s.with_softness(d.softness)
        .with_direction(direction)
        .with_turbulence(ponko::d3::ParticleTurbulence::new(strength, frequency).with_scroll(scroll)))
}

/// Plays a 3D particle effect once at `at`; its entity goes away by itself
/// (Rust `Ctx::play_effect`). Settings that loop play for one `duration`.
/// `facing`, if not null, is where the effect's +Y points, such as a wall's
/// normal. `attached_to`, if not null, is an entity the effect follows, with
/// `at` in its space. `out_entity`, if not null, gets the effect's entity.
/// # Safety
/// `ctx` null or live; `settings` as for
/// `ponko_ctx_set_particle_emitter3d_ex`; the other pointers null or valid.
/// ```
/// use std::ptr::{null, null_mut};
/// let at = ponko_ffi::PonkoTransform3D::default();
/// let s = unsafe { ponko_ffi::ponko_ctx_play_effect3d(null_mut(), null(), at, null(), null(), null_mut()) };
/// assert_eq!(s, ponko_ffi::PonkoStatus::PONKO_INVALID_ARGUMENT);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_play_effect3d(
    ctx: *mut PonkoCtx,
    settings: *const PonkoParticleSettings3DEx,
    at: crate::PonkoTransform3D,
    facing: *const PonkoVec3,
    attached_to: *const u64,
    out_entity: *mut u64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let s = particles_from_c(settings)?;
            let to = attached_to.as_ref().map(|&bits| entity(c, bits)).transpose()?;
            let mut effect = c.play_effect(&s, crate::three::transform_from_c(at));
            if let Some(&direction) = facing.as_ref() {
                effect = effect.facing(to_c::<_, Vec3>(direction));
            }
            if let Some(to) = to {
                effect = effect.attached_to(to);
            }
            if let Some(out) = out_entity.as_mut() {
                *out = effect.entity().to_bits();
            }
            Ok(())
        })
    })
}

// ---- cameras ----------------------------------------------------------------

/// Whether a camera draws `ctx.debug`'s 3D lines and labels (the
/// `debug_draw` of `PonkoCamera3DEx` and `PonkoTargetCameraEx`, Rust
/// `Camera::debug_draw`). Passed as a `uint32_t`: another value fails with
/// `PONKO_INVALID_ARGUMENT`.
/// ```
/// assert_eq!(ponko_ffi::PonkoDebugDraw::PONKO_DEBUG_DRAW_DEFAULT as u32, 0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum PonkoDebugDraw {
    /// What cameras drew before the flag: the window's camera draws them, a
    /// target camera while it draws particles.
    PONKO_DEBUG_DRAW_DEFAULT,
    /// Always (on the default layer).
    PONKO_DEBUG_DRAW_ON,
    /// Never.
    PONKO_DEBUG_DRAW_OFF,
}

fn debug_draw_to_c(d: Option<bool>) -> u32 {
    (match d {
        None => PonkoDebugDraw::PONKO_DEBUG_DRAW_DEFAULT,
        Some(true) => PonkoDebugDraw::PONKO_DEBUG_DRAW_ON,
        Some(false) => PonkoDebugDraw::PONKO_DEBUG_DRAW_OFF,
    }) as u32
}

fn debug_draw_from_c(d: u32) -> Result<Option<bool>, Failure> {
    match d {
        d if d == PonkoDebugDraw::PONKO_DEBUG_DRAW_DEFAULT as u32 => Ok(None),
        d if d == PonkoDebugDraw::PONKO_DEBUG_DRAW_ON as u32 => Ok(Some(true)),
        d if d == PonkoDebugDraw::PONKO_DEBUG_DRAW_OFF as u32 => Ok(Some(false)),
        _ => Err(invalid("debug_draw is not a PonkoDebugDraw")),
    }
}

/// The version of `PonkoCamera3DEx` this header describes.
pub const PONKO_CAMERA3D_EX_VERSION: u32 = 2;

/// The 3D camera, in a layout that can grow (Rust `ctx.scene3d.camera`):
/// `PonkoCamera3D` plus the fields added since. Read it with
/// `ponko_ctx_camera3d_ex` (set `struct_size` and `version` first), change
/// it, and give it back with `ponko_ctx_set_camera3d_ex`.
///
/// Version 1: `camera`, `occlusion_culling`, `particles`. Version 2:
/// `debug_draw`.
/// ```
/// use ponko_ffi::*;
/// let c = PonkoCamera3D { position: Default::default(), rotation: ponko_quat_identity(), fov_y: 1.0, near: 0.1, far: 100.0 };
/// let mut e: PonkoCamera3DEx = unsafe { std::mem::zeroed() };
/// (e.struct_size, e.version) = (size_of::<PonkoCamera3DEx>() as u32, PONKO_CAMERA3D_EX_VERSION);
/// assert_eq!(unsafe { ponko_camera3d_ex_from(&c, &mut e) }, PonkoStatus::PONKO_OK);
/// assert_eq!((e.camera.far, e.occlusion_culling, e.particles), (100.0, false, true));
/// assert_eq!(e.debug_draw, PonkoDebugDraw::PONKO_DEBUG_DRAW_DEFAULT as u32);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoCamera3DEx {
    /// `sizeof(PonkoCamera3DEx)` as the caller compiled it.
    pub struct_size: u32,
    /// `PONKO_CAMERA3D_EX_VERSION` as the caller compiled it.
    pub version: u32,
    /// The base camera (`PonkoCamera3D`).
    pub camera: PonkoCamera3D,
    /// Skip models hidden behind what was drawn a frame or two before (as
    /// `ponko_ctx_set_occlusion_culling`). Default false.
    pub occlusion_culling: bool,
    /// Draw particles, trails and lines. Default true. Off for a camera that
    /// should show the scene without them.
    pub particles: bool,
    /// Whether it draws `ctx.debug`'s 3D lines and labels, a
    /// `PonkoDebugDraw`. Default `PONKO_DEBUG_DRAW_DEFAULT` (drawn).
    pub debug_draw: u32,
}
assert_header!(PonkoCamera3DEx);

impl Versioned for PonkoCamera3DEx {
    const NAME: &'static str = "PonkoCamera3DEx";
    const VERSION: u32 = PONKO_CAMERA3D_EX_VERSION;
    fn len_of(version: u32) -> Option<usize> {
        match version {
            1 => Some(end_of!(Self, particles: bool)),
            2 => Some(end_of!(Self, debug_draw: u32)),
            _ => None,
        }
    }
}

fn camera_ex_of(c: &ponko::d3::Camera) -> PonkoCamera3DEx {
    PonkoCamera3DEx {
        struct_size: size_of::<PonkoCamera3DEx>() as u32,
        version: PONKO_CAMERA3D_EX_VERSION,
        camera: camera_to_c(c),
        occlusion_culling: c.occlusion_culling,
        particles: c.particles,
        debug_draw: debug_draw_to_c(c.debug_draw),
    }
}

/// Fills the fields of `out_camera`'s version from a plain camera, with the
/// defaults for the rest (no occlusion culling, particles drawn, debug
/// drawing `PONKO_DEBUG_DRAW_DEFAULT`).
/// `struct_size` and `version` must be set first.
/// # Safety
/// `camera` null or readable; `out_camera` null or a writable descriptor with
/// its header set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_camera3d_ex_from(
    camera: *const PonkoCamera3D,
    out_camera: *mut PonkoCamera3DEx,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let camera = camera.as_ref().ok_or_else(|| invalid("camera is null"))?;
        let value = PonkoCamera3DEx {
            struct_size: size_of::<PonkoCamera3DEx>() as u32,
            version: PONKO_CAMERA3D_EX_VERSION,
            camera: *camera,
            occlusion_culling: false,
            particles: true,
            debug_draw: debug_draw_to_c(None),
        };
        write_desc(out_camera, &value)
    })
}

/// Reads the 3D camera into the fields of `out_camera`'s version (set its
/// `struct_size` and `version` first).
/// # Safety
/// `ctx` null or live; `out_camera` null or a writable descriptor with its
/// header set.
/// ```
/// let s = unsafe { ponko_ffi::ponko_ctx_camera3d_ex(std::ptr::null_mut(), std::ptr::null_mut()) };
/// assert_eq!(s, ponko_ffi::PonkoStatus::PONKO_INVALID_ARGUMENT);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_camera3d_ex(ctx: *mut PonkoCtx, out_camera: *mut PonkoCamera3DEx) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { ctx_access(ctx, |c| write_desc(out_camera, &camera_ex_of(&c.scene3d.camera))) })
}

/// Changes the 3D camera from its versioned form: `fov_y` must be between 0
/// and pi, and `0 < near_plane < far_plane`. Fields newer than the caller's version keep
/// their current values. Nothing changes when it fails.
/// # Safety
/// `ctx` null or live; `camera` null or a readable descriptor.
/// ```
/// let s = unsafe { ponko_ffi::ponko_ctx_set_camera3d_ex(std::ptr::null_mut(), std::ptr::null()) };
/// assert_eq!(s, ponko_ffi::PonkoStatus::PONKO_INVALID_ARGUMENT);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_camera3d_ex(ctx: *mut PonkoCtx, camera: *const PonkoCamera3DEx) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let read = read_desc(camera, camera_ex_of(&c.scene3d.camera))?;
            let mut next = camera_from_c(c.scene3d.camera, &read.camera)?;
            next.occlusion_culling = read.occlusion_culling;
            next.particles = read.particles;
            next.debug_draw = debug_draw_from_c(read.debug_draw)?;
            c.scene3d.camera = next;
            Ok(())
        })
    })
}

/// The version of `PonkoTargetCameraEx` this header describes.
pub const PONKO_TARGET_CAMERA_EX_VERSION: u32 = 3;

/// A camera drawing the 3D world into a render target each frame, in a
/// layout that can grow (Rust `TargetCamera`): `PonkoTargetCamera` plus the
/// fields added since. Make one from a plain camera (for example the
/// result of `ponko_ctx_reflection_camera`) with `ponko_target_camera_ex_from`,
/// change `particles` for a camera that shouldn't show particles and
/// `debug_draw` for one that should show `ctx.debug`'s drawing or not
/// whatever `particles` says, and give the list to
/// `ponko_ctx_set_target_cameras_ex`.
///
/// Version 1: `target_camera`, `particles`. Version 2: `debug_draw`.
/// Version 3: `has_cull_box`, `cull_box_min`, `cull_box_max`, `has_clear`,
/// `clear`. Its screen effects are set apart, with
/// `ponko_ctx_set_target_camera_effects`.
/// ```
/// use ponko_ffi::*;
/// let t = PonkoTargetCamera {
///     camera: PonkoCamera3D { position: Default::default(), rotation: ponko_quat_identity(), fov_y: 1.0, near: 0.1, far: 100.0 },
///     target: PonkoTexture { id: 0, width: 64, height: 64 },
///     has_clip_plane: false,
///     clip_plane: [0.0; 4],
/// };
/// let mut e: PonkoTargetCameraEx = unsafe { std::mem::zeroed() };
/// (e.struct_size, e.version) = (size_of::<PonkoTargetCameraEx>() as u32, PONKO_TARGET_CAMERA_EX_VERSION);
/// assert_eq!(unsafe { ponko_target_camera_ex_from(&t, &mut e) }, PonkoStatus::PONKO_OK);
/// assert!(e.particles);
/// assert_eq!(e.debug_draw, PonkoDebugDraw::PONKO_DEBUG_DRAW_DEFAULT as u32);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoTargetCameraEx {
    /// `sizeof(PonkoTargetCameraEx)` as the caller compiled it.
    pub struct_size: u32,
    /// `PONKO_TARGET_CAMERA_EX_VERSION` as the caller compiled it.
    pub version: u32,
    /// The base camera (`PonkoTargetCamera`).
    pub target_camera: PonkoTargetCamera,
    /// Draw particles, trails and lines. Default true. Off for a monitor that
    /// should show the room but not the smoke.
    pub particles: bool,
    /// Whether it draws `ctx.debug`'s 3D lines and labels, a
    /// `PonkoDebugDraw`. Default `PONKO_DEBUG_DRAW_DEFAULT`: while it draws
    /// particles (a version 1 caller gets that too).
    pub debug_draw: u32,
    /// Only models reaching into the world box from `cull_box_min` to
    /// `cull_box_max` are drawn (Rust `TargetCamera::cull_box`). Default
    /// false: everything in view.
    pub has_cull_box: bool,
    /// One corner of the culling box (either order; version 3).
    pub cull_box_min: PonkoVec3,
    /// The opposite corner (version 3).
    pub cull_box_max: PonkoVec3,
    /// Clear to `clear` (alpha too) instead of the main view's clear colour
    /// and sky (Rust `TargetCamera::clear`). Default false.
    pub has_clear: bool,
    /// The background, as Rust `Color` (version 3).
    pub clear: PonkoColor,
}
assert_header!(PonkoTargetCameraEx);

impl Versioned for PonkoTargetCameraEx {
    const NAME: &'static str = "PonkoTargetCameraEx";
    const VERSION: u32 = PONKO_TARGET_CAMERA_EX_VERSION;
    fn len_of(version: u32) -> Option<usize> {
        match version {
            1 => Some(end_of!(Self, particles: bool)),
            2 => Some(end_of!(Self, debug_draw: u32)),
            3 => Some(end_of!(Self, clear: PonkoColor)),
            _ => None,
        }
    }
}

/// A descriptor holding `target_camera`, with every later field at its
/// default: particles drawn, debug drawing `PONKO_DEBUG_DRAW_DEFAULT`, no
/// culling box, the main view's background.
fn target_ex_defaults(target_camera: PonkoTargetCamera) -> PonkoTargetCameraEx {
    PonkoTargetCameraEx {
        struct_size: size_of::<PonkoTargetCameraEx>() as u32,
        version: PONKO_TARGET_CAMERA_EX_VERSION,
        target_camera,
        particles: true,
        debug_draw: debug_draw_to_c(None),
        has_cull_box: false,
        cull_box_min: PonkoVec3::default(),
        cull_box_max: PonkoVec3::default(),
        has_clear: false,
        clear: to_c(Color::TRANSPARENT),
    }
}

fn target_ex_of(t: &ponko::render::TargetCamera) -> PonkoTargetCameraEx {
    PonkoTargetCameraEx {
        struct_size: size_of::<PonkoTargetCameraEx>() as u32,
        version: PONKO_TARGET_CAMERA_EX_VERSION,
        target_camera: target_camera_to_c(t),
        particles: t.camera.particles,
        debug_draw: debug_draw_to_c(t.camera.debug_draw),
        has_cull_box: t.cull_box.is_some(),
        cull_box_min: t.cull_box.map(|(min, _)| to_c(min)).unwrap_or_default(),
        cull_box_max: t.cull_box.map(|(_, max)| to_c(max)).unwrap_or_default(),
        has_clear: t.clear.is_some(),
        clear: to_c(t.clear.unwrap_or(Color::TRANSPARENT)),
    }
}

/// Fills the fields of `out_camera`'s version from a plain target camera,
/// with the defaults for the rest (particles drawn, debug drawing
/// `PONKO_DEBUG_DRAW_DEFAULT`). `struct_size` and `version` must be set first.
/// # Safety
/// `camera` null or readable; `out_camera` null or a writable descriptor with
/// its header set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_target_camera_ex_from(
    camera: *const PonkoTargetCamera,
    out_camera: *mut PonkoTargetCameraEx,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let camera = camera.as_ref().ok_or_else(|| invalid("camera is null"))?;
        write_desc(out_camera, &target_ex_defaults(*camera))
    })
}

/// Replaces the target cameras drawn each frame with `count` of them, from
/// their versioned forms (Rust `ctx.scene3d.passes.target_cameras`); 0
/// draws none. Each target must come from `ponko_ctx_create_render_target`.
/// A camera drawing into the same target as the one it replaces (at the same
/// index) keeps that one's screen effects
/// (`ponko_ctx_set_target_camera_effects`). `cameras` is an array of `count` pointers, so
/// each descriptor can be of its own version. Nothing changes when it fails.
/// # Safety
/// `ctx` null or live; `cameras` holds `count` pointers (may be null when 0),
/// each to a readable descriptor.
/// ```
/// let s = unsafe { ponko_ffi::ponko_ctx_set_target_cameras_ex(std::ptr::null_mut(), std::ptr::null(), 0) };
/// assert_eq!(s, ponko_ffi::PonkoStatus::PONKO_INVALID_ARGUMENT);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_target_cameras_ex(
    ctx: *mut PonkoCtx,
    cameras: *const *const PonkoTargetCameraEx,
    count: usize,
) -> PonkoStatus {
    let mut list = Vec::with_capacity(count);
    let mut particles = Vec::with_capacity(count);
    // SAFETY: forwarded caller contract.
    let status = boundary(|| unsafe {
        if cameras.is_null() && count > 0 {
            return Err(invalid("cameras is null"));
        }
        let given = if count == 0 {
            &[][..]
        } else {
            std::slice::from_raw_parts(cameras, count)
        };
        // Fields past a caller's version keep their defaults.
        // SAFETY: plain data, all-zero valid.
        let defaults = target_ex_defaults(std::mem::zeroed());
        for &camera in given {
            let d = read_desc(camera, defaults)?;
            list.push(d.target_camera);
            let (min, max): (Vec3, Vec3) = (to_c(d.cull_box_min), to_c(d.cull_box_max));
            if d.has_cull_box && !(min.is_finite() && max.is_finite()) {
                return Err(invalid("the culling box needs finite corners"));
            }
            let cull_box = d.has_cull_box.then(|| (min.min(max), min.max(max)));
            let clear: Option<Color> = d.has_clear.then(|| to_c(d.clear));
            particles.push((d.particles, debug_draw_from_c(d.debug_draw)?, cull_box, clear));
        }
        Ok(())
    });
    if status != PonkoStatus::PONKO_OK {
        return status;
    }
    // SAFETY: forwarded caller contract; `list` is a local.
    let status = unsafe { set_target_cameras(ctx, list.as_ptr(), list.len()) };
    if status != PonkoStatus::PONKO_OK {
        return status;
    }
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            for (t, &(on, debug_draw, cull_box, clear)) in c.scene3d.passes.target_cameras.iter_mut().zip(&particles) {
                t.camera.particles = on;
                t.camera.debug_draw = debug_draw;
                t.cull_box = cull_box;
                t.clear = clear;
            }
            Ok(())
        })
    })
}

/// Reads target camera number `index` (counting from 0, up to the count
/// `ponko_ctx_target_cameras` gives) into the fields of `out_camera`'s
/// version (set its `struct_size` and `version` first).
/// # Safety
/// `ctx` null or live; `out_camera` null or a writable descriptor with its
/// header set.
/// ```
/// let s = unsafe { ponko_ffi::ponko_ctx_target_camera_ex(std::ptr::null_mut(), 0, std::ptr::null_mut()) };
/// assert_eq!(s, ponko_ffi::PonkoStatus::PONKO_INVALID_ARGUMENT);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_target_camera_ex(
    ctx: *mut PonkoCtx,
    index: usize,
    out_camera: *mut PonkoTargetCameraEx,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let t = c
                .scene3d
                .passes
                .target_cameras
                .get(index)
                .ok_or_else(|| invalid("no target camera with that index"))?;
            write_desc(out_camera, &target_ex_of(t))
        })
    })
}

// ---- item icons ---------------------------------------------------------------

/// The version of `PonkoIcon` this header describes.
pub const PONKO_ICON_VERSION: u32 = 1;

/// How `ponko_ctx_render_icon` draws a model (Rust `Icon`): the icon's
/// size, where it is seen from, how bright, on what background. Set the
/// header, fill it with `ponko_icon_defaults`, change what you want.
/// ```
/// use ponko_ffi::*;
/// let mut icon: PonkoIcon = unsafe { std::mem::zeroed() };
/// (icon.struct_size, icon.version) = (size_of::<PonkoIcon>() as u32, PONKO_ICON_VERSION);
/// assert_eq!(unsafe { ponko_icon_defaults(64, &mut icon) }, PonkoStatus::PONKO_OK);
/// assert_eq!((icon.size, icon.exposure, icon.background.a), (64, 1.0, 0.0));
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoIcon {
    /// `sizeof(PonkoIcon)` as the caller compiled it.
    pub struct_size: u32,
    /// `PONKO_ICON_VERSION` as the caller compiled it.
    pub version: u32,
    /// Width and height in pixels. Default 128.
    pub size: u32,
    /// Where the camera is, seen from the model's center (only the
    /// direction counts). Default from the front-right and above.
    pub from: PonkoVec3,
    /// The camera's vertical field of view, in radians. Default 0.5.
    pub fov_y: f32,
    /// Multiplies the light before tone mapping. Default 1.
    pub exposure: f32,
    /// Behind the model. Default transparent (alpha 0).
    pub background: PonkoColor,
    /// Multiplied with the materials' colours. Default white.
    pub color: PonkoColor,
}
assert_header!(PonkoIcon);

impl Versioned for PonkoIcon {
    const NAME: &'static str = "PonkoIcon";
    const VERSION: u32 = PONKO_ICON_VERSION;
    fn len_of(version: u32) -> Option<usize> {
        match version {
            1 => Some(end_of!(Self, color: PonkoColor)),
            _ => None,
        }
    }
}

fn icon_to_c(icon: &ponko::render::Icon) -> PonkoIcon {
    PonkoIcon {
        struct_size: size_of::<PonkoIcon>() as u32,
        version: PONKO_ICON_VERSION,
        size: icon.size,
        from: to_c(icon.from),
        fov_y: icon.fov_y,
        exposure: icon.exposure,
        background: to_c(icon.background),
        color: to_c(icon.color),
    }
}

/// Fills the fields of `out_icon`'s version with the defaults (Rust
/// `Icon::new(size)`). `struct_size` and `version` must be set first.
/// # Safety
/// `out_icon` null or a writable descriptor with its header set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_icon_defaults(size: u32, out_icon: *mut PonkoIcon) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { write_desc(out_icon, &icon_to_c(&ponko::render::Icon::new(size))) })
}

/// Draws `mesh` into a new square render target that keeps the picture,
/// for a UI image: an item icon (Rust `Graphics::render_icon`). The mesh is
/// framed to fill it, seen from `icon->from`, lit by the scene's sun and
/// sky light only and tone mapped as the main view is, on
/// `icon->background`; nothing of the game's world is in it and nothing is
/// added to the world. It is drawn with the next frame, then keeps the
/// picture. `parts` and `materials` (`count`
/// pairs, as `ponko_ctx_set_model_part_materials` takes) draw chosen parts
/// with other materials; `count` 0 draws the mesh's own. Fields newer than
/// the caller's version take their defaults. A mesh that isn't live, a
/// size of 0, a `from` that isn't a direction or a field of view outside 0
/// to pi is an error.
/// # Safety
/// `ctx` null or live; `icon` null or a readable descriptor; `parts` and
/// `materials` hold `count` values each; `out_texture` writable.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_render_icon(std::ptr::null_mut(), ponko_ffi::PonkoMesh { id: 0 }, std::ptr::null(), std::ptr::null(), std::ptr::null(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_render_icon(
    ctx: *mut PonkoCtx,
    mesh: crate::three::PonkoMesh,
    icon: *const PonkoIcon,
    parts: *const u32,
    materials: *const crate::three::PonkoMaterial,
    count: usize,
    out_texture: *mut PonkoTexture,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            if out_texture.is_null() {
                return Err(invalid("output is null"));
            }
            let d = read_desc(icon, icon_to_c(&ponko::render::Icon::default()))?;
            let mut settings = ponko::render::Icon::new(d.size)
                .with_from(to_c(d.from))
                .with_exposure(d.exposure)
                .with_background(to_c(d.background))
                .with_color(to_c(d.color));
            settings.fov_y = d.fov_y;
            if count > 0 {
                if parts.is_null() || materials.is_null() {
                    return Err(invalid("parts or materials is null"));
                }
                let parts = std::slice::from_raw_parts(parts, count);
                let materials = std::slice::from_raw_parts(materials, count);
                if materials.iter().any(|&m| !c.gfx.is_live(to_c(m))) {
                    return Err(invalid("a material wasn't made by this game"));
                }
                let list: Vec<(usize, ponko::render::Material)> = parts
                    .iter()
                    .zip(materials)
                    .map(|(&part, &m)| (part as usize, to_c(m)))
                    .collect();
                settings = settings.with_materials(ponko::render::ModelMaterials::new(&list));
            }
            let target = c
                .gfx
                .try_render_icon(to_c(mesh), &settings)
                .map_err(crate::invalid_owned)?;
            crate::ctx::out(out_texture, texture_to_c(target.texture()))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_one_ends_at_its_last_field() {
        assert_eq!(PonkoPostEx::len_of(1), Some(offset_of!(PonkoPostEx, msaa) + 4));
        assert_eq!(
            PonkoParticleSettings3DEx::len_of(1),
            Some(offset_of!(PonkoParticleSettings3DEx, softness) + 4)
        );
        assert_eq!(
            PonkoParticleSettings3DEx::len_of(2),
            Some(offset_of!(PonkoParticleSettings3DEx, turbulence_scroll) + 12)
        );
        assert_eq!(
            PonkoCamera3DEx::len_of(1),
            Some(offset_of!(PonkoCamera3DEx, particles) + 1)
        );
        assert_eq!(
            PonkoTargetCameraEx::len_of(1),
            Some(offset_of!(PonkoTargetCameraEx, particles) + 1)
        );
        assert_eq!(
            PonkoCamera3DEx::len_of(2),
            Some(offset_of!(PonkoCamera3DEx, debug_draw) + 4)
        );
        assert_eq!(
            PonkoTargetCameraEx::len_of(2),
            Some(offset_of!(PonkoTargetCameraEx, debug_draw) + 4)
        );
        assert_eq!(
            PonkoPostEx::len_of(2),
            Some(offset_of!(PonkoPostEx, ssr_thin_objects) + 1)
        );
        assert_eq!(PonkoPostEx::len_of(3), Some(offset_of!(PonkoPostEx, upscaler) + 4));
        assert_eq!(
            PonkoPostEx::len_of(4),
            Some(offset_of!(PonkoPostEx, auto_exposure_mask) + size_of::<PonkoTexture>())
        );
        assert_eq!(
            PonkoTargetCameraEx::len_of(3),
            Some(offset_of!(PonkoTargetCameraEx, clear) + size_of::<PonkoColor>())
        );
        assert_eq!(PonkoTargetCameraEx::len_of(4), None);
        assert_eq!(
            PonkoIcon::len_of(1),
            Some(offset_of!(PonkoIcon, color) + size_of::<PonkoColor>())
        );
        assert_eq!(PonkoIcon::len_of(2), None);
        assert_eq!(
            PonkoPostEx::len_of(5),
            Some(offset_of!(PonkoPostEx, ssr_transparent) + 1)
        );
        assert_eq!(
            PonkoPostEx::len_of(6),
            Some(offset_of!(PonkoPostEx, auto_exposure_proportional) + 1)
        );
        assert_eq!(
            PonkoPostEx::len_of(7),
            Some(offset_of!(PonkoPostEx, film_grain_response) + 4)
        );
        assert_eq!(PonkoPostEx::len_of(8), None);
    }

    /// A descriptor with its header set for version 1.
    fn header<T>(version: u32) -> T {
        // SAFETY: every descriptor is plain data, all-zero valid.
        let mut d: T = unsafe { std::mem::zeroed() };
        let words = (&raw mut d).cast::<u32>();
        // SAFETY: the first two words of a descriptor are its header.
        unsafe {
            words.write(size_of::<T>() as u32);
            words.add(1).write(version);
        }
        d
    }

    #[test]
    fn particle_direction_and_turbulence_reach_the_engine_and_a_version_1_caller_gets_the_defaults() {
        use crate::PonkoStatus::{PONKO_INVALID_ARGUMENT as BAD, PONKO_OK as OK};
        use crate::ctx::with_ctx;
        use ponko::d3::{ParticleDirection, ParticleEmitter, Transform};
        use ponko::prelude::Game;

        Game::new("particle descriptors", 8, 8).run_headless_with(0, |ctx| {
            let [bent, old, plain, lively] = [(); 4].map(|()| ctx.world.spawn((Transform::default(),)));
            with_ctx(ctx, |c| {
                // SAFETY: `c` is live for this closure; every descriptor is a local.
                unsafe {
                    let mut d: PonkoParticleSettings3DEx = header(PONKO_PARTICLE_SETTINGS3D_EX_VERSION);
                    assert_eq!(ponko_particle_settings3d_ex_defaults(&mut d), OK);
                    assert_eq!(
                        (d.direction, d.turbulence_strength, d.turbulence_frequency),
                        (
                            PonkoParticleDirection3D::PONKO_PARTICLE_DIRECTION_SHAPE as u32,
                            0.0,
                            1.0
                        )
                    );
                    d.direction = PonkoParticleDirection3D::PONKO_PARTICLE_DIRECTION_AXIS as u32;
                    d.direction_axis = PonkoVec3 {
                        x: 0.0,
                        y: -3.0,
                        z: 0.0,
                    };
                    d.turbulence_strength = 0.5;
                    d.turbulence_frequency = 2.0;
                    d.turbulence_scroll = PonkoVec3 { x: 1.0, y: 0.0, z: 0.0 };
                    assert_eq!(ponko_ctx_set_particle_emitter3d_ex(c, bent.to_bits(), &d), OK);
                    // A version 1 caller's struct ends at softness: the rest is its own memory.
                    let mut v1 = d;
                    v1.version = 1;
                    v1.struct_size = (offset_of!(PonkoParticleSettings3DEx, softness) + 4) as u32;
                    assert_eq!(ponko_ctx_set_particle_emitter3d_ex(c, old.to_bits(), &v1), OK);
                    // The refusals leave the emitter alone.
                    let mut bad = d;
                    for (what, change) in [
                        (
                            "unknown direction",
                            (|b: &mut PonkoParticleSettings3DEx| b.direction = 9) as fn(&mut _),
                        ),
                        ("zero axis", |b| b.direction_axis = PonkoVec3 { x: 0.0, y: 0.0, z: 0.0 }),
                        ("NaN axis", |b| b.direction_axis.x = f32::NAN),
                        ("negative strength", |b| b.turbulence_strength = -1.0),
                        ("NaN frequency", |b| b.turbulence_frequency = f32::NAN),
                        ("negative frequency", |b| b.turbulence_frequency = -1.0),
                        ("infinite scroll", |b| b.turbulence_scroll.z = f32::INFINITY),
                    ] {
                        bad = d;
                        change(&mut bad);
                        assert_eq!(
                            ponko_ctx_set_particle_emitter3d_ex(c, plain.to_bits(), &bad),
                            BAD,
                            "{what}"
                        );
                    }
                    let _ = bad;
                    // The axis is only read for the axis direction.
                    let mut random = d;
                    random.direction = PonkoParticleDirection3D::PONKO_PARTICLE_DIRECTION_RANDOM as u32;
                    random.direction_axis = PonkoVec3 { x: 0.0, y: 0.0, z: 0.0 };
                    assert_eq!(ponko_ctx_set_particle_emitter3d_ex(c, plain.to_bits(), &random), OK);
                    // The live calls change the emitter they name, and nothing else of it.
                    assert_eq!(ponko_ctx_set_particle_emitter3d_ex(c, lively.to_bits(), &d), OK);
                    let keys = [
                        crate::PonkoParticleColorKey {
                            t: 0.0,
                            color: crate::PonkoColor {
                                r: 1.0,
                                g: 0.0,
                                b: 0.0,
                                a: 1.0,
                            },
                        },
                        crate::PonkoParticleColorKey {
                            t: 0.5,
                            color: crate::PonkoColor {
                                r: 0.0,
                                g: 1.0,
                                b: 0.0,
                                a: 1.0,
                            },
                        },
                    ];
                    assert_eq!(crate::ponko_ctx_particle_set_rate(c, lively.to_bits(), 250.0), OK);
                    let down = PonkoVec3 {
                        x: 0.0,
                        y: -0.5,
                        z: 0.0,
                    };
                    assert_eq!(crate::ponko_ctx_particle_set_gravity(c, lively.to_bits(), down), OK);
                    assert_eq!(
                        crate::ponko_ctx_particle_set_color_keys(c, lively.to_bits(), keys.as_ptr(), 2),
                        OK
                    );
                    let wind = PonkoVec3 { x: 0.0, y: 0.0, z: 2.0 };
                    assert_eq!(
                        crate::ponko_ctx_particle_set_turbulence(c, lively.to_bits(), 3.0, 0.25, wind),
                        OK
                    );
                }
            });
            let live = ctx
                .world
                .get::<ParticleEmitter>(lively)
                .expect("an emitter")
                .settings()
                .clone();
            assert_eq!((live.rate, live.gravity), (250.0, Vec3::new(0.0, -0.5, 0.0)));
            assert_eq!(live.color_over_life.keys().len(), 2);
            let t = live.turbulence;
            assert_eq!(
                (t.strength, t.frequency, t.scroll),
                (3.0, 0.25, Vec3::new(0.0, 0.0, 2.0))
            );
            assert_eq!(
                live.direction,
                ParticleDirection::Axis(Vec3::new(0.0, -3.0, 0.0)),
                "the rest stays"
            );
            assert_eq!(
                ctx.world
                    .get::<ParticleEmitter>(old)
                    .expect("an emitter")
                    .settings()
                    .rate,
                10.0
            );
            let settings = |e| ctx.world.get::<ParticleEmitter>(e).map(|e| e.settings().clone());
            let s = settings(bent).expect("an emitter");
            assert_eq!(s.direction, ParticleDirection::Axis(Vec3::new(0.0, -3.0, 0.0)));
            let t = s.turbulence;
            assert_eq!((t.strength, t.frequency, t.scroll), (0.5, 2.0, Vec3::X));
            let s = settings(old).expect("an emitter");
            assert_eq!(s.direction, ParticleDirection::Shape, "version 1 has no direction");
            assert_eq!(s.turbulence.strength, 0.0, "and no turbulence");
            let s = settings(plain).expect("an emitter");
            assert_eq!(s.direction, ParticleDirection::Random, "the last good set stands");
        });
    }

    #[test]
    fn softness_and_camera_flags_reach_the_engine() {
        use crate::PonkoStatus::{PONKO_INVALID_ARGUMENT as BAD, PONKO_OK as OK};
        use crate::ctx::with_ctx;
        use crate::{
            PonkoTexture, ponko_ctx_camera3d_ex, ponko_ctx_create_render_target, ponko_particle_settings3d_default,
        };
        use ponko::d3::{ParticleEmitter, Transform};
        use ponko::prelude::Game;

        Game::new("render descriptors", 8, 8).run_headless_with(0, |ctx| {
            let (soft, plain) = (
                ctx.world.spawn((Transform::default(),)),
                ctx.world.spawn((Transform::default(),)),
            );
            with_ctx(ctx, |c| {
                // SAFETY: `c` is live for this closure; every descriptor is a local.
                unsafe {
                    let mut d: PonkoParticleSettings3DEx = header(PONKO_PARTICLE_SETTINGS3D_EX_VERSION);
                    assert_eq!(ponko_particle_settings3d_ex_defaults(&mut d), OK);
                    d.softness = 1.5;
                    assert_eq!(ponko_ctx_set_particle_emitter3d_ex(c, soft.to_bits(), &d), OK);
                    d.softness = -1.0;
                    assert_eq!(
                        ponko_ctx_set_particle_emitter3d_ex(c, plain.to_bits(), &d),
                        BAD,
                        "negative"
                    );
                    d.softness = f32::NAN;
                    assert_eq!(ponko_ctx_set_particle_emitter3d_ex(c, plain.to_bits(), &d), BAD, "NaN");
                    d.softness = 0.0;
                    d.settings.lifetime_min = 0.0;
                    assert_eq!(
                        ponko_ctx_set_particle_emitter3d_ex(c, plain.to_bits(), &d),
                        BAD,
                        "the base settings' checks"
                    );
                    d.settings = ponko_particle_settings3d_default();
                    assert_eq!(ponko_ctx_set_particle_emitter3d_ex(c, plain.to_bits(), &d), OK);

                    // The main camera: both flags come back and change.
                    let mut cam: PonkoCamera3DEx = header(PONKO_CAMERA3D_EX_VERSION);
                    assert_eq!(ponko_ctx_camera3d_ex(c, &mut cam), OK);
                    assert!(cam.particles && !cam.occlusion_culling, "the defaults");
                    assert_eq!(cam.debug_draw, PonkoDebugDraw::PONKO_DEBUG_DRAW_DEFAULT as u32);
                    cam.particles = false;
                    cam.occlusion_culling = true;
                    cam.debug_draw = PonkoDebugDraw::PONKO_DEBUG_DRAW_OFF as u32;
                    cam.camera.fov_y = 1.0;
                    assert_eq!(ponko_ctx_set_camera3d_ex(c, &cam), OK);
                    let mut bad = cam;
                    bad.camera.near_plane = 0.0;
                    bad.particles = true;
                    assert_eq!(ponko_ctx_set_camera3d_ex(c, &bad), BAD);
                    let mut bad = cam;
                    bad.debug_draw = 3;
                    bad.particles = true;
                    assert_eq!(ponko_ctx_set_camera3d_ex(c, &bad), BAD, "not a PonkoDebugDraw");
                    // A version 1 caller leaves the flag as it is.
                    let mut v1 = cam;
                    v1.version = 1;
                    v1.debug_draw = 3;
                    assert_eq!(ponko_ctx_set_camera3d_ex(c, &v1), OK);
                    assert_eq!(ponko_ctx_camera3d_ex(c, &mut cam), OK);
                    assert_eq!(cam.camera.fov_y, 1.0);

                    // Target cameras: one without particles, one with.
                    let mut target = PonkoTexture {
                        id: 0,
                        width: 0,
                        height: 0,
                    };
                    assert_eq!(ponko_ctx_create_render_target(c, 16, 16, &mut target), OK);
                    let mut plain = PonkoTargetCamera {
                        camera: cam.camera,
                        target,
                        has_clip_plane: false,
                        clip_plane: [0.0; 4],
                    };
                    plain.camera.near_plane = 0.2;
                    let mut monitor: PonkoTargetCameraEx = header(PONKO_TARGET_CAMERA_EX_VERSION);
                    assert_eq!(ponko_target_camera_ex_from(&plain, &mut monitor), OK);
                    monitor.particles = false;
                    monitor.debug_draw = PonkoDebugDraw::PONKO_DEBUG_DRAW_ON as u32;
                    let mut mirror = monitor;
                    mirror.particles = true;
                    // A version 1 caller gets the default debug drawing.
                    mirror.version = 1;
                    mirror.debug_draw = 3;
                    let list = [&raw const monitor, &raw const mirror];
                    assert_eq!(ponko_ctx_set_target_cameras_ex(c, list.as_ptr(), 2), OK);
                    let mut read: PonkoTargetCameraEx = header(PONKO_TARGET_CAMERA_EX_VERSION);
                    assert_eq!(ponko_ctx_target_camera_ex(c, 0, &mut read), OK);
                    assert!(!read.particles && read.target_camera.camera.near_plane == 0.2);
                    assert_eq!(read.debug_draw, PonkoDebugDraw::PONKO_DEBUG_DRAW_ON as u32);
                    let mut bad = monitor;
                    bad.debug_draw = 7;
                    let list = [&raw const bad];
                    assert_eq!(
                        ponko_ctx_set_target_cameras_ex(c, list.as_ptr(), 1),
                        BAD,
                        "not a PonkoDebugDraw"
                    );
                    assert_eq!(ponko_ctx_target_camera_ex(c, 2, &mut read), BAD, "past the end");
                    let none = [std::ptr::null::<PonkoTargetCameraEx>()];
                    assert_eq!(
                        ponko_ctx_set_target_cameras_ex(c, none.as_ptr(), 1),
                        BAD,
                        "null descriptor"
                    );
                    assert_eq!(ponko_ctx_set_target_cameras_ex(c, std::ptr::null(), 1), BAD);
                }
            });
            let softness = |e| ctx.world.get::<ParticleEmitter>(e).map(|e| e.settings().softness);
            assert_eq!((softness(soft), softness(plain)), (Some(1.5), Some(0.0)));
            let camera = ctx.scene3d.camera;
            assert!(
                !camera.particles && camera.occlusion_culling && camera.debug_draw == Some(false),
                "the refused set changed nothing"
            );
            let flags: Vec<(bool, Option<bool>)> = ctx
                .scene3d
                .passes
                .target_cameras
                .iter()
                .map(|t| (t.camera.particles, t.camera.debug_draw))
                .collect();
            assert_eq!(
                flags,
                [(false, Some(true)), (true, None)],
                "the refused calls changed nothing"
            );
        });
    }

    #[test]
    fn the_post_round_trips_through_its_versioned_form() {
        let mut p = Post::default();
        p.split_toning.shadows = Color::rgb(0.35, 0.5, 0.6);
        p.depth_of_field.enabled = true;
        p.msaa = 2;
        p.exposure = 0.5;
        let back = post_of_ex(Post::default(), &post_ex_of(&p)).ok().expect("valid");
        assert_eq!(back, p);
    }
}
