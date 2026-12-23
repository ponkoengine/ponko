//! Path batches without a GPU: instances that follow paths, read back
//! where they are as the batch's clock runs with the frames, scaled,
//! paused or set; motions and paths changed; what isn't a path batch
//! refuses the path setters, and a path batch refuses
//! `set_instance_transforms`. (The renderer's side is in
//! `src/render/instance_paths_render_test.rs`.)
#![cfg(feature = "3d")]

use ponko::prelude::*;
use ponko::render::{InstanceBatch, InstanceBatchOptions, InstancePath, MaterialDesc, MeshData, PathEnd, PathMotion};

fn cube(ctx: &mut Ctx) -> ponko::render::Mesh {
    let material = ctx.gfx.create_material(MaterialDesc::default());
    ctx.gfx.create_mesh(&MeshData::cube(1.0), material)
}

/// A straight road 100 units long along +X.
fn road() -> InstancePath {
    InstancePath::polyline(vec![Vec3::ZERO, vec3(100.0, 0.0, 0.0)])
}

fn position(ctx: &Ctx, batch: InstanceBatch, index: usize) -> Vec3 {
    ctx.gfx.instance_transform(batch, index).unwrap().w_axis.truncate()
}

fn near(a: Vec3, b: Vec3) {
    assert!((a - b).length() < 1e-3, "{a} against {b}");
}

#[derive(Clone, Copy)]
struct Traffic(InstanceBatch);

/// `frames` headless frames of a batch of one instance 10 units along the
/// road at 6 units a second; `each` runs every frame with the batch and
/// the frame's number (from 0).
fn run(frames: u64, mut each: impl FnMut(&mut Ctx, InstanceBatch, u32) + 'static) {
    let mut frame = 0;
    Game::new("paths", 1, 1)
        .headless_frames(true)
        .system(move |ctx: &mut Ctx| {
            let batch = ctx.world.resource::<Traffic>().0;
            each(ctx, batch, frame);
            frame += 1;
        })
        .run_headless_with(frames, |ctx| {
            let mesh = cube(ctx);
            let batch = ctx.gfx.create_path_batch(
                mesh,
                &[road()],
                &[PathMotion::new(0, 10.0, 6.0)],
                &[],
                InstanceBatchOptions::default(),
            );
            ctx.world.insert_resource(Traffic(batch));
        });
}

#[test]
fn instances_move_as_the_frames_clock_runs() {
    let frames = std::rc::Rc::new(std::cell::Cell::new(0u32));
    let seen = frames.clone();
    let mut elapsed = 0.0f64;
    run(30, move |ctx, batch, _| {
        elapsed += f64::from(ctx.time.frame_dt());
        seen.set(seen.get() + 1);
        let time = ctx.gfx.instance_path_time(batch).unwrap();
        assert!((time - elapsed).abs() < 1e-9, "{time} against {elapsed}");
        near(position(ctx, batch, 0), vec3(10.0 + 6.0 * time as f32, 0.0, 0.0));
    });
    assert_eq!(frames.get(), 30);
}

#[test]
fn a_time_scale_speeds_the_clock_and_pausing_stops_it() {
    let mut last = None::<f64>;
    run(30, move |ctx, batch, frame| {
        let time = ctx.gfx.instance_path_time(batch).unwrap();
        let dt = f64::from(ctx.time.frame_dt());
        assert!(dt > 0.0);
        if let Some(before) = last {
            let expected = match frame {
                ..=10 => dt,
                11..=20 => 3.0 * dt,
                _ => 0.0,
            };
            assert!(
                (time - before - expected).abs() < 1e-9,
                "frame {frame}: {} against {expected}",
                time - before
            );
        }
        last = Some(time);
        // From the next frame on.
        if frame == 10 {
            assert!(ctx.gfx.set_instance_path_time_scale(batch, 3.0));
        }
        if frame == 20 {
            assert!(ctx.gfx.set_instance_paths_paused(batch, true));
        }
    });
}

