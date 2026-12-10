//! Offscreen path batches with distance levels
//! (`Graphics::create_path_batch_levels`): each instance draws the level
//! whose band holds its distance from the camera, picked where it is placed
//! this frame, on the GPU-driven path and on the CPU path.
//!
//! The near level glows red and the far one blue. An instance near the
//! camera is red and one past the switch blue; the negative control is the
//! same batch seen from close by, where both are red. An instance that
//! drives away turns from red to blue. A moving frame of a batch of levels
//! uploads no instance data.
use super::gpu3d::BatchPath;
use super::instance_emissive_render_test::dark_rig;
use super::render_test_support as support;
use super::static_batch_render_test::{BatchRig, RigSetup, glow};
use crate::prelude::*;
use crate::render::traffic;
use crate::render::{
    GpuFeature, InstanceBatch, InstanceBatchOptions, InstanceLevel, InstancePath, Mesh, MeshData, PathMotion,
};

/// Where the near level hands over to the far one.
const SWITCH: f32 = 9.0;

/// A rig looking along -Z from 6 units out, in the dark, on `path`, with
/// the two levels: a red cube near, a blue one far. `None` where it can't
/// run (logged).
fn rig_on(path: BatchPath) -> Option<(BatchRig, [InstanceLevel; 2])> {
    let (mut rig, _) = dark_rig(RigSetup::default(), path)?;
    if path == BatchPath::Gpu && !support::needs(&rig.gpu.device, GpuFeature::ComputeCulling) {
        return None;
    }
    let red = rig.mesh(&MeshData::cube(1.0), glow(Color::rgb(1.0, 0.0, 0.0)));
    let blue = rig.mesh(&MeshData::cube(1.0), glow(Color::rgb(0.0, 0.0, 1.0)));
    let level = |mesh: Mesh, min_distance, max_distance| InstanceLevel {
        mesh,
        min_distance,
        max_distance,
        camera: true,
        shadows: true,
    };
    Some((rig, [level(red, 0.0, SWITCH), level(blue, SWITCH, f32::INFINITY)]))
}

/// The mean colour (0 to 255 a channel) round world point `p`.
fn color_at(rig: &BatchRig, image: &support::Image, p: Vec3) -> Vec3 {
    let c = rig.ctx.scene3d.camera.view_proj() * p.extend(1.0);
    let ndc = c.truncate() / c.w;
    let x = ((ndc.x * 0.5 + 0.5) * image.width as f32) as i32;
    let y = ((0.5 - ndc.y * 0.5) * image.height as f32) as i32;
    let mut sum = Vec3::ZERO;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let px = image.pixel((x + dx) as u32, (y + dy) as u32);
            sum += Vec3::new(f32::from(px[0]), f32::from(px[1]), f32::from(px[2]));
        }
    }
    sum / 9.0
}

/// Which level is drawn at `p`: red or blue, or `None` for neither.
fn level_at(rig: &BatchRig, image: &support::Image, p: Vec3) -> Option<usize> {
    let c = color_at(rig, image, p);
    if c.x > 60.0 && c.z < 20.0 {
        Some(0)
    } else if c.z > 60.0 && c.x < 20.0 {
        Some(1)
    } else {
        None
    }
}

/// Draws `batch` at `time` and returns the picture.
fn image_at(rig: &mut BatchRig, batch: InstanceBatch, time: f64) -> support::Image {
    assert!(rig.ctx.gfx.set_instance_path_time(batch, time - 1.0 / 60.0));
    rig.frame();
    assert!(rig.ctx.gfx.set_instance_path_time(batch, time));
    rig.image()
}

/// Two still instances: one 6 units from the camera at the left, one 14
/// units away at the right.
fn standing_pair(rig: &mut BatchRig, levels: &[InstanceLevel]) -> (InstanceBatch, [Vec3; 2]) {
    let near = vec3(-1.2, 0.0, 0.0);
    let far = vec3(2.5, 0.0, -8.0);
    let paths = [
        InstancePath::polyline(vec![near, near + Vec3::X]),
        InstancePath::polyline(vec![far, far + Vec3::X]),
    ];
    let motion = [PathMotion::new(0, 0.0, 0.0), PathMotion::new(1, 0.0, 0.0)];
    let batch = rig
        .ctx
        .gfx
        .create_path_batch_levels(levels, &paths, &motion, &[], InstanceBatchOptions::default());
    (rig.upload(batch), [near, far])
}

