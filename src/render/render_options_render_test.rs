//! The render options a graphics settings screen offers, drawn offscreen:
//! anisotropic filtering sharpens a ground running off toward the horizon,
//! multisampling takes 1 and 8 samples (and switches to 8 while running),
//! camera motion blur smears the frame along the camera's motion and
//! nothing else, film grain adds noise that changes every frame, and the
//! fog's sun tints color it toward and away from the sun. Each check
//! compares against the same scene without the option (the negative
//! control); with the option at its default the frame is the plain one.
//!
//! Skips without a GPU adapter (and 8x without an adapter that has it).

use super::render_test_support::{self as support, Image};
use super::static_batch_render_test::{BatchRig, RigSetup};
use crate::d3::Transform as Transform3D;
use crate::prelude::*;
use crate::render::{AmbientOcclusion, AntiAliasing, MaterialDesc, MeshData, Model};

/// A material that glows `color` whatever the light.
fn glow(color: Color) -> MaterialDesc {
    literal!(MaterialDesc {
        color: Color::BLACK,
        emissive: color,
        ..Default::default()
    })
}

/// A rig with nothing else in the post chain (no bloom, no antialiasing),
/// its camera at the origin looking down -Z.
fn rig(setup: RigSetup) -> Option<BatchRig> {
    let mut rig = BatchRig::new(setup)?;
    rig.ctx.scene3d.camera.position = Vec3::ZERO;
    rig.ctx.scene3d.camera.rotation = Quat::IDENTITY;
    rig.ctx.scene3d.post.bloom = 0.0;
    rig.ctx.scene3d.post.anti_aliasing = AntiAliasing::None;
    Some(rig)
}

fn cube(rig: &mut BatchRig, size: f32, color: Color, at: Vec3) {
    let mesh = rig.mesh(&MeshData::cube(size), glow(color));
    rig.ctx.world.spawn((Transform3D::at(at), Model::new(mesh)));
}

/// The mean absolute difference between neighbouring pixels in the rows
/// `rows` (green channel, 0..1): how much detail shows there.
fn detail(image: &Image, rows: std::ops::Range<u32>) -> f32 {
    let mut sum = 0.0;
    let mut n = 0.0;
    for y in rows {
        for x in 0..image.width - 1 {
            let a = f32::from(image.pixel(x, y)[1]);
            let b = f32::from(image.pixel(x + 1, y)[1]);
            sum += (a - b).abs() / 255.0;
            n += 1.0;
        }
    }
    sum / n
}

/// Pixels in `rows` that are neither the background nor the cube's full
/// color: the soft edges, which blur widens.
fn soft(image: &Image, rows: std::ops::Range<u32>) -> usize {
    let mut count = 0;
    for y in rows {
        for x in 0..image.width {
            let g = image.pixel(x, y)[1];
            count += usize::from((25..=200).contains(&g));
        }
    }
    count
}

#[test]
fn anisotropic_filtering_sharpens_a_slanted_ground() {
    let Some(mut rig) = rig(RigSetup {
        size: (192, 128),
        ..Default::default()
    }) else {
        return;
    };
    let texture = super::upscale_render_test::checker_texture(&mut rig);
    let shader = rig
        .ctx
        .gfx
        .create_shader("textured", super::upscale_render_test::TEXTURED);
    rig.renderer
        .create_shader(&rig.gpu.device, "textured", super::upscale_render_test::TEXTURED)
        .unwrap();
    let ground = rig.mesh(
        &MeshData::plane(1.0),
        literal!(MaterialDesc {
            color: Color::WHITE,
            texture: Some(texture),
            shader: Some(shader),
            ..Default::default()
        }),
    );
    rig.ctx.world.spawn((
        Transform3D {
            position: vec3(0.0, 0.0, -6.0),
            scale: vec3(16.0, 1.0, 16.0),
            ..Default::default()
        },
        Model::new(ground),
    ));
    let camera = &mut rig.ctx.scene3d.camera;
    camera.far = 50.0;
    camera.position = vec3(0.0, 0.6, 2.0);
    camera.look_at(vec3(0.0, 0.0, -6.0));
    // The far half of the ground: the slant is steepest there.
    let far = 50..80;
    assert_eq!(rig.renderer.anisotropy(), 8, "the default");
    let eight = rig.image();
    rig.renderer.set_anisotropy(&rig.gpu.device, 1);
    assert_eq!(rig.renderer.anisotropy(), 1);
    let off = rig.image();
    rig.renderer.set_anisotropy(&rig.gpu.device, 16);
    let sixteen = rig.image();
    if rig.gpu.device.adapter_info().device_type == wgpu::DeviceType::Cpu {
        // A software driver filters plainly at any level.
        assert_eq!(support::diff(&off, &sixteen, 0).max_channel, 0);
        return;
    }
    let (off_detail, eight_detail, sixteen_detail) = (
        detail(&off, far.clone()),
        detail(&eight, far.clone()),
        detail(&sixteen, far.clone()),
    );
    assert!(
        eight_detail > off_detail * 1.2,
        "8x keeps more of the far checker than plain filtering: {off_detail} -> {eight_detail}"
    );
    assert!(
        sixteen_detail >= eight_detail * 0.98,
        "16x keeps at least as much: {eight_detail} -> {sixteen_detail}"
    );
    // Back to 8: exactly the first frame (the materials were bound again,
    // nothing else changed).
    rig.renderer.set_anisotropy(&rig.gpu.device, 8);
    assert_eq!(support::diff(&eight, &rig.image(), 0).max_channel, 0);
}

