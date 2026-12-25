//! Camera rigs in running games: the same camera at 30, 60 and 144 frames a
//! second, and the third-person camera kept out of walls by the 3D physics.

use std::cell::RefCell;
use std::rc::Rc;

use ponko::camera::{CameraShake, CameraTarget};
use ponko::d2::{FollowCamera, PixelPerfect};
use ponko::prelude::*;

/// Where the 2D follow camera is after one second of a hero running right
/// and up at a steady speed, with frames at `hz`.
fn follow_2d_at(hz: u32) -> Vec2 {
    let out = Rc::new(RefCell::new(Vec2::ZERO));
    let seen = out.clone();
    let mut follow = FollowCamera::default()
        .with_dead_zone(vec2(24.0, 16.0))
        .with_look_ahead(vec2(32.0, 0.0))
        .with_bounds(Rect::new(0.0, 0.0, 2000.0, 1000.0));
    let mut frames = 0u32;
    Game::new("follow", 640, 360)
        .fixed_hz(hz)
        .headless_frames(true)
        .system(move |ctx: &mut Ctx| {
            let t = frames as f32 / hz as f32; // the first frame is at 0 s
            frames += 1;
            let hero = vec2(300.0, 600.0) + vec2(150.0, -60.0) * t;
            follow.update(&mut ctx.camera, hero, ctx.time.frame_dt());
            *seen.borrow_mut() = ctx.camera.center();
        })
        .run_headless(u64::from(hz) + 1);
    out.take()
}

#[test]
fn a_shaken_camera_stands_where_it_was_put_as_soon_as_a_frame_starts() {
    let rest = vec2(70.0, 30.0);
    let farthest = Rc::new(RefCell::new([0.0f32; 2]));
    let seen = farthest.clone();
    let run = |calm: bool| {
        let seen = seen.clone();
        *seen.borrow_mut() = [0.0; 2];
        // The 3D camera looks down a little from the start.
        #[cfg(feature = "3d")]
        let level = Rc::new(std::cell::Cell::new(Quat::IDENTITY));
        #[cfg(feature = "3d")]
        let (at_start, each_frame) = (level.clone(), level.clone());
        Game::new("shake", 640, 360)
            .headless_frames(true)
            .setup(move |ctx| {
                ctx.camera.position = rest; // and nobody touches it again
                ctx.ui.set_reduced_motion(calm);
                #[cfg(feature = "3d")]
                at_start.set(ctx.scene3d.camera.rotation);
            })
            .system(move |ctx: &mut Ctx| {
                if ctx.time.frame() % 40 == 5 {
                    ctx.shake_camera(0.8);
                }
                assert_eq!(ctx.camera.position, rest);
                #[cfg(feature = "3d")]
                assert_eq!(ctx.scene3d.camera.rotation, each_frame.get());
            })
            .add(Phase::Late, move |ctx: &mut Ctx| {
                let mut seen = seen.borrow_mut();
                seen[0] = seen[0].max(ctx.camera.position.distance(rest));
                #[cfg(feature = "3d")]
                {
                    let turned = ctx.scene3d.camera.rotation.angle_between(level.get());
                    seen[1] = seen[1].max(turned);
                }
            })
            .run_headless(120);
        *farthest.borrow()
    };
    let [moved, turned] = run(false);
    assert!(moved > 0.5, "{moved}");
    assert!(turned > 0.01 || cfg!(not(feature = "3d")), "{turned}");
    // An angle is worked out to about a thousandth.
    let [moved, turned] = run(true);
    assert!(
        moved == 0.0 && turned < 0.002,
        "with reduced motion it stays still: {moved}, {turned}"
    );
}

#[test]
fn the_2d_follow_camera_is_where_it_was_at_30_60_and_144_hz() {
    let ends = [30, 60, 144].map(follow_2d_at);
    for e in &ends[1..] {
        assert!(e.distance(ends[0]) < 0.01, "{ends:?}");
    }
    // The hero is at (450, 540). The camera: the dead zone's edge (12 and
    // 8 units), 32 ahead on x, minus the steady lag of speed x smooth time.
    let expect = vec2(450.0 - 12.0 + 32.0 - 150.0 * 0.15, 540.0 + 8.0 + 60.0 * 0.15);
    assert!(ends[0].distance(expect) < 0.01, "{ends:?}");
}

#[test]
fn pixel_perfect_follows_the_window_size() {
    Game::new("retro", 1366, 768).run_headless_with(1, |ctx| {
        let pixels = PixelPerfect::new(320.0, 180.0);
        ctx.camera.look_at(vec2(160.3, 90.7));
        pixels.apply(&mut ctx.camera);
        assert_eq!(ctx.camera.zoom, 4.0, "the largest whole scale that fits");
        assert_eq!(
            ctx.camera.position,
            ctx.camera.position.round(),
            "on the art pixel grid"
        );
        let bars = pixels.screen_rect(ctx.camera.viewport());
        assert_eq!(bars.size(), vec2(1280.0, 720.0));
        // A sprite placed by hand sits on the same grid.
        let coin = pixels.snap_point(vec2(10.4, 3.6), ctx.camera.zoom);
        assert_eq!(coin, vec2(10.0, 4.0));
    });
}

