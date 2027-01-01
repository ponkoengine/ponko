//! Four cars on hilly ground: a road car, a sports car, a kart and a truck,
//! each a `Car` with its size. The engine gives them wheels, springs, an
//! engine, brakes and grip.
//!
//!   `cargo run --release --example vehicle --features physics3d`
//!
//! W accelerates, S brakes (and reverses once stopped), A and D steer, Space
//! is the handbrake. Tab gets into the next car, R puts this one back on its
//! wheels. A controller drives as well.
//!
//! `HEADLESS=1` takes each car to a flat test track instead, without a
//! window: how fast it gets, how soon it stops, and whether it stays on its
//! wheels in a turn at half of its top speed.
// A default and then the fields that differ: what reads best here.
#![allow(clippy::field_reassign_with_default)]

use ponko::attach::Attached3D;
#[cfg(feature = "3d")]
use ponko::d3::*;
use ponko::prelude::*;
use ponko::render::{Material, MeshData};
use ponko::terrain::{TerrainMaterialDesc, TextureKind};

const N: usize = 129;
const SIZE: f32 = 512.0;

fn height(x: f32, z: f32) -> f32 {
    (x * 0.03).sin() * 3.0 + (z * 0.025).cos() * 4.0 + (x * 0.011 + z * 0.007).sin() * 6.0
}

