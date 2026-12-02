//! A material's `drawn_position` hook: each vertex is drawn where the hook
//! says (here slid along its view ray to inside the camera's far plane),
//! while the surface is shaded where the vertex really is (fog by its true
//! distance). Through a game's own frame with the offscreen renderer;
//! skips without a GPU.
use super::render_test_support::{Image, keep_image, offscreen_ctx};
use crate::prelude::*;
use crate::render::{MaterialDesc, MeshData, Model};

const SIZE: (u32, u32) = (48, 48);

/// Slides every vertex along its view ray to 90 units from the camera.
const SLIDE: &str = "
fn drawn_position(v: Vertex) -> vec3<f32> {
    let camera = frame.camera.xyz;
    return camera + normalize(v.position - camera) * 90.0;
}
";

/// A red unlit box 300 units away, past the camera's far plane (100), in
/// a black fog that is total from 250 on, over a white background, drawn
/// with `shader`: the middle pixel.
fn past_the_far_plane(shader: Option<&str>) -> Option<[u8; 4]> {
    let mut ctx = offscreen_ctx(SIZE)?;
    ctx.scene3d.sky.atmosphere = false;
    ctx.scene3d.lighting.shadows = false;
    ctx.gfx.clear_color = Color::WHITE;
    ctx.scene3d.sky.fog_color = Color::BLACK;
    ctx.scene3d.sky.fog_start = 100.0;
    ctx.scene3d.sky.fog_end = 250.0;
    let mut desc = MaterialDesc::color(Color::rgb(1.0, 0.0, 0.0));
    desc.unlit = true;
    desc.shader = shader.map(|s| ctx.gfx.create_shader("slide", s));
    let material = ctx.gfx.create_material(desc);
    let mesh = ctx.gfx.create_mesh(&MeshData::cube(60.0), material);
    // Culled by its bounds where it really is: grow them to reach the
    // camera, where it is drawn.
    if shader.is_some() {
        ctx.gfx.set_mesh_gpu_bounds(mesh, vec3(0.0, 0.0, 300.0), 10.0);
    }
    ctx.world
        .spawn((crate::d3::Transform::at(vec3(0.0, 0.0, -300.0)), Model::new(mesh)));
    let mut camera = ctx.scene3d.camera;
    camera.position = Vec3::ZERO;
    camera.far = 100.0;
    camera.look_at(vec3(0.0, 0.0, -300.0));
    ctx.scene3d.camera = camera;
    ctx.render_frame();
    let path = std::env::temp_dir().join(format!(
        "ponko-drawn-position-{}-{:?}.png",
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
    Some(middle)
}

#[test]
fn a_drawn_position_inside_the_far_plane_shows_far_geometry_shaded_where_it_is() {
    let Some(clipped) = past_the_far_plane(None) else {
        return;
    };
    // The control: past the far plane nothing is drawn: the background.
    assert!(clipped[..3].iter().all(|&c| c > 240), "clipped: {clipped:?}");
    // Slid inside the far plane it is drawn, and fogged by its true
    // distance (300: all fog, black), not where it is drawn (90: no fog,
    // red).
    let slid = past_the_far_plane(Some(SLIDE)).unwrap();
    assert!(
        slid[..3].iter().all(|&c| c < 15),
        "drawn, fogged where it is: {slid:?}"
    );
}
