//! Camera-relative rendering (`Graphics::set_camera_relative`): a lit,
//! shadowed scene of models and instances 200 km from zero draws, with it
//! on, as the same scene at zero; with it off (the negative control) the
//! `f32` products 200 km out move its edges and lights visibly. Through a
//! game's own frame with the offscreen renderer; skips without a GPU.
use super::render_test_support::{self as support, Image, keep_image, offscreen_ctx};
use crate::d3::{PointLight as PointLight3D, Transform as Transform3D};
use crate::prelude::*;
use crate::render::{InstanceBatchOptions, MaterialDesc, MeshData};

const SIDE: u32 = 128;
/// Where the far scene is: every position in it is a multiple of 1/64 m,
/// which `f32` holds exactly there, so the scene itself is the same.
const FAR: Vec3 = Vec3::new(200_000.0, 0.0, -150_016.0);

/// The scene around `at`, seen closely (a narrow view: a pixel is about
/// 6 mm), after a few frames: a ground, a block and a ring of small
/// instanced blocks, lit by the sun (with shadows) and a point light with
/// shadows of its own. With `moving`, temporal antialiasing is on and the
/// camera slides 1 m sideways over eight frames, from half a metre left of
/// `at` to half a metre right.
fn scene(at: Vec3, relative: bool, moving: bool) -> Option<Image> {
    let mut ctx = offscreen_ctx((SIDE, SIDE))?;
    ctx.gfx.set_camera_relative(relative);
    if moving {
        ctx.scene3d.post.anti_aliasing = crate::render::AntiAliasing::Taa;
    }
    ctx.scene3d.sky.atmosphere = false;
    let matte = ctx.gfx.create_material(literal!(MaterialDesc {
        color: Color::rgb(0.8, 0.8, 0.75),
        roughness: 1.0,
        ..Default::default()
    }));
    let red = ctx.gfx.create_material(literal!(MaterialDesc {
        color: Color::rgb(0.8, 0.2, 0.15),
        roughness: 0.5,
        ..Default::default()
    }));
    let ground = ctx.gfx.create_mesh(&MeshData::plane(8.0), matte);
    let block = ctx.gfx.create_mesh(&MeshData::cube(0.5), red);
    let small = ctx.gfx.create_mesh(&MeshData::cube(0.125), matte);
    ctx.world.spawn((Transform3D::at(at), Model::new(ground)));
    ctx.world.spawn((
        Transform3D::at(at + vec3(0.0, 0.25, 0.0)).rotated(Quat::from_rotation_y(0.5)),
        Model::new(block),
    ));
    let ring: Vec<Mat4> = (0..12)
        .map(|i| {
            let turn = i as f32 * std::f32::consts::TAU / 12.0;
            let place = vec3(turn.cos() * 0.625, 0.0625, turn.sin() * 0.625);
            // Snapped to 1/64 m, which the far scene holds exactly.
            let place = (place * 64.0).round() / 64.0;
            Mat4::from_rotation_translation(Quat::from_rotation_y(turn), at + place)
        })
        .collect();
    ctx.gfx
        .create_instance_batch(small, &ring, InstanceBatchOptions::default());
    ctx.world.spawn((
        Transform3D::at(at + vec3(0.5, 0.75, 0.5)),
        PointLight3D {
            color: Color::rgb(1.0, 0.8, 0.5),
            intensity: 6.0,
            range: 4.0,
            shadows: true,
            ..Default::default()
        },
    ));
    ctx.scene3d.lighting.shadows = true;
    ctx.scene3d.lighting.shadow_distance = 8.0;
    let mut camera = ctx.scene3d.camera;
    camera.fov_y = 0.4;
    camera.near = 0.25;
    camera.far = 50.0;
    let frames = if moving { 9 } else { 4 };
    for i in 0..frames {
        let side = if moving { -0.5 + i as f32 * 0.125 } else { 0.0 };
        camera.position = at + vec3(side, 1.5, 3.0);
        camera.look_at(at + vec3(side, 0.25, 0.0));
        ctx.scene3d.camera = camera;
        if i + 1 < frames {
            ctx.render_frame();
        }
    }
    Some(capture(&mut ctx))
}

/// Draws the next frame and reads it back.
fn capture(ctx: &mut crate::ctx::Ctx) -> Image {
    let path = std::env::temp_dir().join(format!(
        "ponko-camera-relative-{}-{:?}.png",
        std::process::id(),
        std::thread::current().id()
    ));
    ctx.gfx.queue_screenshot(path.clone(), 0, None);
    assert_eq!(ctx.render_frame(), crate::render::FrameStatus::Offscreen);
    let shot = image::open(&path).expect("the frame was captured").to_rgba8();
    let _ = std::fs::remove_file(&path);
    Image {
        width: shot.width(),
        height: shot.height(),
        rgba: shot.into_raw(),
    }
}