#[test]
fn a_shaken_camera_returns_to_rest_when_the_trauma_is_gone() {
    let mut shake = CameraShake::default();
    shake.add_trauma(1.0);
    let rest = vec2(100.0, 100.0);
    let mut moved = 0.0f32;
    Game::new("shake", 320, 180)
        .fixed_hz(60)
        .headless_frames(true)
        .system(move |ctx: &mut Ctx| {
            shake.update(ctx.time.frame_dt());
            ctx.camera.look_at(rest);
            shake.apply_2d(&mut ctx.camera);
            moved = moved.max(ctx.camera.center().distance(rest));
            if ctx.time.frame() > 70 {
                assert_eq!(ctx.camera.center(), rest, "a second of decay ends the shake");
                assert!(moved > 1.0, "it shook first");
            }
        })
        .run_headless(80);
}

#[test]
fn a_shake_can_drive_a_camera_of_the_games_own() {
    // A game with its own camera code reads the offsets instead of `apply_2d`.
    let mut shake = CameraShake::default();
    assert_eq!(shake.offset_2d(), Vec2::ZERO);
    shake.add_trauma(1.0);
    let (mut moved, mut turned) = (0.0f32, 0.0f32);
    for _ in 0..30 {
        shake.update(1.0 / 60.0);
        let (offset, angles) = (shake.offset_2d(), shake.angles());
        assert!(offset.abs().cmple(shake.max_offset).all(), "{offset}");
        assert!(angles.abs().cmple(shake.max_angles).all(), "{angles}");
        moved = moved.max(offset.length());
        turned = turned.max(angles.length());
    }
    assert!(moved > 0.0 && turned > 0.0);
    for _ in 0..60 {
        shake.update(1.0 / 60.0);
    }
    assert_eq!((shake.offset_2d(), shake.angles()), (Vec2::ZERO, Vec3::ZERO));
}

/// Runs a third-person camera with [`Behind`] for `seconds` at `hz`, for a
/// character that runs `wish` as its player sees it, and gives the camera's
/// yaw and how far it turned in all.
#[cfg(feature = "3d")]
fn run_behind(hz: u32, seconds: u32, wish: Vec2) -> (f32, f32) {
    use ponko::d3::{Behind, ThirdPersonCamera, Transform};
    let out = Rc::new(RefCell::new((0.0, 0.0f32)));
    let seen = out.clone();
    let mut rig = ThirdPersonCamera {
        behind: Some(Behind::default()),
        ..default()
    };
    let mut hero = Transform::default();
    Game::new("behind", 640, 360)
        .fixed_hz(hz)
        .headless_frames(true)
        .system(move |ctx: &mut Ctx| {
            let dt = ctx.time.frame_dt();
            let velocity = rig.walk_direction(wish) * 5.0;
            hero.position += velocity * dt;
            let before = rig.yaw;
            rig.follow(&mut ctx.scene3d.camera, &hero, velocity, dt);
            let (yaw, turned) = &mut *seen.borrow_mut();
            (*yaw, *turned) = (rig.yaw, *turned + (rig.yaw - before).abs());
        })
        .run_headless(u64::from(hz * seconds));
    out.take()
}

#[cfg(feature = "3d")]
#[test]
fn the_third_person_camera_comes_round_but_never_spins() {
    // Forward and "back", straight or nearly: nothing to come round to.
    for back in [vec2(0.0, -1.0), vec2(0.0, 1.0), vec2(0.5, 1.0), vec2(-0.5, 1.0)] {
        assert_eq!(run_behind(60, 10, back), (0.0, 0.0), "{back}");
    }
    // To the side it goes round, as far at every frame rate.
    let ends = [30, 60, 144].map(|hz| run_behind(hz, 3, vec2(-1.0, 0.0)).0);
    assert!(ends[0] > 0.5, "to the left: {ends:?}");
    assert!(ends.iter().all(|e| (e - ends[2]).abs() < 0.06), "{ends:?}");
}

#[cfg(feature = "3d")]
#[test]
fn a_vehicle_has_its_camera_behind_it_and_the_player_can_look_around() {
    use ponko::d3::{Behind, ThirdPersonCamera, Transform};
    Game::new("car", 640, 360).run_headless_with(0, |ctx| {
        let camera = &mut ctx.scene3d.camera;
        let mut rig = ThirdPersonCamera {
            behind: Some(Behind::vehicle()),
            ..default()
        };
        let mut car = Transform {
            rotation: Quat::from_rotation_y(1.0),
            ..Transform::default()
        };
        let mut drive = |rig: &mut ThirdPersonCamera, speed: f32, seconds: u32| {
            for _ in 0..seconds * 60 {
                let velocity = car.forward() * speed;
                car.position += velocity / 60.0;
                rig.follow(camera, &car, velocity, 1.0 / 60.0);
            }
            camera.fov_y
        };
        let still = drive(&mut rig, 0.0, 2);
        assert_eq!(rig.yaw, 0.0, "a parked car turns nothing");
        let fast = drive(&mut rig, 30.0, 4);
        assert!((rig.yaw - 1.0).abs() < 1e-2, "behind the car: {}", rig.yaw);
        assert!((rig.pitch + 0.25).abs() < 1e-2);
        assert!((fast - still - 8f32.to_radians()).abs() < 1e-3, "wider at speed");
        assert!((drive(&mut rig, 0.0, 4) - still).abs() < 1e-4, "and back");
        rig.look(vec2(400.0, 0.0));
        rig.kick(0.1, 0.1);
        assert!((rig.yaw - 0.0).abs() < 1e-2);
        drive(&mut rig, 30.0, 5);
        assert!((rig.yaw - 1.0).abs() < 1e-2, "back after a while: {}", rig.yaw);
        drive(&mut rig, -6.0, 5);
        let back = rig.flat_forward().dot(Quat::from_rotation_y(1.0) * Vec3::Z);
        assert!(back > 0.999, "backing up it looks back: {back}");
    });
}

