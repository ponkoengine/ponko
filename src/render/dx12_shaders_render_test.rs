//! The Direct3D 12 shader cache (`dx12_shaders`): the engine's HLSL is
//! the HLSL wgpu would compile, its pipelines draw, a second device with
//! the same setup compiles nothing again, and bytecode the GPU refuses
//! falls back to wgpu. Skips off Direct3D 12 (run with
//! `WGPU_BACKEND=dx12`), and without DXC or the cache.
use super::dx12_shaders::{Dx12Shaders, verify};
use super::render_test_support::{Image, offscreen_ctx, skip};
use crate::prelude::*;
use crate::render::{MaterialDesc, MeshData, Model};

const SIZE: (u32, u32) = (48, 48);

/// A game with the 3D renderer up, a glowing green cube in front of the
/// camera on a blue background, and its cache; `None` (skipped) without one.
fn game() -> Option<(crate::ctx::Ctx, std::sync::Arc<Dx12Shaders>)> {
    let mut ctx = offscreen_ctx(SIZE)?;
    let renderer = ctx.gfx.renderer.as_ref()?;
    let Some(shaders) = Dx12Shaders::of(renderer.device()) else {
        skip(format_args!(
            "no Direct3D 12 shader cache on this device (not Direct3D 12, no DXC, or turned off)"
        ));
        return None;
    };
    ctx.scene3d.sky.atmosphere = false;
    ctx.gfx.clear_color = Color::rgb(0.0, 0.0, 1.0);
    let material = ctx
        .gfx
        .create_material(MaterialDesc::color(Color::BLACK).with_emissive(Color::rgb(0.0, 1.0, 0.0)));
    let green = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
    ctx.world.spawn((crate::d3::Transform::default(), Model::new(green)));
    ctx.scene3d.camera.position = vec3(0.0, 0.0, 4.0);
    ctx.scene3d.camera.look_at(Vec3::ZERO);
    Some((ctx, shaders))
}

fn frame(ctx: &mut crate::ctx::Ctx) -> Image {
    let path = std::env::temp_dir().join(format!(
        "ponko-dx12-shaders-{}-{:?}.png",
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

fn green_pixels(image: &Image) -> usize {
    image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[1] > 150 && p[0] < 100 && p[2] < 100)
        .count()
}

/// Every pipeline the renderer builds from cached bytecode in a frame is
/// also built through wgpu, and the HLSL wgpu-hal makes for each stage is
/// the engine's, character for character: the binding options
/// (`dx12_shaders::layout`) and the module the engine parses match wgpu's.
/// This must hold before wgpu is updated.
#[test]
fn the_engines_hlsl_is_wgpus() {
    verify::set(true);
    let before = verify::COMPARED.load(std::sync::atomic::Ordering::Relaxed);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Some((mut ctx, _shaders)) = game() else {
            return false;
        };
        frame(&mut ctx);
        true
    }));
    verify::set(false);
    if !result.expect("the frame was drawn") {
        return;
    }
    let compared = verify::COMPARED.load(std::sync::atomic::Ordering::Relaxed) - before;
    assert!(compared >= 20, "the renderer's pipelines were compared ({compared})");
    let different = verify::DIFFERENT.lock().unwrap().clone();
    assert!(
        different.is_empty(),
        "{} of {compared} pipelines' HLSL differs from wgpu's; first: {}",
        different.len(),
        different[0]
    );
}

/// The renderer's pipelines come from cached bytecode (only the few the
/// cache can't take go through wgpu) and draw the scene; a second
/// renderer on a new device with the same setup compiles none again.
#[test]
fn pipelines_of_cached_bytecode_draw_and_a_second_device_compiles_nothing() {
    let Some((mut ctx, shaders)) = game() else {
        return;
    };
    let image = frame(&mut ctx);
    let green = green_pixels(&image);
    assert!(green > 50, "the cube is drawn ({green} green pixels)");
    let (passthrough, fallback) = shaders.pipeline_counts();
    assert!(
        passthrough > 4 * fallback.max(1),
        "most pipelines are built from cached bytecode ({passthrough} against {fallback} through wgpu)"
    );
    // The store is shared by devices of the same setup: counted before the
    // second device builds anything (its renderer starts in `game`).
    let (compiles_before, hits_before) = shaders.store_counts();
    drop(ctx);
    drop(shaders);

    let Some((mut again, shaders)) = game() else {
        return;
    };
    let image = frame(&mut again);
    assert_eq!(green_pixels(&image), green, "the same picture");
    let (compiles, hits) = shaders.store_counts();
    assert_eq!(compiles, compiles_before, "nothing compiled again");
    assert!(hits > hits_before, "the bytecode came from the store");
}

/// Bytecode the GPU refuses (a damaged cache) is forgotten and the
/// pipelines are built through wgpu instead: the frame is the same, and
/// nothing panics.
#[test]
fn bytecode_the_gpu_refuses_falls_back_to_wgpu() {
    let Some((mut ctx, shaders)) = game() else {
        return;
    };
    let green = green_pixels(&frame(&mut ctx));
    drop(ctx);
    shaders.damage_store();
    let Some((mut again, shaders)) = game() else {
        return;
    };
    let image = frame(&mut again);
    assert_eq!(green_pixels(&image), green, "the same picture through wgpu");
    // The device's renderer started in `game`, on the damaged store.
    let (_, fallback) = shaders.pipeline_counts();
    assert!(fallback > 4, "the refused pipelines went through wgpu ({fallback})");
}
