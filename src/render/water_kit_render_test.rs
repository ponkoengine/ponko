//! Offscreen GPU tests of the water kit's newer parts, on a whole game
//! context drawn by the production renderer into a texture (no window):
//! waves from a spectrum (the GPU's FFT works out the field the CPU does,
//! a GPU without compute shaders gets the CPU's field uploaded, the drawn
//! surface is where the CPU height query says, the sea has waves) and
//! contact ripples on a WebGL2-class GPU (the CPU's simulation leaves what
//! the compute pass does). `spectrum_waves_cost` (ignored, run by hand)
//! measures what the spectrum costs at each size. Skips without a GPU.
use super::gpu::Renderer;
use super::regression_stage::{REFERENCE, luma, mean_color};
use super::render_test_support::*;
use crate::d3::Transform as Transform3D;
use crate::prelude::*;
use crate::render::{FrameStatus, GpuTier, MaterialDesc, Model, TargetCamera, Tonemap};
use crate::time::FrameTiming;
use crate::water::{
    SpectrumParts, Water, WaterDesc, WaterGlint, WaterQuality, WaterReflection, WaveSpectrum, Waves, shaders,
    water_mesh,
};

/// A game context whose renderer draws offscreen, on a device with
/// `tier`'s limits (`None`: a desktop game's), with GPU timestamps if
/// `timestamps` and the adapter has them. `None` without a GPU.
pub(super) fn offscreen(size: (u32, u32), tier: Option<GpuTier>, timestamps: bool) -> Option<Box<Ctx>> {
    let gpu = gpu_with(|adapter| {
        let engine = wgpu::Limits {
            max_sampled_textures_per_shader_stage: adapter.limits().max_sampled_textures_per_shader_stage.clamp(16, 24),
            ..wgpu::Limits::default()
        };
        Ok(wgpu::DeviceDescriptor {
            required_limits: tier.map_or(engine.clone(), |t| t.device_limits(engine)),
            // Block-compressed textures as a desktop game has them.
            required_features: adapter.features()
                & match (timestamps, tier) {
                    (true, _) => wgpu::Features::TIMESTAMP_QUERY,
                    (false, None) => wgpu::Features::TEXTURE_COMPRESSION_BC,
                    (false, Some(_)) => wgpu::Features::empty(),
                },
            ..Default::default()
        })
    })?;
    let mut ctx = Box::new(Ctx::new(1.0 / 60.0, Vec2::new(size.0 as f32, size.1 as f32)));
    ctx.audio.headless = true;
    ctx.gfx.renderer = Some(Renderer::offscreen(gpu, size));
    // Behind everything, the flat sky's colour (as the kit's other suite).
    ctx.gfx.clear(Color::rgb(0.55, 0.7, 0.95));
    let scene = &mut ctx.scene3d;
    scene.post.bloom = 0.0;
    scene.post.tonemap = Tonemap::None;
    scene.sky.atmosphere = false;
    scene.sky.sky_color = Color::rgb(0.55, 0.7, 0.95);
    scene.sky.ground_color = Color::rgb(0.35, 0.3, 0.25);
    let lighting = &mut scene.lighting;
    lighting.shadows = false;
    lighting.sun_direction = vec3(-0.45, -0.6, -0.65);
    lighting.sun_color = Color::WHITE;
    lighting.sun_intensity = 2.5;
    lighting.ambient_intensity = 1.0;
    Some(ctx)
}

/// One frame as a headless game runs it: the clock moves on a 60th of a
/// second, one fixed step, the water kit's update runs, the frame is drawn.
pub(super) fn frame(ctx: &mut Ctx) {
    ctx.begin_frame(FrameTiming {
        dt: 1.0 / 60.0,
        seconds: 1.0 / 60.0,
        fixed_steps: 1,
        alpha: 0.0,
        game: 1.0 / 60.0,
    });
    ctx.time.advance_tick();
    crate::water::update_water(ctx);
    assert_eq!(ctx.render_frame(), FrameStatus::Offscreen, "the frame was drawn");
}

/// One frame of `dt` seconds on the engine's clock at the game's speed
/// (`ctx.time.pause`, `resume`, `set_speed`, as `game::frame_timing`
/// feeds it): its fixed steps, the water kit's update, the frame drawn.
fn clocked_frame(ctx: &mut Ctx, clock: &mut crate::time::Clock, dt: f64) {
    let mut timing = clock.advance(dt, ctx.time.effective_sim_speed());
    timing.fixed_steps += ctx.time.take_pending_steps();
    ctx.begin_frame(timing);
    for _ in 0..timing.fixed_steps {
        ctx.time.advance_tick();
    }
    crate::water::update_water(ctx);
    assert_eq!(ctx.render_frame(), FrameStatus::Offscreen, "the frame was drawn");
}

/// The frame as an image (a screenshot of the next frame).
pub(super) fn image(ctx: &mut Ctx, name: &str) -> Image {
    let path = std::env::temp_dir().join(format!("ponko-water-kit-{}-{name}.png", std::process::id()));
    ctx.gfx.save_screenshot(&path);
    frame(ctx);
    let png = ::image::open(&path).expect("the screenshot was saved").to_rgba8();
    let _ = std::fs::remove_file(&path);
    let image = Image {
        width: png.width(),
        height: png.height(),
        rgba: png.into_raw(),
    };
    keep_image(&image);
    image
}

/// The texels of render target `target` as the GPU holds them (RGBA half
/// floats, row by row).
fn read_target(ctx: &Ctx, target: crate::render::RenderTarget) -> Vec<[f32; 4]> {
    let renderer = ctx.gfx.renderer.as_ref().expect("an offscreen renderer");
    let (device, queue, texture) = renderer.texture_for_test(target.texture().id);
    let bytes = read_texture(device, queue, texture.expect("the target is on the GPU"));
    bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|p| std::array::from_fn(|i| half::f16::from_le_bytes([p[2 * i], p[2 * i + 1]]).to_f32()))
        .collect()
}

/// A sea from a spectrum, on a small square (64 texels) so the CPU's
/// FFT is quick in a debug build.
fn spectrum_sea() -> WaterDesc {
    WaterDesc {
        ripples: false,
        underwater: false,
        ..WaterDesc::sea(0.0, vec2(0.8, -0.6), 1.5)
            .with_waves(Waves::spectrum(
                WaveSpectrum::new(vec2(8.0, -6.0), 1.5).with_tile(96.0, 64),
            ))
            .with_quality(WaterQuality::High)
            .with_reflection(WaterReflection::Sky)
    }
}

