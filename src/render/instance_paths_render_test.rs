//! Offscreen path batches: instances that follow paths, placed each frame
//! by a compute pass on the GPU-driven path and by the engine on the CPU
//! path and at WebGL2's limits.
//!
//! The compute pass writes each instance where the engine reads it back
//! (`instance_transform`), with last frame's place next to it and each
//! cell's box round its instances. A path batch at a time draws as a batch
//! of instances standing at those places does, on every path, with its
//! shadows; the negative control is the same batch at another time. Its
//! motion vectors are its instances' motion over one frame, and none while
//! paused. Far from the world origin and after an origin shift it draws
//! the same. A frame uploads its clock (64 bytes), not its instances.
use super::gpu3d::{BatchPath, Route};
use super::instance_emissive_render_test::{brightness, dark_rig, lamp_material};
use super::render_test_support as support;
use super::static_batch_render_test::{BatchRig, RigSetup, assert_same, glow, ground};
use crate::path::PathEnd;
use crate::prelude::*;
use crate::render::traffic;
use crate::render::{
    AntiAliasing, GpuFeature, InstanceBatch, InstanceBatchOptions, InstancePath, Mesh, MeshData, PathMotion,
};

/// Same device, placement worked out on the GPU and on the CPU: a few
/// pixels along the edges may round the other way.
const PLACED: support::Tolerance = support::Tolerance {
    channel: 24,
    outliers: 0.004,
    edge: 1,
};

/// Far from the origin the paths' points are rounded to ~1/250 of a unit:
/// a few more pixels round the other way along the edges.
const FAR: support::Tolerance = support::Tolerance {
    channel: 24,
    outliers: 0.01,
    edge: 1,
};

/// A box longer along Z (the way it travels) than wide, so a wrong turn
/// shows.
fn car(rig: &mut BatchRig, desc: crate::render::MaterialDesc) -> Mesh {
    let mut data = MeshData::cube(1.0);
    for p in &mut data.positions {
        *p *= vec3(0.5, 0.4, 1.2);
    }
    rig.mesh(&data, desc)
}

/// A smooth closed loop round the origin and a straight line behind it,
/// raised by `lift`.
fn tracks(lift: Vec3) -> Vec<InstancePath> {
    vec![
        InstancePath::smooth(vec![
            vec3(2.5, 0.0, 0.0) + lift,
            vec3(0.0, 0.0, -1.6) + lift,
            vec3(-2.5, 0.0, 0.0) + lift,
            vec3(0.0, 0.0, 1.6) + lift,
        ])
        .with_closed(true),
        InstancePath::polyline(vec![vec3(-3.0, 0.8, -2.5) + lift, vec3(3.0, 0.8, -2.5) + lift]),
    ]
}

/// Six instances, each a different way of moving.
fn motions() -> Vec<PathMotion> {
    vec![
        PathMotion::new(0, 0.0, 1.5),
        PathMotion::new(0, 4.0, -2.0).with_lane(0.4).with_bank(1.0),
        PathMotion::new(0, 8.0, 1.0).with_bob(0.3, 0.7),
        PathMotion::new(1, 1.0, 1.3).with_end(PathEnd::PingPong),
        PathMotion::new(1, 2.0, 0.9).with_end(PathEnd::Stop),
        PathMotion::new(1, 5.0, 0.0),
    ]
}

/// At 5.3 s the ping-pong instance is on its way back and the stopping
/// one has stopped.
const LATER: f64 = 5.3;

/// A rig looking down at the tracks from in front, in the dark, on `path`;
/// `None` where it can't run (logged).
fn rig_on(setup: RigSetup, path: BatchPath) -> Option<(BatchRig, Mesh)> {
    let (mut rig, _) = dark_rig(setup, path)?;
    if path == BatchPath::Gpu && !support::needs(&rig.gpu.device, GpuFeature::ComputeCulling) {
        return None;
    }
    rig.ctx.scene3d.camera.position = vec3(0.0, 6.0, 6.0);
    rig.ctx.scene3d.camera.look_at(vec3(0.0, 0.0, -0.5));
    let mesh = car(&mut rig, lamp_material());
    Some((rig, mesh))
}