/// How close the far scene drawn camera-relative comes to the scene at
/// zero: the shadow views' matrices are built in absolute coordinates
/// (then restated from the render origin in `f64`), so a few pixels along
/// shadow edges may differ.
const SAME_SCENE: support::Tolerance = support::Tolerance {
    channel: 16,
    outliers: 0.01,
    edge: 1,
};

#[test]
fn a_scene_200_km_out_drawn_camera_relative_matches_the_scene_at_zero() {
    let Some(home) = scene(Vec3::ZERO, false, false) else {
        return;
    };
    let lit = home.fraction(0..SIDE, 0..SIDE, |p| p[0] > 60);
    assert!(lit > 0.3, "the scene draws ({lit})");
    // At zero the render origin is zero: on and off are the same picture.
    let home_relative = scene(Vec3::ZERO, true, false).expect("a GPU, as above");
    let same = support::diff_within(&home_relative, &home, SAME_SCENE);
    assert!(
        same.within(SAME_SCENE),
        "at zero, camera-relative changes the picture: {same}"
    );
    let far = scene(FAR, true, false).expect("a GPU, as above");
    keep_image(&far);
    let d = support::diff_within(&far, &home, SAME_SCENE);
    // Negative control: the same far scene drawn from zero.
    let absolute = scene(FAR, false, false).expect("a GPU, as above");
    let control = support::diff_within(&absolute, &home, SAME_SCENE);
    eprintln!("200 km out, camera-relative against at zero: {d}; drawn from zero: {control}");
    assert!(
        d.within(SAME_SCENE),
        "200 km out, the camera-relative scene isn't the scene at zero: {d}"
    );
    assert!(
        !control.within(SAME_SCENE),
        "the far scene drawn from zero passes too ({control}): the check compares nothing"
    );
}

/// Where the moving camera crosses a line of the render origin's grid
/// (x = 195.5 × 1,024 m) halfway through its slide.
const ON_A_LINE: Vec3 = Vec3::new(200_192.0, 0.0, -150_016.0);

#[test]
fn a_camera_crossing_a_render_origin_line_with_temporal_antialiasing_draws_as_at_zero() {
    let Some(home) = scene(Vec3::ZERO, true, true) else {
        return;
    };
    let lit = home.fraction(0..SIDE, 0..SIDE, |p| p[0] > 60);
    assert!(lit > 0.3, "the scene draws ({lit})");
    // The render origin moves by 1,024 m between the fourth and the fifth
    // frame: the history, the clouds' and the motion's last camera are
    // restated from the new one.
    assert_ne!(
        crate::three::collect::render_origin_of(ON_A_LINE + vec3(-0.5, 1.5, 3.0)),
        crate::three::collect::render_origin_of(ON_A_LINE + vec3(0.5, 1.5, 3.0)),
        "the slide crosses a line"
    );
    let far = scene(ON_A_LINE, true, true).expect("a GPU, as above");
    keep_image(&far);
    let d = support::diff_within(&far, &home, SAME_SCENE);
    let absolute = scene(ON_A_LINE, false, true).expect("a GPU, as above");
    let control = support::diff_within(&absolute, &home, SAME_SCENE);
    eprintln!("crossing a line 200 km out, camera-relative against at zero: {d}; drawn from zero: {control}");
    assert!(
        d.within(SAME_SCENE),
        "crossing a render origin line, the picture isn't the one at zero: {d}"
    );
    assert!(
        !control.within(SAME_SCENE),
        "the far scene drawn from zero passes too ({control}): the check compares nothing"
    );
}

/// The effects drawn with the particles' pipelines, one at a time: each
/// builds its own geometry (on the CPU or in its vertex shader) and each
/// has its own negative control.
#[derive(Clone, Copy, Debug)]
enum Effect {
    /// Camera-facing particles: a world-space emitter's and a turned,
    /// local-space emitter's.
    Particles,
    /// A ribbon through points (`Line3D`), turned to face the camera.
    Ribbon,
    /// A trail behind an entity (`Trail3D`).
    Trail,
    /// A billboard 3D text.
    Text,
    /// `ctx.debug`'s lines, a few pixels wide, and its labels: one drawn
    /// as screen text, one depth-tested in the frame.
    DebugLines,
}

const EFFECTS: [Effect; 5] = [
    Effect::Particles,
    Effect::Ribbon,
    Effect::Trail,
    Effect::Text,
    Effect::DebugLines,
];