/// The largest difference between the GPU's field and the CPU's at `t`,
/// per channel (height, sway x, sway z).
fn field_error(gpu: &[[f32; 4]], water: &Water, t: f32) -> [f32; 3] {
    let cpu = water.desc().waves.spectrum_field().unwrap().field(t, false);
    let mut worst = [0.0f32; 3];
    for (g, c) in gpu.iter().zip(&cpu.texels) {
        for i in 0..3 {
            worst[i] = worst[i].max((g[i] - c[i]).abs());
        }
    }
    worst
}

/// The field target of the water on `entity`, and whether the GPU's
/// passes make it.
fn field_of(ctx: &Ctx, entity: Entity) -> (crate::render::RenderTarget, bool) {
    let water = ctx.world.get::<Water>(entity).unwrap();
    let SpectrumParts { field, gpu } = water.parts().spectrum.expect("waves from a spectrum have a field");
    (field, gpu.is_some())
}

/// Spawns `desc` and draws `frames` frames; returns the GPU's field and
/// how far it is from the CPU's now and a second later (the negative
/// control), and whether the GPU's passes made it.
fn spectrum_field(tier: Option<GpuTier>, frames: usize) -> Option<([f32; 3], [f32; 3], bool, f32)> {
    let mut ctx = offscreen((64, 64), tier, false)?;
    ctx.scene3d.camera.position = vec3(0.0, 6.0, 10.0);
    ctx.scene3d.camera.look_at(Vec3::ZERO);
    let e = Water::spawn(&mut ctx, spectrum_sea());
    for _ in 0..frames {
        frame(&mut ctx);
    }
    let t = ctx.world.get::<Water>(e).unwrap().drawn_time(&ctx.time);
    let (target, on_gpu) = field_of(&ctx, e);
    let gpu = read_target(&ctx, target);
    let water = ctx.world.get::<Water>(e).unwrap();
    let highest = gpu.iter().map(|g| g[0].abs()).fold(0.0, f32::max);
    Some((
        field_error(&gpu, water, t),
        field_error(&gpu, water, t + 1.0),
        on_gpu,
        highest,
    ))
}

#[test]
fn the_gpu_fft_works_out_the_field_the_cpu_does() {
    let Some(gpu) = gpu() else { return };
    if !needs(&gpu.device, crate::render::GpuFeature::Compute) {
        return;
    }
    drop(gpu);
    let Some((now, later, on_gpu, highest)) = spectrum_field(None, 5) else {
        return;
    };
    eprintln!("GPU FFT vs CPU FFT: worst {now:?} m (a second off: {later:?} m), highest {highest} m");
    assert!(on_gpu, "a GPU with compute shaders runs the FFT passes");
    assert!(highest > 0.6, "the field has waves: up to {highest} m");
    // Half floats in every one of the 13 passes: millimetres.
    assert!(
        now.iter().all(|e| *e < 0.02),
        "the GPU's field is the CPU's to 2 cm: {now:?}"
    );
    assert!(later[0] > 0.2, "a second later the waves have moved on: {later:?}");
}

#[test]
fn without_compute_shaders_the_cpu_uploads_the_same_field() {
    let Some((now, later, on_gpu, highest)) = spectrum_field(Some(GpuTier::WebGl2), 3) else {
        return;
    };
    eprintln!("uploaded vs CPU field: worst {now:?} m (a second off: {later:?} m), highest {highest} m");
    assert!(!on_gpu, "WebGL2 has no compute passes: the CPU works the field out");
    assert!(highest > 0.6, "the uploaded field has waves: up to {highest} m");
    assert!(now.iter().all(|e| *e < 0.005), "only half floats' rounding: {now:?}");
    assert!(later[0] > 0.2, "a second later the waves have moved on: {later:?}");
}

#[test]
fn a_paused_or_sped_up_sea_is_drawn_on_the_simulations_clock() {
    // Floating bodies ride the waves at the simulation's time: after a
    // pause and at double speed the field drawn (by the GPU's FFT, or
    // uploaded by the CPU from the steps' moments) is still the CPU's at
    // the drawn time, not at the frame's.
    for tier in [None, Some(GpuTier::WebGl2)] {
        let Some(mut ctx) = offscreen((64, 64), tier, false) else {
            return;
        };
        ctx.scene3d.camera.position = vec3(0.0, 6.0, 10.0);
        ctx.scene3d.camera.look_at(Vec3::ZERO);
        let e = Water::spawn(&mut ctx, spectrum_sea());
        let mut clock = crate::time::Clock::new(60);
        let dt = |i: u32| (0.75 + 0.5 * f64::from((i * 7919) % 101) / 100.0) / 90.0;
        let check = |ctx: &Ctx, when: &str| {
            let water = ctx.world.get::<Water>(e).unwrap();
            let t = water.drawn_time(&ctx.time);
            let (target, on_gpu) = field_of(ctx, e);
            let gpu = read_target(ctx, target);
            let (now, frame_clock) = (
                field_error(&gpu, water, t),
                field_error(&gpu, water, ctx.time.elapsed() as f32),
            );
            eprintln!(
                "{tier:?} {when}: drawn at {t} s, frame clock {} s: off {now:?} m (at the frame's time: {frame_clock:?} m)",
                ctx.time.elapsed()
            );
            // The GPU's FFT where the device has compute shaders: not on
            // WebGL2's limits, whether this test asks for them or
            // `PONKO_GPU_TIER=webgl2` forces them on the whole run.
            let computes = ctx
                .gfx
                .gpu_capabilities()
                .is_some_and(|c| c.available(crate::render::GpuFeature::Compute));
            assert!(tier.is_none() || !computes, "{tier:?}: WebGL2's limits have no compute");
            assert_eq!(
                on_gpu, computes,
                "{tier:?} {when}: the FFT runs on the GPU where it computes"
            );
            // The GPU's half-float FFT (as `the_gpu_fft_works_out_the_field_the_cpu_does`),
            // or the upload's blend of two steps (a few mm) and half floats.
            assert!(
                now.iter().all(|e| *e < 0.02),
                "{tier:?} {when}: the field drawn is the CPU's at the drawn time: {now:?}"
            );
            assert!(
                frame_clock[0] > 0.2,
                "{tier:?} {when}: not the frame clock's waves: {frame_clock:?}"
            );
        };
        for i in 0..20 {
            clocked_frame(&mut ctx, &mut clock, dt(i));
        }
        ctx.time.pause();
        for _ in 0..6 {
            clocked_frame(&mut ctx, &mut clock, 0.2);
        }
        check(&ctx, "paused 1.2 s");
        ctx.time.resume();
        ctx.time.set_speed(2.0);
        for i in 20..50 {
            clocked_frame(&mut ctx, &mut clock, dt(i));
        }
        check(&ctx, "resumed at double speed");
    }
}