// ANCHOR: cars
/// One of each kind, by its width, height and length.
fn cars() -> [(&'static str, Car, Color); 4] {
    [
        ("road", Car::road(vec3(1.8, 1.45, 4.2)), Color::hex(0x3C78B4)),
        ("sports", Car::sports(vec3(1.95, 1.15, 4.4)), Color::hex(0xC8402E)),
        ("kart", Car::kart(vec3(1.3, 0.65, 1.9)), Color::hex(0xE8B830)),
        ("truck", Car::truck(vec3(2.5, 3.0, 8.0)), Color::hex(0x5A8C50)),
    ]
}
// ANCHOR_END: cars

// ANCHOR: drive
/// The keys, or a controller, to the car you sit in.
fn drive(ctx: &mut Ctx) {
    let car = ctx.world.resource::<Garage>().driven();
    let held = |plus, minus| f32::from(ctx.input.key_down(plus)) - f32::from(ctx.input.key_down(minus));
    let mut input = CarInput {
        throttle: held(Key::W, Key::S),
        steer: held(Key::D, Key::A),
        handbrake: ctx.input.key_down(Key::Space),
    };
    if let Some(&pad) = ctx.input.gamepads().first() {
        let pull = |trigger| ctx.input.gamepad_axis(pad, trigger);
        input.throttle += pull(GamepadAxis::RightTrigger) - pull(GamepadAxis::LeftTrigger);
        input.steer += ctx.input.gamepad_stick(pad, GamepadStick::Left).x;
        input.handbrake |= ctx.input.gamepad_down(pad, GamepadButton::South);
    }
    let car = ctx.world.get_mut::<Car>(car).expect("one of the four");
    car.input = input;
    if ctx.input.key_pressed(Key::R) {
        car.right_itself();
    }
}
// ANCHOR_END: drive

/// The four cars, and which of them is driven.
struct Garage {
    cars: Vec<Entity>,
    at: usize,
}

impl Garage {
    fn driven(&self) -> Entity {
        self.cars[self.at]
    }
}

/// Tab: out of this car, into the next.
fn change_cars(ctx: &mut Ctx) {
    if !ctx.input.key_pressed(Key::Tab) {
        return;
    }
    let garage = ctx.world.resource_mut::<Garage>();
    let left = garage.driven();
    garage.at = (garage.at + 1) % garage.cars.len();
    let next = garage.driven();
    ctx.world.remove::<CameraTarget>(left);
    ctx.world.insert(next, CameraTarget);
    if let Some(car) = ctx.world.get_mut::<Car>(left) {
        car.input = CarInput {
            handbrake: true,
            ..CarInput::default()
        };
    }
    see(ctx, next);
}

/// The camera as far behind as the car is long.
fn see(ctx: &mut Ctx, car: Entity) {
    let length = ctx.world.get::<Car>(car).map_or(4.0, |car| car.size.z);
    ctx.world.resource_mut::<ThirdPersonCamera>().distance = 3.0 + length * 1.1;
}

/// Every frame: the mouse or the right stick looks around the car, and a
/// second later the camera comes back behind it.
fn look(ctx: &mut Ctx) {
    ctx.world.resource_mut::<ThirdPersonCamera>().look_input(&ctx.input);
}

/// A body of a few boxes, and wheels that turn.
fn dress(ctx: &mut Ctx, e: Entity, car: &Car, name: &str, color: Color) {
    let size = car.size;
    let part = |ctx: &mut Ctx, color: Color, size: Vec3, at: Vec3| {
        let look = ctx.gfx.shape(MeshData::cube(1.0), color);
        let place = Transform {
            scale: size,
            ..Transform::at(at)
        };
        ctx.world.spawn((place, Attached3D::to(e).offset(place), look));
    };
    let (low, dark) = (car.wheel_radius * 0.7, Color::hex(0x1E2228));
    let (hull, cabin, back) = match name {
        "kart" => (0.35, 0.3, 0.25),
        "truck" => (0.3, 0.22, -0.36),
        _ => (0.5, 0.48, 0.06),
    };
    let top = low + (size.y - low) * hull;
    // Narrow between the wheels, wide over them.
    let over = car.wheel_radius * 1.7;
    part(
        ctx,
        dark,
        vec3(size.x * 0.68, over - low, size.z * 0.98),
        Vec3::Y * (low + over) * 0.5,
    );
    part(
        ctx,
        color,
        vec3(size.x, top - over, size.z),
        Vec3::Y * (over + top) * 0.5,
    );
    let tall = size.y - top;
    let middle = vec3(0.0, top + tall * 0.5, size.z * back);
    part(ctx, dark, vec3(size.x * 0.86, tall * 0.98, size.z * cabin), middle);
    if name == "truck" {
        let load = vec3(size.x, tall, size.z * 0.7);
        part(ctx, Color::hex(0xD8D4C8), load, vec3(0.0, middle.y, size.z * 0.14));
    } else {
        let roof = vec3(size.x * 0.88, tall * 0.12, size.z * cabin * 0.9);
        part(ctx, color, roof, middle.with_y(size.y - roof.y * 0.5));
    }
    for (x, z, glow) in [
        (-0.34, -0.5, 0xFFF4D0),
        (0.34, -0.5, 0xFFF4D0),
        (-0.36, 0.5, 0xB01818),
        (0.36, 0.5, 0xB01818),
    ] {
        let at = vec3(size.x * x, (over + top) * 0.5, size.z * z);
        part(
            ctx,
            Color::hex(glow),
            vec3(size.x * 0.18, (top - over) * 0.45, 0.04),
            at,
        );
    }
    // ANCHOR: wheels
    let radius = car.wheel_radius;
    let tyre = ctx
        .gfx
        .shape(MeshData::cylinder(radius * 0.6, radius), Color::hex(0x202020));
    let spoke = ctx.gfx.shape(MeshData::cube(1.0), Color::hex(0xB8BCC0));
    // A cylinder stands upright: a wheel lies on its side.
    let lying = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    for i in 0..4 {
        let wheel = (
            Transform::default(),
            Attached3D::to(e),
            WheelModel::new(i).turned(lying),
            tyre,
        );
        let wheel = ctx.world.spawn(wheel);
        // ANCHOR_END: wheels
        for scale in [vec3(1.3, 0.64, 0.25), vec3(0.25, 0.64, 1.3)] {
            let place = Transform {
                scale: scale * radius,
                ..Transform::default()
            };
            ctx.world.spawn((place, Attached3D::to(wheel).offset(place), spoke));
        }
    }
}

fn build_world(ctx: &mut Ctx) {
    let corner = vec3(-SIZE / 2.0, 0.0, -SIZE / 2.0);
    let step = SIZE / (N - 1) as f32;
    let heights: Vec<f32> = (0..N * N)
        .map(|i| height(corner.x + (i % N) as f32 * step, corner.z + (i / N) as f32 * step))
        .collect();
    let ground = ctx.physics3d.heightfield(&heights, SIZE);
    let look = grass(ctx);
    ctx.scene3d.sky.land_color = Color::hex(0x3E6B2D); // the grass goes on to the horizon
    let tile = ctx.gfx.create_terrain_tile(&heights, SIZE, look);
    ctx.world
        .spawn((Transform::at(corner), tile, RigidBody::fixed(), Collider::mesh(ground)));
    let mut garage = Garage {
        cars: Vec::new(),
        at: 0,
    };
    for (i, (name, car, color)) in cars().into_iter().enumerate() {
        let x = i as f32 * 4.0;
        let e = ctx
            .world
            .spawn((Transform::at(vec3(x, height(x, 0.0) + 0.3, 0.0)), car));
        dress(ctx, e, &car, name, color);
        garage.cars.push(e);
    }
    let first = garage.driven();
    ctx.world.insert_resource(garage);
    // The camera, which the engine keeps behind the `CameraTarget`.
    let mut rig = ThirdPersonCamera::default();
    rig.behind = Some(Behind::vehicle());
    ctx.world.insert_resource(rig);
    ctx.world.insert(first, CameraTarget);
    see(ctx, first);
}

/// A one-layer terrain material: grass everywhere.
fn grass(ctx: &mut Ctx) -> Material {
    let mut random = ponko::random::Rng::new(7);
    let green: Vec<u8> = (0..16 * 16)
        .flat_map(|_| {
            let shade = random.range(200.0, 255.0) as u8;
            [
                (70 * shade as u32 / 255) as u8,
                (120 * shade as u32 / 255) as u8,
                45,
                255,
            ]
        })
        .collect();
    let layers = ctx.gfx.create_texture_array(16, 16, &[&green], TextureKind::Color);
    let weights = ctx
        .gfx
        .create_texture_array(1, 1, &[&[255, 0, 0, 0]], TextureKind::Data);
    let corner = vec2(-SIZE / 2.0, -SIZE / 2.0);
    ctx.gfx
        .create_terrain_material(&TerrainMaterialDesc::new(layers, weights, corner, vec2(SIZE, SIZE)))
}

/// One car's drive on the test track.
struct Trip {
    car: Entity,
    seconds: f32,
    /// Its speed at the start of the brakes, and where that was.
    braked: Option<(f32, Vec3)>,
    stopped: Option<f32>,
    /// How far it leaned at most, and how far it turned.
    lean: f32,
    turned: f32,
    facing: Vec3,
}

/// Full throttle for `run` seconds, then the brakes until it stands.
fn straight(ctx: &mut Ctx, run: f32) {
    let dt = ctx.time.dt();
    let trip = ctx.world.resource::<Trip>();
    let (e, t) = (trip.car, trip.seconds);
    let at = ctx.world.get::<Transform>(e).expect("the car").position;
    let car = ctx.world.get_mut::<Car>(e).expect("the car");
    let speed = car.speed();
    car.input.throttle = if t < run {
        1.0
    } else if speed > 0.5 {
        -1.0
    } else {
        0.0
    };
    let trip = ctx.world.resource_mut::<Trip>();
    trip.seconds += dt;
    if t >= run && trip.braked.is_none() {
        trip.braked = Some((speed, at));
    }
    if let Some((_, from)) = trip.braked
        && speed < 0.5
        && trip.stopped.is_none()
    {
        trip.stopped = Some(from.distance(at));
    }
}

/// Up to half of its top speed, then the wheel all the way round.
fn corner(ctx: &mut Ctx) {
    let dt = ctx.time.dt();
    let trip = ctx.world.resource::<Trip>();
    let (e, turning) = (trip.car, trip.seconds > 0.0);
    let (up, facing) = {
        let at = ctx.world.get::<Transform>(e).expect("the car");
        ((at.rotation * Vec3::Y).y, at.forward())
    };
    let car = ctx.world.get_mut::<Car>(e).expect("the car");
    let half = car.speed() >= car.top_speed * 0.5;
    car.input.throttle = if half { 0.0 } else { 1.0 };
    let turning = turning || half;
    car.input.steer = f32::from(turning);
    let trip = ctx.world.resource_mut::<Trip>();
    if turning {
        trip.seconds += dt;
        trip.lean = trip.lean.max(up.clamp(-1.0, 1.0).acos());
        trip.turned += trip.facing.angle_between(facing);
    }
    trip.facing = facing;
}

/// Runs `system` on a flat track with this car alone.
fn track(car: &Car, seconds: f32, system: impl Fn(&mut Ctx) + 'static) -> Trip {
    let car = *car;
    let mut world = Game::new("track", 1, 1)
        .physics3d(vec3(0.0, -9.81, 0.0))
        .add(Phase::BeforePhysics, move |ctx: &mut Ctx| system(ctx))
        .setup(move |ctx: &mut Ctx| {
            let ground = (Transform::at(vec3(0.0, -5.0, 0.0)), RigidBody::fixed());
            let ground = ctx.world.spawn(ground);
            ctx.world
                .insert(ground, Collider::cuboid(vec3(20_000.0, 10.0, 20_000.0)));
            let car = ctx.world.spawn((Transform::default(), car));
            ctx.world.insert_resource(Trip {
                car,
                seconds: 0.0,
                braked: None,
                stopped: None,
                lean: 0.0,
                turned: 0.0,
                facing: Vec3::NEG_Z,
            });
        })
        .run_headless((seconds * 50.0) as u64);
    world.remove_resource::<Trip>().expect("put there above")
}

/// What the cars do on a flat track, in numbers.
fn headless() {
    println!("car     top m/s   stops in   in the turn: leans   turns   ");
    let mut failed = Vec::new();
    for (name, car, _) in cars() {
        let run = 60.0;
        let trip = track(&car, run + 25.0, move |ctx| straight(ctx, run));
        let (top, _) = trip.braked.expect("it drove until the brakes");
        let stops = trip.stopped.unwrap_or(f32::INFINITY);
        let turn = track(&car, 40.0, corner);
        let (lean, turned) = (turn.lean.to_degrees(), turn.turned.to_degrees());
        println!("{name:7} {top:5.1}   {stops:6.1} m               {lean:4.1}°   {turned:4.0}°");
        if (top / car.top_speed - 1.0).abs() > 0.05 || stops.is_infinite() || lean > 30.0 || turned < 60.0 {
            failed.push(name);
        }
    }
    assert!(failed.is_empty(), "these don't drive as they should: {failed:?}");
    println!("all of them get to their top speed, stop, and stay on their wheels");
}

fn main() {
    if std::env::var("HEADLESS").is_ok() {
        headless();
        return;
    }
    // ANCHOR: setup
    Game::new("Ponko: vehicle", 1280, 720)
        .add(Phase::BeforePhysics, change_cars)
        .add(Phase::BeforePhysics, drive) // what the wheels do in this tick's step
        .physics3d(vec3(0.0, -9.81, 0.0))
        .system(look)
        // ANCHOR_END: setup
        .setup(|ctx| {
            build_world(ctx);
            ctx.input.capture_mouse(true);
        })
        .run();
}
