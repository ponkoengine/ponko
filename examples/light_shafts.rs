//! Light shafts: low sun through a forest in morning mist, by a lake.
//!
//! As a benchmark, or with `GLASS=1`, the mist is thicker and the camera
//! carries three glass panes: every pixel then has fog with shafts behind up
//! to four see-through layers, which makes it the scene the shafts' cost is
//! measured on (`book/src/3d.md`, "Light shafts").
//!
//!   `cargo run --release --example light_shafts --features 3d`
//!
//! - 1: shafts in each material (the default), 2: their own pass at half
//!   resolution, 3: at quarter resolution, 0: no shafts.
//! - T: temporal antialiasing on and off. Escape: quit.
//! - `SHAFTS=material|half|quarter|off` starts with that; `TAA=0` without
//!   temporal antialiasing; `UPSCALER=metalfx-temporal|metalfx-spatial|fsr`
//!   with `RENDER_SCALE=0.5` draws at that share and upscales;
//!   `FULLSCREEN=1` at the display's own resolution; `SHOT=path.png` saves
//!   frame 120 and quits.
//! - As a benchmark (`book/src/performance.md`, "Benchmark runs"):
//!   `PONKO_BENCH=600 PONKO_BENCH_STEP=16.667 cargo run --release --example light_shafts --features 3d`.
//!   The window is 960 x 540 points: 1920 x 1080 pixels on a display of
//!   scale 2.

#[allow(unused_imports)]
#[cfg(feature = "3d")]
use ponko::d3::*;
use ponko::prelude::*;
use ponko::render::{AntiAliasing, Blend, LightShaftMode, MaterialDesc, MeshData, Upscaler};

/// The glass panes in front of the camera.
#[derive(Component)]
struct Pane(f32);

/// A number from 0 to 1 for `i`, the same every run.
fn hash(i: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x & 0xFFFF) as f32 / 65535.0
}

fn mode_named(name: &str) -> Option<(f32, LightShaftMode)> {
    Some(match name {
        "off" => (0.0, LightShaftMode::InMaterial),
        "material" => (1.0, LightShaftMode::InMaterial),
        "half" => (1.0, LightShaftMode::Half),
        "quarter" => (1.0, LightShaftMode::Quarter),
        _ => return None,
    })
}

fn set_mode(ctx: &mut Ctx, (shafts, mode): (f32, LightShaftMode)) {
    ctx.scene3d.sky.light_shafts = shafts;
    ctx.scene3d.sky.light_shaft_mode = mode;
    println!("light shafts {shafts}, {mode:?}");
}

/// The camera drifts slowly between the trees, by the game's clock (so a
/// benchmark with `PONKO_BENCH_STEP` sees the same frames every run), and
/// carries the glass with it.
fn camera(ctx: &mut Ctx) {
    for (key, name) in [
        (Key::Num0, "off"),
        (Key::Num1, "material"),
        (Key::Num2, "half"),
        (Key::Num3, "quarter"),
    ] {
        if ctx.input.key_pressed(key) {
            set_mode(ctx, mode_named(name).unwrap());
        }
    }
    if ctx.input.key_pressed(Key::T) {
        let post = &mut ctx.scene3d.post;
        post.anti_aliasing = if post.anti_aliasing == AntiAliasing::Taa {
            AntiAliasing::default()
        } else {
            AntiAliasing::Taa
        };
    }
    if ctx.input.key_pressed(Key::Escape) {
        ctx.quit();
    }
    let t = ctx.time.elapsed() as f32;
    let position = vec3(
        (t * 0.15).sin() * 6.0,
        2.5 + (t * 0.23).sin() * 0.5,
        30.0 - t * 0.4 % 20.0,
    );
    let ahead = position + vec3((t * 0.1).sin() * 0.3, 0.05, -1.0);
    ctx.scene3d.camera.position = position;
    ctx.scene3d.camera.look_at(ahead);
    let rotation = ctx.scene3d.camera.rotation;
    let forward = (ahead - position).normalize();
    ctx.world
        .query::<(&mut Transform, &Pane)>()
        .for_each(|(transform, pane)| {
            transform.position = position + forward * pane.0;
            transform.rotation = rotation;
        });
}

