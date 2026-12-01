//! A material's texture whose pixels change keeps mipmaps that follow
//! them: its smaller levels are made again with the next frame (one
//! command buffer for every texture changed since the last), so a surface
//! far enough away to read them shows the new pixels. Through a game's own
//! frame with the offscreen renderer; skips without a GPU.
use super::render_test_support::offscreen_ctx;
use crate::prelude::*;
use crate::render::{MaterialDesc, MeshData, Model};

const SIZE: (u32, u32) = (48, 48);
const SIDE: u32 = 256;

fn solid(rgba: [u8; 4]) -> Vec<u8> {
    rgba.repeat((SIDE * SIDE) as usize)
}

/// The middle pixel of the next frame.
fn middle(ctx: &mut crate::ctx::Ctx, name: &str) -> [u8; 4] {
    let path = std::env::temp_dir().join(format!(
        "ponko-mip-refresh-{name}-{}-{:?}.png",
        std::process::id(),
        std::thread::current().id()
    ));
    ctx.gfx.queue_screenshot(path.clone(), 0, None);
    assert_eq!(ctx.render_frame(), crate::render::FrameStatus::Offscreen);
    let shot = image::open(&path).expect("the frame was captured").to_rgba8();
    let _ = std::fs::remove_file(&path);
    shot.get_pixel(SIZE.0 / 2, SIZE.1 / 2).0
}

#[test]
fn a_distant_surface_shows_its_textures_new_pixels() {
    let Some(mut ctx) = offscreen_ctx(SIZE) else { return };
    ctx.scene3d.sky.atmosphere = false;
    ctx.scene3d.lighting.shadows = false;
    ctx.scene3d.sky.fog_end = 1.0e6;
    ctx.scene3d.sky.fog_start = 1.0e6;
    ctx.gfx.clear_color = Color::BLACK;
    let texture = ctx.gfx.create_texture(SIDE, SIDE, &solid([255, 0, 0, 255]));
    let mut desc = MaterialDesc::color(Color::WHITE);
    desc.unlit = true;
    desc.texture = Some(texture);
    let material = ctx.gfx.create_material(desc);
    // A few pixels across: it reads one of the texture's smallest levels.
    let mesh = ctx.gfx.create_mesh(&MeshData::cube(8.0), material);
    ctx.world
        .spawn((crate::d3::Transform::at(vec3(0.0, 0.0, -100.0)), Model::new(mesh)));
    let mut camera = ctx.scene3d.camera;
    camera.position = Vec3::ZERO;
    camera.far = 500.0;
    camera.look_at(vec3(0.0, 0.0, -100.0));
    ctx.scene3d.camera = camera;
    ctx.render_frame();
    // The control: red before the change.
    let before = middle(&mut ctx, "red");
    assert!(before[0] > 200 && before[2] < 40, "red at first: {before:?}");
    // Changed twice before one frame: the last pixels show.
    ctx.gfx.update_texture(texture, &solid([0, 255, 0, 255]));
    ctx.gfx.update_texture(texture, &solid([0, 0, 255, 255]));
    let after = middle(&mut ctx, "blue");
    assert!(
        after[2] > 200 && after[0] < 40 && after[1] < 40,
        "blue after: {after:?}"
    );
}