/// The probe's surface: each drawn point writes where it is, unlit and
/// opaque, scaled into the range where half floats are finest (x and z
/// over 32 m, height over 8 m, plus one so the water is never zero).
const PROBE_SURFACE: &str = "
fn surface(s: Surface) -> Surface {
    var out = s;
    out.unlit = true;
    out.albedo = vec3<f32>(0.0);
    out.emissive = vec3<f32>(s.world.x / 32.0 + 0.5, s.world.y / 8.0 + 1.0, s.world.z / 32.0 + 0.5);
    return out;
}";

#[test]
fn the_drawn_spectrum_waves_are_where_the_cpu_height_query_says() {
    for tier in [None, Some(GpuTier::WebGl2)] {
        let Some(mut ctx) = offscreen((64, 64), tier, false) else {
            return;
        };
        ctx.scene3d.sky.sky_color = Color::BLACK;
        ctx.scene3d.sky.ground_color = Color::BLACK;
        ctx.gfx.clear(Color::BLACK);
        // The sea's own surface is hidden; a patch 28 m across, drawn by
        // the kit's vertex hook over the same field, is seen from straight
        // above by a target camera that keeps HDR values.
        let e = Water::spawn(&mut ctx, spectrum_sea());
        let surface = crate::water::shown_by(&ctx.world, e).unwrap();
        ctx.world.despawn(surface);
        let (field, _) = field_of(&ctx, e);
        let water = ctx.world.get::<Water>(e).unwrap();
        let desc = WaterDesc {
            follow_camera: false,
            center: Vec2::ZERO,
            size: vec2(28.0, 28.0),
            ..water.desc().clone()
        };
        let source = format!(
            "// ponko: material inputs\n{}{}{}{PROBE_SURFACE}",
            shaders::wave_library(&desc.waves),
            shaders::WAVES_TIME,
            shaders::VERTEX
        );
        let shader = ctx.gfx.create_shader("water probe", &source);
        let probe = ctx.gfx.create_material(literal!(MaterialDesc {
            shader: Some(shader),
            double_sided: true,
            texture: Some(field.texture()),
            ..Default::default()
        }));
        let mesh = ctx.gfx.create_mesh(&water_mesh(&desc), probe);
        ctx.world.spawn((Transform3D::default(), Model::new(mesh)));
        let target = ctx.gfx.create_render_target(96, 96);
        let mut camera = ctx.scene3d.camera;
        camera.position = vec3(0.0, 60.0, 0.0);
        camera.look_at(vec3(0.0, 0.0, -0.001));
        camera.fov_y = 0.3;
        ctx.scene3d
            .passes
            .target_cameras
            .push(TargetCamera::new(camera, target));
        for _ in 0..4 {
            frame(&mut ctx);
        }
        let t = ctx.world.get::<Water>(e).unwrap().drawn_time(&ctx.time);
        let drawn: Vec<(Vec2, f32)> = read_target(&ctx, target)
            .iter()
            .filter(|p| p[1] > 0.5)
            .map(|p| (vec2((p[0] - 0.5) * 32.0, (p[2] - 0.5) * 32.0), (p[1] - 1.0) * 8.0))
            .collect();
        assert!(drawn.len() > 5000, "the probe saw the water: {} texels", drawn.len());
        let water = ctx.world.get::<Water>(e).unwrap();
        let off = |at: f32| {
            drawn
                .iter()
                .map(|&(p, h)| (h - water.desc().waves.height_at(p, at)).abs())
                .fold(0.0f32, f32::max)
        };
        let (lo, hi) = drawn
            .iter()
            .fold((f32::MAX, f32::MIN), |(lo, hi), &(_, h)| (lo.min(h), hi.max(h)));
        let (worst, later) = (off(t), off(t + 1.0));
        eprintln!(
            "{tier:?}: drawn vs CPU height: {} texels from {lo} to {hi} m, worst {worst} m (a second off: {later} m)",
            drawn.len()
        );
        // The tolerance: the mesh's flat triangles (vertices 18 cm apart
        // over texels 1.5 m apart), the GPU's half-float field (a few mm)
        // and half floats' rounding of the values read back (under 8 mm of
        // height and 16 mm along the ground, times the slope).
        assert!(
            worst < 0.04,
            "{tier:?}: the drawn surface is within 4 cm of the CPU height: off by up to {worst} m"
        );
        assert!(hi - lo > 0.5, "{tier:?}: and it has waves: {lo} to {hi}");
        assert!(later > 0.2, "{tier:?}: a different time's waves are off: {later} m");
    }
}

#[test]
fn waves_of_the_table_are_drawn_on_the_simulations_clock() {
    let Some(mut ctx) = offscreen((64, 64), None, false) else {
        return;
    };
    ctx.scene3d.sky.sky_color = Color::BLACK;
    ctx.scene3d.sky.ground_color = Color::BLACK;
    ctx.gfx.clear(Color::BLACK);
    // As above: the sea itself is hidden, a patch of it is drawn by the
    // kit's vertex hook with the values the sea's own material has.
    let e = Water::spawn(&mut ctx, WaterDesc::sea(0.0, vec2(0.8, -0.6), 1.5));
    let surface = crate::water::shown_by(&ctx.world, e).unwrap();
    ctx.world.despawn(surface);
    let desc = WaterDesc {
        follow_camera: false,
        center: Vec2::ZERO,
        size: vec2(28.0, 28.0),
        ..ctx.world.get::<Water>(e).unwrap().desc().clone()
    };
    let source = format!(
        "// ponko: material inputs\n{}{}{}{PROBE_SURFACE}",
        shaders::wave_library(&desc.waves),
        shaders::WAVES_TIME,
        shaders::VERTEX
    );
    let shader = ctx.gfx.create_shader("water probe", &source);
    let mut material = literal!(MaterialDesc {
        shader: Some(shader),
        double_sided: true,
        custom_inputs: ctx.world.get::<Water>(e).unwrap().surface_inputs(),
        ..Default::default()
    });
    let probe = ctx.gfx.create_material(material);
    let mesh = ctx.gfx.create_mesh(&water_mesh(&desc), probe);
    ctx.world.spawn((Transform3D::default(), Model::new(mesh)));
    let target = ctx.gfx.create_render_target(96, 96);
    let mut camera = ctx.scene3d.camera;
    camera.position = vec3(0.0, 60.0, 0.0);
    camera.look_at(vec3(0.0, 0.0, -0.001));
    camera.fov_y = 0.3;
    ctx.scene3d
        .passes
        .target_cameras
        .push(TargetCamera::new(camera, target));
    let mut clock = crate::time::Clock::new(60);
    let mut check = |ctx: &mut Ctx, when: &str| {
        // The frame that shows the values of the last update.
        material.custom_inputs = ctx.world.get::<Water>(e).unwrap().surface_inputs();
        ctx.gfx.update_material(probe, material);
        assert_eq!(ctx.render_frame(), FrameStatus::Offscreen);
        let water = ctx.world.get::<Water>(e).unwrap();
        let drawn = read_target(ctx, target);
        let off = |t: f32| {
            drawn
                .iter()
                .filter(|p| p[1] > 0.5)
                .map(|p| {
                    let at = vec2((p[0] - 0.5) * 32.0, (p[2] - 0.5) * 32.0);
                    ((p[1] - 1.0) * 8.0 - water.height_at(at, t)).abs()
                })
                .fold(0.0f32, f32::max)
        };
        let t = water.drawn_time(&ctx.time);
        let (now, frame_clock) = (off(t), off(ctx.time.elapsed() as f32));
        eprintln!("{when}: drawn at {t} s, off {now} m (at the frame's time: {frame_clock} m)");
        assert!(now < 0.04, "{when}: off by {now} m");
        frame_clock
    };
    for _ in 0..40 {
        clocked_frame(&mut ctx, &mut clock, 1.0 / 90.0);
    }
    check(&mut ctx, "running");
    ctx.time.pause();
    for _ in 0..100 {
        clocked_frame(&mut ctx, &mut clock, 1.0 / 90.0);
    }
    let frame_clock = check(&mut ctx, "paused 1.1 s");
    assert!(frame_clock > 0.2, "the frame's clock went on: {frame_clock} m");
    ctx.time.resume();
    ctx.time.set_speed(2.0);
    for _ in 0..50 {
        clocked_frame(&mut ctx, &mut clock, 1.0 / 90.0);
    }
    check(&mut ctx, "at double speed");
}