/// The path batch of [`tracks`] and [`motions`], handed to the renderer.
fn path_batch(rig: &mut BatchRig, mesh: Mesh, lift: Vec3, options: InstanceBatchOptions) -> InstanceBatch {
    let batch = rig
        .ctx
        .gfx
        .create_path_batch(mesh, &tracks(lift), &motions(), &[], options);
    rig.upload(batch)
}

/// Where the engine reads `batch`'s instances back now.
fn read_back(rig: &BatchRig, batch: InstanceBatch) -> Vec<Mat4> {
    let len = rig.ctx.gfx.instance_batch_len(batch).unwrap();
    (0..len)
        .map(|i| rig.ctx.gfx.instance_transform(batch, i).unwrap())
        .collect()
}

/// Draws `batch` at `time` (two frames, the first one of the time before),
/// and returns the picture.
fn image_at(rig: &mut BatchRig, batch: InstanceBatch, time: f64) -> support::Image {
    assert!(rig.ctx.gfx.set_instance_path_time(batch, time - 1.0 / 60.0));
    rig.frame();
    assert!(rig.ctx.gfx.set_instance_path_time(batch, time));
    rig.image()
}

/// Draws a batch of instances standing at `transforms` in `batch`'s
/// place, and frees it again: the picture to compare with.
fn standing(rig: &mut BatchRig, mesh: Mesh, transforms: &[Mat4], options: InstanceBatchOptions) -> support::Image {
    let still = rig.batch(mesh, transforms, options);
    rig.frame();
    let image = rig.image();
    rig.free(still);
    image
}

fn close(a: Vec3, b: Vec3, what: &str) {
    assert!((a - b).abs().max_element() < 2e-3, "{what}: {a} against {b}");
}