/// The effect scenes' side: finer than the scenes above (a pixel is about
/// 3.5 mm), as their shapes are thin.
const EFFECT_SIDE: u32 = 384;

/// `effect` around `at` over a dark ground, seen as the scene above, after
/// a few frames. Every position given
/// is a multiple of 1/16 m, which `f32` holds exactly 1,000 km out.
fn effect_scene(effect: Effect, at: Vec3, relative: bool) -> Option<Image> {
    use crate::d3::{Line as Line3D, ParticleEmitter, ParticleSettings, Text as Text3D, Trail};
    use crate::particles::{ParticleCurve, ParticleGradient, ParticleSpace};
    let mut ctx = offscreen_ctx((EFFECT_SIDE, EFFECT_SIDE))?;
    ctx.gfx.set_camera_relative(relative);
    ctx.scene3d.sky.atmosphere = false;
    let dark = ctx.gfx.create_material(literal!(MaterialDesc {
        color: Color::rgb(0.05, 0.05, 0.05),
        roughness: 1.0,
        ..Default::default()
    }));
    let ground = ctx.gfx.create_mesh(&MeshData::plane(8.0), dark);
    ctx.world.spawn((Transform3D::at(at), Model::new(ground)));
    let bright = Color::rgb(1.0, 0.75, 0.25);
    let steady = |c: Color| ParticleGradient::new(vec![(0.0, c), (1.0, c)]);
    let zigzag = |y: f32| -> Vec<Vec3> {
        (0..8)
            .map(|i| vec3(-0.875 + i as f32 * 0.25, y + if i % 2 == 0 { 0.0 } else { 0.1875 }, 0.0))
            .collect()
    };
    match effect {
        Effect::Particles => {
            let settings = literal!(ParticleSettings {
                lifetime: (1.0e6, 1.0e6),
                gravity: Vec3::ZERO,
                size: (0.1875, 0.1875),
                rotation: (0.4, 0.4),
                color_over_life: steady(bright),
                ..Default::default()
            });
            let points: Vec<Vec3> = (0..6)
                .map(|i| at + vec3(-0.75 + i as f32 * 0.3125, 0.25 + (i % 2) as f32 * 0.25, 0.0))
                .collect();
            ctx.world.spawn((
                Transform3D::at(at),
                ParticleEmitter::at_points_for_test(settings.clone(), &points),
            ));
            let local = literal!(ParticleSettings {
                space: ParticleSpace::Local,
                ..settings
            });
            let points = [vec3(-0.25, 0.0, 0.0), vec3(0.0, 0.0, 0.0), vec3(0.25, 0.0, 0.0)];
            ctx.world.spawn((
                Transform3D::at(at + vec3(0.0, 0.875, 0.0)).rotated(Quat::from_rotation_z(0.3)),
                ParticleEmitter::at_points_for_test(local, &points),
            ));
        }
        Effect::Ribbon => {
            ctx.world.spawn((
                Transform3D::at(at + vec3(0.0, 0.25, 0.0)).rotated(Quat::from_rotation_y(0.2)),
                Line3D::new(zigzag(0.0), 0.0625, bright),
            ));
        }
        Effect::Trail => {
            let mut trail = Trail::new(1.0e6, 0.0625);
            trail.width = ParticleCurve::new(vec![(0.0, 0.0625), (1.0, 0.0625)]);
            trail.color = steady(bright);
            for p in zigzag(0.5) {
                trail.update(0.0, at + p);
            }
            ctx.world.spawn((Transform3D::at(at + vec3(0.875, 0.6875, 0.0)), trail));
        }
        Effect::Text => {
            ctx.world.spawn((
                Transform3D::at(at + vec3(0.0, 0.5, 0.0)),
                Text3D {
                    size: 0.25,
                    color: bright,
                    billboard: true,
                    ..Text3D::new("Far 0123")
                },
            ));
        }
        Effect::DebugLines => {}
    }
    let mut camera = ctx.scene3d.camera;
    camera.fov_y = 0.4;
    camera.near = 0.25;
    camera.far = 50.0;
    camera.position = at + vec3(0.0, 1.5, 3.0);
    camera.look_at(at + vec3(0.0, 0.5, 0.0));
    ctx.scene3d.camera = camera;
    for i in 0..3 {
        if let Effect::DebugLines = effect {
            let debug = &mut ctx.debug;
            debug.set_enabled(true);
            for (a, b) in zigzag(0.25).iter().zip(zigzag(0.25).iter().skip(1)) {
                debug.line(at + *a, at + *b, bright).width(2.0);
            }
            debug
                .line(at + vec3(-0.5, 0.75, 0.0), at + vec3(0.5, 0.875, 0.0), bright)
                .width(1.5);
            // A label as screen text over the frame, and one in it.
            debug.text(at + vec3(-0.25, 1.0, 0.0), "debug", bright);
            debug.text(at + vec3(0.25, 0.625, 0.0), "tested", bright).depth_tested();
            ctx.gfx.frame3d.debug_lines.clear();
            ctx.hand_over_debug_draw();
        }
        if i < 2 {
            ctx.render_frame();
        }
    }
    Some(capture(&mut ctx))
}