/// The sixth frame of a sea seen from `eye`, and how many pipelines the
/// frames after the third built. Before the fourth, the world's origin
/// moves by `shift`, and with `follow` false the water isn't told.
fn sea_across_a_shift(waves: &Waves, eye: Vec3, shift: Vec3, follow: bool, name: &str) -> Option<(Image, usize)> {
    let mut ctx = offscreen((160, 160), None, false)?;
    ctx.scene3d.camera.position = eye;
    ctx.scene3d.camera.look_at(eye + vec3(0.0, -2.0, -6.0));
    let sand = ctx
        .gfx
        .create_material(MaterialDesc::color(Color::rgb(0.7, 0.6, 0.4)).with_roughness(1.0));
    let ground = ctx.gfx.create_mesh(&crate::render::MeshData::plane(80.0), sand);
    ctx.world
        .spawn((Transform3D::at(vec3(0.0, -5.0, 0.0)), Model::new(ground)));
    let sea = WaterDesc {
        underwater: true,
        ..spectrum_sea().with_waves(waves.clone())
    };
    let e = Water::spawn(&mut ctx, sea);
    for _ in 0..3 {
        frame(&mut ctx);
    }
    crate::origin::shift(&mut ctx, shift);
    if !follow {
        let origin = ctx.gfx.world_origin().position();
        ctx.world.get_mut::<Water>(e).unwrap().pretend_followed(origin);
    }
    let mut built = 0;
    for _ in 0..3 {
        frame(&mut ctx);
        built += ctx.perf.render_stats().pipelines_built;
    }
    Some((image(&mut ctx, name), built))
}

#[test]
fn an_origin_shift_compiles_nothing_and_the_sea_looks_the_same() {
    /// The same sea, but for the rounding of its patterns' places.
    const SAME: Tolerance = Tolerance {
        channel: 2,
        outliers: 0.01,
        edge: 1,
    };
    let table = Waves::sea(vec2(0.6, -1.0), 1.0);
    let spectrum = Waves::spectrum(WaveSpectrum::new(vec2(8.0, -6.0), 1.5).with_tile(96.0, 64));
    let far = vec3(1537.0, 0.0, -911.0);
    for (kind, waves) in [("table", &table), ("spectrum", &spectrum)] {
        for (side, eye) in [("above", vec3(0.0, 4.0, 8.0)), ("below", vec3(0.0, -3.0, 8.0))] {
            let shot = |shift: Vec3, follow: bool, name: &str| {
                sea_across_a_shift(waves, eye, shift, follow, &format!("shift_{kind}_{side}_{name}"))
            };
            let Some((stayed, _)) = shot(Vec3::ZERO, true, "stayed") else {
                return;
            };
            let (moved, built) = shot(far, true, "moved").unwrap();
            assert_eq!(built, 0, "{kind}, {side}: pipelines built after the shift");
            let off = diff_within(&moved, &stayed, SAME);
            assert!(off.within(SAME), "{kind}, {side}: the sea changed: {off}");
            // The negative control: waves that didn't follow are told apart.
            let (stuck, _) = shot(far, false, "stuck").unwrap();
            let off = diff_within(&stuck, &stayed, SAME);
            assert!(!off.within(SAME), "{kind}, {side}: the check compares nothing: {off}");
        }
    }
}

/// How much the water's brightness changes at the scale of waves (as the
/// kit's other suite measures it): the lower half, blurred, each spot's
/// distance from its row's mean.
fn swell(image: &Image, r: u32) -> f32 {
    let (mut sum, mut n) = (0.0, 0.0);
    for y in (image.height / 2..image.height - r).step_by(2) {
        let row: Vec<f32> = (r..image.width - r)
            .step_by(2)
            .map(|x| luma(mean_color(image, x, y, r)))
            .collect();
        let mean = row.iter().sum::<f32>() / row.len() as f32;
        sum += row.iter().map(|v| (v - mean).abs()).sum::<f32>();
        n += row.len() as f32;
    }
    sum / n
}

/// The sea from `waves`, seen from 4 m up, after three frames.
fn sea_image(waves: Waves, name: &str) -> Option<(Image, wgpu::AdapterInfo)> {
    let mut ctx = offscreen((160, 160), None, false)?;
    ctx.scene3d.camera.position = vec3(0.0, 4.0, 8.0);
    ctx.scene3d.camera.look_at(vec3(0.0, 0.0, -12.0));
    Water::spawn(&mut ctx, spectrum_sea().with_waves(waves));
    for _ in 0..2 {
        frame(&mut ctx);
    }
    let image = image(&mut ctx, name);
    let info = ctx.gfx.renderer.as_ref().unwrap().texture_for_test(0).0.adapter_info();
    Some((image, info))
}

