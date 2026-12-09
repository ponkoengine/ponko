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
    let matte = ctx.gfx.create_material(MaterialDesc {
        color: Color::rgb(0.8, 0.8, 0.75),
        roughness: 1.0,
        ..Default::default()
    });
    let red = ctx.gfx.create_material(MaterialDesc {
        color: Color::rgb(0.8, 0.2, 0.15),
        roughness: 0.5,
        ..Default::default()
    });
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
    let path = std::env::temp_dir().join(format!(
        "ponko-camera-relative-{}-{:?}.png",
        std::process::id(),
        std::thread::current().id()
    ));
    ctx.gfx.queue_screenshot(path.clone(), 0, None);
    assert_eq!(ctx.render_frame(), crate::render::FrameStatus::Offscreen);
    let shot = image::open(&path).expect("the frame was captured").to_rgba8();
    let _ = std::fs::remove_file(&path);
    Some(Image {
        width: shot.width(),
        height: shot.height(),
        rgba: shot.into_raw(),
    })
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