#[test]
fn the_compute_pass_places_instances_where_the_engine_reads_them_back() {
    let Some((mut rig, mesh)) = rig_on(RigSetup::default(), BatchPath::Auto) else {
        return;
    };
    if !rig.compute_culling() {
        return support::skip("path batches are placed on the GPU with compute culling");
    }
    let batch = path_batch(&mut rig, mesh, Vec3::ZERO, InstanceBatchOptions::default());
    assert_eq!(rig.renderer.batch_route(batch.id), Some(Route::Gpu));
    assert!(rig.ctx.gfx.set_instance_path_time(batch, LATER - 0.25));
    rig.frame();
    let before = read_back(&rig, batch);
    assert!(rig.ctx.gfx.set_instance_path_time(batch, LATER));
    rig.frame();
    let now = read_back(&rig, batch);
    // The negative control: everything but the instance at speed 0 moved.
    for (i, (a, b)) in before.iter().zip(&now).enumerate() {
        let moved = (a.w_axis - b.w_axis).length();
        assert_eq!(moved > 0.1, i != 5 && i != 4, "instance {i} moved {moved}");
    }
    let block = rig
        .renderer
        .read_batch_block(&rig.gpu.device, &rig.gpu.queue, batch.id)
        .expect("a GPU-driven batch");
    let engine = rig.ctx.gfx.assets3d.instance_batches[batch.id as usize]
        .as_ref()
        .unwrap();
    let (center, radius) = engine.bounds;
    let stride = 9;
    let records = |i: usize| 1 + engine.order[i] as usize * stride;
    for i in 0..now.len() {
        let r = records(i);
        let v = |k: usize| Vec3::from_slice(&block[r + k][..3]);
        for (k, axis) in [now[i].x_axis, now[i].y_axis, now[i].z_axis, now[i].w_axis]
            .iter()
            .enumerate()
        {
            close(v(k), axis.truncate(), &format!("instance {i}, column {k}"));
        }
        close(v(5), now[i].transform_point3(center), &format!("instance {i}'s sphere"));
        assert_eq!(block[r + 5][3], radius);
        // Last frame's place, with its position in the axes' w.
        let past = |k: usize| block[r + 6 + k];
        for (k, axis) in [before[i].x_axis, before[i].y_axis, before[i].z_axis]
            .iter()
            .enumerate()
        {
            close(
                Vec3::from_slice(&past(k)[..3]),
                axis.truncate(),
                &format!("instance {i}, last frame's column {k}"),
            );
        }
        let position = vec3(past(0)[3], past(1)[3], past(2)[3]);
        close(
            position,
            before[i].w_axis.truncate(),
            &format!("instance {i}, last frame"),
        );
    }
    // Each cell's box holds its instances' spheres, and no more than they
    // reach.
    let cells = 1 + now.len() * stride;
    let mut covered = 0;
    for cell in block[cells..].as_chunks::<2>().0 {
        let (lo, hi) = (Vec3::from_slice(&cell[0][..3]), Vec3::from_slice(&cell[1][..3]));
        let (start, count) = (cell[0][3].to_bits() as usize, cell[1][3].to_bits() as usize);
        let (mut tight_lo, mut tight_hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for at in start..start + count {
            let r = 1 + at * stride;
            let c = Vec3::from_slice(&block[r + 5][..3]);
            tight_lo = tight_lo.min(c - radius);
            tight_hi = tight_hi.max(c + radius);
        }
        close(lo, tight_lo, "a cell's box, low");
        close(hi, tight_hi, "a cell's box, high");
        covered += count;
    }
    assert_eq!(covered, now.len(), "the cells hold every instance");
}

/// A path batch at [`LATER`] draws as instances standing where the engine
/// reads them; at the time before (the negative control) it doesn't.
fn draws_where_it_reads_back(setup: RigSetup, path: BatchPath, route: Route) {
    let Some((mut rig, mesh)) = rig_on(setup, path) else {
        return;
    };
    let options = InstanceBatchOptions::default();
    let batch = path_batch(&mut rig, mesh, Vec3::ZERO, options);
    let route = if route == Route::CpuSmall && !rig.compute_culling() {
        Route::CpuNoCompute
    } else {
        route
    };
    assert_eq!(rig.renderer.batch_route(batch.id), Some(route));
    let early = image_at(&mut rig, batch, 1.0);
    let early_places = read_back(&rig, batch);
    let moving = image_at(&mut rig, batch, LATER);
    support::keep_image(&moving);
    let places = read_back(&rig, batch);
    rig.free(batch);
    let still = standing(&mut rig, mesh, &places, options);
    assert_same(&format!("{route:?} at {LATER} s"), &moving, &still, PLACED, 0.03);
    let before = standing(&mut rig, mesh, &early_places, options);
    assert_same(&format!("{route:?} at 1 s"), &early, &before, PLACED, 0.03);
    // The negative control: the other time's picture.
    let d = support::diff(&moving, &before, PLACED.channel);
    assert!(!d.within(PLACED), "{route:?}: the batch moved between the times: {d}");
}

#[test]
fn a_path_batch_draws_where_it_reads_back_on_the_gpu_driven_path() {
    draws_where_it_reads_back(RigSetup::default(), BatchPath::Gpu, Route::Gpu);
}

#[test]
fn a_path_batch_draws_where_it_reads_back_on_the_cpu_path() {
    draws_where_it_reads_back(RigSetup::default(), BatchPath::Cpu, Route::CpuSmall);
}

#[test]
fn a_path_batch_draws_where_it_reads_back_at_webgl2_limits() {
    let webgl2 = RigSetup {
        compute: false,
        ..Default::default()
    };
    draws_where_it_reads_back(webgl2, BatchPath::Auto, Route::CpuNoCompute);
}

/// Under the sun on a ground, the moving batch's shadows are where the
/// standing one's are, after its shadows were drawn at another time (the
/// cache must not keep them).
fn shadows_follow(path: BatchPath) {
    let Some((mut rig, _)) = rig_on(RigSetup::default(), path) else {
        return;
    };
    ground(&mut rig);
    rig.ctx.scene3d.lighting.sun_intensity = 3.0;
    rig.ctx.scene3d.lighting.shadows = true;
    rig.ctx.scene3d.lighting.shadow_distance = 30.0;
    let mesh = car(&mut rig, glow(Color::rgb(0.0, 0.2, 0.2)));
    let options = InstanceBatchOptions::default();
    // Lifted, so the shadows fall clear of the instances.
    let lift = Vec3::Y * 1.2;
    let batch = path_batch(&mut rig, mesh, lift, options);
    for _ in 0..3 {
        rig.frame();
    }
    let early = read_back(&rig, batch);
    // Paused, then on to the later time and paused there: the frames
    // after the time stood still draw from a shadow cache.
    assert!(rig.ctx.gfx.set_instance_paths_paused(batch, true));
    let moving = image_at(&mut rig, batch, LATER);
    rig.frame();
    let moving_again = rig.image();
    assert_same(&format!("{path:?}: paused"), &moving, &moving_again, PLACED, 0.3);
    let places = read_back(&rig, batch);
    rig.free(batch);
    let still = standing(&mut rig, mesh, &places, options);
    assert_same(&format!("{path:?}: shadows"), &moving_again, &still, PLACED, 0.3);
    let before = standing(&mut rig, mesh, &early, options);
    let d = support::diff(&moving_again, &before, PLACED.channel);
    assert!(!d.within(PLACED), "{path:?}: the shadows moved: {d}");
}

#[test]
fn a_path_batchs_shadows_follow_it_on_the_gpu_driven_path() {
    shadows_follow(BatchPath::Gpu);
}

#[test]
fn a_path_batchs_shadows_follow_it_on_the_cpu_path() {
    shadows_follow(BatchPath::Cpu);
}

/// The motion vector the last frame wrote where the camera sees `at`.
fn motion_at(rig: &BatchRig, at: Vec3) -> Option<Vec2> {
    let texture = rig.renderer.velocity_texture()?;
    let bytes = support::read_texture(&rig.gpu.device, &rig.gpu.queue, texture);
    let size = texture.width();
    let p = rig.ctx.scene3d.camera.view_proj().project_point3(at);
    let (x, y) = (
        ((p.x * 0.5 + 0.5) * size as f32) as u32,
        ((0.5 - p.y * 0.5) * texture.height() as f32) as u32,
    );
    let i = ((y * size + x) * 4) as usize;
    let half = |k: usize| half::f16::from_le_bytes([bytes[i + k * 2], bytes[i + k * 2 + 1]]).to_f32();
    let v = vec2(half(0), half(1));
    (v != Vec2::ZERO).then_some(v)
}

#[test]
fn a_path_batch_writes_its_motion_vectors_and_none_while_paused() {
    let Some((mut rig, mesh)) = rig_on(RigSetup::default(), BatchPath::Gpu) else {
        return;
    };
    rig.ctx.scene3d.post.anti_aliasing = AntiAliasing::Taa;
    // One instance down the straight track, fast.
    let line = InstancePath::polyline(vec![vec3(-3.0, 0.0, 0.0), vec3(3.0, 0.0, 0.0)]);
    let batch = rig.ctx.gfx.create_path_batch(
        mesh,
        &[line],
        &[PathMotion::new(0, 1.0, 6.0)],
        &[],
        InstanceBatchOptions::default(),
    );
    let batch = rig.upload(batch);
    let dt = 1.0 / 60.0;
    for k in 0..3 {
        assert!(rig.ctx.gfx.set_instance_path_time(batch, f64::from(k) * dt));
        rig.frame();
    }
    // 1 unit along the line from -3, then 6 units a second.
    let (before, at) = (
        vec3(-2.0 + 6.0 * dt as f32, 0.0, 0.0),
        vec3(-2.0 + 12.0 * dt as f32, 0.0, 0.0),
    );
    close(read_back(&rig, batch)[0].w_axis.truncate(), at, "read back");
    let view_proj = rig.ctx.scene3d.camera.view_proj();
    let (b, a) = (view_proj.project_point3(before), view_proj.project_point3(at));
    let expected = vec2((b.x - a.x) * 0.5, (a.y - b.y) * 0.5);
    let got = motion_at(&rig, at);
    eprintln!("motion {got:?}, expected {expected:?}");
    let got = got.expect("the moving instance writes motion");
    assert!(
        (got - expected).abs().max_element() < 0.002,
        "it moved one frame: {got:?} against {expected:?}"
    );
    // Paused: two frames later it stands still and writes none.
    assert!(rig.ctx.gfx.set_instance_paths_paused(batch, true));
    rig.frame();
    rig.frame();
    assert_eq!(motion_at(&rig, at), None, "a paused batch writes no motion");
    // A time scale of 0 the same.
    assert!(rig.ctx.gfx.set_instance_paths_paused(batch, false));
    assert!(rig.ctx.gfx.set_instance_path_time_scale(batch, 0.0));
    rig.ctx.gfx.advance_instance_paths(dt);
    rig.frame();
    assert_eq!(motion_at(&rig, at), None, "a stopped clock writes no motion");
}

/// Far from the origin (single precision's steps there are ~1/250 of a
/// unit), and after an origin shift brings it back, the batch draws as
/// one made at the origin.
#[test]
fn a_path_batch_draws_the_same_far_away_and_after_an_origin_shift() {
    for path in [BatchPath::Gpu, BatchPath::Cpu] {
        let Some((mut rig, mesh)) = rig_on(RigSetup::default(), path) else {
            continue;
        };
        let options = InstanceBatchOptions::default();
        let near = path_batch(&mut rig, mesh, Vec3::ZERO, options);
        let at_origin = image_at(&mut rig, near, LATER);
        rig.free(near);
        let far = vec3(40_000.0, 0.0, -25_000.0);
        let camera = rig.ctx.scene3d.camera.position;
        rig.ctx.scene3d.camera.position = camera + far;
        rig.ctx.scene3d.camera.look_at(far + vec3(0.0, 0.0, -0.5));
        let batch = path_batch(&mut rig, mesh, far, options);
        let far_away = image_at(&mut rig, batch, LATER);
        assert_same(&format!("{path:?}: far away"), &far_away, &at_origin, FAR, 0.03);
        // The shift brings the camera back too.
        rig.shift_origin(far);
        assert!((rig.ctx.scene3d.camera.position - camera).length() < 0.01);
        let shifted = image_at(&mut rig, batch, LATER);
        assert_same(&format!("{path:?}: shifted"), &shifted, &at_origin, FAR, 0.03);
        let p = read_back(&rig, batch)[0].w_axis.truncate();
        assert!(p.length() < 10.0, "{path:?}: read back near the new origin: {p}");
        // The negative control: the camera 0.6 to the side sees it elsewhere.
        rig.ctx.scene3d.camera.position.x += 0.6;
        let off = image_at(&mut rig, batch, LATER);
        let d = support::diff(&off, &at_origin, FAR.channel);
        assert!(!d.within(FAR), "{path:?}: seen from elsewhere, it moved: {d}");
    }
}

/// An instance whose cell started out of view and drives into it is
/// drawn there: the cells' boxes are its paths'.
#[test]
fn an_instance_that_drives_into_view_is_drawn() {
    for path in [BatchPath::Gpu, BatchPath::Cpu] {
        let Some((mut rig, mesh)) = rig_on(RigSetup::default(), path) else {
            continue;
        };
        rig.ctx.scene3d.camera.position = vec3(0.0, 0.5, 6.0);
        rig.ctx.scene3d.camera.look_at(Vec3::ZERO);
        // A long road from far out of view through the origin.
        let road = InstancePath::polyline(vec![vec3(400.0, 0.0, 0.0), vec3(-400.0, 0.0, 0.0)]);
        let options = literal!(InstanceBatchOptions {
            cell_size: 16.0,
            ..Default::default()
        });
        let motion = [PathMotion::new(0, 0.0, 50.0), PathMotion::new(0, 401.5, 0.0)];
        let batch = rig.ctx.gfx.create_path_batch(mesh, &[road], &motion, &[], options);
        let batch = rig.upload(batch);
        let image = image_at(&mut rig, batch, 0.0);
        let (left, right) = (vec3(-1.5, 0.0, 0.0), vec3(1.5, 0.0, 0.0));
        let (l, r) = (brightness(&rig, &image, left, 0), brightness(&rig, &image, right, 0));
        assert!(l > 60.0 && r < 6.0, "{path:?}: one in view: {l} {r}");
        // 398.5 units on: at the right.
        let image = image_at(&mut rig, batch, 398.5 / 50.0);
        let (l, r) = (brightness(&rig, &image, left, 0), brightness(&rig, &image, right, 0));
        assert!(l > 60.0 && r > 60.0, "{path:?}: the other drove into view: {l} {r}");
    }
}

#[test]
fn a_frame_of_a_moving_path_batch_uploads_its_clock_not_its_instances() {
    let Some((mut rig, mesh)) = rig_on(RigSetup::default(), BatchPath::Gpu) else {
        return;
    };
    let motion: Vec<PathMotion> = (0..5000)
        .map(|i| PathMotion::new(i % 2, i as f32 * 0.01, 1.0 + (i % 7) as f32 * 0.1))
        .collect();
    let batch = rig
        .ctx
        .gfx
        .create_path_batch(mesh, &tracks(Vec3::ZERO), &motion, &[], Default::default());
    let batch = rig.upload(batch);
    for k in 0..3 {
        assert!(rig.ctx.gfx.set_instance_path_time(batch, f64::from(k) * 0.1));
        rig.frame();
    }
    traffic::take();
    assert!(rig.ctx.gfx.set_instance_path_time(batch, 0.4));
    rig.frame();
    let t = traffic::take();
    assert_eq!(t.static_batches, 0, "no instance data uploaded");
    // One instance's motion changed: its 32 bytes.
    let one = rig.ctx.gfx.instance_path_motion(batch, 17).unwrap();
    assert!(rig.ctx.gfx.set_instance_path_motion(batch, 17, &[one.with_speed(3.0)]));
    rig.frame();
    let t = traffic::take();
    assert_eq!(t.static_batches, 32, "one motion uploaded");
}

/// Moving frames of a path batch allocate nothing: neither the engine's
/// flush (on the CPU path, placing every instance and moving them) nor the
/// renderer's preparation of the batches; nor do they make buffers.
#[test]
fn moving_frames_of_a_path_batch_allocate_nothing() {
    for path in [BatchPath::Gpu, BatchPath::Cpu] {
        let Some((mut rig, mesh)) = rig_on(RigSetup::default(), path) else {
            continue;
        };
        rig.ctx.scene3d.lighting.shadows = true;
        let motion: Vec<PathMotion> = (0..3000)
            .map(|i| PathMotion::new(i % 2, i as f32 * 0.01, 1.0 + (i % 7) as f32 * 0.1).with_lane(0.2))
            .collect();
        let batch = rig
            .ctx
            .gfx
            .create_path_batch(mesh, &tracks(Vec3::ZERO), &motion, &[], Default::default());
        let batch = rig.upload(batch);
        let mut time = 0.0;
        for k in 0..12 {
            time += 1.0 / 60.0;
            let (_, flushed) = crate::three::test_alloc::count_allocations(|| {
                rig.ctx.gfx.advance_instance_paths(1.0 / 60.0);
            });
            assert!(rig.ctx.gfx.instance_path_time(batch).unwrap() - time < 1e-9);
            traffic::take();
            rig.frame();
            let uploads = traffic::take();
            let [_, ran, preparing] = rig.prepared_allocations;
            let at_rest = rig.batch_preparation_allocations();
            if k >= 8 {
                assert_eq!(flushed, 0, "{path:?}: frame {k}: the clock allocated");
                assert!(ran >= 1, "{path:?}: the frame prepared its batches");
                assert_eq!(preparing, 0, "{path:?}: frame {k} allocated preparing its batches");
                assert_eq!(at_rest, 0, "{path:?}: frame {k} allocated preparing them again");
                assert_eq!(uploads.buffers_created, 0, "{path:?}: frame {k} made buffers");
            }
        }
        // The engine's flush itself, on a moving frame: what it allocates
        // itself (wgpu's own staging for a write isn't its).
        rig.ctx.gfx.advance_instance_paths(1.0 / 60.0);
        let (renderer, gpu, assets) = (&mut rig.renderer, &rig.gpu, &mut rig.ctx.gfx.assets3d);
        let (_, [_, _, flushed]) = crate::three::test_alloc::count_marked_allocations(|| {
            let _ours = crate::three::test_alloc::marked();
            assets.flush_instance_paths(Some(&mut |call| match call {
                crate::three::paths::PathCall::OnGpu(row) => renderer.instance_paths_on_gpu(row),
                crate::three::paths::PathCall::Frame(row, batch, frame) => {
                    renderer.advance_instance_paths(&gpu.device, &gpu.queue, row, batch, frame);
                    true
                }
            }));
            renderer.move_instances_gathered(&gpu.device, &gpu.queue, |send| assets.flush_instance_moves(send));
        });
        assert_eq!(flushed, 0, "{path:?}: the flush allocated");
    }
}