#[test]
fn a_sea_from_a_spectrum_has_waves() {
    let rough_sea = Waves::spectrum(WaveSpectrum::new(vec2(8.0, -6.0), 2.5).with_tile(128.0, 128));
    let Some((image, info)) = sea_image(rough_sea, "spectrum") else {
        return;
    };
    let Some((calm, _)) = sea_image(Waves::none(), "flat") else {
        return;
    };
    let (rough, still) = (swell(&image, 8), swell(&calm, 8));
    eprintln!("spectrum sea: swell {rough} with waves, {still} flat");
    assert!(rough > 3.5, "waves light and shade the sea: {rough}");
    assert!(
        still < rough * 0.6,
        "flat water has only fine ripples: {still} vs {rough}"
    );
    check_reference(
        "water_spectrum_sea",
        &image,
        REFERENCE,
        "Water kit sea (High, sky reflection, crest foam) with Waves::spectrum: wind (8, -6) m/s, 2.5 m \
         significant height, a 128 m square of 128 texels, choppiness 1, seed 1; mesh following the camera; \
         sky-coloured background, flat sky light (0.55, 0.7, 0.95), sun (-0.45, -0.6, -0.65) at 2.5, ambient 1, \
         no tonemapping; camera at (0, 4, 8) looking at (0, 0, -12); 160x160, the offscreen game renderer \
         (4x multisampling); frame 3 at 60 fps.",
        &info,
    );
    reference_rejects("water_spectrum_sea", &calm, REFERENCE, "the waves off");
}

#[test]
fn far_wave_crests_stay_lit_from_above() {
    let Some(mut ctx) = offscreen((640, 360), None, false) else {
        return;
    };
    let sea = WaterDesc {
        ripples: false,
        underwater: false,
        ..WaterDesc::sea(0.0, vec2(-0.8, 0.5), 1.2)
    };
    Water::spawn(&mut ctx, sea);

    let camera = &mut ctx.scene3d.camera;
    camera.position = vec3(-8.0, 9.0, 22.0);
    camera.rotation = Quat::from_rotation_y(-1.2) * Quat::from_rotation_x(-0.25);
    for _ in 0..2 {
        frame(&mut ctx);
    }
    let above = image(&mut ctx, "crests from above");
    // The far strip just below the skyline reflects the bright sky at
    // grazing angles. The dark underside has almost no red light.
    let dark_crest = |[red, _, _, _]: [u8; 4]| red < 32;
    let dark_above = above.fraction(32..608, 103..146, dark_crest);
    let visible_sea = above.fraction(32..608, 140..146, |[red, _, _, _]| red < 125);

    // Negative control: look at the corresponding strip from below,
    // outside Snell's window, where the dark underside belongs.
    let camera = &mut ctx.scene3d.camera;
    camera.position.y = -9.0;
    camera.rotation = Quat::from_rotation_y(-1.2) * Quat::from_rotation_x(0.25);
    let below = image(&mut ctx, "crests from below");
    let dark_below = below.fraction(32..608, 214..257, dark_crest);

    eprintln!(
        "far sea dark pixels: {:.2}% above, {:.2}% below",
        dark_above * 100.0,
        dark_below * 100.0
    );
    assert!(
        visible_sea > 0.5,
        "water covers the lower part of the strip: {visible_sea}"
    );
    assert!(
        dark_below > 0.7,
        "the underside at grazing angles is dark: {dark_below}"
    );
    assert!(dark_above < 0.002, "dark patches on the far sea: {dark_above}");
}

/// A lake under a low sun, seen looking towards it (the glint is on the
/// water about 8 m ahead), with the glint settings `glint` (strength, sharpness;
/// `None`: spawned without any, as before), after three frames.
fn glint_image(glint: Option<(f32, f32)>, name: &str) -> Option<Image> {
    let mut ctx = offscreen((192, 192), None, false)?;
    // The sun is 17 degrees up, in front of the camera.
    ctx.scene3d.lighting.sun_direction = vec3(0.0, -0.3, -1.0);
    ctx.scene3d.lighting.sun_intensity = 0.05;
    ctx.scene3d.camera.position = vec3(0.0, 2.5, 0.0);
    ctx.scene3d.camera.look_at(vec3(0.0, 0.0, 40.0));
    let lake = WaterDesc {
        ripples: false,
        underwater: false,
        ..WaterDesc::lake(vec2(0.0, 20.0), vec2(80.0, 80.0), 0.0).with_reflection(WaterReflection::Sky)
    };
    match glint {
        Some((strength, sharpness)) => {
            let e = Water::spawn_with_glint(&mut ctx, lake, WaterGlint::new(strength, sharpness));
            assert_eq!(
                ctx.world.get::<Water>(e).unwrap().glint(),
                WaterGlint::new(strength, sharpness)
            );
        }
        None => {
            Water::spawn(&mut ctx, lake);
        }
    }
    for _ in 0..2 {
        frame(&mut ctx);
    }
    Some(image(&mut ctx, name))
}

/// How much light the sun's glint adds in `image`: the luma over the same
/// scene without it (`bare`), summed over the pixels it brightens, the
/// brightest of them, and how many it brightens by more than 12 of 255.
fn glint_light(image: &Image, bare: &Image) -> (f32, f32, usize) {
    let (mut total, mut peak, mut wide) = (0.0f32, 0.0f32, 0usize);
    for y in 0..image.height {
        for x in 0..image.width {
            let more = (luma(mean_color(image, x, y, 0)) - luma(mean_color(bare, x, y, 0))).max(0.0);
            total += more;
            peak = peak.max(more);
            wide += usize::from(more > 12.0);
        }
    }
    (total, peak, wide)
}

#[test]
fn the_suns_glint_follows_its_strength_and_its_width() {
    let Some(bare) = glint_image(Some((0.0, 600.0)), "no glint") else {
        return;
    };
    let (Some(plain), Some(default)) = (glint_image(None, "plain"), glint_image(Some((1.0, 600.0)), "default")) else {
        return;
    };
    let (Some(soft), Some(wide), Some(narrow)) = (
        glint_image(Some((0.25, 600.0)), "a quarter of the strength"),
        glint_image(Some((1.0, 150.0)), "a wider glint"),
        glint_image(Some((1.0, 2400.0)), "a narrower glint"),
    ) else {
        return;
    };
    let (full, soft_light, wide_light, narrow_light) = (
        glint_light(&default, &bare),
        glint_light(&soft, &bare),
        glint_light(&wide, &bare),
        glint_light(&narrow, &bare),
    );
    eprintln!(
        "glint light (total, peak, pixels over 12): default {full:?}, quarter strength {soft_light:?}, \
         wider {wide_light:?}, narrower {narrow_light:?}"
    );
    // The control: the explicit defaults are the water as it always was.
    assert_eq!(
        glint_light(&plain, &default),
        (0.0, 0.0, 0),
        "the default glint draws the picture a water spawned without one does"
    );
    assert!(full.1 > 40.0 && full.2 >= 4, "the default glint is there: {full:?}");
    assert!(
        soft_light.0 < full.0 * 0.5 && soft_light.1 < full.1 * 0.5,
        "a quarter of the strength gives about a quarter of the light: {soft_light:?} vs {full:?}"
    );
    assert!(
        wide_light.2 > full.2 + full.2 / 3 && wide_light.1 < full.1 * 0.6,
        "a lower exponent is a wider, dimmer glint: {wide_light:?} vs {full:?}"
    );
    assert!(
        narrow_light.2 < full.2 && narrow_light.1 > wide_light.1,
        "a higher exponent is a narrower glint: {narrow_light:?} vs {full:?}"
    );
}

