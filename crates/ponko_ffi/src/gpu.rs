//! What the GPU can do (Rust `GpuCapabilities`) and the GPU tiers (Rust
//! `GpuTier`): the report as JSON, and plain answers for the tier and each
//! feature.

use std::ffi::c_char;

use ponko::render::GpuCapabilities;
use ponko::render::GpuFeature;
use ponko::render::GpuTier;

use crate::ctx::{ctx_access, out};
use crate::perf::write_text;
use crate::three::{PonkoGraphicsQuality, scratch_quality};
use crate::{PonkoCtx, PonkoStatus, PonkoStatus::PONKO_NOT_FOUND, boundary, error, invalid};

/// A class of GPU (Rust `GpuTier`): what every device of the class draws.
/// See `ponko_gpu_tier_report` for the features each may lack.
/// ```
/// assert_eq!(ponko_ffi::PonkoGpuTier::PONKO_GPU_TIER_DESKTOP as u32, 2);
/// ```
#[repr(C)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PonkoGpuTier {
    /// No compute shaders: WebGL2 and anything below baseline.
    PONKO_GPU_TIER_WEBGL2 = 0,
    /// Compute shaders and storage: every screen-space effect and GPU culling.
    PONKO_GPU_TIER_BASELINE = 1,
    /// Also GPU skinning, decals and global illumination.
    PONKO_GPU_TIER_DESKTOP = 2,
}

/// A renderer feature that depends on the GPU (Rust `GpuFeature`).
/// These ABI IDs are stable and new values are appended. The JSON report
/// identifies features by name.
/// ```
/// assert_eq!(ponko_ffi::PonkoGpuFeature::PONKO_GPU_FEATURE_MULTISAMPLING as u32, 12);
/// ```
#[repr(C)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PonkoGpuFeature {
    /// GPU timestamp queries (per-pass GPU times).
    PONKO_GPU_FEATURE_TIMESTAMPS = 0,
    /// Compute shaders and storage textures.
    PONKO_GPU_FEATURE_COMPUTE = 1,
    /// Storage buffers in shaders.
    PONKO_GPU_FEATURE_STORAGE_BUFFERS = 2,
    /// Static instance batches culled per instance on the GPU.
    PONKO_GPU_FEATURE_COMPUTE_CULLING = 3,
    /// Skinned and morphed meshes posed on the GPU.
    PONKO_GPU_FEATURE_GPU_SKINNING = 4,
    /// Hiding models behind others with the previous frame's depth.
    PONKO_GPU_FEATURE_OCCLUSION_CULLING = 5,
    /// Temporal antialiasing.
    PONKO_GPU_FEATURE_TEMPORAL_ANTIALIASING = 6,
    /// Ground-truth ambient occlusion.
    PONKO_GPU_FEATURE_AMBIENT_OCCLUSION = 7,
    /// Screen-space contact shadows.
    PONKO_GPU_FEATURE_CONTACT_SHADOWS = 8,
    /// Screen-space reflections.
    PONKO_GPU_FEATURE_SCREEN_SPACE_REFLECTIONS = 9,
    /// Probe-based global illumination.
    PONKO_GPU_FEATURE_GLOBAL_ILLUMINATION = 10,
    /// Projected decals.
    PONKO_GPU_FEATURE_DECALS = 11,
    /// The game's multisampling count for the 3D frame.
    PONKO_GPU_FEATURE_MULTISAMPLING = 12,
    /// Apple's MetalFX spatial upscaler on supported macOS devices.
    PONKO_GPU_FEATURE_METALFX_SPATIAL_UPSCALING = 13,
    /// Apple's MetalFX temporal upscaler on supported macOS devices.
    PONKO_GPU_FEATURE_METALFX_TEMPORAL_UPSCALING = 14,
    /// Frame generation through MetalFX on supported macOS 26+ devices.
    PONKO_GPU_FEATURE_FRAME_GENERATION = 15,
    /// AMD FSR 3.1 temporal upscaling on GPUs with compute shaders.
    PONKO_GPU_FEATURE_FSR_UPSCALING = 16,
    /// Experimental NVIDIA DLSS Super Resolution capability detection.
    PONKO_GPU_FEATURE_DLSS_SUPER_RESOLUTION = 17,
}

