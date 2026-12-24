//! Offscreen crowds with a look per character: each character's tint and
//! custom value (`CrowdInstance::color`, `CrowdInstance::custom`) reach the
//! level's material shader, in `vertex` and in `surface`, and
//! `set_crowd_colors` / `set_crowd_custom` change them in place without
//! touching the clips; a crowd 200 km out drawn camera-relative draws as
//! at zero. Skips without a GPU.
use super::crowd_render_test::{bend, crowd, figure, skinned_mesh, upload};
use super::render_test_support::{self as support, Image, offscreen_ctx};
use super::static_batch_render_test::{BatchRig, RigSetup};
use crate::prelude::*;
use crate::render::{Crowd, CrowdAnimation, CrowdInstance, CrowdLevel, CrowdOptions, GpuFeature, MaterialDesc};

/// A shader that glows its character's custom value (rgb) and lifts it by
/// its `w`: the value read in `surface` and in `vertex`.
const GLOW_CUSTOM: &str = "
fn vertex(v: Vertex) -> Vertex {
    var o = v;
    o.position.y += ponko_instance_custom().w;
    return o;
}
fn surface(s: Surface) -> Surface {
    var o = s;
    o.albedo = vec3<f32>(0.0);
    o.emissive = ponko_instance_custom().rgb;
    return o;
}
";

/// A shader that glows its character's tint, whatever the light.
const GLOW_TINT: &str = "
fn surface(s: Surface) -> Surface {
    var o = s;
    o.albedo = vec3<f32>(0.0);
    o.emissive = s.color.rgb;
    return o;
}
";

/// Where the three figures stand, left to right.
const XS: [f32; 3] = [-1.3, 0.0, 1.3];

/// A rig looking at three figures side by side, drawn by one crowd whose
/// level's material runs `shader`, each figure with `look(i)` applied.
fn three_figures(
    setup: RigSetup,
    shader: &str,
    look: impl Fn(usize, CrowdInstance) -> CrowdInstance,
) -> Option<(BatchRig, Crowd)> {
    let mut rig = BatchRig::new(setup)?;
    rig.skins = true;
    rig.ctx.scene3d.camera.position = vec3(0.0, 1.6, 7.0);
    rig.ctx.scene3d.camera.look_at(vec3(0.0, 1.6, 0.0));
    let handle = rig.ctx.gfx.create_shader("crowd look", shader);
    rig.renderer
        .create_shader(&rig.gpu.device, "crowd look", shader)
        .expect("compiles");
    let (skeleton, data) = figure();
    let material = literal!(MaterialDesc {
        color: Color::WHITE,
        shader: Some(handle),
        ..Default::default()
    });
    let mesh = skinned_mesh(&mut rig, &data, material, &skeleton);
    let animation = CrowdAnimation::bake(&skeleton, &[bend(&skeleton).into()], 30.0);
    let people: Vec<CrowdInstance> = XS
        .iter()
        .enumerate()
        .map(|(i, &x)| {
            // Held upright, so the pixels below don't move.
            look(
                i,
                CrowdInstance::new(Mat4::from_translation(vec3(x, 0.0, 0.0))).with_speed(0.0),
            )
        })
        .collect();
    let c = crowd(
        &mut rig,
        &animation,
        &[CrowdLevel::new(mesh, 0.0, f32::INFINITY)],
        &people,
        CrowdOptions::default(),
    );
    Some((rig, c))
}

/// The pixel of `image` where world point `p` lands.
fn at(rig: &BatchRig, image: &Image, p: Vec3) -> [u8; 4] {
    let c = rig.ctx.scene3d.camera.view_proj() * p.extend(1.0);
    let x = (c.x / c.w * 0.5 + 0.5) * image.width as f32;
    let y = (0.5 - c.y / c.w * 0.5) * image.height as f32;
    image.pixel(x as u32, y as u32)
}

/// Figure `i`'s hips, as drawn (also where a figure lifted half a metre
/// has them).
fn hips(rig: &BatchRig, image: &Image, i: usize) -> [u8; 4] {
    at(rig, image, vec3(XS[i], 0.75, 0.15))
}

