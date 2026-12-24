//! Paths and what goes along them ([`ponko::path`]).
#![cfg(all(feature = "physics", feature = "physics3d"))]

use std::f32::consts::{FRAC_PI_2, TAU};

use ponko::prelude::*;
use ponko::{d2, d3};

#[derive(Component)]
struct Cargo;

/// A corner: 100 to the right, then 50 down.
fn corner() -> Path {
    Path::straight([vec2(0.0, 0.0), vec2(100.0, 0.0), vec2(100.0, 50.0)])
}

/// Where a follower of `path` is after each of `ticks` ticks (60 a second),
/// and which ends it told of.
fn walk(path: Path, ticks: u64, follow: fn(PathFollower) -> PathFollower) -> (Vec<Vec2>, Vec<bool>) {
    let mut world = Game::new("walk", 1, 1)
        .setup(move |ctx| {
            let path = ctx.world.spawn((d2::Transform::default(), path));
            let on = follow(PathFollower::new(path).speed(60.0));
            ctx.world.spawn((d2::Transform::default(), on));
            ctx.world.insert_resource((Vec::<Vec2>::new(), Vec::<bool>::new()));
        })
        .sim_system(|ctx: &mut Ctx| {
            let mut at = Vec2::ZERO;
            ctx.world
                .query::<(&PathFollower, &d2::Transform)>()
                .for_each(|(_, t)| at = t.position);
            let ends: Vec<bool> = ctx.events.read::<PathDone>().iter().map(|done| done.at_start).collect();
            let log = ctx.world.resource_mut::<(Vec<Vec2>, Vec<bool>)>();
            log.0.push(at);
            log.1.extend(ends);
        })
        .run_headless(ticks);
    std::mem::take(world.resource_mut::<(Vec<Vec2>, Vec<bool>)>())
}

#[test]
fn a_follower_keeps_its_speed_on_every_kind_of_path() {
    let points = [vec2(0.0, 0.0), vec2(30.0, 60.0), vec2(200.0, 10.0), vec2(220.0, 90.0)];
    let handles = points.map(|p| [vec2(-30.0, 0.0), p, vec2(30.0, 0.0)]);
    for path in [
        Path::smooth(points),
        Path::smooth(points).closed(),
        Path::with_handles(handles),
        Path::with_handles(handles).closed(),
    ] {
        let (at, _) = walk(path, 170, |f| f);
        for (tick, w) in at.windows(2).enumerate() {
            let step = w[0].distance(w[1]);
            assert!((0.97..=1.001).contains(&step), "tick {tick}: {step}");
        }
    }
}

#[test]
fn at_the_end_it_starts_again_turns_round_or_stops() {
    // 150 long, 1 a tick.
    let (at, ends) = walk(corner(), 160, |f| f);
    assert_eq!(at[119], vec2(100.0, 20.0));
    assert!(at[155].distance(vec2(6.0, 0.0)) < 1e-3, "{}", at[155]);
    assert_eq!(ends, [false]);

    let (at, ends) = walk(corner(), 310, |f| f.at_end(PathEnd::PingPong));
    assert!(at[159].distance(vec2(100.0, 40.0)) < 1e-3, "{}", at[159]);
    assert!(at[304].distance(vec2(5.0, 0.0)) < 1e-2, "{}", at[304]);
    assert_eq!(ends, [false, true], "once at each end");

    let (at, ends) = walk(corner(), 400, |f| f.at_end(PathEnd::Stop));
    assert_eq!(at[399], vec2(100.0, 50.0));
    assert_eq!(ends, [false], "it says it once");

    // Backwards from the middle.
    let (at, ends) = walk(corner(), 60, |f| f.speed(-60.0).from(30.0).at_end(PathEnd::Stop));
    assert_eq!((at[59], ends), (Vec2::ZERO, vec![true]));
}