/// A wide lake seen from `up` metres, straight at where it mirrors the sun,
/// with the glint at `strength`.
fn lake_from_above(up: f32, strength: f32) -> Option<Image> {
    let mut ctx = offscreen((160, 160), None, false)?;
    ctx.scene3d.lighting.sun_direction = vec3(0.0, -1.0, -0.5);
    ctx.scene3d.camera.far = 5000.0;
    ctx.scene3d.camera.position = vec3(0.0, up, 0.0);
    ctx.scene3d.camera.look_at(vec3(0.0, 0.0, up * 0.5));
    let lake = WaterDesc {
        ripples: false,
        underwater: false,
        ..WaterDesc::lake(Vec2::ZERO, Vec2::splat(6000.0), 0.0).with_reflection(WaterReflection::Sky)
    };
    Water::spawn_with_glint(&mut ctx, lake, WaterGlint::new(strength, 600.0));
    for _ in 0..2 {
        frame(&mut ctx);
    }
    Some(image(&mut ctx, &format!("lake from {up} m, glint {strength}")))
}

/// From high up the waves are too small for the pixels: flattened out, the
/// water was a mirror with one burning patch.
#[test]
fn from_high_up_the_suns_glint_is_a_sheen_and_not_a_patch() {
    let light = |up: f32| Some(glint_light(&lake_from_above(up, 1.0)?, &lake_from_above(up, 0.0)?));
    let (Some(near), Some(far)) = (light(4.0), light(800.0)) else {
        return;
    };
    eprintln!("glint light (total, peak, pixels over 12): from 4 m {near:?}, from 800 m {far:?}");
    assert!(near.1 > 120.0, "near by, points of the sun sparkle: {near:?}");
    assert!(far.1 < 90.0, "from high up nothing burns: {far:?}");
    assert!(far.0 > 1000.0, "but the sun still lies on the water: {far:?}");
}

#[test]
fn a_sea_goes_on_to_the_horizon() {
    let sea = |level: f32| {
        let mut ctx = offscreen((160, 160), None, false)?;
        ctx.scene3d.camera.far = 20_000.0;
        ctx.scene3d.camera.position = vec3(0.0, 100.0, 0.0);
        ctx.scene3d.camera.look_at(vec3(0.0, 100.0, -100.0));
        let sea = WaterDesc {
            ripples: false,
            underwater: false,
            ..WaterDesc::sea(level, Vec2::X, 1.0).with_reflection(WaterReflection::Sky)
        };
        Water::spawn(&mut ctx, sea);
        for _ in 0..2 {
            frame(&mut ctx);
        }
        Some(image(&mut ctx, &format!("sea at {level} m")))
    };
    // The control: a sea far over the camera leaves the lower half empty.
    let (Some(sea), Some(empty)) = (sea(0.0), sea(1.0e6)) else {
        return;
    };
    // Five pixels under the horizon is 1.5 km and more away.
    let covered = (0..160)
        .filter(|&x| (luma(mean_color(&sea, x, 84, 0)) - luma(mean_color(&empty, x, 84, 0))).abs() > 4.0)
        .count();
    eprintln!("covered {covered} of 160");
    assert!(covered > 150, "the sea ends before the horizon: {covered} of 160");
}

/// A lake with ripples, on a device with `tier`'s limits; touched in the
/// middle on the second frame, then drawn for `frames` more. Its ripple
/// field and whether a compute pass ran it.
fn touched_lake(tier: Option<GpuTier>, touch: Vec2, frames: usize) -> Option<(Vec<[f32; 4]>, bool, usize)> {
    let mut ctx = offscreen((64, 64), tier, false)?;
    ctx.scene3d.camera.position = vec3(0.0, 10.0, 12.0);
    ctx.scene3d.camera.look_at(Vec3::ZERO);
    let e = Water::spawn(
        &mut ctx,
        WaterDesc {
            underwater: false,
            ripple_area: 32.0,
            ..WaterDesc::lake(Vec2::ZERO, vec2(32.0, 32.0), 0.0)
                .with_reflection(WaterReflection::Sky)
                .with_quality(WaterQuality::Medium)
        },
    );
    frame(&mut ctx);
    ctx.world.get_mut::<Water>(e).unwrap().touch(touch, 1.0, 0.2);
    for _ in 0..frames {
        frame(&mut ctx);
    }
    let water = ctx.world.get::<Water>(e).unwrap();
    let ripples = water.parts().ripples.expect("the lake has ripples");
    let side = ripples.target.width() as usize;
    Some((read_target(&ctx, ripples.target), ripples.compute.is_some(), side))
}

/// The strongest ripple on a ring `r` texels from the middle.
fn ring(texels: &[[f32; 4]], side: usize, r: f32) -> f32 {
    (0..96)
        .map(|i| {
            let a = i as f32 / 96.0 * std::f32::consts::TAU;
            let (x, y) = (side as f32 / 2.0 + a.cos() * r, side as f32 / 2.0 + a.sin() * r);
            texels[y as usize * side + x as usize][0].abs()
        })
        .fold(0.0, f32::max)
}

#[test]
fn contact_ripples_spread_on_a_webgl2_class_gpu() {
    let Some((texels, compute, side)) = touched_lake(Some(GpuTier::WebGl2), Vec2::ZERO, 60) else {
        return;
    };
    assert!(!compute, "no compute pass on WebGL2: the CPU runs the ripples");
    let rings: Vec<f32> = (2..side / 2 - 2).map(|r| ring(&texels, side, r as f32)).collect();
    let (peak, strongest) = rings
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(i, v)| (i + 2, *v))
        .unwrap();
    let far = rings[rings.len() - 8..].iter().copied().fold(0.0, f32::max);
    eprintln!("WebGL2 ripples after 60 frames: strongest ring {peak} texels out ({strongest}), {far} at the edge");
    assert!(strongest > 0.005, "the ring carries the touch: {strongest}");
    assert!((8..=24).contains(&peak), "the ring is on its way out: {peak} texels");
    assert!(far < strongest * 0.05, "it hasn't reached the edge: {far}");
    // The negative control: a touch outside the field does nothing.
    let Some((quiet, _, _)) = touched_lake(Some(GpuTier::WebGl2), vec2(100.0, 0.0), 5) else {
        return;
    };
    assert!(quiet.iter().all(|t| t[0] == 0.0), "a touch outside makes no ripples");
}

