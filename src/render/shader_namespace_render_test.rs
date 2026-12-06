//! A game's shaders that declare helpers of their own under the names the
//! engine used after 0.2.0-rc.1 without its reserved prefix
//! (`terrain_height`, `instance_emissive`, `tent_below`, `drawn_position`...;
//! see `gpu3d/shader_namespace_test.rs`) compile on the GPU and draw with
//! their own helpers. Through a game's own frame with the offscreen
//! renderer; skips without a GPU.
use super::gpu3d::shader_namespace_test::{game_shader, names_games_may_declare};
use super::render_test_support::{Image, keep_image, offscreen_ctx};
use crate::prelude::*;
use crate::render::{MaterialDesc, MeshData, Model};

const SIZE: (u32, u32) = (32, 32);

/// Over a black background (or the sky shader `sky`), an unlit red box in
/// the middle drawn with material shader `material`: the frame.
fn frame(material: Option<&str>, sky: Option<&str>) -> Option<image::RgbaImage> {
    let mut ctx = offscreen_ctx(SIZE)?;
    ctx.scene3d.sky.atmosphere = false;
    ctx.scene3d.sky.fog_end = 1.0e6;
    ctx.scene3d.lighting.shadows = false;
    ctx.gfx.clear_color = Color::BLACK;
    if let Some(sky) = sky {
        let shader = ctx
            .gfx
            .try_create_sky_shader("own names sky", sky)
            .expect("the sky shader compiles");
        ctx.scene3d.sky.shader = Some(shader);
    }
    let mut desc = MaterialDesc::color(Color::rgb(1.0, 0.0, 0.0));
    desc.unlit = true;
    desc.shader = material.map(|s| {
        ctx.gfx
            .try_create_shader("own names", s)
            .expect("the material shader compiles")
    });
    let material = ctx.gfx.create_material(desc);
    let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
    ctx.world
        .spawn((crate::d3::Transform::at(vec3(0.0, 0.0, -5.0)), Model::new(mesh)));
    let mut camera = ctx.scene3d.camera;
    camera.position = Vec3::ZERO;
    camera.look_at(vec3(0.0, 0.0, -5.0));
    ctx.scene3d.camera = camera;
    ctx.render_frame();
    let path = std::env::temp_dir().join(format!(
        "ponko-shader-names-{}-{:?}.png",
        std::process::id(),
        std::thread::current().id()
    ));
    ctx.gfx.queue_screenshot(path.clone(), 0, None);
    assert_eq!(ctx.render_frame(), crate::render::FrameStatus::Offscreen);
    let shot = image::open(&path).expect("the frame was captured").to_rgba8();
    let _ = std::fs::remove_file(&path);
    keep_image(&Image {
        width: shot.width(),
        height: shot.height(),
        rgba: shot.clone().into_raw(),
    });
    Some(shot)
}

fn green(p: [u8; 4]) -> bool {
    p[1] > 150 && p[0] < 60 && p[2] < 60
}

fn red(p: [u8; 4]) -> bool {
    p[0] > 150 && p[1] < 60 && p[2] < 60
}

/// The issue's case drawn: a material shader with its own `terrain_height`,
/// `instance_emissive`, `tent_below`, `drawn_position`... (each returning
/// half its argument; together they make the green channel 1) draws the
/// box green, and a sky shader built the same way draws the background
/// green. Before the engine reserved its names, `try_create_shader` failed
/// with "redefinition of".
#[test]
fn game_shaders_with_helpers_named_like_the_engines_compile_and_draw() {
    let names = names_games_may_declare();
    // The control: without the shaders, the red box over black.
    let Some(plain) = frame(None, None) else {
        return;
    };
    let middle = |shot: &image::RgbaImage| shot.get_pixel(SIZE.0 / 2, SIZE.1 / 2).0;
    let corner = |shot: &image::RgbaImage| shot.get_pixel(1, 1).0;
    assert!(red(middle(&plain)), "the box without a shader: {:?}", middle(&plain));
    assert!(
        !green(corner(&plain)),
        "the background without a sky shader: {:?}",
        corner(&plain)
    );

    let material = game_shader("material", &names);
    let sky = game_shader("sky", &names);
    let drawn = frame(Some(&material), Some(&sky)).expect("the GPU was there a moment ago");
    assert!(
        green(middle(&drawn)),
        "the box, from the game's own helpers: {:?}",
        middle(&drawn)
    );
    assert!(
        green(corner(&drawn)),
        "the sky, from the game's own helpers: {:?}",
        corner(&drawn)
    );
}

/// Every other kind of game shader built the same way compiles on this
/// device (on the `webgl2` tier, a texture compute pass as a fragment pass).
#[test]
fn every_kind_of_game_shader_with_helpers_named_like_the_engines_compiles() {
    let Some(mut ctx) = offscreen_ctx(SIZE) else {
        return;
    };
    let names = names_games_may_declare();
    ctx.gfx
        .try_create_effect("own names effect", &game_shader("effect", &names))
        .expect("a screen effect");
    ctx.gfx
        .try_create_compute("own names compute", &game_shader("compute", &names))
        .expect("a texture compute pass");
    ctx.gfx
        .try_create_sprite_shader("own names sprite", &game_shader("sprite", &names))
        .expect("a sprite shader");
    // A buffer pass needs compute shaders (not on the webgl2 tier).
    let compute = ctx
        .gfx
        .renderer
        .as_ref()
        .unwrap()
        .capabilities()
        .available(crate::render::GpuFeature::Compute);
    if compute {
        ctx.gfx
            .try_create_compute("own names update", &game_shader("update", &names))
            .expect("a buffer compute pass");
    }
    ctx.render_frame();
}
