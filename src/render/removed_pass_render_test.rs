//! What a game takes off `ctx.scene3d.passes` stops running on the next
//! frame, also in a scene with nothing else 3D in it (no meshes, particles,
//! lines or 3D text). That scene's 3D frame is skipped, and what the last
//! frame left for the renderer to draw has to be cleared with it: a removed
//! compute pass ran one more frame, on the compute path and as a fragment
//! pass (WebGL2), and so did the other passes listed with it.
//!
//! Each scenario runs on a device with WebGL2's limits (the fragment path)
//! and, where the adapter has compute shaders, on the default device (the
//! compute path); one test each. A scenario first checks that what it
//! removes was working, so its end state can't hold by accident. Skips
//! without a GPU.
use super::compute_fragment_render_test::{frame, game_on, read_all, webgl2};
use super::render_test_support::{Image, TestGpu, available, gpu, keep_image};
use crate::d3::ScreenEffect;
use crate::prelude::*;
use crate::render::{ComputePass, GpuFeature, MaterialDesc, RenderTarget, TargetCamera, TargetEffect};

/// A scenario as two tests: on the fragment path and on the compute path.
macro_rules! on_both_paths {
    ($($name:ident => $scenario:ident),* $(,)?) => {
        mod fragments {
            use super::*;
            $(
                #[test]
                fn $name() {
                    if let Some(gpu) = webgl2() {
                        $scenario(gpu);
                    }
                }
            )*
        }
        mod compute_shaders {
            use super::*;
            $(
                #[test]
                fn $name() {
                    if let Some(gpu) = gpu().filter(|g| available(&g.device, GpuFeature::Compute)) {
                        $scenario(gpu);
                    }
                }
            )*
        }
    };
}

on_both_paths! {
    a_compute_pass_taken_off_stops_running_in_a_scene_with_nothing_else_3d => compute_pass,
    a_scene_compute_pass_taken_off_stops_running_in_a_scene_with_nothing_else_3d => scene_compute_pass,
    a_target_effect_taken_off_with_the_last_compute_pass_stops_running => target_effect,
    a_screen_effect_taken_off_with_the_last_compute_pass_stops_running => screen_effect,
    a_target_camera_taken_off_with_the_last_compute_pass_stops_drawing => target_camera,
}

/// A pass that adds one to its target's texels each run (each becomes its
/// left neighbour plus one).
fn counter(ctx: &mut Ctx) -> crate::render::Compute {
    ctx.gfx.create_compute(
        "count",
        "fn compute(c: Cell) -> vec4<f32> { return cell_at(c.pixel - vec2<i32>(1, 0)) + vec4<f32>(1.0, 0.0, 0.0, 0.0); }",
    )
}

/// The red channel of every texel of `target`.
fn reds(ctx: &mut Ctx, target: RenderTarget) -> Vec<f32> {
    read_all(ctx, target).iter().map(|t| t.x).collect()
}

fn all_equal(values: &[f32], expected: f32) -> bool {
    values.iter().all(|&v| (v - expected).abs() < 1e-3)
}

/// The issue: a compute pass taken off, nothing else 3D.
fn compute_pass(gpu: TestGpu) {
    let mut ctx = game_on(gpu);
    let target = ctx.gfx.create_render_target(8, 4);
    let count = counter(&mut ctx);
    ctx.scene3d.passes.compute.push(ComputePass::new(count, target));
    frame(&mut ctx);
    ctx.scene3d.passes.compute.clear();
    let after = reds(&mut ctx, target);
    eprintln!("one run, then the pass taken off: {after:?}");
    assert!(all_equal(&after, 1.0), "ran again: {after:?}");
    // Left off, it stays at one run however many frames follow.
    for _ in 0..3 {
        frame(&mut ctx);
    }
    assert!(all_equal(&reds(&mut ctx, target), 1.0));
}

/// The same for a pass of the scene stage.
fn scene_compute_pass(gpu: TestGpu) {
    let mut ctx = game_on(gpu);
    let target = ctx.gfx.create_render_target(8, 4);
    let count = counter(&mut ctx);
    ctx.scene3d.passes.scene_compute.push(ComputePass::new(count, target));
    frame(&mut ctx);
    ctx.scene3d.passes.scene_compute.clear();
    let after = reds(&mut ctx, target);
    eprintln!("one run, then the pass taken off: {after:?}");
    assert!(all_equal(&after, 1.0), "ran again: {after:?}");
}