#[test]
fn setting_the_clock_places_every_instance_then() {
    Game::new("paths", 1, 1).run_headless_with(0, |ctx| {
        let mesh = cube(ctx);
        let motion = [
            PathMotion::new(0, 0.0, 10.0),
            PathMotion::new(0, 0.0, 30.0).with_end(PathEnd::PingPong),
            PathMotion::new(0, 0.0, 30.0).with_end(PathEnd::Stop),
            PathMotion::new(0, 50.0, -10.0).with_lane(2.0),
        ];
        let batch = ctx
            .gfx
            .create_path_batch(mesh, &[road()], &motion, &[], Default::default());
        assert!(ctx.gfx.set_instance_path_time(batch, 4.0));
        assert_eq!(ctx.gfx.instance_path_time(batch), Some(4.0));
        near(position(ctx, batch, 0), vec3(40.0, 0.0, 0.0));
        // 120 along: 20 back from the end.
        near(position(ctx, batch, 1), vec3(80.0, 0.0, 0.0));
        near(position(ctx, batch, 2), vec3(100.0, 0.0, 0.0));
        // Travelling -X, its right is -Z.
        near(position(ctx, batch, 3), vec3(10.0, 0.0, -2.0));
        // Facing the way it travels: -Z of its transform.
        let back = ctx.gfx.instance_transform(batch, 1).unwrap();
        near(back.transform_vector3(Vec3::NEG_Z), Vec3::NEG_X);
        // Hours on, still to the unit's thousandth.
        assert!(ctx.gfx.set_instance_path_time(batch, 36_000.25));
        near(position(ctx, batch, 0), vec3(2.5, 0.0, 0.0));
    });
}

#[test]
fn a_changed_motion_goes_on_from_where_it_is() {
    Game::new("paths", 1, 1).run_headless_with(0, |ctx| {
        let mesh = cube(ctx);
        let motion = vec![PathMotion::new(0, 0.0, 10.0); 300];
        let cars = ctx
            .gfx
            .create_path_batch(mesh, &[road()], &motion, &[], Default::default());
        assert!(ctx.gfx.set_instance_path_time(cars, 3.0));
        let now = ctx.gfx.instance_path_motion(cars, 200).unwrap();
        assert_eq!(now.offset, 30.0);
        assert_eq!(now.speed, 10.0);
        // It stops where it is.
        assert!(
            ctx.gfx
                .set_instance_path_motion(cars, 200, &[now.with_speed(0.0).with_end(PathEnd::Stop)])
        );
        assert!(ctx.gfx.set_instance_path_time(cars, 5.0));
        near(position(ctx, cars, 200), vec3(30.0, 0.0, 0.0));
        near(position(ctx, cars, 199), vec3(50.0, 0.0, 0.0));
        // Changed many times over (more changes than instances).
        for _ in 0..4 {
            let all = vec![PathMotion::new(0, 1.0, 0.0); 300];
            assert!(ctx.gfx.set_instance_path_motion(cars, 0, &all));
        }
        near(position(ctx, cars, 299), vec3(1.0, 0.0, 0.0));
        assert_eq!(ctx.gfx.instance_path_motion(cars, 300), None);
    });
}

#[test]
fn new_paths_keep_each_instances_motion() {
    Game::new("paths", 1, 1).run_headless_with(0, |ctx| {
        let mesh = cube(ctx);
        let boats = ctx.gfx.create_path_batch(
            mesh,
            &[road(), road()],
            &[PathMotion::new(1, 25.0, 0.0)],
            &[],
            Default::default(),
        );
        let north = InstancePath::polyline(vec![vec3(0.0, 0.0, -50.0), vec3(0.0, 0.0, -150.0)]);
        assert!(ctx.gfx.set_instance_paths(boats, &[road(), north]));
        near(position(ctx, boats, 0), vec3(0.0, 0.0, -75.0));
        assert_eq!(ctx.gfx.instance_path_motion(boats, 0).unwrap().path, 1);
    });
}

#[test]
fn smooth_closed_paths_bring_instances_round_again() {
    Game::new("paths", 1, 1).run_headless_with(0, |ctx| {
        let mesh = cube(ctx);
        let ring = InstancePath::smooth(vec![
            vec3(10.0, 0.0, 0.0),
            vec3(0.0, 0.0, -10.0),
            vec3(-10.0, 0.0, 0.0),
            vec3(0.0, 0.0, 10.0),
        ])
        .with_closed(true);
        let length = ring.length();
        // Between the square through the points and the circle.
        assert!(length > 56.6 && length < 62.9, "a rounded loop: {length}");
        let birds = ctx.gfx.create_path_batch(
            mesh,
            &[ring],
            &[PathMotion::new(0, 0.0, length).with_bob(1.0, 1.0).with_bank(1.0)],
            &[],
            Default::default(),
        );
        let start = position(ctx, birds, 0);
        assert!(ctx.gfx.set_instance_path_time(birds, 1.0));
        near(position(ctx, birds, 0), start);
        // Half way round: the other side.
        assert!(ctx.gfx.set_instance_path_time(birds, 0.5));
        let half = position(ctx, birds, 0);
        assert!((half.x + 10.0).abs() < 0.01, "{half}");
    });
}

