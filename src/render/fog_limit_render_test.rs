//! A material's fog limit (`MaterialDesc::fog_limit`): past the distance
//! fog's end a plain material is all fog, one with a limit keeps that much
//! of its colour. Through a game's own frame with the offscreen renderer;
//! skips without a GPU.
use super::render_test_support::{Image, keep_image, offscreen_ctx};
use crate::prelude::*;
use crate::render::{MaterialDesc, MeshData, Model};

const SIZE: (u32, u32) = (48, 48);

/// A red unlit box far past the end of a black distance fog, filling the
/// middle of the view, drawn with `limit`: the middle pixel's red.
fn red_through_fog(limit: f32) -> Option<u8> {
    let mut ctx = offscreen_ctx(SIZE)?;
    ctx.scene3d.sky.atmosphere = false;
    ctx.scene3d.lighting.shadows = false;
    ctx.gfx.clear_color = Color::BLACK;
    ctx.scene3d.sky.fog_color = Color::BLACK;
    ctx.scene3d.sky.fog_start = 10.0;
    ctx.scene3d.sky.fog_end = 20.0;
    let mut desc = MaterialDesc::color(Color::rgb(1.0, 0.0, 0.0));
    desc.unlit = true;
    desc.fog_limit = limit;
    let material = ctx.gfx.create_material(desc);
    let mesh = ctx.gfx.create_mesh(&MeshData::cube(30.0), material);
    ctx.world
        .spawn((crate::d3::Transform::at(vec3(0.0, 0.0, -100.0)), Model::new(mesh)));
    let mut camera = ctx.scene3d.camera;
    camera.position = Vec3::ZERO;
    camera.far = 500.0;
    camera.look_at(vec3(0.0, 0.0, -100.0));
    ctx.scene3d.camera = camera;
    ctx.render_frame();
    let path = std::env::temp_dir().join(format!(
        "ponko-fog-limit-{}-{:?}.png",
        std::process::id(),
        std::thread::current().id()
    ));
    ctx.gfx.queue_screenshot(path.clone(), 0, None);
    assert_eq!(ctx.render_frame(), crate::render::FrameStatus::Offscreen);
    let shot = image::open(&path).expect("the frame was captured").to_rgba8();
    let _ = std::fs::remove_file(&path);
    let middle = shot.get_pixel(SIZE.0 / 2, SIZE.1 / 2).0;
    keep_image(&Image {
        width: shot.width(),
        height: shot.height(),
        rgba: shot.into_raw(),
    });
    Some(middle[0])
}

#[test]
fn a_fog_limit_keeps_part_of_the_surface_past_the_fogs_end() {
    let Some(fogged) = red_through_fog(1.0) else { return };
    // The control: by default nothing of the box is left past the fog's end.
    assert!(fogged < 10, "all fog: {fogged}");
    // At most 72% fog: 28% of the red is left (sRGB-encoded, about 145).
    let kept = red_through_fog(0.72).unwrap();
    assert!((120..175).contains(&kept), "28% of the red shows: {kept}");
    // No fog at all.
    let clear = red_through_fog(0.0).unwrap();
    assert!(clear > 215 && clear > kept + 50, "untouched: {clear}");
}