/// A scene with every pass that reads the scene's depth: reflections,
/// ambient occlusion with contact shadows, TAA, depth of field and motion
/// blur, over a cube.
fn depth_readers(rig: &mut BatchRig) {
    cube(rig, 1.0, Color::WHITE, vec3(0.0, 0.0, -4.0));
    let post = &mut rig.ctx.scene3d.post;
    post.ssr = 1.0;
    post.ambient_occlusion = AmbientOcclusion {
        enabled: true,
        ..Default::default()
    };
    post.contact_shadows = 0.3;
    post.anti_aliasing = AntiAliasing::Taa;
    post.depth_of_field.enabled = true;
    post.motion_blur = 0.5;
    post.film_grain = 0.2;
}

#[test]
fn one_sample_draws_every_depth_reading_pass() {
    let Some(mut rig) = rig(RigSetup {
        samples: 1,
        ..Default::default()
    }) else {
        return;
    };
    if !support::needs(&rig.gpu.device, crate::render::GpuFeature::TemporalAntialiasing) {
        return;
    }
    depth_readers(&mut rig);
    assert_eq!(rig.renderer.samples(), 1);
    for _ in 0..3 {
        let image = rig.image();
        assert!(
            image.pixel(64, 64)[1] > 100,
            "the cube draws: {:?}",
            image.pixel(64, 64)
        );
    }
    assert!(
        !rig.renderer.set_samples(&rig.gpu.device, 4),
        "one sample isn't switched to multisampling while drawn"
    );
    assert_eq!(rig.renderer.samples(), 1);
}

#[test]
fn eight_samples_draw_and_switch_while_running() {
    let Some(mut rig) = rig(RigSetup {
        samples: 8,
        ..Default::default()
    }) else {
        return;
    };
    if !support::needs(&rig.gpu.device, crate::render::GpuFeature::TemporalAntialiasing) {
        return;
    }
    depth_readers(&mut rig);
    let eight = rig.image();
    assert!(eight.pixel(64, 64)[1] > 100);
    assert!(rig.renderer.set_samples(&rig.gpu.device, 4));
    assert_eq!(rig.renderer.samples(), 4);
    rig.image();
    assert!(rig.renderer.set_samples(&rig.gpu.device, 8), "and back");
    assert_eq!(rig.renderer.samples(), 8);
    rig.image();
    assert!(
        !rig.renderer.set_samples(&rig.gpu.device, 1),
        "multisampling isn't switched off while drawn"
    );
}

#[test]
fn motion_blur_smears_the_frame_along_the_camera_motion_only() {
    let Some(mut rig) = rig(RigSetup::default()) else {
        return;
    };
    cube(&mut rig, 1.0, Color::WHITE, vec3(0.0, 0.0, -4.0));
    let rows = 40..88;
    let turn = |rig: &mut BatchRig, yaw: f32| {
        rig.ctx.scene3d.camera.rotation = Quat::from_rotation_y(yaw);
    };
    // The plain frame, after a turn: no blur without the setting.
    turn(&mut rig, 0.0);
    rig.image();
    turn(&mut rig, 0.06);
    let plain = rig.image();
    // With blur: the same turn smears the cube's edges sideways.
    rig.ctx.scene3d.post.motion_blur = 1.0;
    turn(&mut rig, 0.0);
    rig.image();
    turn(&mut rig, 0.06);
    let blurred = rig.image();
    assert!(
        soft(&blurred, rows.clone()) > soft(&plain, rows.clone()) + 40,
        "the turn smears the edges: {} soft pixels plain, {} blurred",
        soft(&plain, rows.clone()),
        soft(&blurred, rows.clone())
    );
    // A still camera blurs nothing: exactly the plain frame.
    let still = rig.image();
    assert_eq!(support::diff(&plain, &still, 0).max_channel, 0, "a still camera");
    // A cut the game reports draws without blur.
    turn(&mut rig, 0.0);
    rig.image();
    turn(&mut rig, 0.06);
    rig.frame3d().motion.reset = true;
    let cut = rig.image();
    assert_eq!(support::diff(&plain, &cut, 0).max_channel, 0, "a reported cut");
}