/// The hero: moved 2 units right every tick.
#[derive(Clone, Copy, Component)]
struct Runner;

fn run_right(ctx: &mut Ctx) {
    ctx.world
        .query::<(&mut d2::Transform, &Runner)>()
        .for_each(|(t, _)| t.position.x += 2.0);
}

/// The hero dies far from the start and the level is loaded again: the hero
/// has the id it had, and the camera must not sail back.
#[test]
fn a_loaded_level_cuts_the_camera_to_its_hero() {
    let centers = Rc::new(RefCell::new(Vec::new()));
    let seen = centers.clone();
    Game::new("again", 640, 360)
        .headless_frames(true)
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 20 {
                ctx.load_scene("level.json").unwrap();
            }
        })
        .add(Phase::Late, move |ctx: &mut Ctx| {
            let rig = ctx.world.resource::<FollowCamera>();
            assert_eq!(rig.smoothing, 0.7, "the rig is still the game's");
            seen.borrow_mut().push(ctx.camera.center());
        })
        .run_headless_with(30, |ctx| {
            let start = vec2(400.0, 200.0);
            let hero = ctx.world.spawn((d2::Transform::at(start), CameraTarget));
            let level = ctx.world.save().unwrap().to_string();
            ctx.assets
                .add_source(ponko::assets::MemorySource::new("mem").with("level.json", level));
            ctx.world.insert_resource(FollowCamera::default().with_smoothing(0.7));
            ctx.world.get_mut::<d2::Transform>(hero).unwrap().position.x = 3400.0;
        });
    let centers = centers.take();
    assert_eq!(centers[10], vec2(3400.0, 200.0));
    assert_eq!(centers.last(), Some(&vec2(400.0, 200.0)), "{centers:?}");
}

#[test]
fn a_follow_camera_resource_follows_the_camera_target_with_no_camera_system() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let seen = log.clone();
    Game::new("fed", 640, 360)
        .headless_frames(true)
        .sim_system(run_right)
        // Late systems see the camera the engine placed this frame.
        .add(Phase::Late, move |ctx: &mut Ctx| {
            let hero = ctx
                .world
                .query::<(&d2::Transform, &Runner)>()
                .iter()
                .next()
                .unwrap()
                .0
                .position;
            seen.borrow_mut().push((hero, ctx.camera.center()));
        })
        .run_headless_with(30, |ctx| {
            ctx.world.insert_resource(FollowCamera::default().with_smoothing(0.0));
            ctx.world
                .spawn((d2::Transform::at(vec2(100.0, 50.0)), Runner, CameraTarget));
        });
    let log = log.borrow();
    assert_eq!(log.len(), 30);
    for (hero, center) in log.iter() {
        assert!(hero.distance(*center) < 1e-3, "on the hero: {center} for {hero}");
    }
    assert!(log.last().unwrap().0.x > 150.0, "the hero ran");
}

#[test]
fn a_new_camera_target_is_cut_to_and_no_target_leaves_the_camera_alone() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let seen = log.clone();
    let mut tick = 0;
    Game::new("cut", 640, 360)
        .headless_frames(true)
        .sim_system(run_right)
        .sim_system(move |ctx: &mut Ctx| {
            tick += 1;
            let heroes: Vec<Entity> = ctx.world.query::<(Entity, &Runner)>().iter().map(|(e, _)| e).collect();
            if tick == 20 {
                // Lost: no target for a while; the game shows a spot of its own.
                for e in heroes {
                    ctx.world.despawn(e);
                }
                ctx.camera.look_at(vec2(-500.0, -500.0));
            } else if tick == 30 {
                // Respawned far away.
                ctx.world
                    .spawn((d2::Transform::at(vec2(3000.0, 50.0)), Runner, CameraTarget));
            }
        })
        .add(Phase::Late, move |ctx: &mut Ctx| {
            let hero = ctx
                .world
                .query::<(&d2::Transform, &Runner)>()
                .iter()
                .next()
                .map(|(t, _)| t.position);
            seen.borrow_mut().push((hero, ctx.camera.center()));
        })
        .run_headless_with(40, |ctx| {
            ctx.world.insert_resource(FollowCamera::default().with_smoothing(0.42));
            ctx.world
                .spawn((d2::Transform::at(vec2(100.0, 50.0)), Runner, CameraTarget));
        });
    let log = log.borrow();
    // The first frame cuts to the hero; then the camera eases after it, behind.
    let (hero, center) = log[0];
    assert!(hero.unwrap().distance(center) < 1e-3, "{log:?}");
    let (hero, center) = log[15];
    assert!(center.x < hero.unwrap().x - 1.0, "easing behind the runner: {log:?}");
    // No target: the game's own camera position stays.
    for (hero, center) in &log[20..29] {
        assert!(
            hero.is_none() && center.distance(vec2(-500.0, -500.0)) < 1e-3,
            "{log:?}"
        );
    }
    // The new target is cut to, not eased to from across the level.
    let (hero, center) = log[29];
    assert!(hero.unwrap().distance(center) < 1e-3, "{log:?}");
}