#[test]
fn the_cpu_ripples_leave_what_the_compute_pass_does() {
    let Some(gpu) = gpu() else { return };
    if !needs(&gpu.device, crate::render::GpuFeature::Compute) {
        return;
    }
    drop(gpu);
    let Some((gpu_field, compute, side)) = touched_lake(None, vec2(3.0, -2.0), 15) else {
        return;
    };
    let Some((cpu_field, cpu_compute, cpu_side)) = touched_lake(Some(GpuTier::WebGl2), vec2(3.0, -2.0), 15) else {
        return;
    };
    assert!(compute && !cpu_compute, "one of each");
    assert_eq!(side, cpu_side, "the same field");
    let worst = gpu_field
        .iter()
        .zip(&cpu_field)
        .map(|(g, c)| (g[0] - c[0]).abs().max((g[1] - c[1]).abs()))
        .fold(0.0f32, f32::max);
    let highest = gpu_field.iter().map(|g| g[0].abs()).fold(0.0f32, f32::max);
    eprintln!("ripples, compute pass vs CPU: worst {worst} of up to {highest}");
    assert!(highest > 0.01, "the touch rippled the water: {highest}");
    assert!(
        worst < highest * 0.02,
        "the CPU's ripples are the compute pass's: off by {worst}"
    );
}

/// The ripple field of `e`: each texel's height, and where it is.
fn ripples_of(ctx: &Ctx, e: Entity) -> Vec<(Vec2, f32)> {
    let water = ctx.world.get::<Water>(e).unwrap();
    let desktop = !ctx.gfx.computes_as_fragments();
    assert_eq!(
        water.parts().ripples.unwrap().compute.is_some(),
        desktop,
        "the pass, or the CPU"
    );
    let (target, square) = (water.ripple_target().unwrap(), water.ripple_square());
    let side = target.width();
    let texel = square.z / side as f32;
    (read_target(ctx, target).iter().enumerate())
        .map(|(i, t)| {
            let at = vec2((i as u32 % side) as f32 + 0.5, (i as u32 / side) as f32 + 0.5);
            (square.truncate() + at * texel, t[0])
        })
        .collect()
}

/// How far out from `centre` the ring is: its texels' distance, weighed by
/// how high they stand, squared.
fn ring_radius(field: &[(Vec2, f32)], centre: Vec2) -> f32 {
    let (mut far, mut all) = (0.0, 0.0);
    for (at, h) in field {
        far += at.distance(centre) * h * h;
        all += h * h;
    }
    far / all
}

#[test]
fn rings_spread_as_fast_at_any_frame_rate_and_stop_with_the_game() {
    for tier in [None, Some(GpuTier::WebGl2)] {
        let mut radii = Vec::new();
        for fps in [30.0, 60.0, 144.0] {
            let Some(mut ctx) = offscreen((160, 160), tier, false) else {
                return;
            };
            ctx.scene3d.camera.position = vec3(0.0, 3.5, 9.0);
            ctx.scene3d.camera.look_at(Vec3::ZERO);
            let desc = WaterDesc::lake(Vec2::ZERO, vec2(20.0, 20.0), 0.0)
                .with_reflection(WaterReflection::Sky)
                .with_waves(Waves::none());
            let e = Water::spawn(&mut ctx, desc);
            let mut clock = crate::time::Clock::new(60);
            clocked_frame(&mut ctx, &mut clock, 1.0 / fps);
            ctx.world.get_mut::<Water>(e).unwrap().touch(Vec2::ZERO, 0.8, 0.3);
            for _ in 0..(1.5 * fps) as usize {
                clocked_frame(&mut ctx, &mut clock, 1.0 / fps);
            }
            image(&mut ctx, &format!("ring at {fps} fps"));
            let field = ripples_of(&ctx, e);
            radii.push(ring_radius(&field, Vec2::ZERO));
            if fps == 60.0 {
                ctx.time.pause();
                for _ in 0..30 {
                    clocked_frame(&mut ctx, &mut clock, 1.0 / fps);
                }
                assert_eq!(ripples_of(&ctx, e), field, "paused, the rings stand still");
                ctx.time.resume();
                ctx.time.set_speed(0.5);
                for _ in 0..60 {
                    clocked_frame(&mut ctx, &mut clock, 1.0 / fps);
                }
                let (slow, before) = (ring_radius(&ripples_of(&ctx, e), Vec2::ZERO), radii[1]);
                eprintln!("a second at half speed: {before} m to {slow} m");
                assert!(
                    (0.8..2.2).contains(&(slow - before)),
                    "half as far in a second of slow motion"
                );
            }
        }
        eprintln!("ring after 1.5 s at 30, 60 and 144 fps: {radii:?} m");
        assert!(
            radii
                .iter()
                .all(|r| (r - radii[1]).abs() < 0.25 && (3.0..5.5).contains(r)),
            "the same ring: {radii:?}"
        );
    }
}

#[test]
fn rings_on_a_sea_are_near_the_camera_and_stay_where_they_are() {
    for tier in [None, Some(GpuTier::WebGl2)] {
        let Some(mut ctx) = offscreen((240, 160), tier, false) else {
            return;
        };
        let at = vec2(300.0, -120.0);
        ctx.scene3d.camera.position = vec3(at.x - 1.5, 3.5, at.y + 8.0);
        ctx.scene3d.camera.look_at(vec3(at.x, 0.0, at.y));
        let desc = WaterDesc::sea(0.0, Vec2::X, 0.5)
            .with_reflection(WaterReflection::Sky)
            .with_waves(Waves::none());
        let e = Water::spawn(&mut ctx, desc);
        frame(&mut ctx);
        ctx.world.get_mut::<Water>(e).unwrap().touch(at, 1.0, 0.3);
        // The camera flies on to the side while the ring spreads.
        for i in 0..60 {
            ctx.scene3d.camera.position.x += 0.05;
            if i == 20 {
                image(&mut ctx, "ring on the sea");
            } else {
                frame(&mut ctx);
            }
        }
        let field = ripples_of(&ctx, e);
        let (mut middle, mut all) = (Vec2::ZERO, 0.0);
        for (p, h) in &field {
            middle += (*p - at) * (h * h);
            all += h * h;
        }
        let (middle, radius) = (middle / all, ring_radius(&field, at));
        eprintln!("the ring's middle moved {middle} m, {radius} m wide");
        assert!(all > 0.01, "a ring by the camera: {all}");
        assert!(
            middle.length() < 0.2,
            "it stays round where the touch was: {middle} m off"
        );
        assert!((1.5..4.5).contains(&radius), "and spreads: {radius} m");
    }
}