#[test]
fn only_path_batches_take_paths_and_they_refuse_transforms() {
    Game::new("paths", 1, 1).run_headless_with(0, |ctx| {
        let mesh = cube(ctx);
        let still = ctx
            .gfx
            .create_instance_batch(mesh, &[Mat4::IDENTITY], Default::default());
        assert!(!ctx.gfx.set_instance_paths(still, &[road()]));
        assert!(!ctx.gfx.set_instance_path_motion(still, 0, &[]));
        assert!(!ctx.gfx.set_instance_path_time(still, 1.0));
        assert!(!ctx.gfx.set_instance_path_time_scale(still, 1.0));
        assert!(!ctx.gfx.set_instance_paths_paused(still, true));
        assert_eq!(ctx.gfx.instance_path_time(still), None);
        assert_eq!(ctx.gfx.instance_path_motion(still, 0), None);
        let cars = ctx.gfx.create_path_batch(
            mesh,
            &[road()],
            &[PathMotion::new(0, 5.0, 1.0)],
            &[Color::RED],
            Default::default(),
        );
        assert!(!ctx.gfx.set_instance_transforms(cars, 0, &[Mat4::IDENTITY]));
        near(position(ctx, cars, 0), vec3(5.0, 0.0, 0.0));
        // Other setters work as on any batch.
        assert!(ctx.gfx.set_instance_emissive(cars, 0, &[0.5]));
        assert!(ctx.gfx.set_instance_custom(cars, 0, &[Vec4::ONE]));
        ctx.gfx.free(cars);
        assert!(!ctx.gfx.set_instance_path_time(cars, 1.0));
        assert_eq!(ctx.gfx.instance_path_motion(cars, 0), None);
    });
}

#[test]
fn a_hundred_thousand_instances_on_a_thousand_paths() {
    Game::new("paths", 1, 1).run_headless_with(0, |ctx| {
        let mesh = cube(ctx);
        let paths: Vec<InstancePath> = (0..1000)
            .map(|i| {
                let z = i as f32 * 4.0;
                InstancePath::polyline(vec![vec3(0.0, 0.0, z), vec3(500.0, 0.0, z)])
            })
            .collect();
        let motion: Vec<PathMotion> = (0..100_000)
            .map(|i| PathMotion::new(i % 1000, (i / 1000) as f32 * 5.0, 8.0))
            .collect();
        let batch = ctx
            .gfx
            .create_path_batch(mesh, &paths, &motion, &[], Default::default());
        assert_eq!(ctx.gfx.instance_batch_len(batch), Some(100_000));
        assert!(ctx.gfx.set_instance_path_time(batch, 2.0));
        near(position(ctx, batch, 54_321), vec3(54.0 * 5.0 + 16.0, 0.0, 321.0 * 4.0));
    });
}

#[test]
#[should_panic(expected = "instance path motion: path 2 of 1; give an index of one of the batch's paths")]
fn a_motion_on_a_path_the_batch_lacks_is_refused() {
    Game::new("paths", 1, 1).run_headless_with(0, |ctx| {
        let mesh = cube(ctx);
        ctx.gfx.create_path_batch(
            mesh,
            &[road()],
            &[PathMotion::new(2, 0.0, 1.0)],
            &[],
            Default::default(),
        );
    });
}

#[test]
#[should_panic(expected = "instance path motion: offset, speed, lane, bob and bank must be finite")]
fn a_motion_that_is_not_finite_is_refused() {
    Game::new("paths", 1, 1).run_headless_with(0, |ctx| {
        let mesh = cube(ctx);
        ctx.gfx.create_path_batch(
            mesh,
            &[road()],
            &[PathMotion::new(0, 0.0, f32::NAN)],
            &[],
            Default::default(),
        );
    });
}

#[test]
#[should_panic(expected = "instance path 0 has no points; give each path at least one")]
fn a_path_without_points_is_refused() {
    Game::new("paths", 1, 1).run_headless_with(0, |ctx| {
        let mesh = cube(ctx);
        ctx.gfx
            .create_path_batch(mesh, &[InstancePath::polyline(vec![])], &[], &[], Default::default());
    });
}

#[test]
#[should_panic(expected = "set_instance_paths: an instance follows path 1, but 1 paths were given")]
fn new_paths_must_cover_every_instances_path() {
    Game::new("paths", 1, 1).run_headless_with(0, |ctx| {
        let mesh = cube(ctx);
        let batch = ctx.gfx.create_path_batch(
            mesh,
            &[road(), road()],
            &[PathMotion::new(1, 0.0, 1.0)],
            &[],
            Default::default(),
        );
        ctx.gfx.set_instance_paths(batch, &[road()]);
    });
}