#[test]
fn film_grain_adds_noise_that_changes_every_frame() {
    let Some(mut rig) = rig(RigSetup::default()) else {
        return;
    };
    cube(&mut rig, 3.0, Color::rgb(0.2, 0.2, 0.2), vec3(0.0, 0.0, -4.0));
    let plain = rig.image();
    assert_eq!(
        support::diff(&plain, &rig.image(), 0).max_channel,
        0,
        "without grain, frames are the same"
    );
    rig.ctx.scene3d.post.film_grain = 0.5;
    let a = rig.image();
    let b = rig.image();
    let noise = support::diff(&plain, &a, 0);
    assert!(
        noise.max_channel >= 4,
        "grain changes the picture: {}",
        noise.max_channel
    );
    assert!(
        support::diff(&a, &b, 0).max_channel > 0,
        "and moves from frame to frame"
    );
    rig.ctx.scene3d.post.film_grain = 0.0;
    assert_eq!(support::diff(&plain, &rig.image(), 0).max_channel, 0, "off again");
}

/// The average color of the pixels in the middle of the image.
fn middle(image: &Image) -> [f32; 3] {
    let mut sum = [0.0; 3];
    let mut n = 0.0;
    for y in 54..74 {
        for x in 54..74 {
            let p = image.pixel(x, y);
            for c in 0..3 {
                sum[c] += f32::from(p[c]);
            }
            n += 1.0;
        }
    }
    sum.map(|s| s / n)
}

#[test]
fn fog_tints_color_the_fog_toward_and_away_from_the_sun() {
    let Some(mut rig) = rig(RigSetup::default()) else {
        return;
    };
    // A dark cube far into grey fog, with the sun straight ahead (its
    // light travelling toward the camera).
    cube(&mut rig, 6.0, Color::BLACK, vec3(0.0, 0.0, -30.0));
    let sky = &mut rig.ctx.scene3d.sky;
    sky.fog_density = 0.04;
    sky.fog_color = Color::GRAY;
    sky.fog_falloff = 1000.0;
    rig.ctx.scene3d.lighting.sun_direction = vec3(0.0, -0.2, 1.0).normalize();
    let plain = middle(&rig.image());
    assert!(
        (plain[0] - plain[2]).abs() < 3.0 && plain[0] > 40.0,
        "grey fog over the cube: {plain:?}"
    );
    let warm = Color::rgb(1.0, 0.6, 0.4);
    let cool = Color::rgb(0.5, 0.7, 1.0);
    // Toward the sun: the sun tint.
    rig.ctx.scene3d.sky.fog_sun_tint = warm;
    rig.ctx.scene3d.sky.fog_away_tint = cool;
    let toward = middle(&rig.image());
    assert!(toward[0] > toward[2] + 15.0, "warm toward the sun: {toward:?}");
    // The sun behind the camera: the away tint.
    rig.ctx.scene3d.lighting.sun_direction = vec3(0.0, -0.2, -1.0).normalize();
    let away = middle(&rig.image());
    assert!(away[2] > away[0] + 15.0, "cool away from it: {away:?}");
    // White tints: the plain fog, exactly.
    rig.ctx.scene3d.sky.fog_sun_tint = Color::WHITE;
    rig.ctx.scene3d.sky.fog_away_tint = Color::WHITE;
    rig.ctx.scene3d.lighting.sun_direction = vec3(0.0, -0.2, 1.0).normalize();
    assert_eq!(middle(&rig.image()), plain, "white tints change nothing");
}

