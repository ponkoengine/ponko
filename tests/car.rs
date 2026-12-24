//! Cars: each kind gets to its top speed and stays on its wheels, and the
//! wheels of a model turn with it.
#![cfg(all(feature = "physics3d", feature = "3d"))]

use std::cell::Cell;
use std::f32::consts::PI;
use std::rc::Rc;

use ponko::assets::MemorySource;
use ponko::attach::Attached3D;
use ponko::d3::{Car, CarInput, Collider, RigidBody, Transform, WheelModel};
use ponko::prelude::*;
use serde_json::json;

/// Drives `car` on level ground: `driver` says what to do each tick. Then
/// the car and where it is.
fn drive(car: Car, ticks: u64, driver: impl Fn(u64, &mut Car, &mut Transform) + 'static) -> (Car, Transform) {
    drive_up(0.0, car, ticks, driver)
}

/// The same up a hill as steep as `degrees`.
fn drive_up(
    degrees: f32,
    car: Car,
    ticks: u64,
    driver: impl Fn(u64, &mut Car, &mut Transform) + 'static,
) -> (Car, Transform) {
    let rotation = Quat::from_rotation_x(degrees.to_radians());
    let on = move |y: f32| Transform {
        rotation,
        ..Transform::at(rotation * Vec3::Y * y)
    };
    let mut world = Game::new("track", 1, 1)
        .physics3d(vec3(0.0, -9.81, 0.0))
        .setup(move |ctx: &mut Ctx| {
            let ground = (on(-5.0), RigidBody::fixed());
            let ground = ctx.world.spawn(ground);
            ctx.world.insert(ground, Collider::cuboid(vec3(9000.0, 10.0, 9000.0)));
            ctx.world.spawn((on(0.0), car));
        })
        .add(Phase::BeforePhysics, move |ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            for (car, at) in ctx.world.query::<(&mut Car, &mut Transform)>().iter() {
                driver(tick, car, at);
            }
        })
        .run_headless(ticks);
    let mut cars = world.query::<(&Car, &Transform)>();
    cars.iter().next().map(|(car, at)| (*car, *at)).expect("the car")
}

fn kinds() -> [(&'static str, Car); 4] {
    [
        ("kart", Car::kart(vec3(1.3, 0.65, 1.9))),
        ("road", Car::road(vec3(1.8, 1.45, 4.2))),
        ("sports", Car::sports(vec3(1.95, 1.15, 4.4))),
        ("truck", Car::truck(vec3(2.5, 3.0, 8.0))),
    ]
}

#[test]
fn every_kind_reaches_its_top_speed_and_stands_again() {
    for (name, car) in kinds() {
        let (there, _) = drive(car, 2500, |_, car, _| car.input.throttle = 1.0);
        let part = there.speed() / car.top_speed;
        assert!((0.93..=1.02).contains(&part), "{name}: {} m/s", there.speed());
        let (stands, at) = drive(car, 700, |tick, car, _| {
            // Numbers out of a broken stick are no input.
            car.input.steer = if tick < 300 { 0.0 } else { f32::NAN };
            car.input.throttle = match tick {
                0..300 => 1.0,
                _ if car.speed() > 0.5 => -1.0,
                _ => 0.0,
            };
        });
        assert!(stands.speed().abs() < 0.05, "{name}: still {} m/s", stands.speed());
        assert!(
            at.position.z < -20.0 && at.position.x.abs() < 1.0,
            "{name}: {}",
            at.position
        );
    }
}

#[test]
fn every_kind_stays_on_its_wheels_with_the_wheel_all_the_way_round_at_half_its_top_speed() {
    for (name, car) in kinds() {
        let right = Rc::new(Cell::new(0.0_f32));
        let far = right.clone();
        drive(car, 2000, move |tick, car, at| {
            far.set(far.get().max(at.position.x));
            let up = at.rotation * Vec3::Y;
            assert!(up.y > 0.85, "{name} leans too far at tick {tick}: {up}");
            let fast = car.speed() >= car.top_speed * 0.5 || car.input.steer != 0.0;
            car.input = CarInput {
                throttle: if fast { 0.4 } else { 1.0 },
                steer: f32::from(fast),
                handbrake: false,
            };
        });
        assert!(right.get() > 3.0, "{name} went right: {}", right.get());
    }
}

#[test]
fn a_hill_neither_stops_a_truck_nor_lets_it_roll_away() {
    let truck = kinds()[3].1;
    let (_, parked) = drive_up(20.0, truck, 500, |_, _, _| ());
    assert!(parked.position.length() < 0.1, "{}", parked.position);
    let (climbs, _) = drive_up(20.0, truck, 500, |_, car, _| car.input.throttle = 1.0);
    assert!(climbs.speed() > 5.0, "{} m/s", climbs.speed());
}

#[test]
fn a_car_on_its_roof_says_so_and_gets_back_on_its_wheels() {
    let (car, at) = drive(Car::default(), 400, |tick, car, at| {
        if tick == 2 {
            (at.position.y, at.rotation) = (2.0, Quat::from_rotation_z(PI));
        }
        assert!(!car.upside_down() || tick > 100, "not at once");
        if car.upside_down() {
            car.right_itself();
        }
    });
    assert!((at.rotation * Vec3::Y).y > 0.99, "{}", at.rotation);
    assert!(at.position.y.abs() < 0.1 && !car.upside_down(), "{}", at.position);
}

/// A body and four wheels, as a modeller names them.
fn model() -> MemorySource {
    let corners: [f32; 9] = [0.0, 0.0, 0.0, 0.3, 0.0, 0.0, 0.0, 0.3, 0.0];
    let bytes: Vec<u8> = corners.iter().flat_map(|x| x.to_le_bytes()).collect();
    let wheel = |name: &str, x: f32, z: f32| json!({"name": name, "mesh": 0, "translation": [x, 0.4, z]});
    let file = json!({
        "asset": {"version": "2.0"},
        "scene": 0, "scenes": [{"nodes": [0]}],
        "nodes": [
            {"name": "body", "mesh": 0, "children": [1, 2, 3, 4]},
            wheel("wheel_fl", -0.7, -1.5), wheel("wheel_fr", 0.7, -1.5),
            wheel("Wheel.RL", -0.7, 1.2), wheel("Wheel.RR", 0.7, 1.2)
        ],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
            "min": [0.0, 0.0, 0.0], "max": [0.3, 0.3, 0.0]}],
        "bufferViews": [{"buffer": 0, "byteLength": bytes.len()}],
        "buffers": [{"uri": "car.bin", "byteLength": bytes.len()}],
    });
    MemorySource::new("mem")
        .with("car.gltf", serde_json::to_vec(&file).unwrap())
        .with("car.bin", bytes)
}