#[test]
fn the_follow_camera_keeps_a_pixel_perfect_grid() {
    Game::new("retro", 1280, 720).run_headless_with(1, |ctx| {
        let mut follow = FollowCamera::default()
            .with_smoothing(0.17)
            .with_pixel_perfect(PixelPerfect::new(320.0, 180.0))
            .with_bounds(Rect::new(0.0, 0.0, 1000.0, 180.0));
        follow.update(&mut ctx.camera, vec2(10.3, 90.0), 0.0);
        assert_eq!(ctx.camera.zoom, 4.0);
        // The bounds were applied at the zoom: the left edge of the level.
        assert_eq!(ctx.camera.visible_rect().min.x, 0.0);
        for i in 1..20 {
            follow.update(&mut ctx.camera, vec2(10.3 + 7.7 * i as f32, 90.0), 1.0 / 60.0);
            assert_eq!(ctx.camera.position, ctx.camera.position.round());
        }
    });
}

#[cfg(feature = "3d")]
mod three {
    use super::*;
    use ponko::d3::{OrbitCamera, ThirdPersonCamera};

    /// Where the third-person camera is after half a second of a character
    /// running at a steady speed while the player turns the view.
    fn chase_at(hz: u32) -> (Vec3, Quat) {
        let out = Rc::new(RefCell::new((Vec3::ZERO, Quat::IDENTITY)));
        let seen = out.clone();
        let mut rig = ThirdPersonCamera {
            follow_smoothing: 0.1,
            ..default()
        };
        let mut orbit = OrbitCamera::new(Vec3::ZERO, 8.0);
        orbit.smoothing = 0.1;
        let mut frames = 0u32;
        Game::new("chase", 800, 600)
            .fixed_hz(hz)
            .headless_frames(true)
            .system(move |ctx: &mut Ctx| {
                let t = frames as f32 / hz as f32; // the first frame is at 0 s
                frames += 1;
                let dt = ctx.time.frame_dt();
                // Half a radian a second of mouse motion, spread over the
                // frames (none before the first).
                let moving = if t > 0.0 { dt } else { 0.0 };
                rig.look(vec2(0.5 / rig.sensitivity * moving, 0.0));
                rig.update(&mut ctx.scene3d.camera, vec3(3.0, 0.0, -5.0) * t, dt);
                let chase = (ctx.scene3d.camera.position, ctx.scene3d.camera.rotation);
                // And an orbit panning steadily, on another camera.
                let mut other = ctx.scene3d.camera;
                orbit.target += vec3(1.0, 0.0, 0.5) * moving;
                orbit.update(&mut other, dt);
                *seen.borrow_mut() = (chase.0 + other.position, chase.1);
            })
            .run_headless(u64::from(hz / 2) + 1);
        out.take()
    }

    #[test]
    fn the_3d_rigs_are_where_they_were_at_30_60_and_144_hz() {
        let ends = [30, 60, 144].map(chase_at);
        for (p, r) in &ends[1..] {
            assert!(p.distance(ends[0].0) < 1e-3, "{ends:?}");
            assert!(r.abs_diff_eq(ends[0].1, 1e-5), "{ends:?}");
        }
    }

    #[test]
    fn world_and_screen_points_convert_both_ways_on_the_game_camera() {
        Game::new("pick", 1280, 720).run_headless_with(1, |ctx| {
            let cam = &mut ctx.scene3d.camera;
            cam.position = vec3(4.0, 8.0, 12.0);
            cam.look_at(Vec3::ZERO);
            let ground = cam.screen_to_ground(vec2(640.0, 360.0), 0.0).unwrap();
            assert!(ground.abs_diff_eq(Vec3::ZERO, 1e-3), "{ground}");
            let back = cam.world_to_screen(ground).unwrap();
            assert!(back.abs_diff_eq(vec2(640.0, 360.0), 1e-2));
            let p = cam.screen_to_world(vec2(100.0, 650.0), 5.0);
            assert!(cam.world_to_screen(p).unwrap().abs_diff_eq(vec2(100.0, 650.0), 1e-2));
        });
    }