#[test]
fn the_distance_fog_glows_by_its_own_share_and_the_mist_in_full() {
    let Some(mut rig) = rig(RigSetup::default()) else {
        return;
    };
    // The dark cube behind distance fog only, the sun straight ahead and
    // a strong glow, so the share shows.
    cube(&mut rig, 6.0, Color::BLACK, vec3(0.0, 0.0, -30.0));
    let sky = &mut rig.ctx.scene3d.sky;
    sky.fog_color = Color::GRAY;
    (sky.fog_start, sky.fog_end) = (5.0, 50.0);
    sky.fog_sun_glow = 0.5;
    sky.fog_sun_focus = 0.0;
    rig.ctx.scene3d.lighting.sun_direction = vec3(0.0, -0.2, 1.0).normalize();
    let full = rig.image();
    let glowing = middle(&full);
    rig.ctx.scene3d.sky.fog_distance_glow = 0.0;
    let unlit = middle(&rig.image());
    assert!(
        glowing[0] > unlit[0] + 10.0,
        "without its share the distance fog doesn't glow: {glowing:?} vs {unlit:?}"
    );
    rig.ctx.scene3d.sky.fog_distance_glow = 0.5;
    let half = middle(&rig.image());
    assert!(
        half[0] > unlit[0] + 3.0 && half[0] < glowing[0] - 3.0,
        "half a share glows between: {unlit:?} < {half:?} < {glowing:?}"
    );
    rig.ctx.scene3d.sky.fog_distance_glow = 1.0;
    assert_eq!(support::diff(&full, &rig.image(), 0).max_channel, 0, "1 is the default");
    // Height fog only: the share changes nothing, the mist glows in full.
    (rig.ctx.scene3d.sky.fog_start, rig.ctx.scene3d.sky.fog_end) = (0.0, 0.0);
    rig.ctx.scene3d.sky.fog_density = 0.04;
    rig.ctx.scene3d.sky.fog_falloff = 1000.0;
    let misty = rig.image();
    rig.ctx.scene3d.sky.fog_distance_glow = 0.0;
    assert_eq!(
        support::diff(&misty, &rig.image(), 0).max_channel,
        0,
        "the height fog keeps its glow"
    );
}

#[test]
fn one_sample_updates_global_illumination() {
    let Some(mut rig) = rig(RigSetup {
        samples: 1,
        // Global illumination's texture slots.
        shrink: |limits| limits.max_sampled_textures_per_shader_stage = 18,
        ..Default::default()
    }) else {
        return;
    };
    if !support::needs(&rig.gpu.device, crate::render::GpuFeature::GlobalIllumination) {
        return;
    }
    // As the engine says of a device with the texture slot.
    rig.ctx.gfx.assets3d.gi_supported = true;
    cube(&mut rig, 1.0, Color::WHITE, vec3(0.0, 0.0, -4.0));
    rig.ctx.scene3d.lighting.gi = crate::render::GlobalIllumination {
        enabled: true,
        extent: vec3(8.0, 4.0, 8.0),
        spacing: 2.0,
        probes_per_frame: crate::render::GlobalIllumination::MAX_PROBES_PER_FRAME,
        intensity: 1.0,
        reach: 0.0,
        sky_indoors: 0.0,
    };
    for _ in 0..3 {
        let image = rig.image();
        assert!(
            image.pixel(64, 64)[1] > 100,
            "the cube draws: {:?}",
            image.pixel(64, 64)
        );
    }
    assert!(
        rig.renderer.gi_probe_codes(&rig.gpu.device, &rig.gpu.queue).is_some(),
        "the probes were made and updated"
    );
}

/// A game drawing offscreen, with nothing 3D made yet.
fn offscreen_game() -> Option<Box<Ctx>> {
    let gpu = support::gpu()?;
    let mut ctx = Box::new(Ctx::new(1.0 / 60.0, vec2(64.0, 64.0)));
    ctx.audio.headless = true;
    ctx.gfx.renderer = Some(super::gpu::Renderer::offscreen(gpu, (64, 64)));
    Some(ctx)
}

/// Draws a frame with a cube in it (the first makes the 3D pass).
fn draw_cube(ctx: &mut Ctx) {
    let material = ctx.gfx.create_material(glow(Color::WHITE));
    let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
    ctx.world
        .spawn((Transform3D::at(vec3(0.0, 0.0, -4.0)), Model::new(mesh)));
    ctx.follow_msaa();
    assert_eq!(ctx.render_frame(), crate::render::FrameStatus::Offscreen);
}

fn renderer(ctx: &Ctx) -> &super::gpu::Renderer {
    ctx.gfx.renderer.as_ref().expect("an offscreen renderer")
}

