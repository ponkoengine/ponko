//! The noise helpers of custom shaders (`hash2`, `noise2`, `fbm2`) look the
//! same far from zero as near it. Skips without a GPU.
use super::render_test_support::Image;
use super::water_kit_render_test::{image, offscreen};
use crate::prelude::*;
use crate::render::{MaterialDesc, MeshData, Model};

const SHADER: &str = "
fn surface(s: Surface) -> Surface {
    var out = s;
    let p = s.world.xz * 24.0 + material.custom[0].xy;
    var v = noise2(p);
    if s.world.x > 0.33 { v = fbm2(p); } else if s.world.x > -0.33 { v = hash2(floor(p)); }
    out.unlit = true;
    out.albedo = vec3<f32>(v);
    return out;
}";

/// `noise2`, `hash2` and `fbm2` side by side, read around `at`.
fn noise(at: Vec2) -> Option<Image> {
    let mut ctx = offscreen((192, 192), None, false)?;
    let shader = ctx.gfx.create_shader("noise", SHADER);
    let mut desc = MaterialDesc::color(Color::WHITE);
    desc.shader = Some(shader);
    desc.custom[0] = vec4(at.x, at.y, 0.0, 0.0);
    let material = ctx.gfx.create_material(desc);
    let mesh = ctx.gfx.create_mesh(&MeshData::plane(2.0), material);
    ctx.world.spawn((crate::d3::Transform::default(), Model::new(mesh)));
    ctx.scene3d.camera.position = vec3(0.0, 1.6, 0.001);
    ctx.scene3d.camera.look_at(Vec3::ZERO);
    Some(image(&mut ctx, "noise"))
}

/// How much `image` changes from pixel to pixel along x and along y, on
/// average, in each third.
fn grain(image: &Image) -> [[f32; 2]; 3] {
    std::array::from_fn(|third| {
        let x0 = third as u32 * 64 + 4;
        let mut sum = [0.0f32; 2];
        for y in 0..190 {
            for x in x0..x0 + 54 {
                let v = |x, y| f32::from(image.pixel(x, y)[0]);
                sum[0] += (v(x + 1, y) - v(x, y)).abs();
                sum[1] += (v(x, y + 1) - v(x, y)).abs();
            }
        }
        sum.map(|s| s / (190.0 * 54.0))
    })
}

#[test]
fn shader_noise_looks_the_same_far_from_zero() {
    let Some(near) = noise(Vec2::ZERO) else { return };
    let here = grain(&near);
    eprintln!("noise grain at zero: {here:?}");
    for at in [vec2(20_000.0, -20_000.0), vec2(300_000.0, 70_000.0)] {
        let there = grain(&noise(at).unwrap());
        eprintln!("noise grain at {at}: {there:?}");
        for (a, b) in here.iter().flatten().zip(there.iter().flatten()) {
            assert!(*a > 1.0, "there is noise at all: {a}");
            assert!((b / a - 1.0).abs() < 0.35, "as lively at {at}: {b} against {a}");
        }
    }
}
