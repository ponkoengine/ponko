//! The shadows of point and spot lights, drawn. Skipped where there is no
//! GPU. `PONKO_SHOTS=folder` keeps the pictures.
#![cfg(all(feature = "embed", feature = "3d"))]

use ponko::d3;
use ponko::look::Look;
use ponko::prelude::*;
use ponko::render::{MaterialDesc, MeshData};

#[path = "common/picture.rs"]
mod picture;

const SIDE: u32 = 400;
/// Two meters beside what casts the shadow, and low: its light grazes the
/// floor.
const LAMP: Vec3 = vec3(-2.0, 1.0, 0.0);
/// What the camera looks down at, from three meters above.
const MIDDLE: Vec3 = vec3(1.1, 0.0, 0.0);

/// How much of the lamp's light reaches each pixel of the floor beside
/// `thing`, from 0 to 1. `None` without a GPU.
fn light_on_the_floor(spot: bool, texels: u32, thing: d3::Transform) -> Option<impl Fn(f32, f32) -> f32> {
    let (device, queue, gpu) = picture::gpu()?;
    let shots = [true, false].map(|shadows| {
        let mut game = Game::new("Lamp", 1, 1).embed(&gpu, SIDE, SIDE).unwrap();
        let ctx = game.ctx();
        ctx.show_look(Look::Flat, 0.0);
        ctx.scene3d.lighting.sun_intensity = 0.0;
        ctx.scene3d.lighting.ambient_intensity = 0.0;
        ctx.scene3d.lighting.light_shadow_resolution = 1024;
        ctx.scene3d.camera.position = MIDDLE + 3.0 * Vec3::Y;
        ctx.scene3d.camera.look_at(MIDDLE);
        ctx.scene3d.camera.fov_y = 45_f32.to_radians();
        let white = ctx.gfx.create_material(MaterialDesc::color(Color::WHITE));
        let cube = ctx.gfx.create_mesh(&MeshData::cube(1.0), white);
        let floor = ctx.gfx.create_mesh(&MeshData::plane(20.0), white);
        ctx.world.spawn((thing, Model::new(cube)));
        ctx.world.spawn((d3::Transform::default(), Model::new(floor)));
        let at = d3::Transform::at(LAMP).looking_at(MIDDLE);
        let (intensity, range, shadow_resolution) = (20.0, 9.0, texels);
        if spot {
            let (inner_angle, outer_angle) = (0.9, 1.0);
            let rest = d3::SpotLight::default();
            let lamp = d3::SpotLight {
                intensity,
                range,
                inner_angle,
                outer_angle,
                shadows,
                shadow_resolution,
                ..rest
            };
            ctx.world.spawn((at, lamp));
        } else {
            let rest = d3::PointLight::default();
            ctx.world.spawn((
                at,
                d3::PointLight {
                    intensity,
                    range,
                    shadows,
                    shadow_resolution,
                    ..rest
                },
            ));
        }
        for _ in 0..3 {
            game.step(1.0 / 60.0, 1);
        }
        let shot = picture::picture(&game, &device, &queue);
        if let Ok(folder) = std::env::var("PONKO_SHOTS") {
            let pixels = shot.pixels.iter().flatten().copied().collect();
            let name = format!(
                "{folder}/{}-{texels}-{shadows}.png",
                if spot { "spot" } else { "point" }
            );
            image::RgbaImage::from_raw(SIDE, SIDE, pixels)
                .unwrap()
                .save(name)
                .unwrap();
        }
        shot
    });
    // By the place on the floor, between the two pixels beside it.
    Some(move |x: f32, z: f32| {
        let pixels = SIDE as f32 / 2.0 / (3.0 * 22.5_f32.to_radians().tan());
        // Straight down, x goes to the left in the picture.
        let at = vec2(MIDDLE.x - x, z - MIDDLE.z) * pixels + SIDE as f32 / 2.0 - 0.5;
        let (left, row) = (at.x.floor() as u32, at.y.round() as u32);
        let light = |i: usize, x: u32| (f32::from(shots[i].at(x, row)[0]) / 255.0).powf(2.2);
        let share = |x: u32| light(0, x) / light(1, x).max(1e-3);
        share(left) + (share(left + 1) - share(left)) * at.x.fract()
    })
}

/// A shadow map has steps, and where the light grazes the floor they are
/// stretched to teeth.
#[test]
fn a_straight_edge_has_a_straight_shadow() {
    for (spot, texels) in [(false, 512), (false, 1024), (true, 512), (true, 1024)] {
        // A beam whose top slants by three degrees: a step every 19 texels.
        let beam = d3::Transform {
            scale: vec3(0.1, 0.5, 3.0),
            rotation: Quat::from_rotation_x(3_f32.to_radians()),
            ..d3::Transform::at(vec3(-0.5, 0.25, 0.0))
        };
        let Some(light) = light_on_the_floor(spot, texels, beam) else {
            return;
        };
        // Where half of the light arrives, and the straight line closest to it.
        let rows: Vec<f32> = (-70..=70).map(|i| i as f32 * 0.01).collect();
        let edge: Vec<f32> = rows
            .iter()
            .map(|&z| {
                (0..1000)
                    .map(|i| 0.3 + i as f32 * 0.002)
                    .find(|&x| light(x, z) > 0.5)
                    .unwrap()
            })
            .collect();
        let n = rows.len() as f32;
        let middle = edge.iter().sum::<f32>() / n;
        let slant = rows.iter().zip(&edge).map(|(z, x)| z * x).sum::<f32>() / rows.iter().map(|z| z * z).sum::<f32>();
        let along: Vec<f32> = rows.iter().map(|&z| light(middle + slant * z, z)).collect();
        let teeth = along.iter().copied().fold(0.0, f32::max) - along.iter().copied().fold(1.0, f32::min);
        assert!(slant.abs() > 0.05, "the beam's shadow was not found: {slant}");
        assert!(
            teeth < 0.2,
            "spot {spot}, {texels} texels: the light along the edge changes by {teeth}"
        );
    }
}

#[test]
fn a_box_touches_its_shadow() {
    for spot in [false, true] {
        let on_the_floor = d3::Transform {
            scale: Vec3::splat(0.4),
            ..d3::Transform::at(vec3(0.6, 0.2, 0.0))
        };
        let Some(light) = light_on_the_floor(spot, 512, on_the_floor) else {
            return;
        };
        for z in [-0.1, 0.0, 0.1] {
            let (near, lit) = (light(0.82, z), light(0.7, z + 0.9));
            assert!(near < 0.1, "spot {spot}: light behind the box: {near}");
            // Its top, which is nearer to the camera, along the edge toward the lamp.
            for x in [0.42, 0.45, 0.5] {
                let top = light(MIDDLE.x + (x - MIDDLE.x) * 3.0 / 2.6, z);
                assert!(top > 0.97, "spot {spot}: shadow on top of the box: {top}");
            }
            assert!(lit > 0.95, "spot {spot}: shadow beside the box: {lit}");
        }
    }
}