fn tier(value: u32) -> Result<GpuTier, crate::Failure> {
    GpuTier::ALL
        .get(value as usize)
        .copied()
        .ok_or_else(|| invalid("tier must be 0 (webgl2), 1 (baseline) or 2 (desktop)"))
}

fn feature(value: u32) -> Result<GpuFeature, crate::Failure> {
    // These are ABI IDs, independent of the order of the Rust enum and report.
    Ok(match value {
        0 => GpuFeature::Timestamps,
        1 => GpuFeature::Compute,
        2 => GpuFeature::StorageBuffers,
        3 => GpuFeature::ComputeCulling,
        4 => GpuFeature::GpuSkinning,
        5 => GpuFeature::OcclusionCulling,
        6 => GpuFeature::TemporalAntialiasing,
        7 => GpuFeature::AmbientOcclusion,
        8 => GpuFeature::ContactShadows,
        9 => GpuFeature::ScreenSpaceReflections,
        10 => GpuFeature::GlobalIllumination,
        11 => GpuFeature::Decals,
        12 => GpuFeature::Multisampling,
        13 => GpuFeature::MetalFxSpatialUpscaling,
        14 => GpuFeature::MetalFxTemporalUpscaling,
        15 => GpuFeature::FrameGeneration,
        16 => GpuFeature::FsrUpscaling,
        17 => GpuFeature::DlssSuperResolution,
        _ => return Err(invalid("feature must be a PonkoGpuFeature (0 to 17)")),
    })
}

/// Runs `f` on the context's report: `PONKO_NOT_FOUND` before a GPU opens
/// (headless runs, before the window).
unsafe fn with_caps<R>(ctx: *const PonkoCtx, f: impl FnOnce(&GpuCapabilities) -> R) -> Result<R, crate::Failure> {
    // SAFETY: forwarded caller contract.
    unsafe {
        ctx_access(ctx, |c| {
            c.gfx
                .gpu_capabilities()
                .map(f)
                .ok_or_else(|| error(PONKO_NOT_FOUND, "no GPU is open (headless, or before the window)"))
        })
    }
}

/// Writes `json` to `buffer` like the other text calls: the length to
/// `out_len`, the text NUL-terminated when it fits.
unsafe fn json_out(
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
    json: &str,
) -> Result<(), crate::Failure> {
    if out_len.is_null() {
        return Err(invalid("output is null"));
    }
    if buffer.is_null() && capacity > 0 {
        return Err(invalid("buffer is null"));
    }
    // SAFETY: checked above; forwarded caller contract.
    unsafe { write_text(buffer, capacity, out_len, json) };
    Ok(())
}

/// The GPU report as JSON (Rust `ctx.gfx.gpu_capabilities()`): the adapter, its
/// limits, `tier`, `forced_tier`, and one `{feature, available, fallback,
/// reason}` entry per feature. Writes its length to `out_len` and, when
/// `capacity` is larger, the NUL-terminated text to `buffer` (call with a
/// null buffer and capacity 0 to size it). `PONKO_NOT_FOUND` before a GPU
/// opens (headless runs, before the window).
/// ```
/// let mut len = 0usize;
/// let s = unsafe { ponko_ffi::ponko_ctx_gpu_capabilities(std::ptr::null(), std::ptr::null_mut(), 0, &mut len) };
/// assert_eq!(s as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `buffer` holds `capacity` bytes (or is null with
/// capacity 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_gpu_capabilities(
    ctx: *const PonkoCtx,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let json = with_caps(ctx, |caps| serde_json::to_string(caps).expect("the report serializes"))?;
        json_out(buffer, capacity, out_len, &json)
    })
}