    #[test]
    fn rigs_take_obstacles_and_panning_from_the_game() {
        // An editor view: panned by the keyboard rather than the mouse.
        let mut orbit = OrbitCamera::new(Vec3::ZERO, 8.0);
        orbit.pan(2.0, 1.0);
        // At yaw 0 right is +X; up is the view's, tilted by the pitch.
        assert!((orbit.target.x - 2.0).abs() < 1e-5, "{}", orbit.target);
        assert!((vec2(orbit.target.y, orbit.target.z).length() - 1.0).abs() < 1e-5 && orbit.target.y > 0.0);
        // A game without 3D physics: the room's back wall, at z = 2, is the only obstacle.
        let mut rig = ThirdPersonCamera {
            pitch: 0.0,
            follow_smoothing: 0.0,
            ..default()
        };
        Game::new("room", 800, 600).run_headless_with(0, move |ctx| {
            let camera = &mut ctx.scene3d.camera;
            for _ in 0..240 {
                rig.update_with(camera, Vec3::ZERO, 1.0 / 60.0, |from, dir, max| {
                    (dir.z > 0.0).then(|| (2.0 - from.z) / dir.z).filter(|&d| d < max)
                });
            }
            assert!(
                (camera.position.z - 2.0).abs() < 1e-3,
                "stops at the wall: {}",
                camera.position
            );
        });
    }

    #[cfg(feature = "physics3d")]
    #[test]
    fn the_third_person_camera_stays_in_front_of_walls() {
        use ponko::d3::{Character, Collider, QueryFilter, RigidBody, Transform};
        let log = Rc::new(RefCell::new(Vec::new()));
        let seen = log.clone();
        let mut rig = ThirdPersonCamera {
            pitch: 0.0,
            ..default()
        };
        Game::new("cave", 800, 600)
            .physics3d(Vec3::ZERO)
            .headless_frames(true)
            .system(move |ctx: &mut Ctx| {
                let hero = ctx
                    .world
                    .query::<(Entity, &Transform, &Character)>()
                    .iter()
                    .next()
                    .map(|(e, t, _)| (e, t.position));
                if let Some((who, at)) = hero {
                    let filter = QueryFilter::default().exclude(who);
                    let dt = ctx.time.frame_dt();
                    rig.update_with_physics(&mut ctx.scene3d.camera, at, &ctx.physics3d, filter, dt);
                    seen.borrow_mut().push((ctx.time.frame(), ctx.scene3d.camera.position));
                }
            })
            .sim_system(|ctx: &mut Ctx| {
                if ctx.time.sim_tick() == 30 {
                    // The wall goes: the camera eases back out.
                    let walls: Vec<Entity> = ctx
                        .world
                        .query::<(Entity, &Collider)>()
                        .iter()
                        .map(|(e, _)| e)
                        .collect();
                    let walls: Vec<Entity> = walls
                        .into_iter()
                        .filter(|&e| ctx.world.get::<Character>(e).is_none())
                        .collect();
                    for w in walls {
                        ctx.world.despawn(w);
                    }
                }
            })
            .run_headless_with(120, |ctx| {
                ctx.world.spawn((Transform::default(), Character::new(1.8, 0.35)));
                // A wall whose near face is 2 units behind the hero's head.
                let wall = Transform::at(vec3(0.0, 1.5, 2.5));
                ctx.world
                    .spawn((wall, RigidBody::fixed(), Collider::cuboid(vec3(10.0, 10.0, 1.0))));
            });
        let log = log.borrow();
        let near = log.iter().find(|(f, _)| *f == 20).unwrap().1;
        assert!(
            near.z <= 2.0 - rig.collision_radius + 1e-2 && near.z > 1.0,
            "in front of the wall: {near}"
        );
        let far = log.last().unwrap().1;
        // 1.5 s after the wall went: 7.5 half-lives of easing out.
        assert!((far.z - rig.distance).abs() < 0.02, "back out to its distance: {far}");
    }
    #[test]
    fn three_d_rig_resources_follow_the_camera_target() {
        use ponko::d3::{FirstPersonCamera, Transform};
        let at = vec3(4.0, 0.0, -2.0);
        // Third person, sticking to the target: where the rig puts the camera itself.
        let rig = ThirdPersonCamera {
            follow_smoothing: 0.0,
            ..default()
        };
        let seen = Rc::new(RefCell::new(None));
        let out = seen.clone();
        Game::new("chase", 800, 600)
            .headless_frames(true)
            .add(Phase::Late, move |ctx: &mut Ctx| {
                let mut expected = ctx.scene3d.camera;
                let mut fresh = rig;
                fresh.update(&mut expected, at, 0.0);
                *out.borrow_mut() = Some((ctx.scene3d.camera, expected));
            })
            .run_headless_with(3, move |ctx| {
                ctx.world.insert_resource(rig);
                ctx.world.spawn((Transform::at(at), CameraTarget));
            });
        let (camera, expected) = seen.borrow().unwrap();
        assert!(
            camera.position.abs_diff_eq(expected.position, 1e-4),
            "{} vs {}",
            camera.position,
            expected.position
        );
        assert!(camera.rotation.abs_diff_eq(expected.rotation, 1e-5));
        assert!(camera.position.z > at.z + 1.0, "behind the target");
        // First person: at the eye, `height` above the target.
        let seen = Rc::new(RefCell::new(None));
        let out = seen.clone();
        Game::new("walk", 800, 600)
            .headless_frames(true)
            .add(Phase::Late, move |ctx: &mut Ctx| {
                *out.borrow_mut() = Some(ctx.scene3d.camera)
            })
            .run_headless_with(2, move |ctx| {
                let eyes = FirstPersonCamera { yaw: 0.5, ..default() };
                ctx.world.insert_resource(eyes);
                ctx.world.spawn((Transform::at(at), CameraTarget));
            });
        let camera = seen.borrow().unwrap();
        assert!(
            camera.position.abs_diff_eq(at + Vec3::Y * 1.6, 1e-5),
            "{}",
            camera.position
        );
        assert!(
            camera.forward().x < -0.4,
            "turned left by the yaw: {}",
            camera.forward()
        );
    }

