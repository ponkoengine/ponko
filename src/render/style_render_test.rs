//! Offscreen GPU tests of the drawn styles (`three::style`), on the
//! production renderer: light in steps from the sun, a lamp and a spot
//! light, on a model, an instance and a skinned one, with stepped shadows;
//! lines round what has them; and large pixels under a sharp UI. Each on a
//! desktop GPU and with WebGL2's limits.
use super::render_test_support::Image;
use super::water_kit_render_test::{frame, image, offscreen};
use crate::anim::{Skeleton, SkeletonJoint};
use crate::d3::{PointLight, SpotLight, Transform};
use crate::prelude::*;
use crate::render::{
    Blend, FrameStatus, GpuTier, InstanceBatchOptions, Material, MaterialDesc, MeshData, Model, Outline, Retro, Toon,
};
use crate::time::FrameTiming;

const SIDE: u32 = 128;
const TIERS: [Option<GpuTier>; 2] = [None, Some(GpuTier::WebGl2)];

/// A camera 4 m in front of the middle, and light from the side only.
fn stage(tier: Option<GpuTier>) -> Option<Box<Ctx>> {
    let mut ctx = offscreen((SIDE, SIDE), tier, false)?;
    let scene = &mut ctx.scene3d;
    scene.camera.position = vec3(0.0, 0.0, 4.0);
    scene.camera.rotation = Quat::IDENTITY;
    scene.lighting.sun_direction = vec3(-1.0, -0.4, -0.5);
    scene.lighting.sun_intensity = 1.4;
    scene.lighting.ambient_intensity = 0.3;
    Some(ctx)
}

fn matte(ctx: &mut Ctx, color: Color) -> Material {
    ctx.gfx.create_material(MaterialDesc::color(color).with_roughness(1.0))
}

/// The brightness of the pixels no farther than `radius` (of half the
/// picture) from the middle.
fn disc(image: &Image, radius: f32) -> Vec<u8> {
    let half = image.width as f32 / 2.0;
    (0..image.width * image.height)
        .filter(|i| {
            let at = vec2((i % image.width) as f32, (i / image.width) as f32) + 0.5 - half;
            at.length() < radius * half
        })
        .map(|i| image.rgba[i as usize * 4 + 1])
        .collect()
}

/// How many of a hundred values are within 2 of one of the three most
/// common ones, and how many of a hundred the second of these has.
fn in_steps(values: &[u8]) -> (f32, f32) {
    let mut left = values.to_vec();
    let mut shares = Vec::new();
    for _ in 0..3 {
        let near = |v: u8| left.iter().filter(|l| l.abs_diff(v) <= 2).count();
        let most = (0..=255u8).max_by_key(|v| near(*v)).unwrap_or(0);
        shares.push(100.0 * near(most) as f32 / values.len() as f32);
        left.retain(|l| l.abs_diff(most) > 2);
    }
    (shares.iter().sum(), shares[1])
}

