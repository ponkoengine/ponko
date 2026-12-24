//! Merged far cells (`FarCellBuilder`): a town of copies seen from 3.4 km
//! draws, as one merged and simplified mesh, the picture its copies draw
//! within a tolerance, on both batch paths of the copies, and the same
//! picture again after an origin shift that moves the cell without
//! building it again. Through a game's own frame with the offscreen
//! renderer; skips without a GPU.
use super::render_test_support::{Image, keep_image, offscreen_ctx};
use crate::prelude::*;
use crate::render::{BatchCulling, FarCellBuilder, InstanceBatchOptions, InstanceLevel, MaterialDesc, MeshData};

const SIZE: (u32, u32) = (128, 128);
/// The camera's field of view: narrow, so a town 3 km away fills the view.
const FOV: f32 = 0.1;
/// Where the town is, and the camera's distance from it.
const TOWN: Vec3 = Vec3::new(0.0, 0.0, -3_000.0);

/// A house about 10 × 12 × 10 m: a box and a narrower box for a roof, in
/// two corner colours.
fn house() -> MeshData {
    let mut mesh = MeshData::default();
    for (size, at, color) in [
        (vec3(10.0, 8.0, 10.0), vec3(0.0, 4.0, 0.0), Color::rgb(0.9, 0.85, 0.7)),
        (vec3(6.0, 4.0, 10.5), vec3(0.0, 10.0, 0.0), Color::rgb(0.7, 0.15, 0.1)),
    ] {
        let cube = MeshData::cube(1.0);
        let first = mesh.positions.len() as u32;
        mesh.positions.extend(cube.positions.iter().map(|&p| p * size + at));
        mesh.normals.extend(&cube.normals);
        mesh.colors.extend(std::iter::repeat_n(color, cube.positions.len()));
        mesh.indices.extend(cube.indices.iter().map(|i| i + first));
    }
    mesh
}

/// 12 × 12 houses 20 m apart around `TOWN + offset`, turned by their place.
fn copies(offset: Vec3) -> Vec<Mat4> {
    let mut out = Vec::new();
    for j in 0..12 {
        for i in 0..12 {
            let at = TOWN + offset + vec3((i as f32 - 5.5) * 20.0, 0.0, (j as f32 - 5.5) * 20.0);
            let turn = Quat::from_rotation_y(((i * 7 + j * 3) % 4) as f32 * 0.4);
            out.push(Mat4::from_rotation_translation(turn, at));
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Draw {
    Nothing,
    Copies(BatchCulling),
    /// The merged cell; with an origin shift of this much before drawing.
    Merged(Vec3),
}

/// The town drawn as `draw`, seen from 3.4 km away and 1.5 km up.
fn town(draw: Draw) -> Option<Image> {
    let mut ctx = offscreen_ctx(SIZE)?;
    ctx.scene3d.sky.atmosphere = false;
    ctx.scene3d.lighting.shadows = false;
    ctx.gfx.clear_color = Color::rgb(0.2, 0.3, 0.2);
    let white = ctx.gfx.create_material(MaterialDesc::default().with_roughness(1.0));
    let house = house();
    let full = ctx.gfx.create_mesh(&house, white);
    let transforms = copies(Vec3::ZERO);
    match draw {
        Draw::Nothing => {}
        Draw::Copies(culling) => {
            ctx.gfx.create_instance_batch(
                full,
                &transforms,
                literal!(InstanceBatchOptions {
                    culling,
                    cast_shadows: false,
                    ..Default::default()
                }),
            );
        }
        Draw::Merged(_) => {
            let mut cell = FarCellBuilder::new(TOWN);
            cell.add(&house, Color::WHITE, &transforms, &[]);
            let grid = FarCellBuilder::pixel_size(3_000.0, FOV, SIZE.1 as f32);
            let merged = cell.build(grid);
            assert!(merged.indices.len() <= cell.triangles() * 3, "never more triangles");
            let mesh = ctx.gfx.create_mesh(&merged, white);
            ctx.gfx.create_instance_batch_levels(
                &[InstanceLevel {
                    mesh,
                    min_distance: cell.switch_distance(2_000.0),
                    max_distance: f32::INFINITY,
                    camera: true,
                    shadows: false,
                }],
                &[Mat4::from_translation(cell.center())],
                &[],
                literal!(InstanceBatchOptions {
                    cast_shadows: false,
                    ..Default::default()
                }),
            );
        }
    }
    let mut camera = ctx.scene3d.camera;
    camera.fov_y = FOV;
    camera.position = vec3(0.0, 1_500.0, 0.0);
    camera.far = 10_000.0;
    camera.look_at(TOWN);
    ctx.scene3d.camera = camera;
    if let Draw::Merged(shift) = draw {
        ctx.render_frame();
        crate::origin::shift(&mut ctx, shift);
    }
    ctx.render_frame();
    let path = std::env::temp_dir().join(format!(
        "ponko-far-cells-{}-{:?}.png",
        std::process::id(),
        std::thread::current().id()
    ));
    ctx.gfx.queue_screenshot(path.clone(), 0, None);
    assert_eq!(ctx.render_frame(), crate::render::FrameStatus::Offscreen);
    let shot = image::open(&path).expect("the frame was captured").to_rgba8();
    let _ = std::fs::remove_file(&path);
    let image = Image {
        width: shot.width(),
        height: shot.height(),
        rgba: shot.into_raw(),
    };
    keep_image(&image);
    Some(image)
}

/// The mean absolute difference per channel (0 to 255) of two pictures,
/// and the share of pixels off by more than 48 in some channel.
fn difference(a: &Image, b: &Image) -> (f64, f64) {
    let (mut sum, mut off) = (0u64, 0usize);
    for (p, q) in a.rgba.as_chunks::<4>().0.iter().zip(b.rgba.as_chunks::<4>().0) {
        let d: Vec<u32> = (0..3).map(|i| u32::from(p[i].abs_diff(q[i]))).collect();
        sum += u64::from(d.iter().sum::<u32>());
        off += usize::from(d.iter().any(|&d| d > 48));
    }
    let n = a.rgba.len() / 4;
    (sum as f64 / (n * 3) as f64, off as f64 / n as f64)
}

#[test]
fn a_merged_far_cell_draws_its_copies_picture_at_distance_on_both_batch_paths() {
    let Some(empty) = town(Draw::Nothing) else { return };
    let merged = town(Draw::Merged(Vec3::ZERO)).unwrap();
    // The control: the town covers enough of the view to tell.
    for culling in [BatchCulling::PreferCpu, BatchCulling::PreferGpu] {
        let full = town(Draw::Copies(culling)).unwrap();
        let (gone, gone_off) = difference(&full, &empty);
        assert!(
            gone > 8.0 && gone_off > 0.1,
            "{culling:?}: the town shows: {gone:.2}, {gone_off:.3}"
        );
        let (mean, off) = difference(&full, &merged);
        assert!(
            mean < gone / 4.0 && off < gone_off / 4.0,
            "{culling:?}: merged {mean:.2} / {off:.3} against missing {gone:.2} / {gone_off:.3}"
        );
    }
}

#[test]
fn a_merged_far_cell_follows_an_origin_shift_without_being_rebuilt() {
    let Some(still) = town(Draw::Merged(Vec3::ZERO)) else {
        return;
    };
    let shifted = town(Draw::Merged(vec3(-2_048.0, 0.0, -2_048.0))).unwrap();
    let (mean, off) = difference(&still, &shifted);
    assert!(mean < 1.0 && off < 0.01, "the same picture: {mean:.2}, {off:.3}");
}
