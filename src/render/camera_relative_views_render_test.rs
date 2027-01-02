//! Camera-relative rendering (`Graphics::set_camera_relative`) in the views
//! besides the main one: a target camera's render target and a window view
//! (split screen). The same lit, shadowed scene (models, an instance
//! batch, a point light with shadows, particles and a ribbon) 200 km and
//! 1,000 km out draws, with it on, as the scene at zero; with it off (the
//! negative control) the `f32` products far out move its edges and lights
//! visibly. Through a game's own frame with the offscreen renderer; skips
//! without a GPU.
use super::render_test_support::{self as support, Image, keep_image, offscreen_ctx};
use crate::camera::Viewport;
use crate::d3::{PointLight as PointLight3D, Transform as Transform3D};
use crate::prelude::*;
use crate::render::{InstanceBatchOptions, MaterialDesc, MeshData, TargetCamera};

/// Each view's side in pixels.
const SIDE: u32 = 128;
/// 200 km out: every position in the scene is a multiple of 1/16 m, which
/// `f32` holds exactly out to 1,000 km, so the scene itself is the same.
const FAR: Vec3 = Vec3::new(200_000.0, 0.0, -150_016.0);
/// 1,000 km out (x), where `f32` steps by 1/16 m.
const VERY_FAR: Vec3 = Vec3::new(1_000_000.0, 0.0, -150_016.0);
/// 1,000 km out on the diagonal, where `f32` steps by 1/16 m in both x and
/// z, so a slanted view's matrix rounds in both.
const VERY_FAR_DIAGONAL: Vec3 = Vec3::new(707_072.0, 0.0, 707_072.0);
/// Where a camera sliding 1 m sideways crosses a line of the render
/// origin's grid (x = 195.5 × 1,024 m) halfway through.
const ON_A_LINE: Vec3 = Vec3::new(200_192.0, 0.0, -150_016.0);

/// The view the scene is looked at through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Seen {
    /// A target camera drawing into a render target, read back.
    Target,
    /// A window view in the right half of the window (split screen), the
    /// main camera in the left half looking at the scene from the other side.
    Window,
}

/// Fills `ctx` with the scene around `at`: a ground, a block and a ring
/// of small instanced blocks, lit by the sun (with shadows) and a point
/// light with shadows of its own, with a few particles and a ribbon over
/// them. Every position is a multiple of 1/16 m.
pub(super) fn fill(ctx: &mut crate::ctx::Ctx, at: Vec3) {
    use crate::d3::{Line as Line3D, ParticleEmitter, ParticleSettings};
    use crate::particles::ParticleGradient;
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
            let place = (place * 16.0).round() / 16.0;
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
    let bright = Color::rgb(1.0, 0.75, 0.25);
    let settings = literal!(ParticleSettings {
        lifetime: (1.0e6, 1.0e6),
        gravity: Vec3::ZERO,
        size: (0.0625, 0.0625),
        color_over_life: ParticleGradient::new(vec![(0.0, bright), (1.0, bright)]),
        ..Default::default()
    });
    let points: Vec<Vec3> = (0..5)
        .map(|i| at + vec3(-0.75 + i as f32 * 0.375, 0.875, 0.25))
        .collect();
    ctx.world.spawn((
        Transform3D::at(at),
        ParticleEmitter::at_points_for_test(settings, &points),
    ));
    let zigzag: Vec<Vec3> = (0..6)
        .map(|i| vec3(-0.625 + i as f32 * 0.25, if i % 2 == 0 { 0.0 } else { 0.125 }, 0.0))
        .collect();
    ctx.world.spawn((
        Transform3D::at(at + vec3(0.0, 1.0, -0.5)),
        Line3D::new(zigzag, 0.03125, bright),
    ));
    ctx.scene3d.lighting.shadows = true;
    ctx.scene3d.lighting.shadow_distance = 8.0;
}

/// The camera looking at the scene around `at`, `side` metres sideways.
pub(super) fn eye(ctx: &crate::ctx::Ctx, at: Vec3, side: f32) -> crate::d3::Camera {
    let mut camera = ctx.scene3d.camera;
    camera.fov_y = 0.4;
    camera.near = 0.25;
    camera.far = 50.0;
    camera.position = at + vec3(side, 1.5, 3.0);
    camera.look_at(at + vec3(side, 0.25, 0.0));
    camera
}

