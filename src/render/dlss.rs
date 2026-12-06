//! NVIDIA DLSS Super Resolution detection (cargo feature `dlss`,
//! experimental): whether NVIDIA's DLSS can run on this machine, asked of
//! NGX (the runtime behind DLSS in NVIDIA's driver) on the Direct3D 12
//! device behind wgpu's. `GpuFeature::DlssSuperResolution` reports it.
//!
//! **Untested on supported hardware.** It is built, linked and asked on a
//! machine without an RTX GPU, where it reports DLSS unavailable. The
//! upscaling itself is not wired up yet: wgpu doesn't hand out its
//! Direct3D 12 command lists, which DLSS records into (see the book's
//! "NVIDIA DLSS (experimental)").
//!
//! Nothing of NVIDIA's is part of the engine: with the feature on, the
//! build reads the developer's own copy of the SDK (`PONKO_DLSS_SDK`),
//! generates the declarations used here into the build output and links
//! NGX's library from there (`build/dlss.rs`). The engine never ships or
//! downloads NVIDIA's DLSS runtime library.

/// Why DLSS can't run on `device` (`Err`), or `Ok`.
#[cfg(windows)]
pub(crate) fn support(device: &wgpu::Device) -> Result<(), &'static str> {
    // SAFETY: only reads the Direct3D 12 device behind wgpu's, for the
    // duration of the query; NGX is started and shut down on it inside.
    unsafe {
        let Some(hal) = device.as_hal::<wgpu::hal::api::Dx12>() else {
            return Err(NOT_DIRECT3D12);
        };
        let raw = windows::core::Interface::as_raw(hal.raw_device());
        ngx_query(raw)
    }
}

/// Elsewhere DLSS doesn't exist.
#[cfg(not(windows))]
pub(crate) fn support(_: &wgpu::Device) -> Result<(), &'static str> {
    Err(NOT_WINDOWS)
}

/// The answer off Windows.
#[cfg_attr(windows, allow(dead_code))]
const NOT_WINDOWS: &str = "DLSS runs on Direct3D 12 (Windows) only";
/// The answer on Windows for a device on another backend (Vulkan, GL).
#[cfg_attr(not(windows), allow(dead_code))]
const NOT_DIRECT3D12: &str = "DLSS runs on Direct3D 12 only";
/// NGX's answers on a Direct3D 12 device.
#[cfg_attr(not(windows), allow(dead_code))]
const NGX_DIDNT_START: &str = "NVIDIA NGX didn't start on this GPU: not an NVIDIA RTX GPU, or no NGX in its driver";
#[cfg_attr(not(windows), allow(dead_code))]
const NEEDS_NEWER_DRIVER: &str = "DLSS needs a newer NVIDIA driver";
#[cfg_attr(not(windows), allow(dead_code))]
const NOT_AVAILABLE: &str = "DLSS is not available on this GPU (it needs an NVIDIA RTX GPU)";

#[cfg(windows)]
#[allow(clippy::all, unsafe_op_in_unsafe_fn, unused_unsafe, dead_code)]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/ngx.rs"));
}

/// Starts NGX on the Direct3D 12 device `raw`, reads whether super sampling
/// is available, and shuts NGX down again.
///
/// # Safety
/// `raw` must be a live `ID3D12Device`.
#[cfg(windows)]
unsafe fn ngx_query(raw: *mut std::ffi::c_void) -> Result<(), &'static str> {
    use generated::ngx::*;
    // NGX writes its logs under this folder.
    let path: Vec<u16> = std::env::temp_dir()
        .to_string_lossy()
        .encode_utf16()
        .chain(Some(0))
        .collect();
    // SAFETY: a live device, a NUL-terminated wide path and no feature
    // information; application ID 0 is NGX's for applications without an
    // NVIDIA ID.
    let init = unsafe { NVSDK_NGX_D3D12_Init(0, path.as_ptr(), raw, std::ptr::null(), NVSDK_NGX_Version_API) };
    if init != NVSDK_NGX_Result_Success {
        return Err(NGX_DIDNT_START);
    }
    let mut params: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut available: i32 = 0;
    let mut needs_driver: i32 = 0;
    // SAFETY: NGX is started; it owns the parameter block, released below.
    unsafe {
        if NVSDK_NGX_D3D12_GetCapabilityParameters(&mut params) == NVSDK_NGX_Result_Success && !params.is_null() {
            NVSDK_NGX_Parameter_GetI(
                params,
                NVSDK_NGX_Parameter_SuperSampling_Available.as_ptr(),
                &mut available,
            );
            NVSDK_NGX_Parameter_GetI(
                params,
                NVSDK_NGX_Parameter_SuperSampling_NeedsUpdatedDriver.as_ptr(),
                &mut needs_driver,
            );
            NVSDK_NGX_D3D12_DestroyParameters(params);
        }
        NVSDK_NGX_D3D12_Shutdown1(raw);
    }
    match (available != 0, needs_driver != 0) {
        (true, _) => Ok(()),
        (false, true) => Err(NEEDS_NEWER_DRIVER),
        (false, false) => Err(NOT_AVAILABLE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What each machine must answer, and that asking never fails or
    /// crashes. On Windows with Direct3D 12 (the render tests' default
    /// adapter there, or `WGPU_BACKEND=dx12`) this runs both unsafe items:
    /// `support` takes the Direct3D 12 device behind wgpu's and `ngx_query`
    /// starts NGX on it, asks and shuts it down. Without an NVIDIA RTX GPU
    /// (as this project's test machines) NGX doesn't start, so the block
    /// that reads its capability parameters runs only on an RTX GPU. On
    /// Vulkan or GL the answer comes before NGX; off Windows there is no
    /// unsafe code.
    #[test]
    fn asking_for_dlss_answers_without_crashing() {
        let Some(gpu) = crate::render::render_test_support::gpu() else {
            return;
        };
        let answer = support(&gpu.device);
        eprintln!("DLSS on {} ({:?}): {answer:?}", gpu.info.name, gpu.info.backend);
        if cfg!(not(windows)) {
            assert_eq!(answer, Err(NOT_WINDOWS));
        } else if gpu.info.backend != wgpu::Backend::Dx12 {
            assert_eq!(answer, Err(NOT_DIRECT3D12));
        } else {
            let ngx_answers = [
                Ok(()),
                Err(NGX_DIDNT_START),
                Err(NEEDS_NEWER_DRIVER),
                Err(NOT_AVAILABLE),
            ];
            assert!(ngx_answers.contains(&answer), "not one of NGX's answers: {answer:?}");
        }
    }

    /// Asking twice on the same device works: NGX is shut down after each
    /// query, so the second start finds it as the first did.
    #[test]
    fn asking_for_dlss_twice_gives_the_same_answer() {
        let Some(gpu) = crate::render::render_test_support::gpu() else {
            return;
        };
        assert_eq!(support(&gpu.device), support(&gpu.device));
    }
}