/// The effect's own pixels: bright and orange, over the dark ground.
fn effect_pixels(image: &Image) -> f32 {
    image.fraction(0..EFFECT_SIDE, 0..EFFECT_SIDE, |p| {
        p[0] > 120 && u32::from(p[2]) * 5 < u32::from(p[0]) * 4
    })
}

/// How close an effect drawn camera-relative far out comes to the same
/// effect at zero.
const SAME_EFFECT: support::Tolerance = support::Tolerance {
    channel: 24,
    outliers: 0.002,
    edge: 1,
};

/// `effect` at `far` against at zero, with camera-relative rendering on
/// and (the negative control) off.
fn effect_far_out(effect: Effect, far: Vec3) -> Option<(support::Diff, support::Diff)> {
    let home = effect_scene(effect, Vec3::ZERO, false)?;
    let drawn = effect_pixels(&home);
    assert!(drawn > 0.002, "{effect:?} draws ({drawn})");
    let home_relative = effect_scene(effect, Vec3::ZERO, true).expect("a GPU, as above");
    let same = support::diff_within(&home_relative, &home, SAME_EFFECT);
    assert!(
        same.within(SAME_EFFECT),
        "{effect:?} at zero: camera-relative changes the picture: {same}"
    );
    let relative = effect_scene(effect, far, true).expect("a GPU, as above");
    keep_image(&relative);
    let absolute = effect_scene(effect, far, false).expect("a GPU, as above");
    Some((
        support::diff_within(&relative, &home, SAME_EFFECT),
        support::diff_within(&absolute, &home, SAME_EFFECT),
    ))
}

#[test]
fn particles_trails_text_and_debug_lines_200_km_out_drawn_camera_relative_match_them_at_zero() {
    for effect in EFFECTS {
        let Some((d, control)) = effect_far_out(effect, FAR) else {
            return;
        };
        eprintln!("{effect:?} 200 km out, camera-relative against at zero: {d}; drawn from zero: {control}");
        assert!(
            d.within(SAME_EFFECT),
            "{effect:?} 200 km out, camera-relative, isn't as at zero: {d}"
        );
        assert!(
            !control.within(SAME_EFFECT),
            "{effect:?} 200 km out drawn from zero passes too ({control}): the check compares nothing"
        );
    }
}

/// 1,000 km out (x), where `f32` steps by 1/16 m.
const VERY_FAR: Vec3 = Vec3::new(1_000_000.0, 0.0, -150_016.0);

#[test]
fn particles_trails_text_and_debug_lines_1000_km_out_drawn_camera_relative_match_them_at_zero() {
    for effect in EFFECTS {
        let Some((d, control)) = effect_far_out(effect, VERY_FAR) else {
            return;
        };
        eprintln!("{effect:?} 1,000 km out, camera-relative against at zero: {d}; drawn from zero: {control}");
        assert!(
            d.within(SAME_EFFECT),
            "{effect:?} 1,000 km out, camera-relative, isn't as at zero: {d}"
        );
        assert!(
            !control.within(SAME_EFFECT),
            "{effect:?} 1,000 km out drawn from zero passes too ({control}): the check compares nothing"
        );
    }
}

/// The screen-space passes, which rebuild positions from the scene's depth.
#[derive(Clone, Copy, Debug)]
enum ScreenPass {
    /// Screen-space reflections in a mirror floor.
    Reflections,
    /// Ambient occlusion around blocks on the ground.
    Occlusion,
}