/// The GPU's tier (a `PonkoGpuTier`, Rust `GpuCapabilities::tier`).
/// `PONKO_NOT_FOUND` before a GPU opens.
/// # Safety
/// `ctx` null or live; `out_tier` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_gpu_tier(ctx: *const PonkoCtx, out_tier: *mut u32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let t = with_caps(ctx, |caps| caps.tier as u32)?;
        out(out_tier, t)
    })
}

/// Whether the GPU has `feature` (a `PonkoGpuFeature`; Rust
/// `GpuCapabilities::available`). The fallback and reason are in the JSON
/// report. `PONKO_NOT_FOUND` before a GPU opens.
/// # Safety
/// `ctx` null or live; `out_available` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_gpu_feature(
    ctx: *const PonkoCtx,
    feature_id: u32,
    out_available: *mut bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let f = feature(feature_id)?;
        let available = with_caps(ctx, |caps| caps.available(f))?;
        out(out_available, available)
    })
}

/// The report a device with exactly `tier`'s minimum limits gives, as JSON
/// (Rust `GpuTier::report`): what the tier guarantees, and for the other
/// features the fallback and the reason. Needs no GPU. Text output as in
/// `ponko_ctx_gpu_capabilities`.
/// ```
/// let mut len = 0usize;
/// let s = unsafe { ponko_ffi::ponko_gpu_tier_report(1, std::ptr::null_mut(), 0, &mut len) };
/// assert_eq!((s as u32, len > 100), (0, true));
/// ```
/// # Safety
/// `buffer` holds `capacity` bytes (or is null with capacity 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_gpu_tier_report(
    tier_id: u32,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let report = tier(tier_id)?.report();
        let json = serde_json::to_string(&report).expect("the report serializes");
        json_out(buffer, capacity, out_len, &json)
    })
}

/// Whether `feature` is available at `tier`'s minimum capabilities (Rust
/// `GpuTier::report().available(..)`). Needs no GPU. For features that
/// require a real device query, use `ponko_ctx_gpu_feature`.
/// ```
/// let mut on = true;
/// let s = unsafe { ponko_ffi::ponko_gpu_tier_feature(0, 6, &mut on) };
/// assert_eq!((s as u32, on), (0, false), "no TAA on WebGL2");
/// ```
/// # Safety
/// `out_available` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_gpu_tier_feature(
    tier_id: u32,
    feature_id: u32,
    out_available: *mut bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let (t, f) = (tier(tier_id)?, feature(feature_id)?);
        out(out_available, t.report().available(f))
    })
}

/// The quality meant for `tier` (Rust
/// `SceneSettings::set_recommended_quality` with `GpuTier::report`): low
/// with FXAA, medium, or high, asking for nothing the tier lacks.
/// ```
/// let mut q = std::mem::MaybeUninit::<ponko_ffi::PonkoGraphicsQuality>::uninit();
/// assert_eq!(unsafe { ponko_ffi::ponko_graphics_quality_for_tier(0, q.as_mut_ptr()) } as u32, 0);
/// assert_eq!(unsafe { q.assume_init() }.anti_aliasing, 1, "FXAA");
/// assert_eq!(unsafe { ponko_ffi::ponko_graphics_quality_for_tier(3, q.as_mut_ptr()) } as u32, 1);
/// ```
/// # Safety
/// `out_quality` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_graphics_quality_for_tier(
    tier_id: u32,
    out_quality: *mut PonkoGraphicsQuality,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let caps = tier(tier_id)?.report();
        out(out_quality, scratch_quality(|s| s.set_recommended_quality(&caps)))
    })
}