/// What a material's first custom value `x` is, as a one-color effect.
const SHOW_X: &str = "fn effect(p: Pixel) -> vec3<f32> { return vec3<f32>(material.custom[0].x, 0.0, 0.0); }";

fn show(ctx: &mut Ctx, x: f32) -> crate::render::Material {
    ctx.gfx
        .create_material(MaterialDesc::default().with_custom([Vec4::new(x, 0.0, 0.0, 0.0); 4]))
}

/// A target effect in a scene only a compute pass keeps drawn, taken off
/// with it: it writes its target once more with what its material says
/// now, if it still runs.
fn target_effect(gpu: TestGpu) {
    let mut ctx = game_on(gpu);
    let keeper_target = ctx.gfx.create_render_target(2, 2);
    let count = counter(&mut ctx);
    let keeper = ComputePass::new(count, keeper_target);
    let target = ctx.gfx.create_render_target(4, 4);
    let effect = ctx.gfx.create_effect("show", SHOW_X);
    let material = show(&mut ctx, 1.0);
    ctx.scene3d.passes.compute.push(keeper);
    ctx.scene3d
        .passes
        .target_effects
        .push(TargetEffect::new(effect, target).with_material(material));
    frame(&mut ctx);
    // Working: its target holds 1.
    assert!(all_equal(&reds(&mut ctx, target), 1.0), "the effect didn't run");
    ctx.scene3d.passes.compute.clear();
    ctx.scene3d.passes.target_effects.clear();
    ctx.gfx.update_material(
        material,
        MaterialDesc::default().with_custom([Vec4::new(5.0, 0.0, 0.0, 0.0); 4]),
    );
    let after = reds(&mut ctx, target);
    eprintln!("target effect taken off, its material now says 5: {after:?}");
    assert!(all_equal(&after, 1.0), "ran again: {after:?}");
}

/// The window after one more frame.
fn window(ctx: &mut Ctx) -> Image {
    window_with(ctx, |_| {})
}

/// The window after one more frame, which `draw`s after it begins (as a
/// game's systems do).
fn window_with(ctx: &mut Ctx, draw: impl FnOnce(&mut Ctx)) -> Image {
    let path = std::env::temp_dir().join(format!(
        "ponko-removed-pass-{}-{:?}.png",
        std::process::id(),
        std::thread::current().id()
    ));
    ctx.gfx.queue_screenshot(path.clone(), 0, None);
    ctx.begin_frame(crate::time::FrameTiming {
        dt: 1.0 / 60.0,
        seconds: 1.0 / 60.0,
        fixed_steps: 0,
        alpha: 0.0,
        game: 1.0 / 60.0,
    });
    draw(ctx);
    // What the game's systems do after each frame's.
    ctx.update_particles();
    ctx.render_frame();
    let shot = image::open(&path).expect("the frame was captured").to_rgba8();
    let _ = std::fs::remove_file(&path);
    let window = Image {
        width: shot.width(),
        height: shot.height(),
        rgba: shot.into_raw(),
    };
    keep_image(&window);
    window
}

/// The red of the window's middle.
fn window_red(ctx: &mut Ctx) -> f32 {
    let window = window(ctx);
    f32::from(window.pixel(window.width / 2, window.height / 2)[0])
}

#[test]
fn a_screen_effect_draws_without_models_or_compute_passes() {
    let Some(gpu) = gpu() else { return };
    let mut ctx = game_on(gpu);
    ctx.gfx.clear_color = Color::BLACK;
    let effect = ctx.gfx.create_effect("show", SHOW_X);
    let material = show(&mut ctx, 1.0);
    assert!(window_red(&mut ctx) < 10.0, "the background starts black");
    ctx.scene3d
        .passes
        .effects
        .push(ScreenEffect::new(effect).with_material(material));
    let red = window_red(&mut ctx);
    eprintln!("screen effect alone: red {red}");
    assert!(red > 100.0, "the effect colors the empty scene");
    ctx.scene3d.passes.effects.clear();
    assert!(
        window_red(&mut ctx) < 10.0,
        "removing the effect restores the background"
    );
}

