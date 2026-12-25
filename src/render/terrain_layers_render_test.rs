//! The built-in terrain material's layers, drawn from straight above with the
//! offscreen renderer (skips without a GPU).
use super::render_test_support::offscreen_ctx;
use crate::prelude::*;
use crate::render::{MeshData, Model};
use crate::terrain::{TerrainMaterialDesc, TextureKind};

/// The frame's width and height, and how many pixels one repeat of the ground's picture is.
const SIDE: u32 = 200;
const REPEAT: u32 = 20;

/// How far on average the ground's brightness is from that one repeat on.
fn off_by_one_repeat(varied: bool) -> Option<f32> {
    let mut ctx = offscreen_ctx((SIDE, SIDE))?;
    ctx.scene3d.sky.atmosphere = false;
    ctx.scene3d.lighting.shadows = false;
    // Dark on the left of the picture and bright on the right.
    let picture: Vec<u8> = (0..16 * 16)
        .flat_map(|i| {
            if i % 16 < 8 {
                [40, 40, 40, 255]
            } else {
                [220, 220, 220, 255]
            }
        })
        .collect();
    let layers = ctx.gfx.create_texture_array(16, 16, &[&picture], TextureKind::Color);
    let weights = [255u8, 0, 0, 0].repeat(4);
    let weights = ctx.gfx.create_texture_array(2, 2, &[&weights], TextureKind::Data);
    let desc = TerrainMaterialDesc::new(layers, weights, Vec2::splat(-20.0), Vec2::splat(40.0))
        .with_layer_size([2.0; 8])
        .with_varied([varied; 8]);
    let ground = ctx.gfx.create_terrain_material(&desc);
    let mesh = ctx.gfx.create_mesh(&MeshData::plane(40.0), ground);
    ctx.world.spawn((crate::d3::Transform::default(), Model::new(mesh)));
    // 20 m across the frame: ten repeats.
    ctx.scene3d.camera.fov_y = 2.0 * (10.0f32 / 30.0).atan();
    ctx.scene3d.camera.position = vec3(0.0, 30.0, 0.0);
    ctx.scene3d.camera.rotation = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    let path = std::env::temp_dir().join(format!("ponko-terrain-layers-{varied}-{}.png", std::process::id()));
    ctx.gfx.queue_screenshot(path.clone(), 0, None);
    assert_eq!(ctx.render_frame(), crate::render::FrameStatus::Offscreen);
    let shot = image::open(&path).expect("the frame was captured").to_luma32f();
    let _ = std::fs::remove_file(&path);
    let pairs = (0..SIDE).flat_map(|y| (0..SIDE - REPEAT).map(move |x| (x, y)));
    let off = pairs.map(|(x, y)| (shot.get_pixel(x, y).0[0] - shot.get_pixel(x + REPEAT, y).0[0]).abs());
    Some(off.sum::<f32>() / (SIDE * (SIDE - REPEAT)) as f32)
}

#[test]
fn a_varied_layer_does_not_repeat_and_a_pattern_does() {
    let (Some(pattern), Some(varied)) = (off_by_one_repeat(false), off_by_one_repeat(true)) else {
        return;
    };
    assert!(pattern < 0.02, "a pattern's pieces line up: {pattern}");
    assert!(varied > 0.1, "no grid shows in a varied layer: {varied}");
}
