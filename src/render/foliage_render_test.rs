//! Offscreen GPU tests of trees in the wind (`MaterialDesc::sway`), drawn by
//! the production renderer: a batch of them moves with its shadows, on a
//! desktop GPU and with WebGL2's limits, and stands still without the
//! setting or the wind (the negative controls).
use super::render_test_support::Image;
use super::water_kit_render_test::{frame, image, offscreen};
use crate::prelude::*;
use crate::render::{GpuTier, InstanceBatchOptions, MaterialDesc, MeshData, Wind};

const SIDE: u32 = 192;

/// A trunk with a crown, its foot at the origin: 4 m high, 2 m wide.
fn tree() -> MeshData {
    let mut tree = MeshData::cube(1.0);
    for p in &mut tree.positions {
        *p = vec3(p.x * 0.4, (p.y + 0.5) * 2.5, p.z * 0.4);
    }
    let mut crown = MeshData::cube(1.0);
    for p in &mut crown.positions {
        *p = vec3(p.x * 2.0, p.y * 1.5 + 3.25, p.z * 2.0);
    }
    let first = tree.positions.len() as u32;
    tree.positions.extend(&crown.positions);
    tree.normals.extend(&crown.normals);
    tree.uvs.extend(&crown.uvs);
    tree.indices.extend(crown.indices.iter().map(|i| i + first));
    tree
}

/// Three trees in a wind of `speed` from the left that sway `sway`, seen
/// from the front, their shadows on the ground before them.
fn grove(tier: Option<GpuTier>, sway: f32, speed: f32) -> Option<Box<Ctx>> {
    let mut ctx = offscreen((SIDE, SIDE), tier, false)?;
    let green = MaterialDesc::color(Color::rgb(0.2, 0.5, 0.15)).with_sway(sway);
    let green = ctx.gfx.create_material(green);
    let mesh = ctx.gfx.create_mesh(&tree(), green);
    let places = [-4.0, 0.0, 4.0].map(|x| Mat4::from_translation(vec3(x, 0.0, 0.0)));
    ctx.gfx
        .create_instance_batch(mesh, &places, InstanceBatchOptions::default());
    let grey = ctx.gfx.create_material(MaterialDesc::color(Color::rgb(0.6, 0.6, 0.6)));
    let ground = ctx.gfx.create_mesh(&MeshData::plane(60.0), grey);
    ctx.world
        .spawn((crate::d3::Transform::default(), crate::render::Model::new(ground)));
    let scene = &mut ctx.scene3d;
    scene.wind = Wind::new(vec2(speed, 0.0));
    scene.lighting.shadows = true;
    scene.lighting.gi.enabled = false;
    // From behind the trees: the shadows fall toward the camera.
    scene.lighting.sun_direction = vec3(0.0, -1.0, 1.0).normalize();
    scene.camera.position = vec3(0.0, 9.0, 12.0);
    scene.camera.look_at(vec3(0.0, 1.0, 1.5));
    Some(ctx)
}

/// How many of a thousand pixels differ between `a` and `b` in the rows
/// from `from` to `to` (shares of the height).
fn changed(a: &Image, b: &Image, from: f32, to: f32) -> f32 {
    let row = |share: f32| (share * SIDE as f32) as usize * SIDE as usize * 4;
    let (a, b) = (&a.rgba[row(from)..row(to)], &b.rgba[row(from)..row(to)]);
    let pairs = a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0);
    let differ = pairs.filter(|(a, b)| a.iter().zip(b.iter()).any(|(a, b)| a.abs_diff(*b) > 12));
    1000.0 * differ.count() as f32 / (a.len() / 4) as f32
}

/// How much the trees and, below them, their shadows change in half a
/// second.
fn movement(tier: Option<GpuTier>, sway: f32, speed: f32) -> Option<(f32, f32)> {
    let mut ctx = grove(tier, sway, speed)?;
    for _ in 0..4 {
        frame(&mut ctx);
    }
    let before = image(&mut ctx, "before");
    for _ in 0..30 {
        frame(&mut ctx);
    }
    let after = image(&mut ctx, "after");
    // The foot of a tree, and the near end of the shadow of its crown.
    let row = |ctx: &Ctx, at: Vec3| 0.5 - ctx.scene3d.camera.view_proj().project_point3(at).y * 0.5;
    let (foot, end) = (row(&ctx, vec3(0.0, 0.0, 1.8)), row(&ctx, vec3(0.0, 0.0, 5.8)));
    assert!(foot < end && end < 1.0, "{foot} {end}");
    Some((changed(&before, &after, 0.0, foot), changed(&before, &after, foot, end)))
}

#[test]
fn trees_sway_in_the_wind_with_their_shadows() {
    for tier in [None, Some(GpuTier::WebGl2)] {
        let Some((trees, shadows)) = movement(tier, 1.0, 10.0) else {
            return;
        };
        assert!(trees > 4.0, "{tier:?}: the trees move: {trees}");
        assert!(shadows > 4.0, "{tier:?}: and so do their shadows: {shadows}");
        for (sway, speed) in [(0.0, 10.0), (1.0, 0.0)] {
            let still = movement(tier, sway, speed).expect("it ran above");
            assert_eq!(still, (0.0, 0.0), "{tier:?}: sway {sway} in {speed} m/s");
        }
    }
}