#[test]
fn a_value_set_by_name_changes_the_picture_of_a_screen_effect() {
    const SHINE: &str = "var<private> shine: f32 = 1.0; // value 0 to 1
        fn effect(p: Pixel) -> vec3<f32> { return vec3<f32>(shine, 0.0, 0.0); }";
    let Some(gpu) = gpu() else { return };
    let mut ctx = game_on(gpu);
    let effect = ctx.gfx.create_effect("shine", SHINE);
    let material = ctx.gfx.create_material(MaterialDesc::default());
    let effect = ScreenEffect::new(effect).with_material(material);
    ctx.scene3d.passes.effects.push(effect);
    assert!(window_red(&mut ctx) > 100.0, "the shader's own value");
    ctx.gfx.set_shader_value(effect, "shine", 0.0);
    assert!(window_red(&mut ctx) < 10.0, "the value that was set");
}

#[test]
fn a_target_effect_writes_without_other_3d_content() {
    let Some(gpu) = gpu() else { return };
    let mut ctx = game_on(gpu);
    let target = ctx.gfx.create_render_target(4, 4);
    assert!(all_equal(&reds(&mut ctx, target), 0.0), "the target starts empty");
    let effect = ctx.gfx.create_effect("show", SHOW_X);
    let material = show(&mut ctx, 1.0);
    ctx.scene3d
        .passes
        .target_effects
        .push(TargetEffect::new(effect, target).with_material(material));
    let written = reds(&mut ctx, target);
    eprintln!("target effect alone: {written:?}");
    assert!(all_equal(&written, 1.0), "the effect colors the target");
}

#[test]
fn a_target_camera_clears_without_other_3d_content() {
    let Some(gpu) = gpu() else { return };
    let mut ctx = game_on(gpu);
    let target = ctx.gfx.create_render_target(4, 4);
    assert!(all_equal(&reds(&mut ctx, target), 0.0), "the target starts empty");
    let mut camera = TargetCamera::new(ctx.scene3d.camera, target);
    camera.clear = Some(Color::rgb(1.0, 0.0, 0.0));
    ctx.scene3d.passes.target_cameras.push(camera);
    let cleared = reds(&mut ctx, target);
    eprintln!("target camera alone: {cleared:?}");
    assert!(cleared.iter().all(|&r| r > 0.5), "the camera clears the target");
}

#[test]
fn an_empty_3d_scene_skips_prepare_after_clearing_the_previous_frame() {
    let Some(gpu) = gpu() else { return };
    let mut ctx = game_on(gpu);
    let target = ctx.gfx.create_render_target(4, 4);

    // Preparation always writes the device limit into the frame, even when
    // it prepares an empty frame. Reset it before each probe.
    let prepared = |ctx: &mut Ctx| {
        ctx.gfx.frame3d.size_limit = 0;
        frame(ctx);
        ctx.gfx.frame3d.size_limit != 0
    };
    assert!(!prepared(&mut ctx), "an initially empty scene skips prepare");
    ctx.scene3d
        .passes
        .target_cameras
        .push(TargetCamera::new(ctx.scene3d.camera, target));
    assert!(prepared(&mut ctx), "a pass-only scene needs preparation");
    ctx.scene3d.passes.target_cameras.clear();
    assert!(prepared(&mut ctx), "the renderer clears the previous frame once");
    assert!(!prepared(&mut ctx), "the now empty scene skips prepare");
    assert!(!prepared(&mut ctx), "subsequent empty frames also skip prepare");
}

/// The share of the window that isn't the black background.
fn lit(ctx: &mut Ctx) -> f32 {
    let window = window(ctx);
    window.fraction(0..window.width, 0..window.height, |p| p[..3].iter().any(|&c| c > 60))
}

/// A screen effect: the window is as red as its material says while it
/// runs.
fn screen_effect(gpu: TestGpu) {
    let mut ctx = game_on(gpu);
    ctx.gfx.clear_color = Color::BLACK;
    let keeper_target = ctx.gfx.create_render_target(2, 2);
    let count = counter(&mut ctx);
    let effect = ctx.gfx.create_effect("show", SHOW_X);
    let material = show(&mut ctx, 1.0);
    ctx.scene3d.passes.compute.push(ComputePass::new(count, keeper_target));
    ctx.scene3d
        .passes
        .effects
        .push(ScreenEffect::new(effect).with_material(material));
    let working = window_red(&mut ctx);
    assert!(working > 100.0, "the effect didn't run: red {working}");
    ctx.scene3d.passes.compute.clear();
    ctx.scene3d.passes.effects.clear();
    let after = window_red(&mut ctx);
    eprintln!("screen effect taken off: red {working} before, {after} after");
    assert!(after < 10.0, "ran again: red {after}");
}