fn main() {
    let fullscreen = std::env::var("FULLSCREEN").is_ok_and(|v| v == "1");
    Game::new("Ponko: light shafts", 960, 540)
        .fullscreen(fullscreen)
        .system(camera)
        .setup(|ctx| {
            ctx.scene3d.camera.far = 600.0;
            // Low morning sun, ahead of the camera: the mist glows toward it.
            ctx.scene3d.lighting.sun_direction = vec3(0.25, -0.35, 1.0).normalize();
            ctx.scene3d.lighting.shadows = true;
            let measured = ["PONKO_BENCH", "GLASS"]
                .iter()
                .any(|name| std::env::var_os(name).is_some());
            let sky = &mut ctx.scene3d.sky;
            sky.fog_density = if measured { 0.015 } else { 0.004 };
            sky.fog_height = 1.0;
            sky.fog_falloff = 12.0;
            sky.fog_sun_glow = 0.12;
            sky.fog_sun_focus = 0.6;
            let mode = std::env::var("SHAFTS").ok().and_then(|n| mode_named(&n));
            set_mode(ctx, mode.unwrap_or((1.0, LightShaftMode::InMaterial)));
            if std::env::var("TAA").map_or(true, |v| v != "0") {
                ctx.scene3d.post.anti_aliasing = AntiAliasing::Taa;
            }
            if let Some(scale) = std::env::var("RENDER_SCALE").ok().and_then(|s| s.parse().ok()) {
                ctx.scene3d.pin_render_scale(scale);
            }
            if let Ok(name) = std::env::var("UPSCALER") {
                ctx.scene3d.post.upscaler = match name.as_str() {
                    "metalfx-temporal" => Upscaler::MetalFxTemporal,
                    "metalfx-spatial" => Upscaler::MetalFxSpatial,
                    "fsr" => Upscaler::Fsr,
                    "temporal" => Upscaler::Temporal,
                    _ => Upscaler::Bilinear,
                };
            }

            let ground = ctx.gfx.create_material(MaterialDesc::color(Color::hex(0x3F4A2E)));
            let bark = ctx.gfx.create_material(MaterialDesc::color(Color::hex(0x4A3826)));
            let leaves = ctx.gfx.create_material(MaterialDesc::color(Color::hex(0x2E5A2A)));
            let water = ctx.gfx.create_material(
                MaterialDesc::color(Color::rgba(0.1, 0.25, 0.3, 0.6))
                    .with_roughness(0.05)
                    .with_blend(Blend::Transparent),
            );
            let glass = ctx.gfx.create_material(
                MaterialDesc::color(Color::rgba(0.85, 0.95, 1.0, 0.12))
                    .with_roughness(0.1)
                    .with_blend(Blend::Transparent)
                    .with_double_sided(true),
            );
            let plane = ctx.gfx.create_mesh(&MeshData::plane(400.0), ground);
            ctx.world.spawn((Transform::default(), Model::new(plane)));
            // A lake under the left half of the view.
            let lake = ctx.gfx.create_mesh(&MeshData::plane(1.0), water);
            ctx.world.spawn((
                Transform {
                    scale: vec3(60.0, 1.0, 200.0),
                    ..Transform::at(vec3(-34.0, 0.3, -40.0))
                },
                Model::new(lake),
            ));
            // The forest: trunks with a block of leaves on each.
            let cube = MeshData::cube(1.0);
            let trunk = ctx.gfx.create_mesh(&cube, bark);
            let crown = ctx.gfx.create_mesh(&cube, leaves);
            for i in 0..400u32 {
                let x = (i % 20) as f32 * 7.0 - 66.0 + hash(i) * 4.0;
                let z = 20.0 - (i / 20) as f32 * 7.0 - hash(i + 1000) * 4.0;
                if x.abs() < 4.0 && z > -10.0 {
                    continue; // the camera's path
                }
                let height = 10.0 + hash(i + 2000) * 8.0;
                ctx.world.spawn((
                    Transform {
                        scale: vec3(0.7, height, 0.7),
                        ..Transform::at(vec3(x, height * 0.5, z))
                    },
                    Model::new(trunk),
                ));
                let size = 3.0 + hash(i + 3000) * 3.0;
                ctx.world.spawn((
                    Transform {
                        scale: vec3(size, size * 0.6, size),
                        ..Transform::at(vec3(x, height, z))
                    },
                    Model::new(crown),
                ));
            }
            // Three panes of glass in front of the camera, covering the view.
            if !measured {
                return;
            }
            let pane = ctx.gfx.create_mesh(&cube, glass);
            for distance in [1.5, 2.0, 2.5] {
                ctx.world.spawn((
                    Transform {
                        scale: vec3(8.0, 6.0, 0.02),
                        ..Transform::default()
                    },
                    Model::new(pane),
                    Pane(distance),
                ));
            }
        })
        .system(|ctx: &mut Ctx| {
            if let Ok(path) = std::env::var("SHOT")
                && ctx.time.frame() == 120
            {
                ctx.gfx.save_screenshot(path);
            }
            if std::env::var_os("SHOT").is_some() && ctx.time.frame() > 125 {
                ctx.quit();
            }
        })
        .run();
}