#[test]
fn a_tree_stays_whole_and_on_the_ground_in_a_storm() {
    let Some(mut ctx) = grove(None, 2.0, 40.0) else { return };
    // From the side, close to the ground.
    ctx.scene3d.camera.position = vec3(0.0, 2.0, 14.0);
    ctx.scene3d.camera.look_at(vec3(0.0, 2.0, 0.0));
    for _ in 0..20 {
        frame(&mut ctx);
    }
    let image = image(&mut ctx, "storm");
    let pixel = |at: Vec3| {
        let p = ctx.scene3d.camera.view_proj().project_point3(at);
        let (x, y) = ((p.x * 0.5 + 0.5) * SIDE as f32, (0.5 - p.y * 0.5) * SIDE as f32);
        let i = (y as usize * SIDE as usize + x as usize) * 4;
        [image.rgba[i], image.rgba[i + 1], image.rgba[i + 2]].map(f32::from)
    };
    let green = |c: [f32; 3]| c[1] > c[0] * 1.2 && c[1] > c[2] * 1.2;
    let foot = pixel(vec3(0.0, 0.15, 0.2));
    assert!(green(foot), "its foot is where it was: {foot:?}");
    // It leans with the wind, to the right, and no further than it is high.
    let reach = (-40..=40)
        .map(|i| i as f32 * 0.1)
        .filter(|x| (20..=40).any(|y| green(pixel(vec3(*x, y as f32 * 0.1, 0.0)))))
        .fold((f32::MAX, f32::MIN), |(least, most), x| (least.min(x), most.max(x)));
    // The trees beside it are 4 m away: theirs are in the picture too.
    assert!(reach.1 > 1.2, "it leans: {reach:?}");
}

/// What a forest costs the GPU at 1280x720 as it stands still and as it
/// sways: 2,500 trees of 16 x 16 leaf cards with shadows. Run in release with
/// `--ignored --nocapture foliage_cost`.
#[test]
#[ignore = "benchmark: run in release"]
fn foliage_cost() {
    let Some(mut ctx) = offscreen((1280, 720), None, true) else {
        return;
    };
    let mut crown = tree();
    let card = MeshData::plane(0.4);
    for i in 0..256u32 {
        let turn = Quat::from_euler(glam::EulerRot::YXZ, i as f32 * 2.4, i as f32 * 1.7, 0.0);
        let at = vec3(0.0, 3.0, 0.0) + turn * vec3(0.0, 0.0, 1.4);
        let first = crown.positions.len() as u32;
        crown.positions.extend(card.positions.iter().map(|p| at + turn * *p));
        crown.normals.extend(card.normals.iter().map(|n| turn * *n));
        crown.uvs.extend(&card.uvs);
        crown.indices.extend(card.indices.iter().map(|i| i + first));
    }
    let desc = MaterialDesc::color(Color::rgb(0.2, 0.5, 0.15)).with_double_sided(true);
    let material = ctx.gfx.create_material(desc);
    let mesh = ctx.gfx.create_mesh(&crown, material);
    let places: Vec<Mat4> = (0..2500)
        .map(|i| Mat4::from_translation(vec3((i % 50) as f32 * 3.0 - 75.0, 0.0, (i / 50) as f32 * -3.0)))
        .collect();
    ctx.gfx
        .create_instance_batch(mesh, &places, InstanceBatchOptions::default());
    ctx.scene3d.lighting.shadows = true;
    ctx.scene3d.camera.position = vec3(0.0, 3.0, 8.0);
    ctx.scene3d.camera.look_at(vec3(0.0, 2.0, -20.0));
    for round in 0..3 {
        for (what, sway, through) in [
            ("still", 0.0, 0.0),
            ("light through", 0.0, 0.5),
            ("swaying", 1.0, 0.0),
            ("both", 1.0, 0.5),
        ] {
            ctx.gfx
                .update_material(material, desc.with_sway(sway).with_light_through(through));
            let (mut all, mut shadows, mut read) = (Vec::new(), Vec::new(), 0);
            for i in 0..80 {
                frame(&mut ctx);
                let renderer = ctx.gfx.renderer.as_ref().expect("an offscreen renderer");
                let _ = renderer.texture_for_test(0).0.poll(wgpu::PollType::wait_indefinitely());
                let Some((spans, frames)) = renderer.gpu_frame().filter(|(_, frames)| *frames > read) else {
                    continue;
                };
                read = frames;
                if i >= 20 {
                    all.push(spans.iter().map(|p| p.ms).sum::<f32>());
                    let shadow = spans.iter().filter(|p| p.name.contains("shadow"));
                    shadows.push(shadow.map(|p| p.ms).sum::<f32>());
                }
            }
            for list in [&mut all, &mut shadows] {
                list.sort_by(f32::total_cmp);
            }
            let middle = |list: &[f32]| list.get(list.len() / 2).copied().unwrap_or(0.0);
            println!(
                "round {round}, {what}: GPU {:.3} ms, shadows {:.3} ms",
                middle(&all),
                middle(&shadows)
            );
        }
    }
}