#[test]
fn toon_light_comes_in_steps_from_every_light_on_every_model() {
    for tier in TIERS {
        for what in ["model", "instance", "skinned"] {
            let Some(mut ctx) = stage(tier) else { return };
            let white = matte(&mut ctx, Color::WHITE);
            let ball = MeshData::sphere(1.2, 48);
            match what {
                "model" => {
                    let mesh = ctx.gfx.create_mesh(&ball, white);
                    ctx.world.spawn((Transform::default(), Model::new(mesh)));
                }
                "instance" => {
                    let mesh = ctx.gfx.create_mesh(&ball, white);
                    ctx.gfx
                        .create_instance_batch(mesh, &[Mat4::IDENTITY], InstanceBatchOptions::default());
                }
                _ => {
                    let mut skinned = MeshData::default();
                    skinned.append_on_joint(&ball, Mat4::IDENTITY, 0);
                    let mesh = ctx.gfx.create_mesh(&skinned, white);
                    let bones = Skeleton::new(vec![SkeletonJoint::new("root", None)]);
                    ctx.world.spawn((Transform::default(), Model::new(mesh), bones));
                }
            }
            let place = Transform::at(vec3(3.0, 1.0, 2.0));
            for light in ["sun", "lamp", "spot light"] {
                let lamp = match light {
                    "sun" => None,
                    "lamp" => Some(ctx.world.spawn((
                        place,
                        PointLight {
                            intensity: 25.0,
                            range: 30.0,
                            ..default()
                        },
                    ))),
                    _ => Some(ctx.world.spawn((
                        place.looking_at(Vec3::ZERO),
                        SpotLight {
                            intensity: 25.0,
                            range: 30.0,
                            inner_angle: 0.8,
                            outer_angle: 0.9,
                            ..default()
                        },
                    ))),
                };
                ctx.scene3d.lighting.sun_intensity = if light == "sun" { 1.4 } else { 0.0 };
                let mut drawn = |toon: Option<Toon>| {
                    ctx.scene3d.lighting.toon = toon;
                    frame(&mut ctx);
                    frame(&mut ctx);
                    let name = if toon.is_some() { "toon" } else { "smooth" };
                    in_steps(&disc(&image(&mut ctx, name), 0.6))
                };
                let (smooth, _) = drawn(None);
                let (toon, second) = drawn(Some(Toon::steps(2).with_softness(0.02).with_rim(0.0)));
                let said = format!("{tier:?}, {light} on {what}: {smooth} % smooth, {toon} % toon, {second} %");
                assert!(toon > 75.0, "nearly all of it is in a few steps ({said})");
                assert!(smooth < 60.0, "and is not without it ({said})");
                assert!(second > 8.0, "there is light and shade ({said})");
                if let Some(lamp) = lamp {
                    ctx.world.despawn(lamp);
                }
            }
        }
    }
}

#[test]
fn toon_shadows_have_one_edge_and_a_material_may_stay_smooth() {
    for tier in TIERS {
        let Some(mut ctx) = stage(tier) else { return };
        ctx.scene3d.lighting.shadows = true;
        ctx.scene3d.lighting.sun_direction = vec3(0.0, -1.0, -0.6);
        ctx.scene3d.lighting.toon = Some(Toon::steps(2).with_softness(0.02));
        let camera = &mut ctx.scene3d.camera;
        camera.position = vec3(0.0, 5.0, 0.0);
        camera.rotation = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
        let white = matte(&mut ctx, Color::WHITE);
        let floor = ctx.gfx.create_mesh(&MeshData::plane(20.0), white);
        ctx.world.spawn((Transform::default(), Model::new(floor)));
        // Behind the camera, its shadow in front of it.
        let ball = ctx.gfx.create_mesh(&MeshData::sphere(1.0, 32), white);
        ctx.world.spawn((Transform::at(vec3(0.0, 7.0, 4.2)), Model::new(ball)));
        for _ in 0..3 {
            frame(&mut ctx);
        }
        let (steps, second) = in_steps(&disc(&image(&mut ctx, "shadow"), 0.9));
        assert!(
            steps > 92.0 && second > 8.0,
            "{tier:?}: light and shadow: {steps} %, {second} %"
        );

        // A ball that opts out has its smooth light in the same world.
        let Some(mut ctx) = stage(tier) else { return };
        ctx.scene3d.lighting.toon = Some(Toon::steps(2).with_softness(0.02));
        let smooth = MaterialDesc::color(Color::WHITE)
            .with_roughness(1.0)
            .with_toon(Some(Toon::OFF));
        let smooth = ctx.gfx.create_material(smooth);
        let ball = ctx.gfx.create_mesh(&MeshData::sphere(1.2, 48), smooth);
        ctx.world.spawn((Transform::default(), Model::new(ball)));
        frame(&mut ctx);
        frame(&mut ctx);
        let (steps, _) = in_steps(&disc(&image(&mut ctx, "opted out"), 0.6));
        assert!(steps < 60.0, "{tier:?}: {steps} % of it is in steps");
    }
}

/// How many pixels are of the lines' red.
fn red(image: &Image) -> usize {
    let line = |p: &&[u8; 4]| p[0] > 150 && p[1] < 90 && p[2] < 90;
    image.rgba.as_chunks().0.iter().filter(line).count()
}