    #[cfg(feature = "physics3d")]
    #[test]
    fn with_its_back_to_a_wall_the_hero_is_looked_at_from_above() {
        use ponko::d3::{Character, Collider, RigidBody, Transform};
        // (over_head, shoulder, height of the ceiling) to where the camera ends up.
        let camera_at = |over_head: f32, shoulder: f32, ceiling: f32| {
            let mut rig = ThirdPersonCamera::default();
            (rig.over_head, rig.shoulder) = (over_head, shoulder);
            let seen = Rc::new(RefCell::new(None));
            let out = seen.clone();
            Game::new("cave", 800, 600)
                .physics3d(Vec3::ZERO)
                .headless_frames(true)
                .add(Phase::Late, move |ctx: &mut Ctx| {
                    *out.borrow_mut() = Some(ctx.scene3d.camera)
                })
                .run_headless_with(60, move |ctx| {
                    ctx.world.insert_resource(rig);
                    ctx.world
                        .spawn((Transform::default(), Character::new(1.8, 0.35), CameraTarget));
                    // Its near face 0.4 behind the hero.
                    let wall = Transform::at(vec3(0.0, 0.0, 0.9));
                    ctx.world
                        .spawn((wall, RigidBody::fixed(), Collider::cuboid(vec3(20.0, 20.0, 1.0))));
                    let above = Transform::at(vec3(0.0, ceiling + 0.5, 0.0));
                    ctx.world
                        .spawn((above, RigidBody::fixed(), Collider::cuboid(vec3(20.0, 1.0, 20.0))));
                });
            seen.borrow().unwrap()
        };
        let camera = camera_at(1.2, 0.0, 5.0);
        let at = camera.position;
        assert!(
            at.y > 2.3 && at.z > 0.0 && at.z < 0.21,
            "over the head, before the wall: {at}"
        );
        assert!(camera.forward().y < -0.5, "looks down: {}", camera.forward());
        let low = camera_at(1.2, 0.0, 2.2).position;
        assert!(low.y > 1.8 && low.y < 2.01, "below the ceiling: {low}");
        for (over_head, shoulder) in [(0.0, 0.0), (1.2, 0.5)] {
            let at = camera_at(over_head, shoulder, 5.0).position;
            assert!(at.y < 1.65, "stays: {at}");
        }
    }

    #[cfg(feature = "physics3d")]
    #[test]
    fn a_fed_third_person_camera_stays_in_front_of_walls_but_not_its_targets_own_collider() {
        use ponko::d3::{Character, Collider, RigidBody, Transform};
        let seen = Rc::new(RefCell::new(None));
        let out = seen.clone();
        let rig = ThirdPersonCamera {
            pitch: 0.0,
            ..default()
        };
        Game::new("cave", 800, 600)
            .physics3d(Vec3::ZERO)
            .headless_frames(true)
            .add(Phase::Late, move |ctx: &mut Ctx| {
                *out.borrow_mut() = Some(ctx.scene3d.camera.position)
            })
            .run_headless_with(10, move |ctx| {
                ctx.world.insert_resource(rig);
                // The character's own capsule is around the pivot: not a wall.
                ctx.world
                    .spawn((Transform::default(), Character::new(1.8, 0.35), CameraTarget));
                let wall = Transform::at(vec3(0.0, 1.5, 2.5));
                ctx.world
                    .spawn((wall, RigidBody::fixed(), Collider::cuboid(vec3(10.0, 10.0, 1.0))));
            });
        let at = seen.borrow().unwrap();
        assert!(
            at.z <= 2.0 - rig.collision_radius + 1e-2 && at.z > 1.0,
            "in front of the wall: {at}"
        );
    }

    #[cfg(feature = "physics3d")]
    use ponko::d3::{Character, Collider, RigidBody, Transform};

    /// Where the fed camera ends up behind a hero with `behind` spawned
    /// between them, 2 units back.
    #[cfg(feature = "physics3d")]
    fn chase_with(rig: ThirdPersonCamera, behind: impl FnOnce(&mut Ctx, Entity, Transform) + 'static) -> f32 {
        let seen = Rc::new(RefCell::new(None));
        let out = seen.clone();
        Game::new("chase", 800, 600)
            .collision_layers(CollisionLayers::new(["leaves"]))
            .physics3d(Vec3::ZERO)
            .headless_frames(true)
            .add(Phase::Late, move |ctx: &mut Ctx| {
                *out.borrow_mut() = Some(ctx.scene3d.camera.position.z)
            })
            .run_headless_with(5, move |ctx| {
                ctx.world.insert_resource(rig);
                let hero = ctx
                    .world
                    .spawn((Transform::default(), Character::new(1.8, 0.35), CameraTarget));
                behind(ctx, hero, Transform::at(vec3(0.0, 1.5, 2.0)));
            });
        seen.borrow().unwrap()
    }