fn red(p: [u8; 4]) -> bool {
    p[0] > 150 && p[1] < 60 && p[2] < 60
}
fn green(p: [u8; 4]) -> bool {
    p[1] > 150 && p[0] < 60 && p[2] < 60
}
fn blue(p: [u8; 4]) -> bool {
    p[2] > 150 && p[0] < 60 && p[1] < 60
}
fn dark(p: [u8; 4]) -> bool {
    p[0] < 40 && p[1] < 40 && p[2] < 40
}

/// Hands the looks `Graphics` just set on characters `first..first + n` to
/// the rig's renderer, as `Graphics::set_crowd_custom` does with its own.
fn send_looks(rig: &mut BatchRig, c: Crowd, first: usize, n: usize) {
    let data = rig.ctx.gfx.assets3d.crowds[c.id as usize].as_ref().expect("the crowd");
    let looks = data.looks[first..first + n].to_vec();
    rig.renderer.set_crowd_looks(&rig.gpu.queue, c.id, first as u32, &looks);
}

fn gpu_path() -> Option<RigSetup> {
    let probe = BatchRig::new(RigSetup::default())?;
    support::needs(&probe.gpu.device, GpuFeature::ComputeCulling).then(RigSetup::default)
}

#[test]
fn a_crowd_material_shader_reads_each_characters_custom_value() {
    let Some(setup) = gpu_path() else {
        return;
    };
    // Left red, middle given nothing, right green and lifted half a metre.
    let Some((mut rig, c)) = three_figures(setup, GLOW_CUSTOM, |i, p| match i {
        0 => p.with_custom(vec4(1.0, 0.0, 0.0, 0.0)),
        2 => p.with_custom(vec4(0.0, 1.0, 0.0, 0.5)),
        _ => p,
    }) else {
        return;
    };
    let image = rig.image();
    support::keep_image(&image);
    let (l, m, r) = (hips(&rig, &image, 0), hips(&rig, &image, 1), hips(&rig, &image, 2));
    assert!(red(l), "the left figure glows its custom red in `surface`: {l:?}");
    assert!(green(r), "the right figure glows its custom green: {r:?}");
    // Negative control: a character nobody gave a value reads zero.
    assert!(dark(m), "the middle figure reads zero and stays dark: {m:?}");
    // `vertex` reads it too: the right figure stands half a metre higher.
    let (w, h) = (image.width, image.height);
    let top = |x: std::ops::Range<u32>| {
        (0..h)
            .find(|&y| x.clone().any(|x| !dark(image.pixel(x, y))))
            .unwrap_or(h)
    };
    let (left_top, right_top) = (top(0..w / 3), top(2 * w / 3..w));
    assert!(
        right_top + 4 < left_top,
        "the lifted figure's head is higher on screen: rows {right_top} against {left_top}"
    );

    // Changed in place: the left one turns blue, the middle one red.
    assert!(
        rig.ctx
            .gfx
            .set_crowd_custom(c, 0, &[vec4(0.0, 0.0, 1.0, 0.0), vec4(1.0, 0.0, 0.0, 0.0)])
    );
    send_looks(&mut rig, c, 0, 2);
    let image = rig.image();
    let (l, m, r) = (hips(&rig, &image, 0), hips(&rig, &image, 1), hips(&rig, &image, 2));
    assert!(blue(l), "the left figure now glows blue: {l:?}");
    assert!(red(m), "the middle figure now glows red: {m:?}");
    assert!(green(r), "the right figure keeps its value: {r:?}");
    assert_eq!(rig.ctx.gfx.crowd_custom(c, 2), Some(vec4(0.0, 1.0, 0.0, 0.5)));
}