/// The preset for the open GPU, fitted to everything it has (Rust
/// `SceneSettings::set_recommended_quality`). Apply it with
/// `ponko_ctx_set_graphics_quality`. `PONKO_NOT_FOUND` before a GPU opens.
/// # Safety
/// `ctx` null or live; `out_quality` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_recommended_graphics_quality(
    ctx: *const PonkoCtx,
    out_quality: *mut PonkoGraphicsQuality,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let q = with_caps(ctx, |caps| scratch_quality(|s| s.set_recommended_quality(caps)))?;
        out(out_quality, q)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c_tier_ids_match_rust_tiers() {
        use PonkoGpuTier::*;
        let tiers = [
            (PONKO_GPU_TIER_WEBGL2, GpuTier::WebGl2),
            (PONKO_GPU_TIER_BASELINE, GpuTier::Baseline),
            (PONKO_GPU_TIER_DESKTOP, GpuTier::Desktop),
        ];
        assert_eq!(tiers.len(), GpuTier::ALL.len());
        for (c, rust) in tiers {
            assert_eq!(c as u32, rust as u32, "{c:?}");
            assert_eq!(tier(c as u32).ok(), Some(rust), "{c:?}");
        }
        assert!(tier(tiers.len() as u32).is_err());
    }

    #[test]
    fn c_feature_ids_keep_their_meaning_and_cover_all_rust_features() {
        use PonkoGpuFeature::*;
        let features = [
            (PONKO_GPU_FEATURE_TIMESTAMPS, GpuFeature::Timestamps),
            (PONKO_GPU_FEATURE_COMPUTE, GpuFeature::Compute),
            (PONKO_GPU_FEATURE_STORAGE_BUFFERS, GpuFeature::StorageBuffers),
            (PONKO_GPU_FEATURE_COMPUTE_CULLING, GpuFeature::ComputeCulling),
            (PONKO_GPU_FEATURE_GPU_SKINNING, GpuFeature::GpuSkinning),
            (PONKO_GPU_FEATURE_OCCLUSION_CULLING, GpuFeature::OcclusionCulling),
            (
                PONKO_GPU_FEATURE_TEMPORAL_ANTIALIASING,
                GpuFeature::TemporalAntialiasing,
            ),
            (PONKO_GPU_FEATURE_AMBIENT_OCCLUSION, GpuFeature::AmbientOcclusion),
            (PONKO_GPU_FEATURE_CONTACT_SHADOWS, GpuFeature::ContactShadows),
            (
                PONKO_GPU_FEATURE_SCREEN_SPACE_REFLECTIONS,
                GpuFeature::ScreenSpaceReflections,
            ),
            (PONKO_GPU_FEATURE_GLOBAL_ILLUMINATION, GpuFeature::GlobalIllumination),
            (PONKO_GPU_FEATURE_DECALS, GpuFeature::Decals),
            (PONKO_GPU_FEATURE_MULTISAMPLING, GpuFeature::Multisampling),
            (
                PONKO_GPU_FEATURE_METALFX_SPATIAL_UPSCALING,
                GpuFeature::MetalFxSpatialUpscaling,
            ),
            (
                PONKO_GPU_FEATURE_METALFX_TEMPORAL_UPSCALING,
                GpuFeature::MetalFxTemporalUpscaling,
            ),
            (PONKO_GPU_FEATURE_FRAME_GENERATION, GpuFeature::FrameGeneration),
            (PONKO_GPU_FEATURE_FSR_UPSCALING, GpuFeature::FsrUpscaling),
            (PONKO_GPU_FEATURE_DLSS_SUPER_RESOLUTION, GpuFeature::DlssSuperResolution),
        ];
        for (id, (c, rust)) in features.into_iter().enumerate() {
            assert_eq!(c as usize, id, "{c:?} ABI ID");
            assert_eq!(feature(c as u32).ok(), Some(rust), "{c:?}");
        }
        for rust in GpuFeature::ALL {
            assert!(
                features.iter().any(|&(_, mapped)| mapped == rust),
                "decide whether the C ABI exposes {rust:?}"
            );
        }
        assert!(feature(features.len() as u32).is_err());
    }
}