    #[cfg(feature = "physics3d")]
    #[test]
    fn only_walls_move_a_fed_third_person_camera_and_the_rig_says_what_they_are() {
        let mut rig = ThirdPersonCamera {
            pitch: 0.0,
            ..default()
        };
        let far = |z: f32| (z - 5.0).abs() < 1e-3;
        let near = |z: f32| z < 2.0;
        let solid = || Collider::cuboid(vec3(4.0, 4.0, 0.4));

        let enemy = |ctx: &mut Ctx, _: Entity, at: Transform| {
            let at = Transform::at(at.position - Vec3::Y * 0.9);
            ctx.world.spawn((at, Character::new(1.8, 0.35)));
        };
        let barrel = move |ctx: &mut Ctx, _: Entity, at: Transform| {
            ctx.world.spawn((at, RigidBody::dynamic(), solid()));
        };
        let door = move |ctx: &mut Ctx, _: Entity, at: Transform| {
            ctx.world.spawn((at, RigidBody::kinematic(), solid()));
        };
        let sword = move |ctx: &mut Ctx, hero: Entity, at: Transform| {
            let sword = ctx.world.spawn((at, RigidBody::kinematic(), solid()));
            ctx.world.set_parent(sword, hero).unwrap();
        };
        let leaves = move |ctx: &mut Ctx, _: Entity, at: Transform| {
            ctx.world.spawn((at, RigidBody::fixed(), solid().layer("leaves")));
        };
        assert!(far(chase_with(rig, enemy)), "an enemy");
        assert!(far(chase_with(rig, barrel)), "a barrel");
        assert!(far(chase_with(rig, sword)), "the hero's sword");
        assert!(near(chase_with(rig, door)), "a door");
        assert!(near(chase_with(rig, leaves)), "every layer counts at first");

        let mut through = rig;
        through.walls = ["default"].into();
        assert!(far(chase_with(through, leaves)), "not that layer");
        assert!(near(chase_with(through, door)));

        rig.stopped_by_bodies = true;
        assert!(near(chase_with(rig, enemy)));
        assert!(near(chase_with(rig, barrel)));
        assert!(far(chase_with(rig, sword)), "never the hero's own");
    }

    /// Under a ceiling right over the head, back to a wall, the camera has no
    /// room but inside the head: the hero and the sword aren't drawn there.
    #[cfg(feature = "physics3d")]
    #[test]
    fn a_camera_inside_the_heros_head_does_not_draw_the_hero() {
        use ponko::d3::{Character, Collider, RigidBody, Transform};
        // How many entities aren't drawn, under a ceiling this high.
        let left_out = |ceiling: f32, hide_within: f32| {
            let seen = Rc::new(RefCell::new(0));
            let out = seen.clone();
            Game::new("cellar", 800, 600)
                .physics3d(Vec3::ZERO)
                .headless_frames(true)
                .add(Phase::Late, move |ctx: &mut Ctx| {
                    *out.borrow_mut() = ctx.scene3d.around_camera.len();
                })
                .run_headless_with(30, move |ctx| {
                    ctx.world.insert_resource(ThirdPersonCamera {
                        hide_within,
                        ..default()
                    });
                    let hero = ctx
                        .world
                        .spawn((Transform::default(), Character::new(1.8, 0.3), CameraTarget));
                    let sword = ctx.world.spawn((Transform::at(vec3(0.4, 1.0, 0.0)),));
                    ctx.world.set_parent(sword, hero).unwrap();
                    let slab = Collider::cuboid(vec3(10.0, 0.5, 10.0));
                    let above = Transform::at(vec3(0.0, ceiling + 0.5, 0.0));
                    ctx.world.spawn((above, RigidBody::fixed(), slab));
                    let wall = Collider::cuboid(vec3(10.0, 10.0, 0.5));
                    ctx.world
                        .spawn((Transform::at(vec3(0.0, 0.0, 0.9)), RigidBody::fixed(), wall));
                });
            let n = *seen.borrow();
            n
        };
        assert_eq!(left_out(1.9, 0.9), 2, "the hero and the sword");
        assert_eq!(left_out(1.9, 0.0), 0, "always drawn");
        assert_eq!(left_out(6.0, 0.9), 0, "room to look over the head");
    }