#[test]
fn asking_a_path_by_distance_and_for_the_nearest_place() {
    let path = corner();
    assert_eq!(path.length(), 150.0);
    let spot = path.at(120.0);
    assert_eq!((spot.position, spot.direction), (vec3(100.0, 20.0, 0.0), Vec3::Y));
    assert_eq!(path.at(-5.0).position, Vec3::ZERO);
    assert_eq!(path.at(999.0).position, vec3(100.0, 50.0, 0.0));
    let near = path.nearest(vec2(108.0, 30.0));
    assert!((near.distance - 130.0).abs() < 1e-3, "{near:?}");
    assert!(near.position.distance(vec3(100.0, 30.0, 0.0)) < 1e-3, "{near:?}");

    // Round and round: 20 past the end is 20 along.
    let ring = Path::straight([vec3(0.0, 0.0, 0.0), vec3(40.0, 0.0, 0.0), vec3(40.0, 0.0, 40.0)]).closed();
    assert_eq!(ring.at(ring.length() + 20.0).position, vec3(20.0, 0.0, 0.0));
    let near = ring.nearest(vec3(18.0, 5.0, 22.0));
    assert!(near.distance > 80.0, "on the way back to the start: {near:?}");

    // A circle of four handles is one, almost.
    let k = 55.228;
    let circle = Path::with_handles([
        [vec2(0.0, k), vec2(-100.0, 0.0), vec2(0.0, -k)],
        [vec2(-k, 0.0), vec2(0.0, -100.0), vec2(k, 0.0)],
        [vec2(0.0, -k), vec2(100.0, 0.0), vec2(0.0, k)],
        [vec2(k, 0.0), vec2(0.0, 100.0), vec2(-k, 0.0)],
    ])
    .closed();
    assert!((circle.length() - TAU * 100.0).abs() < 1.0, "{}", circle.length());

    // Its own points are on it, however it bends between them.
    for path in [
        ring,
        circle,
        Path::smooth([vec2(0.0, 0.0), vec2(50.0, 80.0), vec2(90.0, 0.0)]),
    ] {
        for (i, point) in path.points().iter().enumerate() {
            let there = path.at(path.distance_of(i).unwrap()).position;
            assert!(there.distance(*point) < 1e-3, "{i}: {there} {point}");
        }
    }

    // Nothing to go along is no reason to fail.
    let none = Path::straight(Vec::<Vec2>::new());
    assert_eq!((none.length(), none.at(5.0).position), (0.0, Vec3::ZERO));
    let dot = Path::smooth([vec2(3.0, 4.0), vec2(3.0, 4.0)]);
    assert_eq!(dot.nearest(Vec2::ZERO).position, vec3(3.0, 4.0, 0.0));
}

#[test]
fn it_turns_along_the_path_and_keeps_to_its_side_wherever_the_path_is() {
    let mut world = Game::new("turn", 1, 1)
        .setup(|ctx| {
            // The path is turned a quarter: its right is down in the world.
            let base = d2::Transform::at(vec2(500.0, 0.0)).rotated(FRAC_PI_2);
            let path = ctx.world.spawn((base, corner()));
            let on = PathFollower::new(path).speed(60.0).turn_along().to_the_side(8.0);
            ctx.world.spawn((d2::Transform::default(), on));

            let points = [Vec3::ZERO, vec3(100.0, 0.0, 0.0)];
            let base = d3::Transform::at(vec3(0.0, 7.0, 0.0));
            let path = ctx.world.spawn((base, Path::straight(points)));
            let on = PathFollower::new(path).speed(60.0).turn_along().to_the_side(2.0);
            ctx.world.spawn((d3::Transform::default(), on));
        })
        .run_headless(30);
    let flat = *world
        .query::<(&d2::Transform, &PathFollower)>()
        .iter()
        .next()
        .unwrap()
        .0;
    assert!(flat.position.distance(vec2(492.0, 30.0)) < 1e-3, "{}", flat.position);
    assert!((flat.rotation - FRAC_PI_2).abs() < 1e-5, "{}", flat.rotation);
    let solid = *world
        .query::<(&d3::Transform, &PathFollower)>()
        .iter()
        .next()
        .unwrap()
        .0;
    // Going to +X, the right is +Z.
    assert!(
        solid.position.distance(vec3(30.0, 7.0, 2.0)) < 1e-3,
        "{}",
        solid.position
    );
    assert!((solid.rotation * Vec3::NEG_Z).distance(Vec3::X) < 1e-5);
}