#[test]
fn the_game_settings_reach_the_renderer_before_and_after_3d_is_made() {
    let Some(mut ctx) = offscreen_game() else { return };
    // Set in setup, before anything 3D: they apply when it is made.
    ctx.scene3d.post.anisotropic_filtering = 16;
    ctx.scene3d.post.msaa = 1;
    ctx.follow_msaa();
    assert_eq!(renderer(&ctx).anisotropy_in_use(), None, "no 3D pass yet");
    assert_eq!(renderer(&ctx).msaa_in_use(), 1, "off, recorded before the 3D pass");
    draw_cube(&mut ctx);
    assert_eq!(renderer(&ctx).anisotropy_in_use(), Some(16));
    assert_eq!(renderer(&ctx).msaa_in_use(), 1);
    // While it runs: anisotropy follows; multisampling stays off.
    ctx.scene3d.post.anisotropic_filtering = 3; // the level below: 2
    ctx.scene3d.post.msaa = 4;
    draw_cube(&mut ctx);
    assert_eq!(renderer(&ctx).anisotropy_in_use(), Some(2));
    assert_eq!(renderer(&ctx).msaa_in_use(), 1, "not turned on while 3D is drawn");
    let fallback = renderer(&ctx)
        .capabilities()
        .feature(crate::render::GpuFeature::Multisampling)
        .cloned();
    assert!(
        fallback.is_some_and(|f| !f.available && f.reason.is_some_and(|r| r.contains("without multisampling"))),
        "the capabilities say why"
    );
    // Vsync: the surface's present mode follows, either way.
    assert!(renderer(&ctx).vsync());
    ctx.gfx.set_vsync(false);
    assert!(!renderer(&ctx).vsync() && !ctx.gfx.vsync());
    ctx.gfx.set_vsync(true);
    assert!(renderer(&ctx).vsync());
}

#[test]
fn multisampling_falls_back_to_the_most_the_gpu_takes_below_the_request() {
    let Some(mut ctx) = offscreen_game() else { return };
    if !crate::render::render_test_support::needs(renderer(&ctx).device(), crate::render::GpuFeature::Multisampling) {
        return;
    }
    // The offscreen renderer takes 1 and 4: 8 and 2 fall back to 4.
    for (wanted, used) in [(8, 4), (2, 4), (4, 4), (3, 4)] {
        ctx.scene3d.post.msaa = wanted;
        ctx.follow_msaa();
        assert_eq!(renderer(&ctx).msaa_in_use(), used, "{wanted}x asked for");
    }
    draw_cube(&mut ctx);
    assert_eq!(renderer(&ctx).msaa_in_use(), 4);
    ctx.scene3d.post.msaa = 1;
    draw_cube(&mut ctx);
    assert_eq!(renderer(&ctx).msaa_in_use(), 4, "not turned off while 3D is drawn");
}

#[test]
fn fog_tints_leave_the_distance_fog_plain() {
    let Some(mut rig) = rig(RigSetup::default()) else {
        return;
    };
    // The same dark cube, now behind distance fog only (no height fog),
    // with the sun straight ahead.
    cube(&mut rig, 6.0, Color::BLACK, vec3(0.0, 0.0, -30.0));
    let sky = &mut rig.ctx.scene3d.sky;
    sky.fog_color = Color::GRAY;
    (sky.fog_start, sky.fog_end) = (5.0, 50.0);
    rig.ctx.scene3d.lighting.sun_direction = vec3(0.0, -0.2, 1.0).normalize();
    let plain = rig.image();
    let fogged = middle(&plain);
    assert!(fogged[0] > 40.0, "the distance fog covers the cube: {fogged:?}");
    rig.ctx.scene3d.sky.fog_sun_tint = Color::rgb(1.0, 0.6, 0.4);
    rig.ctx.scene3d.sky.fog_away_tint = Color::rgb(0.5, 0.7, 1.0);
    assert_eq!(
        support::diff(&plain, &rig.image(), 1).max_channel,
        0,
        "the tints leave the distance fog as it was"
    );
    // Height fog over it as well: the mist is tinted, the frame changes.
    rig.ctx.scene3d.sky.fog_density = 0.04;
    rig.ctx.scene3d.sky.fog_falloff = 1000.0;
    let misty = middle(&rig.image());
    assert!(misty[0] > misty[2] + 5.0, "the mist toward the sun is warm: {misty:?}");
}