#[test]
#[should_panic(expected = "set_instance_path_motion: first 1 + 1 is past the 1 instances")]
fn motions_past_the_instances_are_refused() {
    Game::new("paths", 1, 1).run_headless_with(0, |ctx| {
        let mesh = cube(ctx);
        let batch = ctx.gfx.create_path_batch(
            mesh,
            &[road()],
            &[PathMotion::new(0, 0.0, 1.0)],
            &[],
            Default::default(),
        );
        ctx.gfx.set_instance_path_motion(batch, 1, &[PathMotion::default()]);
    });
}

#[test]
#[should_panic(expected = "set_instance_path_time: seconds must be finite")]
fn a_clock_that_is_not_finite_is_refused() {
    Game::new("paths", 1, 1).run_headless_with(0, |ctx| {
        let mesh = cube(ctx);
        let batch = ctx.gfx.create_path_batch(mesh, &[road()], &[], &[], Default::default());
        ctx.gfx.set_instance_path_time(batch, f64::INFINITY);
    });
}

#[test]
#[should_panic(expected = "set_instance_path_time_scale: scale must be finite")]
fn a_time_scale_that_is_not_finite_is_refused() {
    Game::new("paths", 1, 1).run_headless_with(0, |ctx| {
        let mesh = cube(ctx);
        let batch = ctx.gfx.create_path_batch(mesh, &[road()], &[], &[], Default::default());
        ctx.gfx.set_instance_path_time_scale(batch, f32::NAN);
    });
}

#[path = "../examples/path_instances.rs"]
#[allow(dead_code)]
mod path_instances;

#[test]
fn the_path_instances_example_runs_headless() {
    path_instances::game()
        .setup(|ctx| {
            let city = ctx.world.resource::<path_instances::City>();
            let (cars, birds) = (city.cars, city.birds);
            assert_eq!(ctx.gfx.instance_batch_len(cars), Some(path_instances::CARS));
            assert_eq!(ctx.gfx.instance_batch_len(birds), Some(path_instances::BIRDS));
            // Every car keeps to the streets' lanes, 2 m off a street's middle.
            assert!(ctx.gfx.set_instance_path_time(cars, 12.5));
            for i in (0..path_instances::CARS).step_by(97) {
                let p = ctx.gfx.instance_transform(cars, i).unwrap().w_axis;
                let off = |v: f32| ((v / 40.0).round() * 40.0 - v).abs();
                assert!(off(p.x).min(off(p.z)) < 2.01, "car {i} at {p}");
            }
        })
        .run_headless(3);
}

fn levels(near: ponko::render::Mesh, far: ponko::render::Mesh) -> [ponko::render::InstanceLevel; 2] {
    let level = |mesh, min_distance, max_distance| ponko::render::InstanceLevel {
        mesh,
        min_distance,
        max_distance,
        camera: true,
        shadows: true,
    };
    [level(near, 0.0, 50.0), level(far, 50.0, f32::INFINITY)]
}

/// A path batch of levels moves its instances as one of one mesh does:
/// the levels change what is drawn, not where.
#[test]
fn a_path_batch_of_levels_places_its_instances_as_one_of_one_mesh() {
    Game::new("paths", 1, 1).run_headless_with(3, |ctx| {
        let (near, far) = (cube(ctx), cube(ctx));
        let motion = [PathMotion::new(0, 10.0, 5.0), PathMotion::new(0, 60.0, -2.0)];
        let plain = ctx
            .gfx
            .create_path_batch(near, &[road()], &motion, &[], Default::default());
        let leveled = ctx
            .gfx
            .create_path_batch_levels(&levels(near, far), &[road()], &motion, &[], Default::default());
        assert_eq!(ctx.gfx.instance_batch_len(leveled), Some(2));
        for t in [0.0, 1.5, 7.0] {
            assert!(ctx.gfx.set_instance_path_time(plain, t));
            assert!(ctx.gfx.set_instance_path_time(leveled, t));
            for i in 0..2 {
                assert_eq!(
                    position(ctx, plain, i),
                    position(ctx, leveled, i),
                    "{t} s, instance {i}"
                );
            }
        }
    });
}

#[test]
#[should_panic(expected = "path batch: a level's mesh is freed or foreign; create live meshes in this game")]
fn a_path_batch_of_a_freed_level_is_refused() {
    Game::new("paths", 1, 1).run_headless_with(0, |ctx| {
        let (near, far) = (cube(ctx), cube(ctx));
        ctx.gfx.free(far);
        ctx.gfx
            .create_path_batch_levels(&levels(near, far), &[road()], &[], &[], Default::default());
    });
}

#[test]
#[should_panic(expected = "instance batch requires at least one level")]
fn a_path_batch_of_no_levels_is_refused() {
    Game::new("paths", 1, 1).run_headless_with(0, |ctx| {
        ctx.gfx
            .create_path_batch_levels(&[], &[road()], &[], &[], Default::default());
    });
}
