//! Camera-relative rendering (`Graphics::set_camera_relative`) for an
//! instance batch whose instances carry custom values a material shader
//! reads, some of them moved after the batch was made
//! (`Graphics::set_instance_transforms`), on the GPU-driven and the CPU
//! culling paths: 200 km and 1,000 km out it draws as at zero; drawn from
//! zero (the negative control) its edges move. Through a game's own frame
//! with the offscreen renderer; skips without a GPU.
use super::camera_relative_views_render_test::capture;
use super::render_test_support::{self as support, Image, keep_image, offscreen_ctx};
use crate::prelude::*;
use crate::render::{BatchCulling, InstanceBatchOptions, MaterialDesc, MeshData};

const SIDE: u32 = 128;
const FAR: Vec3 = Vec3::new(200_000.0, 0.0, -150_016.0);
const VERY_FAR: Vec3 = Vec3::new(1_000_000.0, 0.0, -150_016.0);

/// How close the far scene drawn camera-relative comes to the scene at
/// zero: edges within a pixel, almost no pixel off (these scenes are
/// flat-coloured, so a moved edge is all that differs).
const SAME: support::Tolerance = support::Tolerance {
    channel: 24,
    outliers: 0.002,
    edge: 1,
};

/// Each copy unlit in its custom value's colour, lifted by its w.
const PAINT: &str = "
fn vertex(v: Vertex) -> Vertex {
    var o = v;
    o.position.y += ponko_instance_custom().w;
    return o;
}
fn surface(s: Surface) -> Surface {
    var o = s;
    o.unlit = true;
    o.albedo = vec3<f32>(0.0);
    o.emissive = ponko_instance_custom().rgb;
    return o;
}
";

/// A row of turned small blocks around `at` on a grey ground, each in its
/// own custom colour, half of them moved one frame after the batch was
/// made; every position a multiple of 1/16 m. `None` without a GPU.
fn painted(at: Vec3, relative: bool, culling: BatchCulling) -> Option<Image> {
    let mut ctx = offscreen_ctx((SIDE, SIDE))?;
    ctx.gfx.set_camera_relative(relative);
    ctx.scene3d.sky.atmosphere = false;
    ctx.scene3d.lighting.shadows = false;
    let grey = ctx.gfx.create_material(MaterialDesc::color(Color::rgb(0.3, 0.3, 0.3)));
    let ground = ctx.gfx.create_mesh(&MeshData::plane(8.0), grey);
    ctx.world.spawn((crate::d3::Transform::at(at), Model::new(ground)));
    let shader = ctx.gfx.create_shader("paint", PAINT);
    let paint = ctx.gfx.create_material(literal!(MaterialDesc {
        shader: Some(shader),
        ..MaterialDesc::color(Color::WHITE)
    }));
    let block = ctx.gfx.create_mesh(&MeshData::cube(0.1875), paint);
    let place = |i: usize, z: f32| {
        Mat4::from_rotation_translation(
            Quat::from_rotation_y(0.3 * i as f32),
            at + vec3(-0.875 + i as f32 * 0.25, 0.125, z),
        )
    };
    let row: Vec<Mat4> = (0..8).map(|i| place(i, 0.0)).collect();
    let batch = ctx.gfx.create_instance_batch(
        block,
        &row,
        literal!(InstanceBatchOptions {
            culling,
            ..Default::default()
        }),
    );
    let colors: Vec<Vec4> = (0..8)
        .map(|i| match i % 3 {
            0 => vec4(1.0, 0.25, 0.0, 0.0),
            1 => vec4(0.0, 1.0, 0.25, 0.0625),
            _ => vec4(0.25, 0.0, 1.0, 0.125),
        })
        .collect();
    assert!(ctx.gfx.set_instance_custom(batch, 0, &colors));
    let mut camera = ctx.scene3d.camera;
    camera.fov_y = 0.5;
    camera.near = 0.25;
    camera.far = 50.0;
    camera.position = at + vec3(0.0, 1.0, 2.5);
    camera.look_at(at + vec3(0.0, 0.125, -0.25));
    ctx.scene3d.camera = camera;
    ctx.render_frame();
    // Every other block steps back half a metre.
    let moved: Vec<Mat4> = (0..4).map(|k| place(2 * k + 1, -0.5)).collect();
    for (k, m) in moved.iter().enumerate() {
        assert!(
            ctx.gfx
                .set_instance_transforms(batch, 2 * k + 1, std::slice::from_ref(m))
        );
    }
    ctx.render_frame();
    ctx.render_frame();
    let image = capture(&mut ctx);
    keep_image(&image);
    Some(image)
}

fn check(far: Vec3, what: &str) {
    for culling in [BatchCulling::PreferGpu, BatchCulling::PreferCpu] {
        let Some(home) = painted(Vec3::ZERO, false, culling) else {
            return;
        };
        let colored = home.fraction(0..SIDE, 0..SIDE, |p| p[0].max(p[1]).max(p[2]) > 150);
        assert!(
            colored > 0.02,
            "{culling:?}: the blocks draw in their colours ({colored})"
        );
        let home_relative = painted(Vec3::ZERO, true, culling).expect("a GPU, as above");
        let same = support::diff_within(&home_relative, &home, SAME);
        assert!(
            same.within(SAME),
            "{culling:?} at zero: camera-relative changes the picture: {same}"
        );
        let relative = painted(far, true, culling).expect("a GPU, as above");
        let absolute = painted(far, false, culling).expect("a GPU, as above");
        let d = support::diff_within(&relative, &home, SAME);
        let control = support::diff_within(&absolute, &home, SAME);
        eprintln!(
            "custom values and moves, {culling:?}, {what}: camera-relative against at zero: {d}; drawn from zero: {control}"
        );
        assert!(
            d.within(SAME),
            "{culling:?} {what}, camera-relative, isn't as at zero: {d}"
        );
        assert!(
            !control.within(SAME),
            "{culling:?} {what} drawn from zero passes too ({control}): the check compares nothing"
        );
    }
}

