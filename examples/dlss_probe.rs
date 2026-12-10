//! Tries NVIDIA DLSS Super Resolution on this machine (feature `dlss`,
//! experimental): opens a window on the high-performance GPU (the discrete
//! one on a laptop), prints the adapter, backend and driver and what
//! `GpuFeature::DlssSuperResolution` reports, then draws a small moving
//! scene twice: natively (TAA, render scale 1) and with `Upscaler::Dlss` at
//! DLSS Quality's render scale (2/3), each for a few seconds. It prints the
//! mean frame time of each and saves a screenshot of each
//! (`dlss_probe_native.png`, `dlss_probe_dlss_quality.png`, in
//! `DLSS_PROBE_OUT` or the current folder), then quits.
//!
//! ```sh
//! PONKO_DLSS_SDK=/path/to/DLSS cargo run --release --features dlss --example dlss_probe > dlss_probe.log 2>&1
//! ```
//!
//! DLSS upscales on Vulkan (the default backend on Windows); with
//! `WGPU_BACKEND=dx12` it is only detected. Where DLSS can't run, the
//! engine prints why on stderr and FSR upscales the second half instead. NGX
//! looks for NVIDIA's `nvngx_dlss.dll` next to the executable; this
//! repository doesn't ship it (see the book's "NVIDIA DLSS (experimental)").
#[cfg(feature = "3d")]
use ponko::d3::*;
use ponko::prelude::*;
use ponko::render::{AntiAliasing, GpuFeature, MaterialDesc, MeshData, ModelMaterial, Upscaler};

/// Frames each half runs, and the frame its screenshot is taken on.
const FRAMES: u32 = 300;
const SHOT_AT: u32 = 240;
/// The frames each half skips before timing (pipelines, history).
const WARMUP: u32 = 60;

/// Where the probe is.
struct Probe {
    frame: u32,
    /// The upscaled half has started.
    upscaled: bool,
    timed_ms: f64,
    timed: u32,
    last: Option<std::time::Instant>,
    out: std::path::PathBuf,
}

#[derive(Component)]
struct Spin(f32);

fn report(ctx: &mut Ctx) {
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
}

fn probe(ctx: &mut Ctx) {
    let t = ctx.time.elapsed() as f32;
    ctx.scene3d.camera.position = vec3((t * 0.4).sin() * 9.0, 3.0, (t * 0.4).cos() * 9.0);
    ctx.scene3d.camera.look_at(vec3(0.0, 0.5, -3.0));
    let dt = ctx.time.dt();
    ctx.world.query::<(&mut Transform, &Spin)>().for_each(|(tr, s)| {
        tr.rotation *= Quat::from_rotation_y(s.0 * dt);
    });
    let now = std::time::Instant::now();
    let p = ctx.world.resource_mut::<Probe>();
    p.frame += 1;
    if let Some(last) = p.last.replace(now)
        && p.frame > WARMUP
    {
        p.timed_ms += now.duration_since(last).as_secs_f64() * 1000.0;
        p.timed += 1;
    }
    let (frame, upscaled, out) = (p.frame, p.upscaled, p.out.clone());
    if frame == 3 && !upscaled {
        report(ctx);
    }
    if frame == SHOT_AT {
        let name = if upscaled {
            "dlss_probe_dlss_quality.png"
        } else {
            "dlss_probe_native.png"
        };
        ctx.gfx.save_screenshot(out.join(name));
    }
    if frame < FRAMES {
        return;
    }
    let p = ctx.world.resource_mut::<Probe>();
    let mean = p.timed_ms / f64::from(p.timed.max(1));
    let label = if upscaled {
        "DLSS Quality (render scale 2/3)"
    } else {
        "native (TAA, render scale 1)"
    };
    let stats = ctx.perf.render_stats();
    println!(
        "{label}: {mean:.2} ms a frame over {} frames; last frame GPU {:.2} ms",
        p.timed,
        stats.gpu_ms.unwrap_or(0.0)
    );
    if upscaled {
        ctx.quit();
        return;
    }
    p.upscaled = true;
    p.frame = 0;
    p.timed = 0;
    p.timed_ms = 0.0;
    p.last = None;
    ctx.scene3d.pin_render_scale(2.0 / 3.0);
    ctx.scene3d.post.upscaler = Upscaler::Dlss;
    println!("switching to Upscaler::Dlss at render scale 2/3");
}

fn main() {
    let out = std::env::var_os("DLSS_PROBE_OUT").map_or_else(|| std::path::PathBuf::from("."), Into::into);
    Game::new("Ponko: DLSS probe", 1280, 720)
        .vsync(false)
        .system(probe)
        .setup(move |ctx| {
            ctx.world.insert_resource(Probe {
                frame: 0,
                upscaled: false,
                timed_ms: 0.0,
                timed: 0,
                last: None,
                out,
            });
            ctx.scene3d.camera.far = 500.0;
            ctx.scene3d.lighting.sun_direction = vec3(-0.8, -0.6, -0.4);
            ctx.scene3d.pin_render_scale(1.0);
            ctx.scene3d.post.anti_aliasing = AntiAliasing::Taa;
            let grass = ctx
                .gfx
                .create_material(MaterialDesc::color(Color::hex(0x5E8C4A)).with_roughness(0.95));
            let ground = ctx.gfx.create_mesh(&MeshData::plane(200.0), grass);
            ctx.world.spawn((Transform::default(), Model::new(ground)));
            // Thin, detailed shapes: where upscalers differ most.
            let ball = ctx.gfx.create_plain_mesh(&MeshData::sphere(0.45, 32));
            for col in 0..6 {
                let material = ctx.gfx.create_material(
                    MaterialDesc::color(Color::hex(0xD8453B)).with_roughness(0.05 + col as f32 * 0.19),
                );
                let at = vec3(col as f32 * 1.1 - 2.75, 0.45, 0.0);
                ctx.world
                    .spawn((Transform::at(at), Model::new(ball), ModelMaterial(material)));
            }
            let cube = ctx.gfx.create_plain_mesh(&MeshData::cube(0.6));
            let mut rng = Rng::new(3);
            for i in 0..400 {
                let (x, z) = ((i % 20) as f32, (i / 20) as f32);
                let at = vec3((x - 10.0) * 1.6, 0.3, -4.0 - z * 1.6);
                let tint = Color::rgb(rng.range(0.3, 1.0), rng.range(0.3, 1.0), rng.range(0.3, 1.0));
                ctx.world.spawn((
                    Transform::at(at).rotated(Quat::from_rotation_y(rng.range(0.0, 6.3))),
                    Model::new(cube).with_color(tint),
                    Spin(rng.range(-2.0, 2.0)),
                ));
            }
        })
        .run();
}