#[test]
fn lines_go_round_what_has_them_behind_what_is_in_front() {
    for tier in TIERS {
        let Some(mut ctx) = stage(tier) else { return };
        let mut cube = |outlined: bool| {
            let grey = MaterialDesc::color(Color::rgb(0.5, 0.5, 0.5)).with_outlined(outlined);
            let grey = ctx.gfx.create_material(grey);
            ctx.gfx.create_mesh(&MeshData::cube(1.2), grey)
        };
        let (with, without) = (cube(true), cube(false));
        let turned = Transform {
            rotation: Quat::from_rotation_y(0.7) * Quat::from_rotation_x(0.4),
            ..default()
        };
        let model = ctx.world.spawn((turned, Model::new(with)));
        frame(&mut ctx);
        assert_eq!(red(&image(&mut ctx, "no lines")), 0, "{tier:?}");

        // 34 pixels of a 1080 line picture are 4 of these 128.
        ctx.scene3d.post.outline = Some(Outline::new(Color::RED, 34.0));
        frame(&mut ctx);
        let lines = red(&image(&mut ctx, "lines"));
        assert!((300..3000).contains(&lines), "{tier:?}: {lines} pixels of line");
        ctx.scene3d.post.outline = Some(Outline::new(Color::RED, 34.0).with_edges(180.0));
        frame(&mut ctx);
        let around = red(&image(&mut ctx, "around only"));
        assert!(
            around > 200 && around < lines,
            "{tier:?}: {around} of {lines} pixels without the inner edges"
        );

        // A pane in front of it covers its lines.
        let pane = MaterialDesc::color(Color::rgba(0.2, 0.9, 0.2, 0.9))
            .with_blend(Blend::Transparent)
            .with_unlit(true);
        let pane = ctx.gfx.create_material(pane);
        let pane = ctx.gfx.create_mesh(&MeshData::cube(1.0), pane);
        let place = Transform {
            position: vec3(0.0, 0.0, 2.0),
            scale: vec3(4.0, 4.0, 0.05),
            ..default()
        };
        let pane = ctx.world.spawn((place, Model::new(pane)));
        frame(&mut ctx);
        assert_eq!(red(&image(&mut ctx, "behind a pane")), 0, "{tier:?}");
        ctx.world.despawn(pane);

        ctx.world.insert(model, Model::new(without));
        frame(&mut ctx);
        assert_eq!(red(&image(&mut ctx, "left out")), 0, "{tier:?}");
    }
}

#[test]
fn large_pixels_are_even_and_the_ui_over_them_stays_sharp() {
    for tier in TIERS {
        let Some(mut ctx) = stage(tier) else { return };
        let paint = matte(&mut ctx, Color::rgb(0.9, 0.5, 0.2));
        let ball = ctx.gfx.create_mesh(&MeshData::sphere(1.2, 48), paint);
        ctx.world.spawn((Transform::default(), Model::new(ball)));
        // Four of the window's pixels each way, and four shades.
        ctx.scene3d.post.retro = Some(Retro::lines(32).with_colors(4));
        frame(&mut ctx);
        let path = std::env::temp_dir().join(format!("ponko-style-{}.png", std::process::id()));
        ctx.gfx.save_screenshot(&path);
        ctx.begin_frame(FrameTiming {
            dt: 1.0 / 60.0,
            seconds: 1.0 / 60.0,
            fixed_steps: 1,
            alpha: 0.0,
            game: 1.0 / 60.0,
        });
        ctx.gfx
            .draw_rect(Rect::new(50.0, 61.0, 1.0, 1.0), Color::hex(0x00_FF_FE));
        assert_eq!(ctx.render_frame(), FrameStatus::Offscreen);
        let png = ::image::open(&path).expect("the screenshot was saved").to_rgba8();
        let _ = std::fs::remove_file(&path);
        let mut shades = std::collections::BTreeSet::new();
        let mut colors = std::collections::BTreeSet::new();
        for (x, y, pixel) in png.enumerate_pixels() {
            if (x, y) == (50, 61) {
                assert!(
                    pixel.0[0] < 5 && pixel.0[1] > 250,
                    "{tier:?}: the UI's own pixel: {pixel:?}"
                );
                continue;
            }
            // The corner of its large pixel, which the UI didn't touch.
            assert_eq!(pixel, png.get_pixel(x / 4 * 4, y / 4 * 4), "{tier:?}: at {x}, {y}");
            shades.insert(pixel.0[0]);
            colors.insert(pixel.0);
        }
        assert!(shades.len() <= 4, "{tier:?}: {shades:?}");
        assert!(colors.len() >= 3, "{tier:?}: there is a picture: {colors:?}");
    }
}
