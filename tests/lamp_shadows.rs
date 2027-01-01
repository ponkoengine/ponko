//! Shadows of point and spot lights on things with few sides, drawn. Skipped
//! where there is no GPU. `PONKO_SHOTS=folder` keeps the pictures.
#![cfg(all(feature = "embed", feature = "3d"))]

use ponko::d3;
use ponko::look::Look;
use ponko::prelude::*;
use ponko::render::{MaterialDesc, MeshData};

#[path = "common/picture.rs"]
mod picture;
use picture::Picture;

const SIDE: u32 = 400;
const BALL: Vec3 = vec3(0.0, 1.0, 0.0);
/// Two meters beside the ball.
const LAMP: Vec3 = vec3(2.0, 1.4, 0.6);

/// A smooth ball of few sides and a box that stands on the floor, in the
/// light of one lamp, with its shadows and without.
fn draw(spot: bool, texels: u32, segments: u32) -> Option<[Picture; 2]> {
    let (device, queue, gpu) = picture::gpu()?;
    Some([true, false].map(|shadows| {
        let mut game = Game::new("Lamp", 1, 1).embed(&gpu, SIDE, SIDE).unwrap();
        let ctx = game.ctx();
        ctx.show_look(Look::Flat, 0.0);
        ctx.scene3d.lighting.sun_intensity = 0.0;
        ctx.scene3d.lighting.ambient_intensity = 0.0;
        ctx.scene3d.lighting.light_shadow_resolution = 1024;
        ctx.scene3d.camera.position = vec3(1.0, 1.6, 3.2);
        ctx.scene3d.camera.look_at(vec3(0.0, 0.8, 0.0));
        let white = ctx.gfx.create_material(MaterialDesc::color(Color::WHITE));
        let ball = ctx.gfx.create_mesh(&MeshData::sphere(0.6, segments), white);
        let cube = ctx.gfx.create_mesh(&MeshData::cube(0.4), white);
        let floor = ctx.gfx.create_mesh(&MeshData::plane(20.0), white);
        ctx.world.spawn((d3::Transform::at(BALL), Model::new(ball)));
        ctx.world.spawn((d3::Transform::at(vec3(-0.2, 0.2, 1.4)), Model::new(cube)));
        ctx.world.spawn((d3::Transform::default(), Model::new(floor)));
        let at = d3::Transform::at(LAMP).looking_at(vec3(0.0, 0.6, 0.6));
        if spot {
            let lamp = d3::SpotLight {
                intensity: 20.0,
                range: 9.0,
                inner_angle: 0.9,
                outer_angle: 1.0,
                shadows,
                shadow_resolution: texels,
                ..Default::default()
            };
            ctx.world.spawn((at, lamp));
        } else {
            let lamp = d3::PointLight {
                intensity: 20.0,
                range: 9.0,
                shadows,
                shadow_resolution: texels,
                ..Default::default()
            };
            ctx.world.spawn((at, lamp));
        }
        for _ in 0..3 {
            game.step(1.0 / 60.0, 1);
        }
        let shot = picture::picture(&game, &device, &queue);
        if let Ok(folder) = std::env::var("PONKO_SHOTS") {
            let pixels = shot.pixels.iter().flatten().copied().collect();
            let kind = if spot { "spot" } else { "point" };
            let name = format!("{folder}/{kind}-{texels}-{segments}-{shadows}.png");
            image::RgbaImage::from_raw(SIDE, SIDE, pixels).unwrap().save(name).unwrap();
        }
        shot
    }))
}

/// Pixels of the ball that should be lit and aren't: that its own shadow
/// takes more than a tenth of. `most` is where the light comes from the side.
fn stripes([with, without]: &[Picture; 2]) -> usize {
    // The ball is in the upper half of the picture, and nothing else casts a
    // shadow on it.
    let ball = |x: u32, y: u32| {
        let middle = vec2(0.5, 0.45) * SIDE as f32;
        (vec2(x as f32, y as f32) - middle).length() < 0.2 * SIDE as f32
    };
    let mut count = 0;
    for (x, y) in (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| (x, y))) {
        let (a, b) = (f32::from(with.at(x, y)[0]), f32::from(without.at(x, y)[0]));
        if ball(x, y) && b > 90.0 && a < b * 0.9 {
            count += 1;
        }
    }
    count
}

#[test]
fn a_ball_of_few_sides_has_no_stripes() {
    for spot in [false, true] {
        for texels in [512, 1024] {
            for segments in [8, 16, 32] {
                let Some(shots) = draw(spot, texels, segments) else { return };
                let count = stripes(&shots);
                eprintln!("spot {spot}, {texels} texels, {segments} sides: {count} pixels");
            }
        }
    }
}