#[test]
fn set_crowd_colors_tints_characters_in_place_and_leaves_their_clips_running() {
    for compute in [true, false] {
        let setup = RigSetup {
            compute,
            ..Default::default()
        };
        let colors = [
            Color::rgb(1.0, 0.0, 0.0),
            Color::rgb(0.0, 1.0, 0.0),
            Color::rgb(0.0, 0.0, 1.0),
        ];
        let Some((mut rig, c)) = three_figures(setup, GLOW_TINT, |i, p| p.with_color(colors[i])) else {
            return;
        };
        let what = if rig.compute_culling() { "GPU path" } else { "CPU path" };
        rig.image();
        let image = rig.image();
        let (l, m, r) = (hips(&rig, &image, 0), hips(&rig, &image, 1), hips(&rig, &image, 2));
        assert!(
            red(l) && green(m) && blue(r),
            "{what}: each figure its own tint: {l:?} {m:?} {r:?}"
        );
        let clock = rig.renderer.crowd_clock(c.id).expect("the crowd");
        // The right two swap tints; nothing else is handed over.
        assert!(rig.ctx.gfx.set_crowd_colors(c, 1, &[colors[2], colors[1]]));
        send_looks(&mut rig, c, 1, 2);
        let image = rig.image();
        let (l, m, r) = (hips(&rig, &image, 0), hips(&rig, &image, 1), hips(&rig, &image, 2));
        assert!(red(l), "{what}: the left figure keeps its tint: {l:?}");
        assert!(blue(m) && green(r), "{what}: the right two swapped: {m:?} {r:?}");
        // The clips ran on from where they were: no update restarted them.
        let after = rig.renderer.crowd_clock(c.id).expect("the crowd");
        assert!(
            after.0 > clock.0,
            "{what}: the crowd's clock ran on ({clock:?} then {after:?}), not reset by an update"
        );
        // A whole update replaces the looks with its own.
        let plain = vec![CrowdInstance::new(Mat4::from_translation(vec3(XS[0], 0.0, 0.0))); 1];
        assert!(rig.ctx.gfx.update_crowd(c, &plain));
        upload(&mut rig, c);
        assert_eq!(rig.ctx.gfx.crowd_len(c), Some(1));
        let image = rig.image();
        let l = hips(&rig, &image, 0);
        assert!(
            l[0] > 150 && l[1] > 150 && l[2] > 150,
            "{what}: white after the update: {l:?}"
        );
    }
}

#[test]
fn the_cpu_path_reads_zero_for_the_custom_value() {
    let setup = RigSetup {
        compute: false,
        ..Default::default()
    };
    let Some((mut rig, _)) = three_figures(setup, GLOW_CUSTOM, |_, p| p.with_custom(vec4(1.0, 0.0, 0.0, 0.0))) else {
        return;
    };
    if rig.compute_culling() {
        return;
    }
    let image = rig.image();
    let l = hips(&rig, &image, 0);
    assert!(dark(l), "WebGL2's CPU path has no custom values yet: {l:?}");
}

/// Where the far crowd stands: a multiple of 1/64 m, which `f32` holds
/// exactly there (a character can be placed no finer than that 200 km out).
const FAR: Vec3 = Vec3::new(200_000.0, 0.0, -150_016.0);
const SIDE: u32 = 128;

