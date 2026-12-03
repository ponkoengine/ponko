//! Asks whether NVIDIA DLSS Super Resolution can run on this machine
//! (feature `dlss`, experimental): opens a window on the high-performance
//! GPU (the discrete one on a laptop), prints the adapter, backend and
//! driver, and what `GpuFeature::DlssSuperResolution` reports, then quits.
//!
//! ```sh
//! PONKO_DLSS_SDK=/path/to/DLSS WGPU_BACKEND=dx12 cargo run --release --features dlss --example dlss_probe
//! ```
//!
//! DLSS runs on Direct3D 12 only, so pick it with `WGPU_BACKEND=dx12`. NGX
//! also looks for NVIDIA's `nvngx_dlss.dll` next to the executable; this
//! repository doesn't ship it (see the book's "NVIDIA DLSS (experimental)").
use ponko::prelude::*;
use ponko::render::GpuFeature;

fn main() {
    let mut frames = 0;
    Game::new("Ponko: DLSS probe", 640, 360)
        .system(move |ctx: &mut Ctx| {
            frames += 1;
            if frames < 3 {
                return;
            }
            match ctx.gfx.gpu_capabilities() {
                Some(caps) => {
                    let a = &caps.adapter;
                    println!(
                        "adapter: {} ({}), backend {}, driver {} {}",
                        a.name, a.device_type, a.backend, a.driver, a.driver_info
                    );
                    match caps.feature(GpuFeature::DlssSuperResolution) {
                        Some(f) if f.available => println!("DLSS Super Resolution: available"),
                        Some(f) => println!(
                            "DLSS Super Resolution: not available: {}",
                            f.reason.as_deref().unwrap_or("no reason given")
                        ),
                        None => println!("DLSS Super Resolution: not reported"),
                    }
                }
                None => println!("no GPU report (headless?)"),
            }
            ctx.quit();
        })
        .run(|_ctx| {});
}