#[test]
fn a_far_path_instance_draws_the_far_level_and_a_near_one_the_near_level() {
    for path in [BatchPath::Gpu, BatchPath::Cpu] {
        let Some((mut rig, levels)) = rig_on(path) else {
            continue;
        };
        let (batch, [near, far]) = standing_pair(&mut rig, &levels);
        let image = image_at(&mut rig, batch, 0.0);
        let eye = rig.ctx.scene3d.camera.position;
        assert!(near.distance(eye) < SWITCH && far.distance(eye) > SWITCH);
        assert_eq!(level_at(&rig, &image, near), Some(0), "{path:?}: near is red");
        assert_eq!(
            level_at(&rig, &image, far),
            Some(1),
            "{path:?}: far is blue: {}",
            color_at(&rig, &image, far)
        );
        // Negative control: the same batch seen from close by draws its
        // near level for both.
        rig.ctx.scene3d.camera.position = vec3(0.5, 0.5, -1.0);
        rig.ctx.scene3d.camera.look_at(vec3(0.5, 0.0, -4.0));
        let image = image_at(&mut rig, batch, 0.0);
        let eye = rig.ctx.scene3d.camera.position;
        assert!(far.distance(eye) < SWITCH);
        assert_eq!(
            level_at(&rig, &image, far),
            Some(0),
            "{path:?}: close by, far is red: {}",
            color_at(&rig, &image, far)
        );
    }
}

/// The level follows the instance as it moves: picked where this frame
/// placed it, not where it was made.
#[test]
fn an_instance_driving_away_switches_to_the_far_level() {
    for path in [BatchPath::Gpu, BatchPath::Cpu] {
        let Some((mut rig, levels)) = rig_on(path) else {
            continue;
        };
        let road = InstancePath::polyline(vec![vec3(0.0, 0.0, 0.0), vec3(0.0, 0.0, -40.0)]);
        let motion = [PathMotion::new(0, 0.0, 4.0)];
        let batch =
            rig.ctx
                .gfx
                .create_path_batch_levels(&levels, &[road], &motion, &[], InstanceBatchOptions::default());
        let batch = rig.upload(batch);
        let image = image_at(&mut rig, batch, 0.0);
        assert_eq!(level_at(&rig, &image, Vec3::ZERO), Some(0), "{path:?}: starts near");
        // 2 s at 4 units a second: 8 units on, 14 from the camera.
        let image = image_at(&mut rig, batch, 2.0);
        let at = vec3(0.0, 0.0, -8.0);
        assert_eq!(
            level_at(&rig, &image, at),
            Some(1),
            "{path:?}: drove past the switch: {}",
            color_at(&rig, &image, at)
        );
        assert_eq!(
            level_at(&rig, &image, Vec3::ZERO),
            None,
            "{path:?}: gone from the start"
        );
    }
}

#[test]
fn a_moving_frame_of_a_path_batch_with_levels_uploads_no_instances() {
    let Some((mut rig, levels)) = rig_on(BatchPath::Gpu) else {
        return;
    };
    let road = InstancePath::polyline(vec![vec3(0.0, 0.0, 0.0), vec3(0.0, 0.0, -400.0)]).with_closed(true);
    let motion: Vec<PathMotion> = (0..5000)
        .map(|i| PathMotion::new(0, i as f32 * 0.16, 2.0 + (i % 7) as f32))
        .collect();
    let batch = rig
        .ctx
        .gfx
        .create_path_batch_levels(&levels, &[road], &motion, &[], InstanceBatchOptions::default());
    let batch = rig.upload(batch);
    for k in 0..3 {
        assert!(rig.ctx.gfx.set_instance_path_time(batch, f64::from(k) * 0.1));
        rig.frame();
    }
    traffic::take();
    assert!(rig.ctx.gfx.set_instance_path_time(batch, 0.4));
    rig.frame();
    assert_eq!(traffic::take().static_batches, 0, "no instance data uploaded");
}