#[test]
fn instances_with_custom_values_and_moves_200_km_out_drawn_camera_relative_match_them_at_zero() {
    check(FAR, "200 km out");
}

#[test]
fn instances_with_custom_values_and_moves_1000_km_out_drawn_camera_relative_match_them_at_zero() {
    check(VERY_FAR, "1,000 km out");
}

/// A [`LargeTerrain`](crate::terrain::LargeTerrain) 64 m wide around `at`,
/// unlit, in per-tile colour images of 25 cm red and blue stripes, seen
/// closely; once settled, the stripes 4 m round `at` turn green and that
/// region is refreshed. Every height and colour is worked out from the
/// point less `at`, so the ground is the same at zero and far out.
fn striped_ground(at: Vec3, relative: bool) -> Option<Image> {
    use crate::terrain::{LargeTerrain, LargeTerrainDesc, TerrainRegion};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let mut ctx = offscreen_ctx((SIDE, SIDE))?;
    ctx.gfx.set_camera_relative(relative);
    ctx.scene3d.sky.atmosphere = false;
    ctx.scene3d.lighting.shadows = false;
    ctx.scene3d.sky.fog_density = 0.0;
    let white = ctx
        .gfx
        .create_material(MaterialDesc::color(Color::WHITE).with_unlit(true));
    let corner = vec2(at.x, at.z) - Vec2::splat(32.0);
    let desc = LargeTerrainDesc::new(corner, 64.0, 2)
        .with_resolution(33)
        .with_max_uploads(1000)
        .with_shadows(false);
    let (ax, az) = (f64::from(at.x), f64::from(at.z));
    let mut terrain = LargeTerrain::new(desc, white, move |region: &TerrainRegion, out: &mut [f32]| {
        let n = region.count();
        for (k, h) in out.iter_mut().enumerate() {
            let p = region.point(k % n, k / n);
            let (x, z) = ((f64::from(p.x) - ax) as f32, (f64::from(p.y) - az) as f32);
            *h = 0.25 * (x / 3.0).sin() * (z / 2.5).cos();
        }
    });
    let green = Arc::new(AtomicBool::new(false));
    let turned = Arc::clone(&green);
    terrain = terrain.with_colors(512, move |region: &TerrainRegion, out: &mut [u8]| {
        let n = region.count();
        let turned = turned.load(Ordering::Relaxed);
        for (k, pixel) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let p = region.point(k % n, k / n);
            let (x, z) = ((f64::from(p.x) - ax) as f32, (f64::from(p.y) - az) as f32);
            *pixel = if turned && x.abs() < 4.0 && z.abs() < 4.0 {
                [20, 230, 20, 255]
            } else if (x * 4.0).floor() as i32 % 2 == 0 {
                [230, 20, 20, 255]
            } else {
                [20, 20, 230, 255]
            };
        }
    });
    let mut camera = ctx.scene3d.camera;
    // Closely (a pixel is about 7 mm), across the refreshed region's
    // east edge at x = 4 m and the sharp stripes beyond it.
    camera.fov_y = 0.4;
    camera.near = 0.125;
    camera.far = 200.0;
    camera.position = at + vec3(3.875, 1.25, 1.75);
    camera.look_at(at + vec3(3.875, 0.0, 0.0));
    ctx.scene3d.camera = camera;
    let settle = |ctx: &mut crate::ctx::Ctx, terrain: &mut LargeTerrain| {
        for _ in 0..60_000 {
            terrain.update_from(ctx, camera.position);
            terrain.uploaded.clear();
            if terrain.is_settled() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("the terrain didn't settle");
    };
    settle(&mut ctx, &mut terrain);
    ctx.render_frame();
    green.store(true, Ordering::Relaxed);
    let middle = vec2(at.x, at.z);
    terrain.refresh_region(&ctx, middle - Vec2::splat(4.0), middle + Vec2::splat(4.0));
    settle(&mut ctx, &mut terrain);
    ctx.render_frame();
    let image = capture(&mut ctx);
    keep_image(&image);
    Some(image)
}

fn check_ground(far: Vec3, what: &str) {
    let Some(home) = striped_ground(Vec3::ZERO, false) else {
        return;
    };
    let green = home.fraction(0..SIDE, 0..SIDE, |p| p[1] > 150 && p[0] < 80);
    let striped = home.fraction(0..SIDE, 0..SIDE, |p| p[0] > 150 || p[2] > 150);
    assert!(
        green > 0.1 && striped > 0.1,
        "refreshed and striped ground ({green}, {striped})"
    );
    let relative = striped_ground(far, true).expect("a GPU, as above");
    let absolute = striped_ground(far, false).expect("a GPU, as above");
    let d = support::diff_within(&relative, &home, SAME);
    let control = support::diff_within(&absolute, &home, SAME);
    eprintln!("large terrain {what}: camera-relative against at zero: {d}; drawn from zero: {control}");
    assert!(
        d.within(SAME),
        "large terrain {what}, camera-relative, isn't as at zero: {d}"
    );
    assert!(
        !control.within(SAME),
        "large terrain {what} drawn from zero passes too ({control}): the check compares nothing"
    );
}

#[test]
fn large_terrain_colours_and_a_refreshed_region_200_km_out_drawn_camera_relative_match_them_at_zero() {
    check_ground(FAR, "200 km out");
}

#[test]
fn large_terrain_colours_and_a_refreshed_region_1000_km_out_drawn_camera_relative_match_them_at_zero() {
    check_ground(VERY_FAR, "1,000 km out");
}