/// What waves from a spectrum add to a frame at each size: the GPU's FFT
/// passes (the whole frame's GPU time against the same sea with Gerstner
/// waves, 1280 x 720) and the CPU's FFT (the height query's, and on
/// WebGL2 each frame's), interleaved run after run. Run by hand in release:
/// `cargo test -p ponko --lib --features gpu-tests --release spectrum_waves_cost -- --ignored --nocapture`.
#[test]
#[ignore]
fn spectrum_waves_cost() {
    let size = (1280, 720);
    let Some(mut ctx) = offscreen(size, None, true) else {
        return;
    };
    let runs: usize = std::env::var("PONKO_SPECTRUM_RUNS")
        .ok()
        .and_then(|r| r.parse().ok())
        .unwrap_or(3);
    ctx.scene3d.camera.position = vec3(0.0, 6.0, 10.0);
    ctx.scene3d.camera.look_at(vec3(0.0, 0.0, -30.0));
    let gerstner = WaterDesc::sea(0.0, vec2(0.8, -0.6), 1.5).with_reflection(WaterReflection::Sky);
    // The frame's GPU time, median of 40 after 20 to settle.
    let measure = |ctx: &mut Ctx, desc: WaterDesc| {
        let e = Water::spawn(ctx, desc);
        let (mut totals, mut read) = (Vec::new(), 0);
        for i in 0..60 {
            frame(ctx);
            // Wait for the GPU, so the next frame reads this one's stamps
            // back; a sample counts only when a new one arrived.
            let renderer = ctx.gfx.renderer.as_ref().unwrap();
            let _ = renderer.texture_for_test(0).0.poll(wgpu::PollType::wait_indefinitely());
            if let Some((spans, frames)) = renderer.gpu_frame()
                && frames > read
            {
                read = frames;
                if i >= 20 && !spans.is_empty() {
                    totals.push(spans.iter().map(|p| p.ms).sum::<f32>());
                }
            }
        }
        crate::water::despawn_water(ctx, e);
        totals.sort_by(f32::total_cmp);
        totals.get(totals.len() / 2).copied()
    };
    for r in 0..runs {
        let Some(base) = measure(&mut ctx, gerstner.clone()) else {
            skip("no GPU timestamps");
            return;
        };
        eprint!("run {r}: frame with Gerstner waves {base:.3} ms");
        for cells in [64, 128, 256] {
            let spectrum = WaveSpectrum::new(vec2(8.0, -6.0), 1.5).with_tile(256.0, cells);
            let total = measure(&mut ctx, gerstner.clone().with_waves(Waves::spectrum(spectrum))).unwrap_or(0.0);
            // The CPU's FFT at a new time each call (the cache keeps two).
            let field = crate::water::spectrum::SpectrumField::new(spectrum);
            let start = std::time::Instant::now();
            for i in 0..10 {
                std::hint::black_box(field.field(i as f32 * 0.1, false));
            }
            let cpu = start.elapsed().as_secs_f32() * 100.0;
            let start = std::time::Instant::now();
            for i in 0..10 {
                std::hint::black_box(field.field(i as f32 * 0.1 + 0.05, true));
            }
            let cpu_speed = start.elapsed().as_secs_f32() * 100.0;
            eprint!(
                "; {cells}: GPU +{:.3} ms, CPU field {cpu:.3} ms ({cpu_speed:.3} ms with velocities)",
                total - base
            );
        }
        eprintln!();
    }
}

/// Where the red of a glowing post on the far shore is, above the waterline
/// and in the lake, seen by a camera turned by `turn` after it looks there:
/// how red the picture is at each of two points of the post and at their
/// mirror images, and beside those.
fn mirrored_post(turn: Quat, name: &str) -> Option<[[u8; 3]; 2]> {
    let mut ctx = offscreen((256, 192), None, false)?;
    let mut red = MaterialDesc::color(Color::BLACK);
    red.emissive = Color::rgb(20.0, 0.0, 0.0);
    let red = ctx.gfx.create_material(red);
    let post = ctx.gfx.create_mesh(&crate::render::MeshData::cube(1.0), red);
    let foot = vec3(1.0, 0.0, -12.0);
    let mut place = Transform3D::at(foot + Vec3::Y * 3.0);
    place.scale = vec3(0.8, 6.0, 0.8);
    ctx.world.spawn((place, Model::new(post)));
    let calm = WaterDesc {
        ripples: false,
        underwater: false,
        waves: Waves::lake(vec2(1.0, 0.0), 0.0),
        ..WaterDesc::lake(vec2(0.0, 0.0), vec2(60.0, 60.0), 0.0).with_reflection(WaterReflection::Planar)
    };
    Water::spawn(&mut ctx, calm);
    ctx.scene3d.camera.position = vec3(0.0, 3.0, 4.0);
    ctx.scene3d.camera.look_at(vec3(0.0, 0.0, -12.0));
    ctx.scene3d.camera.rotation *= turn;
    let camera = ctx.scene3d.camera;
    frame(&mut ctx);
    let picture = image(&mut ctx, name);
    // Red less blue: the sky and the water are blue.
    let red = |p: Vec3| {
        let ndc = camera.view_proj().project_point3(p);
        let x = ((ndc.x * 0.5 + 0.5) * 256.0) as u32;
        let y = ((0.5 - ndc.y * 0.5) * 192.0) as u32;
        let p = picture.pixel(x, y);
        p[0].saturating_sub(p[2])
    };
    Some([0.7, 2.0].map(|h| {
        let up = Vec3::Y * h;
        [red(foot + up), red(foot - up), red(foot - up + Vec3::X * 2.0)]
    }))
}

/// Planar water shows a post on its shore right under it, however the
/// camera is rolled or shaken.
#[test]
fn planar_reflections_stay_joined_to_the_shore_as_the_camera_rolls() {
    let mut shake = crate::camera::CameraShake {
        max_angles: vec3(0.1, 0.1, 0.4),
        ..Default::default()
    };
    shake.add_trauma(1.0);
    shake.update(0.21);
    let a = shake.angles();
    let shaken = Quat::from_euler(glam::EulerRot::YXZ, a.x, a.y, a.z);
    for (name, turn) in [
        ("mirror-level", Quat::IDENTITY),
        ("mirror-rolled", Quat::from_rotation_z(0.4)),
        ("mirror-on-its-side", Quat::from_rotation_z(-1.5)),
        ("mirror-upside-down", Quat::from_rotation_z(3.0)),
        ("mirror-shaken", shaken),
    ] {
        let Some(points) = mirrored_post(turn, name) else {
            return;
        };
        for [post, mirrored, beside] in points {
            assert!(post > 150, "{name}: the post: {points:?}");
            assert!(mirrored > 60, "{name}: its mirror image: {points:?}");
            assert!(beside < 20, "{name}: the water beside it: {points:?}");
        }
    }
}