/// The scene around `at` seen `how`, after a few frames. With `moving`,
/// temporal antialiasing is on and the camera slides 1 m sideways over
/// eight frames, from half a metre left of `at` to half a metre right.
/// `None` without a GPU.
pub(super) fn seen(how: Seen, at: Vec3, relative: bool, moving: bool) -> Option<Image> {
    let window = match how {
        Seen::Target => (SIDE, SIDE),
        Seen::Window => (2 * SIDE, SIDE),
    };
    let mut ctx = offscreen_ctx(window)?;
    ctx.gfx.set_camera_relative(relative);
    if moving {
        ctx.scene3d.post.anti_aliasing = crate::render::AntiAliasing::Taa;
    }
    fill(&mut ctx, at);
    let target = (how == Seen::Target).then(|| ctx.gfx.create_render_target(SIDE, SIDE));
    let frames = if moving { 9 } else { 4 };
    for i in 0..frames {
        let side = if moving { -0.5 + i as f32 * 0.125 } else { 0.0 };
        let camera = eye(&ctx, at, side);
        match target {
            Some(target) => {
                // The main camera sees the scene too (the shadow maps are its).
                ctx.scene3d.camera = camera;
                ctx.scene3d.passes.target_cameras.clear();
                ctx.scene3d
                    .passes
                    .target_cameras
                    .push(TargetCamera::new(camera, target));
            }
            None => {
                let mut main = camera;
                main.position = at + vec3(-side, 1.5, -3.0);
                main.look_at(at + vec3(-side, 0.25, 0.0));
                main.rect = Viewport::split(2, 0);
                ctx.scene3d.camera = main;
                let mut view = camera;
                view.rect = Viewport::split(2, 1);
                ctx.scene3d.views.clear();
                ctx.scene3d.views.push(crate::d3::View::new(view));
            }
        }
        if i + 1 < frames {
            ctx.render_frame();
        }
    }
    let shot = capture(&mut ctx);
    let image = match target {
        Some(target) => {
            let renderer = ctx.gfx.renderer.as_ref().expect("an offscreen renderer");
            let (bytes, width, height) = renderer
                .read_texture_level(target.texture().id, 0)
                .expect("the render target was drawn");
            let encode = |v: f32| (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8;
            let rgba = bytes
                .as_chunks::<8>()
                .0
                .iter()
                .flat_map(|p| {
                    let c = |i: usize| encode(half::f16::from_le_bytes([p[2 * i], p[2 * i + 1]]).to_f32());
                    [c(0), c(1), c(2), 255]
                })
                .collect();
            Image { width, height, rgba }
        }
        None => crop_right(&shot),
    };
    keep_image(&image);
    Some(image)
}

/// The right half of `image` (the window view's).
fn crop_right(image: &Image) -> Image {
    let half = image.width / 2;
    let mut rgba = Vec::with_capacity((half * image.height * 4) as usize);
    for y in 0..image.height {
        let row = (y * image.width + half) as usize * 4;
        rgba.extend_from_slice(&image.rgba[row..row + half as usize * 4]);
    }
    Image {
        width: half,
        height: image.height,
        rgba,
    }
}

/// Draws the next frame and reads it back.
pub(super) fn capture(ctx: &mut crate::ctx::Ctx) -> Image {
    let path = std::env::temp_dir().join(format!(
        "ponko-camera-relative-views-{}-{:?}.png",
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
/// zero (as the main view's test: the shadow views' matrices are built in
/// absolute coordinates, so a few pixels along shadow edges may differ).
pub(super) const SAME_SCENE: support::Tolerance = support::Tolerance {
    channel: 16,
    outliers: 0.01,
    edge: 1,
};

/// The scene seen `how` at `far` (with `moving`) against the same at zero,
/// camera-relative and (the negative control) drawn from zero.
fn far_out(how: Seen, far: Vec3, moving: bool) -> Option<(support::Diff, support::Diff)> {
    let home = seen(how, Vec3::ZERO, false, moving)?;
    let lit = home.fraction(0..SIDE, 0..SIDE, |p| p[0] > 60);
    assert!(lit > 0.3, "{how:?}: the scene draws ({lit})");
    // At zero the render origin is zero: on and off are the same picture.
    let home_relative = seen(how, Vec3::ZERO, true, moving).expect("a GPU, as above");
    let same = support::diff_within(&home_relative, &home, SAME_SCENE);
    assert!(
        same.within(SAME_SCENE),
        "{how:?} at zero: camera-relative changes the picture: {same}"
    );
    let relative = seen(how, far, true, moving).expect("a GPU, as above");
    let absolute = seen(how, far, false, moving).expect("a GPU, as above");
    Some((
        support::diff_within(&relative, &home, SAME_SCENE),
        support::diff_within(&absolute, &home, SAME_SCENE),
    ))
}

fn check(what: &str, how: Seen, far: Vec3, moving: bool) {
    let Some((d, control)) = far_out(how, far, moving) else {
        return;
    };
    eprintln!("{how:?} {what}, camera-relative against at zero: {d}; drawn from zero: {control}");
    assert!(
        d.within(SAME_SCENE),
        "{how:?} {what}, camera-relative, isn't the scene at zero: {d}"
    );
    assert!(
        !control.within(SAME_SCENE),
        "{how:?} {what} drawn from zero passes too ({control}): the check compares nothing"
    );
}

#[test]
fn a_target_camera_200_km_out_drawn_camera_relative_sees_the_scene_at_zero() {
    check("200 km out", Seen::Target, FAR, false);
}

#[test]
fn a_target_camera_1000_km_out_drawn_camera_relative_sees_the_scene_at_zero() {
    check("1,000 km out", Seen::Target, VERY_FAR, false);
}

#[test]
fn a_window_view_200_km_out_drawn_camera_relative_sees_the_scene_at_zero() {
    check("200 km out", Seen::Window, FAR, false);
}

#[test]
fn a_window_view_1000_km_out_drawn_camera_relative_sees_the_scene_at_zero() {
    check("1,000 km out", Seen::Window, VERY_FAR, false);
}

#[test]
fn a_window_view_crossing_a_render_origin_line_with_temporal_antialiasing_draws_as_at_zero() {
    assert_ne!(
        crate::three::collect::render_origin_of(ON_A_LINE + vec3(-0.5, 1.5, 3.0)),
        crate::three::collect::render_origin_of(ON_A_LINE + vec3(0.5, 1.5, 3.0)),
        "the slide crosses a line"
    );
    check("crossing a line 200 km out", Seen::Window, ON_A_LINE, true);
}

#[test]
fn a_target_camera_crossing_a_render_origin_line_draws_as_at_zero() {
    check("crossing a line 200 km out", Seen::Target, ON_A_LINE, true);
}

/// A closed room around `at` lit only through an opening in its roof: the
/// sun falls on its red west wall, and the rest of the room is lit by the
/// light global illumination's probe views see bounce off it. The camera
/// looks at the floor beside the red wall. Every position is a multiple of
/// 1/16 m and the probe grid's spacing is 1 m, so the grid sits on the
/// room the same way at zero and far out. `None` without a GPU that has
/// global illumination.
fn bounced(at: Vec3, relative: bool) -> Option<Image> {
    let mut ctx = support::offscreen_ctx_with_slots((SIDE, SIDE), 18)?;
    ctx.scene3d.lighting.shadow_filter = crate::three::ShadowFilter::Softest;
    ctx.gfx.set_camera_relative(relative);
    ctx.scene3d.sky.atmosphere = false;
    let white = ctx.gfx.create_material(MaterialDesc::color(Color::WHITE));
    let red = ctx
        .gfx
        .create_material(MaterialDesc::color(Color::rgb(0.9, 0.04, 0.04)));
    let cube_white = ctx.gfx.create_mesh(&MeshData::cube(1.0), white);
    let cube_red = ctx.gfx.create_mesh(&MeshData::cube(1.0), red);
    let (inner, outer) = (3.5, 3.875);
    let blocks = [
        (cube_white, vec3(-outer, -0.875, -outer), vec3(outer, -0.5, outer)), // floor
        (cube_red, vec3(-outer, -0.5, -outer), vec3(-inner, 3.5, outer)),     // west
        (cube_white, vec3(inner, -0.5, -outer), vec3(outer, 3.5, outer)),     // east
        (cube_white, vec3(-inner, -0.5, -outer), vec3(inner, 3.5, -inner)),   // north
        (cube_white, vec3(-inner, -0.5, inner), vec3(inner, 3.5, outer)),     // south
        // The roof, with an opening from x -2 to 0 and z -1.5 to 1.5.
        (cube_white, vec3(-outer, 3.5, -outer), vec3(-2.0, 3.875, outer)),
        (cube_white, vec3(0.0, 3.5, -outer), vec3(outer, 3.875, outer)),
        (cube_white, vec3(-2.0, 3.5, -outer), vec3(0.0, 3.875, -1.5)),
        (cube_white, vec3(-2.0, 3.5, 1.5), vec3(0.0, 3.875, outer)),
    ];
    for (mesh, lo, hi) in blocks {
        let mut t = Transform3D::at(at + (lo + hi) * 0.5);
        t.scale = hi - lo;
        ctx.world.spawn((t, Model::new(mesh)));
    }
    let lighting = &mut ctx.scene3d.lighting;
    lighting.sun_direction = vec3(-1.0, -1.0, 0.0);
    lighting.sun_color = Color::WHITE;
    lighting.sun_intensity = 4.0;
    lighting.ambient_intensity = 0.0;
    lighting.shadows = true;
    lighting.shadow_distance = 30.0;
    lighting.gi = crate::render::GlobalIllumination {
        enabled: true,
        extent: vec3(12.0, 4.0, 8.0),
        spacing: 1.0,
        probes_per_frame: crate::render::GlobalIllumination::MAX_PROBES_PER_FRAME,
        intensity: 1.0,
        reach: 0.0,
        sky_indoors: 0.0,
    };
    let mut camera = ctx.scene3d.camera;
    camera.fov_y = 0.9;
    camera.near = 0.125;
    camera.far = 50.0;
    // Into the corner of the red wall, at a slant.
    camera.position = at + vec3(2.5, 1.25, 2.0);
    camera.look_at(at + vec3(-3.5, 0.0, -1.5));
    ctx.scene3d.camera = camera;
    ctx.render_frame();
    if !ctx.gfx.assets3d.gi_supported {
        support::skip(format_args!("no global illumination on this device"));
        return None;
    }
    // Enough frames for every probe to look around twice (two bounces).
    for _ in 0..80 {
        ctx.render_frame();
    }
    let image = capture(&mut ctx);
    keep_image(&image);
    Some(image)
}

/// How close bounced light far out comes to the same at zero. The probes
/// update in an order the GPU's readbacks steer, so two runs of the same
/// scene differ by a few levels in places (up to 14 measured at zero).
const SAME_BOUNCE: support::Tolerance = support::Tolerance {
    channel: 16,
    outliers: 0.01,
    edge: 1,
};

/// `control_differs`: so far out that drawing it from zero shows.
fn bounced_far_out(far: Vec3, what: &str, control_differs: bool) {
    let Some(home) = bounced(Vec3::ZERO, false) else {
        return;
    };
    let redness = home.fraction(0..SIDE, 0..SIDE, |p| p[0] > p[1] + 20);
    assert!(redness > 0.3, "the red wall and its bounce show ({redness})");
    let home_relative = bounced(Vec3::ZERO, true).expect("a GPU, as above");
    let same = support::diff_within(&home_relative, &home, SAME_BOUNCE);
    assert!(
        same.within(SAME_BOUNCE),
        "at zero, camera-relative changes the bounced light: {same}"
    );
    let relative = bounced(far, true).expect("a GPU, as above");
    let absolute = bounced(far, false).expect("a GPU, as above");
    let d = support::diff_within(&relative, &home, SAME_BOUNCE);
    let control = support::diff_within(&absolute, &home, SAME_BOUNCE);
    eprintln!("bounced light {what}, camera-relative against at zero: {d}; drawn from zero: {control}");
    assert!(
        d.within(SAME_BOUNCE),
        "bounced light {what}, camera-relative, isn't as at zero: {d}"
    );
    assert!(
        !control_differs || !control.within(SAME_BOUNCE),
        "bounced light {what} drawn from zero passes too ({control}): the check compares nothing"
    );
}

#[test]
fn bounced_light_200_km_out_drawn_camera_relative_matches_it_at_zero() {
    bounced_far_out(FAR, "200 km out", false);
}

#[test]
fn bounced_light_1000_km_out_drawn_camera_relative_matches_it_at_zero() {
    bounced_far_out(VERY_FAR_DIAGONAL, "1,000 km out", true);
}
