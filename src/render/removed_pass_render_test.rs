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
use crate::prelude::*;
use crate::render::{ComputePass, GpuFeature, MaterialDesc, RenderTarget, ScreenEffect, TargetCamera, TargetEffect};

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
    ctx.gfx
        .update_material(material, MaterialDesc::default().with_custom([Vec4::new(5.0, 0.0, 0.0, 0.0); 4]));
    let after = reds(&mut ctx, target);
    eprintln!("target effect taken off, its material now says 5: {after:?}");
    assert!(all_equal(&after, 1.0), "ran again: {after:?}");
}

/// The red of the window's middle.
fn window_red(ctx: &mut Ctx) -> f32 {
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
    });
    ctx.render_frame();
    let shot = image::open(&path).expect("the frame was captured").to_rgba8();
    let _ = std::fs::remove_file(&path);
    let window = Image {
        width: shot.width(),
        height: shot.height(),
        rgba: shot.into_raw(),
    };
    keep_image(&window);
    f32::from(window.pixel(window.width / 2, window.height / 2)[0])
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
    assert!(ctx.gfx.frame3d.views.is_empty(), "the removed camera is still in the frame");
}