/// A target camera in a scene only a compute pass keeps drawn, taken off
/// with it: the frame lists no view for the renderer to draw again. (What
/// another draw would show is the same picture, so the list is what tells.)
fn target_camera(gpu: TestGpu) {
    let mut ctx = game_on(gpu);
    let keeper_target = ctx.gfx.create_render_target(2, 2);
    let count = counter(&mut ctx);
    let target = ctx.gfx.create_render_target(4, 4);
    let mut view = TargetCamera::new(ctx.scene3d.camera, target);
    view.clear = Some(Color::rgb(1.0, 0.0, 0.0));
    ctx.scene3d.passes.compute.push(ComputePass::new(count, keeper_target));
    ctx.scene3d.passes.target_cameras.push(view);
    frame(&mut ctx);
    assert_eq!(ctx.gfx.frame3d.views.len(), 1, "the camera didn't draw");
    let working = reds(&mut ctx, target);
    assert!(working.iter().all(|&r| r > 0.5), "the camera didn't draw: {working:?}");
    ctx.scene3d.passes.compute.clear();
    ctx.scene3d.passes.target_cameras.clear();
    frame(&mut ctx);
    assert!(
        ctx.gfx.frame3d.views.is_empty(),
        "the removed camera is still in the frame"
    );
}

/// A game with a black background, no sky, and the camera five meters back
/// looking at the origin, where each scenario's one thing is.
fn lone(gpu: TestGpu) -> Ctx {
    let mut ctx = game_on(gpu);
    ctx.gfx.clear_color = Color::BLACK;
    ctx.scene3d.camera.position = vec3(0.0, 0.0, 5.0);
    ctx.scene3d.camera.look_at(Vec3::ZERO);
    // Any render target brings the 3D renderer, as a game's compute passes do.
    let _ = ctx.gfx.create_render_target(1, 1);
    ctx
}

/// What is drawn while something exists and is gone once the game removes
/// it. A scenario sets it up (`spawn`), and `remove`s it: `lit` before is
/// above a quarter of a percent, after it's nothing.
fn gone_when_removed(name: &str, gpu: TestGpu, spawn: impl FnOnce(&mut Ctx), remove: impl FnOnce(&mut Ctx)) {
    let mut ctx = lone(gpu);
    spawn(&mut ctx);
    // Particles need a few frames to be there.
    for _ in 0..20 {
        window(&mut ctx);
    }
    let before = lit(&mut ctx);
    assert!(before > 0.0025, "{name}: nothing was drawn to begin with ({before})");
    remove(&mut ctx);
    let after = lit(&mut ctx);
    eprintln!("{name}: {before} of the window drawn, {after} after taking it off");
    assert!(after == 0.0, "{name}: still drawn one more frame ({after})");
    assert!(lit(&mut ctx) == 0.0, "{name}: drawn again");
}

fn any_gpu() -> Option<TestGpu> {
    gpu()
}

#[test]
fn a_model_whose_mesh_is_freed_with_it_is_gone_the_next_frame() {
    let Some(gpu) = any_gpu() else { return };
    let held = std::cell::Cell::new(None);
    let held = &held;
    gone_when_removed(
        "model",
        gpu,
        |ctx| {
            let material = ctx
                .gfx
                .create_material(MaterialDesc::color(Color::BLACK).with_emissive(Color::WHITE));
            let cube = ctx.gfx.create_mesh(&crate::render::MeshData::cube(3.0), material);
            let model = ctx
                .world
                .spawn((crate::d3::Transform::default(), crate::render::Model::new(cube)));
            held.set(Some((model, cube)));
        },
        |ctx| {
            let (model, cube) = held.get().unwrap();
            ctx.world.despawn(model);
            ctx.free(cube);
        },
    );
}

#[test]
fn a_line_is_gone_the_next_frame_once_despawned() {
    let Some(gpu) = any_gpu() else { return };
    let line = std::cell::Cell::new(None);
    let line = &line;
    gone_when_removed(
        "line",
        gpu,
        |ctx| {
            let points = vec![vec3(-3.0, 0.0, 0.0), vec3(3.0, 0.0, 0.0)];
            line.set(Some(ctx.world.spawn((
                crate::d3::Transform::default(),
                crate::d3::Line::new(points, 0.6, Color::WHITE),
            ))));
        },
        |ctx| {
            ctx.world.despawn(line.get().unwrap());
        },
    );
}