    #[cfg(feature = "physics3d")]
    #[test]
    fn over_the_shoulder_the_camera_stays_on_the_heros_side_of_a_wall() {
        let seen = Rc::new(RefCell::new(None));
        let out = seen.clone();
        let mut rig = ThirdPersonCamera::default();
        (rig.shoulder, rig.pitch) = (0.5, 0.0);
        Game::new("cover", 800, 600)
            .physics3d(Vec3::ZERO)
            .headless_frames(true)
            .add(Phase::Late, move |ctx: &mut Ctx| {
                *out.borrow_mut() = Some(ctx.scene3d.camera.position)
            })
            .run_headless_with(5, move |ctx| {
                ctx.world.insert_resource(rig);
                ctx.world
                    .spawn((Transform::default(), Character::new(1.8, 0.3), CameraTarget));
                // Thin enough for the camera to be past it at the shoulder.
                let wall = Transform::at(vec3(0.36, 1.5, 0.0));
                let shape = Collider::cuboid(vec3(0.02, 10.0, 20.0));
                ctx.world.spawn((wall, RigidBody::fixed(), shape));
            });
        let at = seen.borrow().unwrap();
        assert!(at.x > 0.1 && at.x <= 0.15, "beside the head, not in the wall: {at}");
        assert!((at.z - 5.0).abs() < 1e-2, "with all its distance: {at}");
    }
}

/// A one-screen room, one beside it that is glided to, and a cellar far away
/// with an alcove in it. The hero is put where `path` says, a frame each; the
/// camera's middle in each frame. The world is saved in frame `save_at` and
/// loaded again five frames later.
fn through_rooms(path: Vec<Vec2>, save_at: Option<usize>) -> Vec<Vec2> {
    use ponko::reflect::WorldReflect as _;
    let seen = Rc::new(RefCell::new(Vec::new()));
    let out = seen.clone();
    let name = format!("ponko-test-camera-areas-{}-{save_at:?}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    let (mut frame, frames) = (0, path.len() as u64);
    Game::new("rooms", 320, 180)
        .data_dir(&dir)
        .headless_frames(true)
        .setup(|ctx| {
            let bounds = Rect::new(-5000.0, -5000.0, 10_000.0, 10_000.0);
            ctx.world.insert_resource(FollowCamera::default().with_bounds(bounds));
            for (at, scale, area) in [
                (vec2(160.0, 90.0), 1.0, r#"{ "size": [320, 180] }"#),
                (vec2(480.0, 90.0), 2.0, r#"{ "size": [160, 90], "glide": 0.5 }"#),
                (vec2(2000.0, 0.0), 1.0, r#"{ "size": [1000, 600], "glide": 0.5 }"#),
                (vec2(2000.0, 0.0), 1.0, r#"{ "size": [320, 180], "offset": [0, 90] }"#),
            ] {
                let mut place = d2::Transform::at(at);
                place.scale = Vec2::splat(scale);
                let room = ctx.world.spawn((place,));
                let area = serde_json::from_str(area).unwrap();
                ctx.world.set_json(room, "CameraArea2D", area).unwrap();
            }
            ctx.world.spawn((d2::Transform::default(), CameraTarget));
        })
        .system(move |ctx: &mut Ctx| {
            if save_at == Some(frame) {
                ctx.save_world("rooms").unwrap();
            }
            if save_at.is_some_and(|at| at + 5 == frame) {
                ctx.load_world("rooms").unwrap();
            } else {
                let hero = ctx.world.query::<&mut d2::Transform>().filter::<With<CameraTarget>>();
                hero.single().unwrap().position = path[frame.min(path.len() - 1)];
            }
            frame += 1;
        })
        .add(Phase::Late, move |ctx: &mut Ctx| {
            out.borrow_mut().push(ctx.camera.center());
        })
        .run_headless(frames);
    let _ = std::fs::remove_dir_all(&dir);
    seen.take()
}

#[test]
fn the_camera_stays_in_the_room_its_target_is_in() {
    let (first, second) = (vec2(160.0, 90.0), vec2(480.0, 90.0));
    let mut path = vec![vec2(300.0, 20.0); 5]; // in the first room, at its edge
    path.extend([vec2(330.0, 20.0); 40]); // walks into the second, which glides
    path.extend([vec2(310.0, 20.0); 5]); // and back, which cuts
    path.extend([vec2(2000.0, -200.0); 5]); // a door to the cellar: too far to glide
    path.extend([vec2(2100.0, 100.0); 5]); // its alcove
    path.extend([vec2(-1000.0, 0.0); 5]); // outside of all
    let seen = through_rooms(path, None);
    assert_eq!(seen[..5], [first; 5]);
    let way = &seen[5..35];
    assert!(way[0].x < 170.0 && way[14].x > 300.0 && way[14].x < 340.0, "{way:?}");
    assert!(way.windows(2).all(|w| w[1].x > w[0].x), "{way:?}");
    assert_eq!(seen[40], second);
    assert_eq!(seen[45], first);
    // The cellar is larger than the view: it scrolls, and stops at its edge.
    assert_eq!(seen[50], vec2(2000.0, -200.0));
    assert_eq!(seen[55], vec2(2000.0, 90.0), "the smaller of two");
    assert_eq!(seen[60], vec2(-1000.0, 0.0), "as its own bounds say");
}

#[test]
fn a_load_shows_the_room_of_the_save() {
    let mut path = vec![vec2(300.0, 20.0); 5];
    path.extend([vec2(2000.0, -250.0); 6]);
    let seen = through_rooms(path, Some(2));
    assert_eq!(seen[6], vec2(2000.0, -210.0));
    assert_eq!(seen[7], vec2(160.0, 90.0), "in the frame of the load");
}