#[test]
fn the_named_wheels_of_a_model_steer_and_roll_where_the_model_has_them() {
    let mut world = Game::new("model", 1, 1)
        .physics3d(vec3(0.0, -9.81, 0.0))
        .hot_reload(false)
        .setup(|ctx: &mut Ctx| {
            ctx.assets.add_source(model());
            let ground = ctx
                .world
                .spawn((Transform::at(vec3(0.0, -5.0, 0.0)), RigidBody::fixed()));
            ctx.world.insert(ground, Collider::cuboid(vec3(500.0, 10.0, 500.0)));
            let car = ctx.spawn_prefab("car.gltf", Transform::default()).unwrap();
            let mut road = Car::road(vec3(1.8, 1.4, 4.2));
            (road.wheel_radius, road.input.throttle, road.input.steer) = (0.4, 1.0, 1.0);
            ctx.world.insert(car, road);
        })
        .run_headless(100);
    let car = *world.query::<&Car>().iter().next().expect("the car");
    assert!(car.speed() > 3.0, "{} m/s", car.speed());
    assert_eq!(car.wheel_count, 4);
    let first = car.wheels[0];
    assert!(first.abs_diff_eq(vec3(-0.7, 0.4, -1.5), 1e-4), "{first}");
    let mut wheels: Vec<(u32, Transform)> = (world.query::<(&WheelModel, &Attached3D)>().iter())
        .map(|(wheel, at)| (wheel.wheel, at.offset))
        .collect();
    wheels.sort_by_key(|(wheel, _)| *wheel);
    assert_eq!(wheels.len(), 4);
    for (wheel, at) in wheels {
        let place = car.wheels[wheel as usize];
        assert!(
            at.position.with_y(0.0).abs_diff_eq(place.with_y(0.0), 1e-3),
            "{wheel}: {at:?}"
        );
        assert!((at.position.y - 0.4).abs() < 0.1, "{wheel}: {at:?}");
        let axle = at.rotation * Vec3::X;
        assert_eq!(axle.z > 0.1, wheel < 2, "only the front ones steer: {wheel} {axle}");
        assert!(at.rotation.angle_between(Quat::IDENTITY) > 0.05, "it rolls");
    }
}