#[test]
fn a_particle_emitter_is_gone_the_next_frame_once_despawned() {
    let Some(gpu) = any_gpu() else { return };
    let emitter = std::cell::Cell::new(None);
    let emitter = &emitter;
    gone_when_removed(
        "particles",
        gpu,
        |ctx| {
            let settings = crate::d3::ParticleSettings::default()
                .with_rate(400.0)
                .with_size(1.5, 1.5)
                .with_gravity(Vec3::ZERO);
            emitter.set(Some(ctx.world.spawn((
                crate::d3::Transform::default(),
                crate::d3::ParticleEmitter::new(settings),
            ))));
        },
        |ctx| {
            ctx.world.despawn(emitter.get().unwrap());
        },
    );
}

/// `ctx.debug`'s lines last a frame: the next frame, which draws none,
/// shows none.
#[test]
fn debug_lines_not_drawn_again_are_gone_the_next_frame() {
    let Some(gpu) = any_gpu() else { return };
    let mut ctx = lone(gpu);
    ctx.debug.set_enabled(true);
    let lit_of = |w: &Image| w.fraction(0..w.width, 0..w.height, |p| p[..3].iter().any(|&c| c > 60));
    let drawn = window_with(&mut ctx, |ctx| {
        ctx.debug
            .line(vec3(-3.0, 0.0, 0.0), vec3(3.0, 0.0, 0.0), Color::WHITE)
            .width(12.0)
            .on_top();
    });
    let before = lit_of(&drawn);
    assert!(before > 0.0025, "nothing was drawn to begin with ({before})");
    let after = lit_of(&window(&mut ctx));
    eprintln!("debug lines: {before} of the window drawn, {after} the frame after");
    assert!(after == 0.0, "still drawn one more frame ({after})");
}

/// A window view (`SceneSettings::views`) taken off with the last compute
/// pass: the frame lists no view for the renderer to draw again.
#[test]
fn a_window_view_taken_off_with_the_last_compute_pass_stops_drawing() {
    let Some(gpu) = any_gpu() else { return };
    let mut ctx = lone(gpu);
    let keeper_target = ctx.gfx.create_render_target(2, 2);
    let count = counter(&mut ctx);
    ctx.scene3d.passes.compute.push(ComputePass::new(count, keeper_target));
    ctx.scene3d.camera.rect = crate::camera::Viewport::split(2, 0);
    let mut view = crate::d3::View::new(ctx.scene3d.camera);
    view.camera.rect = crate::camera::Viewport::split(2, 1);
    ctx.scene3d.views.push(view);
    frame(&mut ctx);
    assert_eq!(ctx.gfx.frame3d.window_views.len(), 1, "the view didn't draw");
    ctx.scene3d.passes.compute.clear();
    ctx.scene3d.views.clear();
    ctx.scene3d.camera.rect = crate::camera::Viewport::FULL;
    frame(&mut ctx);
    assert!(
        ctx.gfx.frame3d.window_views.is_empty(),
        "the removed view is still in the frame"
    );
}

/// A pass over a GPU buffer (compute path only: WebGL2 has no storage)
/// taken off with nothing else 3D.
#[test]
fn a_buffer_compute_pass_taken_off_stops_running_in_a_scene_with_nothing_else_3d() {
    let Some(gpu) = gpu().filter(|g| available(&g.device, GpuFeature::StorageBuffers)) else {
        return;
    };
    let mut ctx = game_on(gpu);
    let buffer = ctx.gfx.create_gpu_buffer(4, &[]);
    let count = ctx
        .gfx
        .create_compute("count", "fn update(i: u32) { items[i] = items[i] + vec4<f32>(1.0); }");
    ctx.scene3d.passes.compute.push(ComputePass::for_buffer(count, buffer));
    frame(&mut ctx);
    ctx.scene3d.passes.compute.clear();
    let read = ctx.gfx.read_gpu_buffer(buffer, 0..4);
    ctx.render_frame();
    let mut values = None;
    for _ in 0..30 {
        ctx.begin_frame(crate::time::FrameTiming {
            dt: 1.0 / 60.0,
            seconds: 1.0 / 60.0,
            fixed_steps: 0,
            alpha: 0.0,
            game: 1.0 / 60.0,
        });
        if let Some(answer) = ctx.gfx.readback(read) {
            values = Some(answer.expect("a buffer read works").to_vec());
            break;
        }
        ctx.render_frame();
    }
    let values = values.expect("an answer in 30 frames");
    eprintln!("one run, then the pass taken off: {values:?}");
    assert!(values.iter().all(|v| (v.x - 1.0).abs() < 1e-3), "ran again: {values:?}");
}