/// The frame `ctx` draws next, as an image.
fn shot(ctx: &mut Ctx) -> Image {
    let path = std::env::temp_dir().join(format!(
        "ponko-crowd-look-{}-{:?}.png",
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

/// Three figures bent half way, each glowing its custom colour, around
/// `at`, the middle one's waist seen closely (a pixel is about 6 mm, finer
/// than `f32` positions 200 km out multiplied as they are), through a game's own
/// frame; with `recolor`, the middle one's value is changed to blue after
/// the first frames (by `Graphics`, which hands it to the renderer).
fn far_crowd(at: Vec3, relative: bool, recolor: bool) -> Option<Image> {
    let mut ctx = offscreen_ctx((SIDE, SIDE))?;
    let compute = ctx
        .gfx
        .gpu_capabilities()
        .is_some_and(|c| c.available(GpuFeature::ComputeCulling));
    if !compute {
        return None;
    }
    ctx.gfx.set_camera_relative(relative);
    ctx.scene3d.sky.atmosphere = false;
    let shader = ctx.gfx.create_shader("crowd look", GLOW_CUSTOM);
    let material = ctx.gfx.create_material(literal!(MaterialDesc {
        color: Color::WHITE,
        shader: Some(shader),
        ..Default::default()
    }));
    let (skeleton, data) = figure();
    let mesh = ctx.gfx.create_skinned_mesh(&data, material, &skeleton);
    let animation = CrowdAnimation::bake(&skeleton, &[bend(&skeleton).into()], 30.0);
    let colors = [
        vec4(1.0, 0.0, 0.0, 0.0),
        vec4(0.0, 1.0, 0.0, 0.0),
        vec4(1.0, 1.0, 0.0, 0.0),
    ];
    let people: Vec<CrowdInstance> = XS
        .iter()
        .zip(colors)
        .map(|(&x, custom)| {
            CrowdInstance::new(Mat4::from_translation(at + vec3(x, 0.0, 0.0)))
                .playing(0, 0.5)
                .with_speed(0.0)
                .with_custom(custom)
        })
        .collect();
    let c = ctx.gfx.create_crowd(
        &animation,
        &[CrowdLevel::new(mesh, 0.0, f32::INFINITY)],
        &people,
        CrowdOptions::default(),
    );
    let mut camera = ctx.scene3d.camera;
    camera.fov_y = 0.12;
    camera.near = 0.25;
    camera.far = 50.0;
    camera.position = at + vec3(0.0, 1.1, 6.0);
    camera.look_at(at + vec3(0.0, 1.1, 0.0));
    ctx.scene3d.camera = camera;
    for _ in 0..3 {
        ctx.render_frame();
    }
    if recolor {
        assert!(ctx.gfx.set_crowd_custom(c, 1, &[vec4(0.0, 0.0, 1.0, 0.0)]));
    }
    Some(shot(&mut ctx))
}

/// How close the far crowd comes to the one at zero: drawn camera-relative
/// none of its pixels is off (on an M4 Max); drawn from zero, its skinned
/// edges move by a few pixels (0.4% of them on an M4 Max).
const SAME_CROWD: support::Tolerance = support::Tolerance {
    channel: 16,
    outliers: 0.001,
    edge: 1,
};

#[test]
fn a_crowd_200_km_out_drawn_camera_relative_matches_the_crowd_at_zero() {
    let Some(home) = far_crowd(Vec3::ZERO, false, false) else {
        return;
    };
    let lit = home.fraction(0..SIDE, 0..SIDE, |p| !dark(p));
    assert!(lit > 0.05, "the crowd draws ({lit})");
    let far = far_crowd(FAR, true, false).expect("a GPU, as above");
    support::keep_image(&far);
    let d = support::diff_within(&far, &home, SAME_CROWD);
    // Negative control: the same far crowd drawn from zero.
    let absolute = far_crowd(FAR, false, false).expect("a GPU, as above");
    let control = support::diff_within(&absolute, &home, SAME_CROWD);
    eprintln!("crowd 200 km out, camera-relative against at zero: {d}; drawn from zero: {control}");
    assert!(
        d.within(SAME_CROWD),
        "200 km out, the camera-relative crowd isn't the crowd at zero: {d}"
    );
    assert!(
        !control.within(SAME_CROWD),
        "the far crowd drawn from zero passes too ({control}): the check compares nothing"
    );
    // A value changed there through `Graphics` reaches the renderer: the
    // middle figure turns from green to blue, the others stay.
    let recolored = far_crowd(FAR, true, true).expect("a GPU, as above");
    let count = |i: &Image, f: fn([u8; 4]) -> bool| i.fraction(0..SIDE, 0..SIDE, f);
    assert!(count(&far, green) > 0.01 && count(&far, blue) == 0.0, "green before");
    assert!(
        count(&recolored, blue) > 0.01 && count(&recolored, green) == 0.0,
        "blue after, green gone: {} {}",
        count(&recolored, blue),
        count(&recolored, green)
    );
}