/// `pass` around `at`, seen closely as the effect scenes are, after a few
/// frames with temporal antialiasing and the camera sliding 1 m sideways
/// over the render origin's grid line at x = 195.5 × 1,024 m when `at` is
/// [`ON_A_LINE`]. `None` without a GPU, or one without the pass.
fn screen_scene(pass: ScreenPass, at: Vec3, relative: bool) -> Option<Image> {
    let gpu = support::gpu()?;
    if !support::needs(&gpu.device, crate::render::GpuFeature::ScreenSpaceReflections) {
        return None;
    }
    let size = (EFFECT_SIDE, EFFECT_SIDE);
    let mut ctx = crate::ctx::Ctx::new(1.0 / 60.0, glam::Vec2::new(size.0 as f32, size.1 as f32));
    ctx.audio.headless = true;
    ctx.gfx.renderer = Some(super::gpu::Renderer::offscreen(gpu, size));
    ctx.gfx.set_camera_relative(relative);
    ctx.scene3d.sky.atmosphere = false;
    ctx.scene3d.post.bloom = 0.0;
    ctx.scene3d.post.anti_aliasing = crate::render::AntiAliasing::Taa;
    ctx.scene3d.lighting.shadows = false;
    let (floor, block) = match pass {
        ScreenPass::Reflections => {
            ctx.scene3d.post.ssr = 1.0;
            ctx.scene3d.lighting.sun_intensity = 0.0;
            (
                literal!(MaterialDesc {
                    color: Color::WHITE,
                    roughness: 0.0,
                    metallic: 1.0,
                    ..Default::default()
                }),
                literal!(MaterialDesc {
                    color: Color::BLACK,
                    emissive: Color::rgb(4.0, 0.0, 0.0),
                    ..Default::default()
                }),
            )
        }
        ScreenPass::Occlusion => {
            let ao = &mut ctx.scene3d.post.ambient_occlusion;
            ao.enabled = true;
            ao.radius = 0.25;
            ao.intensity = 2.0;
            let matte = literal!(MaterialDesc {
                color: Color::rgb(0.8, 0.8, 0.8),
                roughness: 1.0,
                ..Default::default()
            });
            (matte, matte)
        }
    };
    let floor = ctx.gfx.create_material(floor);
    let block = ctx.gfx.create_material(block);
    let ground = ctx.gfx.create_mesh(&MeshData::plane(8.0), floor);
    let small = ctx.gfx.create_mesh(&MeshData::cube(0.125), block);
    ctx.world.spawn((Transform3D::at(at), Model::new(ground)));
    for i in 0..7 {
        let place = vec3(-0.75 + i as f32 * 0.25, 0.0625 + (i % 2) as f32 * 0.125, -0.25);
        ctx.world.spawn((
            Transform3D::at(at + place).rotated(Quat::from_rotation_y(0.375 * i as f32)),
            Model::new(small),
        ));
    }
    let mut camera = ctx.scene3d.camera;
    camera.fov_y = 0.4;
    camera.near = 0.25;
    camera.far = 50.0;
    let frames = 9;
    for i in 0..frames {
        let side = -0.5 + i as f32 * 0.125;
        camera.position = at + vec3(side, 1.0, 2.5);
        camera.look_at(at + vec3(side, 0.0, -0.25));
        ctx.scene3d.camera = camera;
        if i + 1 < frames {
            ctx.render_frame();
        }
    }
    Some(capture(&mut ctx))
}

/// How close a screen-space pass drawn camera-relative far out comes to
/// the same pass at zero.
const SAME_PASS: support::Tolerance = support::Tolerance {
    channel: 16,
    outliers: 0.002,
    edge: 1,
};

#[test]
fn reflections_and_ambient_occlusion_200_km_out_drawn_camera_relative_match_them_at_zero() {
    for pass in [ScreenPass::Reflections, ScreenPass::Occlusion] {
        let Some(home) = screen_scene(pass, Vec3::ZERO, false) else {
            return;
        };
        let home_relative = screen_scene(pass, Vec3::ZERO, true).expect("a GPU, as above");
        let same = support::diff_within(&home_relative, &home, SAME_PASS);
        assert!(
            same.within(SAME_PASS),
            "{pass:?} at zero: camera-relative changes the picture: {same}"
        );
        let far = screen_scene(pass, ON_A_LINE, true).expect("a GPU, as above");
        keep_image(&home);
        keep_image(&far);
        let d = support::diff_within(&far, &home, SAME_PASS);
        let absolute = screen_scene(pass, ON_A_LINE, false).expect("a GPU, as above");
        let control = support::diff_within(&absolute, &home, SAME_PASS);
        eprintln!(
            "{pass:?} crossing a line 200 km out, camera-relative against at zero: {d}; drawn from zero: {control}"
        );
        assert!(
            d.within(SAME_PASS),
            "{pass:?} 200 km out, camera-relative, isn't as at zero: {d}"
        );
        assert!(
            !control.within(SAME_PASS),
            "{pass:?} 200 km out drawn from zero passes too ({control}): the check compares nothing"
        );
    }
}
