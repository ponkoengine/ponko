//! With `physics-determinism` the simulation comes out the same, bit for bit,
//! on every processor and system: the maths of the engine around rapier too.
//!
//! The numbers below are from a Mac with Apple silicon. A change of the physics
//! or of what is hashed changes them: take the new ones from one machine, and
//! see that another kind of processor agrees (on a Mac also with
//! `--target x86_64-apple-darwin`).
#![cfg(all(feature = "physics3d", feature = "physics-determinism"))]

use ponko::attach::{Attached, Attached3D};
use ponko::math::EulerRot;
use ponko::prelude::*;
use ponko::reflect::world_hash;
use ponko::water::{Buoyancy, Water, WaterDesc, WaterPlugin};
use ponko::{d2, d3};

const TICKS: u64 = 600;

fn at(position: Vec3, rotation: Quat) -> d3::Transform {
    d3::Transform {
        rotation,
        ..d3::Transform::at(position)
    }
}

fn floor(ctx: &mut Ctx) {
    ctx.world.spawn((
        d3::Transform::at(vec3(0.0, -0.5, 0.0)),
        d3::RigidBody::fixed(),
        d3::Collider::cuboid(vec3(400.0, 1.0, 400.0)),
    ));
}

/// Boxes that start turned and fall into a heap; every third is turned by the
/// game now and then.
fn turned(ctx: &mut Ctx) {
    floor(ctx);
    for i in 0..40 {
        let n = i as f32;
        let place = vec3((n * 0.73) % 3.0 - 1.5, 1.0 + n * 0.8, (n * 0.41) % 2.0 - 1.0);
        let turn = Quat::from_euler(EulerRot::YXZ, n * 0.37, n * 0.21, n * 1.3);
        ctx.world.spawn((
            at(place, turn),
            d3::RigidBody::dynamic(),
            d3::Collider::cuboid(vec3(0.8, 0.6, 0.7)),
            d3::Velocity::default(),
        ));
    }
}
fn turn_some(ctx: &mut Ctx) {
    let t = ctx.time.sim_tick();
    if !t.is_multiple_of(50) {
        return;
    }
    let mut n = 0;
    ctx.world
        .query::<(&mut d3::Transform, &d3::Velocity)>()
        .for_each(|(at, _)| {
            n += 1;
            if n % 3 == 0 {
                at.rotation *= Quat::from_rotation_y(t as f32 * 0.013);
            }
        });
}

fn car(ctx: &mut Ctx) {
    floor(ctx);
    let mut vehicle = d3::Vehicle::new();
    for (x, z) in [(-0.8, -1.3), (0.8, -1.3), (-0.8, 1.3), (0.8, 1.3)] {
        vehicle = vehicle.with_wheel(d3::Wheel::new(vec3(x, -0.3, z), 0.35));
    }
    ctx.world.spawn((
        at(vec3(0.0, 1.0, 0.0), Quat::from_rotation_y(0.7)),
        d3::RigidBody::dynamic()
            .mass(1200.0)
            .center_of_mass(vec3(0.0, -0.3, 0.0)),
        d3::Collider::cuboid(vec3(1.8, 0.6, 4.2)),
        d3::Velocity::default(),
        vehicle,
    ));
}
fn steer(ctx: &mut Ctx) {
    let t = ctx.time.sim_tick() as f32;
    ctx.world.query::<&mut d3::Vehicle>().for_each(|v| {
        for (i, wheel) in v.wheels_mut().iter_mut().enumerate() {
            if i < 2 {
                // Left and right, without a sine of this machine.
                wheel.steer_angle = ((t / 60.0) % 2.0 - 1.0) * 0.5;
            } else {
                wheel.motor_torque = 500.0;
            }
        }
    });
}

fn boat(ctx: &mut Ctx) {
    let sea = WaterDesc::sea(0.0, vec2(1.0, 0.4), 1.2);
    Water::spawn(ctx, sea);
    for i in 0..4 {
        let size = vec3(1.0, 0.6, 1.4);
        ctx.world.spawn((
            d3::Transform::at(vec3(i as f32 * 7.0, 1.0, i as f32 * 3.0)),
            d3::RigidBody::dynamic(),
            d3::Collider::cuboid(size).density(500.0),
            d3::Velocity::default(),
            Buoyancy::cuboid(size),
        ));
    }
}

/// Lamps on turning bodies, and lamps on those.
fn attached(ctx: &mut Ctx) {
    for i in 0..20 {
        let n = i as f32;
        let body = ctx.world.spawn((
            at(vec3(n * 3.0, 0.0, 0.0), Quat::from_rotation_x(n * 0.3)),
            d3::RigidBody {
                gravity_scale: 0.0,
                ..d3::RigidBody::dynamic()
            },
            d3::Collider::cuboid(vec3(1.0, 0.5, 2.0)),
            d3::Velocity {
                angular: vec3(0.3, 1.1 + n * 0.1, 0.2),
                ..d3::Velocity::default()
            },
        ));
        let offset = |y: f32| at(vec3(0.3, y, 0.2), Quat::from_rotation_z(n * 0.17));
        let lamp = (ctx.world).spawn((d3::Transform::default(), Attached3D::to(body).offset(offset(1.0))));
        (ctx.world).spawn((d3::Transform::default(), Attached3D::to(lamp).offset(offset(0.5))));
    }
}

/// The same in 2D.
fn children(ctx: &mut Ctx) {
    for i in 0..20 {
        let n = i as f32;
        let body = ctx.world.spawn((
            d2::Transform::at(vec2(n * 60.0, 0.0)),
            d2::RigidBody {
                gravity_scale: 0.0,
                ..d2::RigidBody::dynamic()
            },
            d2::Collider::rect(vec2(30.0, 10.0)),
            d2::Velocity {
                angular: 0.7 + n * 0.11,
                ..d2::Velocity::default()
            },
        ));
        let on = Attached::to(body).offset(vec2(9.0, 4.0)).rotated(n * 0.2);
        let child = ctx.world.spawn((d2::Transform::default(), on));
        let on = Attached::to(child).offset(vec2(5.0, 1.0)).rotated(0.4);
        ctx.world.spawn((d2::Transform::default(), on));
    }
}

fn hash(build: fn(&mut Ctx), each: fn(&mut Ctx)) -> u64 {
    let world = Game::new("same everywhere", 64, 64)
        .physics(vec2(0.0, 600.0))
        .physics3d(vec3(0.0, -9.81, 0.0))
        .plugin(WaterPlugin)
        .add(Phase::BeforePhysics, each)
        .run_headless_with(TICKS, build);
    world_hash(&world)
}

#[test]
fn a_simulation_is_the_same_on_every_processor() {
    let nothing: fn(&mut Ctx) = |_| {};
    type Scene = (&'static str, u64, fn(&mut Ctx), fn(&mut Ctx));
    let scenes: [Scene; 5] = [
        ("turned bodies", 0x14933e895f0769e4, turned, turn_some),
        ("a driven car", 0xa5039a99c5ac079b, car, steer),
        ("floating bodies", 0x3c3a312515f4421c, boat, nothing),
        ("attached in 3D", 0x50c2d77c1254247b, attached, nothing),
        ("children in 2D", 0x34930c236a5c4125, children, nothing),
    ];
    let got = scenes.map(|(name, _, build, each)| (name, hash(build, each)));
    for (name, hash) in got {
        println!("{name}: {hash:#018x}");
    }
    assert_eq!(got, scenes.map(|(name, wanted, ..)| (name, wanted)));
}