#[test]
fn a_platform_on_a_path_carries_who_stands_on_it() {
    let mut world = Game::new("ride", 1, 1)
        .physics(vec2(0.0, 900.0))
        .physics3d(vec3(0.0, -20.0, 0.0))
        .setup(|ctx| {
            let path = Path::smooth([vec2(0.0, 100.0), vec2(150.0, 90.0), vec2(300.0, 100.0)]);
            let path = ctx.world.spawn((d2::Transform::default(), path));
            let slab = d2::Collider::rect(vec2(80.0, 10.0));
            let on = PathFollower::new(path).speed(60.0);
            let at = d2::Transform::at(vec2(0.0, 100.0));
            ctx.world.spawn((at, on, d2::RigidBody::kinematic(), slab));
            let crate_ = d2::Collider::rect(vec2(16.0, 16.0));
            let at = d2::Transform::at(vec2(0.0, 86.0));
            ctx.world.spawn((at, d2::RigidBody::dynamic(), crate_, Cargo));

            let path = Path::smooth([Vec3::ZERO, vec3(4.0, 0.2, 0.0), vec3(9.0, 0.0, 1.0)]);
            let path = ctx.world.spawn((d3::Transform::default(), path));
            let slab = d3::Collider::cuboid(vec3(3.0, 0.4, 3.0));
            let on = PathFollower::new(path).speed(1.5);
            ctx.world
                .spawn((d3::Transform::default(), on, d3::RigidBody::kinematic(), slab));
            let at = d3::Transform::at(vec3(0.0, 0.7, 0.0));
            let crate_ = d3::Collider::cuboid(Vec3::splat(1.0));
            ctx.world.spawn((at, d3::RigidBody::dynamic(), crate_, Cargo));
        })
        .run_headless(180);
    let mut cargo = world.query::<(&d2::Transform, &Cargo)>();
    let cargo = cargo.iter().next().unwrap().0.position;
    let mut slab = world.query::<(&d2::Transform, &PathFollower)>();
    let slab = slab.iter().next().unwrap().0.position;
    // Six behind from when it started off, and standing on it.
    assert!(
        slab.x > 170.0 && slab.distance(cargo + vec2(0.0, 13.0)) < 6.0,
        "{cargo} {slab}"
    );
    let mut cargo = world.query::<(&d3::Transform, &Cargo)>();
    let cargo = cargo.iter().next().unwrap().0.position;
    let mut slab = world.query::<(&d3::Transform, &PathFollower)>();
    let slab = slab.iter().next().unwrap().0.position;
    assert!(
        slab.x > 4.0 && slab.distance(cargo - vec3(0.0, 0.7, 0.0)) < 0.2,
        "{cargo} {slab}"
    );
}

#[test]
fn a_saved_level_has_its_path_and_who_is_on_the_way() {
    let mut world = Game::new("save", 1, 1)
        .setup(|ctx| {
            let path = Path::with_handles([
                [Vec2::ZERO, vec2(0.0, 0.0), vec2(40.0, 0.0)],
                [vec2(0.0, -40.0), vec2(90.0, 90.0), Vec2::ZERO],
            ]);
            let path = ctx.world.spawn((d2::Transform::default(), path));
            let on = PathFollower::new(path).speed(60.0).at_end(PathEnd::PingPong);
            ctx.world.spawn((d2::Transform::default(), on));
        })
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 20 {
                let saved = ctx.world.save().expect("saves");
                ctx.world.load(&saved).expect("loads");
            }
        })
        .run_headless(60);
    let (path, at) = world
        .query::<(&PathFollower, &d2::Transform)>()
        .iter()
        .map(|(f, t)| (f.path, t.position))
        .next()
        .unwrap();
    let path = world.get::<Path>(path).expect("the follower knows its path");
    assert_eq!(path.curve(), PathCurve::Handles);
    let now = path.nearest(at);
    assert!((now.distance - 60.0).abs() < 1.5, "{now:?}");
}

#[test]
fn a_road_its_traffic_and_its_noise_follow_the_same_line() {
    use ponko::audio::AmbientShape;
    use ponko::render::{InstancePath, MeshData, SweepOptions};
    let path = Path::smooth([Vec3::ZERO, vec3(40.0, 0.0, 10.0), vec3(60.0, 0.0, 60.0)]);
    let cars = InstancePath::from(&path);
    assert!((cars.length() - path.length()).abs() < 0.01);
    let road = MeshData::sweep(
        &path.line(),
        &[vec2(-2.0, 0.0), vec2(2.0, 0.0)],
        &SweepOptions::default(),
    );
    let road = road.expect("a road along the path");
    let half = path.at(path.length() / 2.0).position;
    let near = road.positions.iter().map(|p| Vec3::from(*p).distance(half));
    assert!(near.fold(f32::INFINITY, f32::min) < 2.5);
    let noise = AmbientShape::from(&path).nearest(half.as_dvec3());
    assert!(noise.as_vec3().distance(half) < 0.01);

    let ring = Path::straight([Vec3::ZERO, Vec3::X * 10.0, Vec3::Z * 10.0]).closed();
    assert!((InstancePath::from(&ring).length() - ring.length()).abs() < 1e-3);
    let side = AmbientShape::from(&ring).nearest(vec3(0.0, 0.0, 5.0).as_dvec3());
    assert!(side.as_vec3().distance(vec3(0.0, 0.0, 5.0)) < 1e-3, "its last side too");
}
