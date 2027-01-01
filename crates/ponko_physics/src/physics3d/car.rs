//! A car that drives: [`Car`] turns a throttle, a brake and a steering wheel
//! into what the wheels of a [`Vehicle3D`] do, with numbers that are right for
//! a car of its size.

use std::collections::HashMap;

use glam::{Quat, Vec3};
use ponko_ecs::{Component, Entity, World};
use serde::{Deserialize, Serialize};

use super::{Collider3D, Physics3D, RigidBody3D, Transform3D, Vehicle3D, Velocity3D, Wheel3D};
use crate::attach::{Attached3D, compose3d, relative3d};
use crate::hierarchy::{Children, EntityName, WorldHierarchy as _};

/// A car: the body, the wheels, the engine, the brakes and the steering. Set
/// its [`input`](Self::input) each tick and it drives.
///
/// Take one of the four kinds and change what you like: [`road`](Self::road),
/// [`sports`](Self::sports), [`kart`](Self::kart) and [`truck`](Self::truck).
/// The `size` is that of the whole car in meters: width, height and length.
/// Its [`Transform`](crate::d3::Transform) is on the ground in the middle of
/// it, as a [`Character`](crate::d3::Character)'s is at its feet, and it faces
/// -Z.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::d3::{Car, CarInput, Transform};
///
/// fn setup(ctx: &mut Ctx) {
///     let mut car = Car::road(vec3(1.8, 1.2, 4.2));
///     car.top_speed = 60.0;
///     ctx.world.spawn((Transform::at(vec3(0.0, 0.0, 0.0)), car));
/// }
///
/// fn drive(ctx: &mut Ctx) {
///     let axis = |plus: Key, minus: Key| {
///         f32::from(ctx.input.key_down(plus)) - f32::from(ctx.input.key_down(minus))
///     };
///     let input = CarInput {
///         throttle: axis(Key::W, Key::S),
///         steer: axis(Key::D, Key::A),
///         handbrake: ctx.input.key_down(Key::Space),
///     };
///     for car in ctx.world.query::<&mut Car>().iter() {
///         car.input = input;
///     }
/// }
/// # let _ = (setup, drive);
/// ```
///
/// What it needs comes with it, made for its numbers at the next physics step:
/// a dynamic [`RigidBody`](crate::d3::RigidBody), a box for a
/// [`Collider`](crate::d3::Collider), a [`Velocity`](crate::d3::Velocity) and
/// a [`Vehicle`](crate::d3::Vehicle) with the wheels. One you make yourself,
/// it uses as it is.
///
/// Things below it named `wheel_fl`, `wheel_fr`, `wheel_rl` and `wheel_rr`
/// (front left to rear right; `Wheel.FL` is as good), as the parts of a model
/// spawned from a file are, are its wheels: it takes their places and turns
/// them. [`WheelModel`] says so of anything else.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Component)]
#[component(requires(RigidBody3D = unmade_body(), Collider3D = unmade_collider(), Vehicle3D))]
#[serde(default)]
pub struct Car {
    /// What the driver does. Yours to set each tick.
    pub input: CarInput,
    /// Width, height and length of the whole car.
    #[field(range = 0.1..=20.0, unit = "m")]
    pub size: Vec3,
    /// How heavy it is.
    #[field(range = 20.0..=50_000.0, unit = "kg")]
    pub mass: f32,
    /// As fast as it gets on flat ground. Backwards it is a third of that.
    #[field(range = 1.0..=150.0, unit = "m/s")]
    pub top_speed: f32,
    /// How fast it gets faster from a standstill, as long as the tyres hold.
    #[field(range = 0.5..=20.0, unit = "m/s²")]
    pub acceleration: f32,
    /// How fast the brakes slow it down, as long as the tyres hold.
    #[field(range = 0.5..=20.0, unit = "m/s²")]
    pub braking: f32,
    /// How far the front wheels turn at a standstill; less the faster it goes.
    #[field(angle, range = 0.0..=1.2)]
    pub steering: f32,
    /// How well the tyres hold: 1 for ordinary ones on a dry road.
    #[field(range = 0.1..=3.0)]
    pub grip: f32,
    /// The wheels the engine turns.
    pub driven: DrivenWheels,
    /// The radius of its wheels.
    #[field(range = 0.05..=2.0, unit = "m")]
    pub wheel_radius: f32,
    /// How many of `wheels` there are, up to eight. 0: those of its model,
    /// else one in each corner.
    #[field(limit = 0.0..=Car::MAX_WHEELS)]
    pub wheel_count: u32,
    /// Where the middles of its wheels are, from the car's own place, as they
    /// stand on the ground: front left, front right, rear left, rear right.
    #[serde(deserialize_with = "up_to_eight")]
    #[field(unit = "m")]
    pub wheels: [Vec3; Car::MAX_WHEELS],
    /// How it goes, as of the last step.
    #[field(read_only)]
    pub state: CarState,
}

/// A list of places, with nothing for those it doesn't say.
fn up_to_eight<'de, D: serde::Deserializer<'de>>(from: D) -> Result<[Vec3; Car::MAX_WHEELS], D::Error> {
    let list = Vec::<Vec3>::deserialize(from)?;
    if list.len() > Car::MAX_WHEELS {
        return Err(serde::de::Error::custom("a car has at most 8 wheels"));
    }
    let mut all = [Vec3::ZERO; Car::MAX_WHEELS];
    all[..list.len()].copy_from_slice(&list);
    Ok(all)
}

/// What the driver of a [`Car`] does.
///
/// ```
/// use ponko::d3::CarInput;
/// let full_speed_ahead = CarInput { throttle: 1.0, ..CarInput::default() };
/// assert_eq!(full_speed_ahead.steer, 0.0);
/// ```
#[derive(ponko_macros::Describe, Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CarInput {
    /// 1 is full throttle, -1 brakes and then drives backwards.
    #[field(range = -1.0..=1.0)]
    pub throttle: f32,
    /// -1 is all the way to the left, 1 to the right.
    #[field(range = -1.0..=1.0)]
    pub steer: f32,
    /// Holds the back wheels: it stops there, or its back slides out.
    pub handbrake: bool,
}

/// The wheels the engine of a [`Car`] turns.
#[derive(ponko_macros::Describe, Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DrivenWheels {
    /// The front ones: it goes where they point.
    Front,
    /// The back ones: its back slides out with too much throttle in a turn.
    #[default]
    Back,
    /// All of them.
    All,
}

/// How a [`Car`] goes.
#[derive(ponko_macros::Describe, Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CarState {
    /// Along the car, negative backwards.
    #[field(unit = "m/s")]
    pub speed: f32,
    /// How much its tyres slide, from 0 to 1.
    pub drifting: f32,
    /// How far its front wheels are turned: the steering wheel takes a moment.
    #[field(angle)]
    pub steer: f32,
    /// How long it has been lying on its roof or its side.
    #[field(unit = "s")]
    pub fallen: f32,
    /// Is put on its wheels at the next step ([`Car::right_itself`]).
    pub righting: bool,
}

/// Draws a wheel of a [`Car`]: the entity it is on, which is attached to the
/// car (or to something that is), goes, steers and rolls with that wheel.
/// Parts of a model with the names of wheels get it by themselves.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::attach::Attached3D;
/// use ponko::d3::{Car, Transform, WheelModel};
/// use ponko::render::Model;
///
/// fn spawn(ctx: &mut Ctx, body: Model, tyre: Model) {
///     let car = ctx.world.spawn((Transform::default(), Car::kart(vec3(1.2, 0.6, 1.8)), body));
///     for wheel in 0..4 {
///         ctx.world.spawn((Transform::default(), Attached3D::to(car), WheelModel::new(wheel), tyre));
///     }
/// }
/// # let _ = spawn;
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, Component)]
#[serde(default)]
pub struct WheelModel {
    /// Which wheel, by its place in [`Car::wheels`]: 0 front left, 1 front
    /// right, 2 rear left, 3 rear right.
    #[field(range = 0..=7)]
    pub wheel: u32,
    /// How its model is turned to stand like a wheel, its axle along X.
    pub turned: Quat,
}

impl WheelModel {
    /// Draws wheel number `wheel` with a model whose axle is along X.
    #[must_use]
    pub fn new(wheel: u32) -> Self {
        Self {
            wheel,
            turned: Quat::IDENTITY,
        }
    }

    /// With a model that has to be turned by `turned` first.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::d3::WheelModel;
    /// // A cylinder stands upright.
    /// let lying = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    /// assert_eq!(WheelModel::new(0).turned(lying).turned, lying);
    /// ```
    #[must_use]
    pub fn turned(self, turned: Quat) -> Self {
        Self { turned, ..self }
    }
}

/// The body of a car that hasn't been made for it yet.
fn unmade_body() -> RigidBody3D {
    RigidBody3D::dynamic()
}

/// The same for its collider: nobody's own is a box of no size.
fn unmade_collider() -> Collider3D {
    Collider3D::cuboid(Vec3::ZERO)
}

/// What the parts of the cars were last made for.
#[derive(Debug, Default)]
pub(super) struct Garage {
    built: HashMap<Entity, Built>,
    /// How much hung from each when its wheels were last looked for.
    parts: HashMap<Entity, usize>,
    spare: Vec<Entity>,
    models: Vec<(Entity, WheelModel)>,
}

/// What a car's wheels, body and collider were made for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Built {
    size: Vec3,
    scale: Vec3,
    mass: f32,
    grip: f32,
    radius: f32,
    count: usize,
    places: [Vec3; Car::MAX_WHEELS],
}

impl Default for Car {
    fn default() -> Self {
        Self::road(Vec3::new(1.8, 1.2, 4.2))
    }
}

impl Car {
    /// The most wheels a car has.
    pub const MAX_WHEELS: usize = Vehicle3D::MAX_WHEELS;

    /// An ordinary car: 1200 kg, front-wheel drive, 45 m/s (160 km/h).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let car = ponko::d3::Car::road(vec3(1.8, 1.2, 4.2));
    /// assert_eq!((car.mass, car.top_speed), (1200.0, 45.0));
    /// ```
    #[must_use]
    pub fn road(size: Vec3) -> Self {
        Self {
            input: CarInput::default(),
            size,
            mass: 1200.0,
            top_speed: 45.0,
            acceleration: 4.3,
            braking: 9.0,
            steering: 0.6,
            grip: 1.3,
            driven: DrivenWheels::Front,
            wheel_radius: 0.35,
            wheel_count: 0,
            wheels: [Vec3::ZERO; Car::MAX_WHEELS],
            state: CarState::default(),
        }
    }

    /// A fast one: 70 m/s (250 km/h), rear-wheel drive, wide tyres.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let car = ponko::d3::Car::sports(vec3(1.9, 1.15, 4.4));
    /// assert_eq!((car.top_speed, car.grip), (70.0, 1.6));
    /// ```
    #[must_use]
    pub fn sports(size: Vec3) -> Self {
        Self {
            mass: 1300.0,
            top_speed: 70.0,
            acceleration: 8.0,
            braking: 11.0,
            steering: 0.55,
            grip: 1.6,
            driven: DrivenWheels::Back,
            wheel_radius: 0.34,
            ..Self::road(size)
        }
    }

    /// A small, light one that turns on a coin: 180 kg, 22 m/s (80 km/h).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let kart = ponko::d3::Car::kart(vec3(1.2, 0.6, 1.8));
    /// assert_eq!((kart.mass, kart.wheel_radius), (180.0, 0.15));
    /// ```
    #[must_use]
    pub fn kart(size: Vec3) -> Self {
        Self {
            mass: 180.0,
            top_speed: 22.0,
            acceleration: 7.0,
            braking: 9.0,
            steering: 0.5,
            grip: 1.6,
            driven: DrivenWheels::Back,
            wheel_radius: 0.15,
            ..Self::road(size)
        }
    }

    /// A heavy, slow one: 6000 kg, 25 m/s (90 km/h).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let truck = ponko::d3::Car::truck(vec3(2.5, 3.0, 8.0));
    /// assert_eq!((truck.mass, truck.top_speed), (6000.0, 25.0));
    /// ```
    #[must_use]
    pub fn truck(size: Vec3) -> Self {
        Self {
            mass: 6000.0,
            top_speed: 25.0,
            acceleration: 1.8,
            braking: 6.0,
            steering: 0.5,
            grip: 1.1,
            driven: DrivenWheels::Back,
            wheel_radius: 0.5,
            ..Self::road(size)
        }
    }

    /// With its wheels at these places ([`wheels`](Self::wheels)): for more
    /// than four, or where a model has them elsewhere. Those in front of the
    /// middle steer.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let places = [-2.6, 1.2, 2.4].into_iter().flat_map(|z| [-1.0, 1.0].map(|x| vec3(x, 0.5, z)));
    /// let truck = ponko::d3::Car::truck(vec3(2.5, 3.0, 8.0)).wheels(places);
    /// assert_eq!(truck.wheel_count, 6);
    /// ```
    #[must_use]
    pub fn wheels(mut self, places: impl IntoIterator<Item = Vec3>) -> Self {
        self.wheel_count = 0;
        for (own, place) in self.wheels.iter_mut().zip(places) {
            *own = place;
            self.wheel_count += 1;
        }
        self
    }

    /// How fast it goes along itself, in m/s: negative backwards.
    #[must_use]
    pub fn speed(&self) -> f32 {
        self.state.speed
    }

    /// How much its tyres slide, from 0 to 1: for smoke, marks on the road and
    /// the sound of it.
    #[must_use]
    pub fn drifting(&self) -> f32 {
        self.state.drifting
    }

    /// It has been lying on its roof or its side, still, for two seconds.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// fn help(world: &mut World) {
    ///     for car in world.query::<&mut ponko::d3::Car>().iter() {
    ///         if car.upside_down() {
    ///             car.right_itself();
    ///         }
    ///     }
    /// }
    /// # let _ = help;
    /// ```
    #[must_use]
    pub fn upside_down(&self) -> bool {
        self.state.fallen >= 2.0
    }

    /// Puts it back on its wheels at the next step: where it is, facing as it
    /// did, standing still.
    pub fn right_itself(&mut self) {
        self.state.righting = true;
    }

    /// How far the wheels go up and down.
    fn travel(&self) -> f32 {
        (self.wheel_radius * 0.8).clamp(0.05, 0.5)
    }

    fn sane(value: f32, least: f32) -> f32 {
        if value.is_finite() { value.max(least) } else { least }
    }

    /// What its parts have to be made for now.
    fn wants(&self, scale: Vec3) -> Built {
        let size = Vec3::from(self.size.to_array().map(|s| Self::sane(s, 0.05)));
        let radius = Self::sane(self.wheel_radius, 0.02);
        let mut places = [Vec3::ZERO; Car::MAX_WHEELS];
        let mut count = (self.wheel_count as usize).min(Car::MAX_WHEELS);
        for (place, own) in places.iter_mut().zip(&self.wheels[..count]) {
            *place = if own.is_finite() { *own } else { Vec3::ZERO };
        }
        if count == 0 {
            let x = size.x * 0.43;
            let z = (size.z * 0.31).min((size.z * 0.5 - radius).max(0.0));
            let corners = [(-x, -z), (x, -z), (-x, z), (x, z)];
            for (place, (x, z)) in places.iter_mut().zip(corners) {
                *place = Vec3::new(x, radius, z);
            }
            count = 4;
        }
        Built {
            size,
            scale,
            mass: Self::sane(self.mass, 1.0),
            grip: Self::sane(self.grip, 0.0),
            radius,
            count,
            places,
        }
    }
}

impl Built {
    fn places(&self) -> &[Vec3] {
        &self.places[..self.count]
    }

    /// Between the front and the back wheels.
    fn middle(&self) -> f32 {
        let z = || self.places().iter().map(|p| p.z);
        (z().fold(f32::MAX, f32::min) + z().fold(f32::MIN, f32::max)) * 0.5
    }

    fn body(&self) -> RigidBody3D {
        // Low, as an engine and a floor are: it leans in a turn, and stands.
        RigidBody3D::dynamic()
            .mass(self.mass)
            .center_of_mass(Vec3::new(0.0, self.size.y * 0.25, self.middle()))
    }

    /// A box from over the axles to the roof. In a transform that makes the
    /// picture larger, it stays as large as the car is.
    fn collider(&self) -> Collider3D {
        let under = (self.radius * 0.7).min(self.size.y * 0.4);
        let scale = self.scale.abs().max(Vec3::splat(1e-3));
        let size = Vec3::new(self.size.x, self.size.y - under, self.size.z);
        Collider3D::cuboid(size / scale)
            .offset(Vec3::Y * (under + size.y * 0.5) / scale)
            .friction(0.3)
    }

    /// The wheels, soft enough to follow the ground and stiff enough for a
    /// jump off a ramp, by the weight each carries.
    fn vehicle(&self, car: &Car, was: Vehicle3D) -> Vehicle3D {
        let share = self.mass / self.count.max(1) as f32;
        let travel = car.travel();
        // Its own weight once more, and half, pushes a wheel up to its stop.
        let spring = share * 9.81 * 1.5 / (travel * 0.5);
        let mut vehicle = Vehicle3D { wheel_count: 0, ..was };
        for (i, place) in self.places().iter().enumerate() {
            let mut wheel = Wheel3D::new(*place + Vec3::Y * travel * 0.5, self.radius);
            wheel.mass = (self.mass * 0.015).max(0.5);
            wheel.suspension_distance = travel;
            wheel.spring = spring;
            wheel.damper = 1.2 * (spring * share).sqrt();
            // `Car` slows it down by itself.
            wheel.damping_rate = 0.0;
            wheel.forward_friction.stiffness = self.grip;
            wheel.sideways_friction.stiffness = self.grip;
            if let Some(old) = was.wheels().get(i) {
                (wheel.angular_velocity, wheel.spin) = (old.angular_velocity, old.spin);
            }
            vehicle = vehicle.with_wheel(wheel);
        }
        vehicle
    }
}

/// Before the bodies are taken into the physics world: makes the parts of new
/// cars, and of cars whose numbers you changed.
pub(super) fn build(world: &mut World, garage: &mut Garage) {
    let Garage { built, spare, .. } = garage;
    let mut cars = 0;
    world
        .query::<(
            Entity,
            &mut Car,
            &mut Transform3D,
            &mut Velocity3D,
            &mut RigidBody3D,
            &mut Collider3D,
            &mut Vehicle3D,
        )>()
        .for_each(|(e, car, at, velocity, body, collider, vehicle)| {
            cars += 1;
            if car.state.righting {
                right(car, at, velocity);
            }
            let (wants, before) = (car.wants(at.scale), built.get(&e).copied());
            if before == Some(wants) {
                return;
            }
            // What isn't as it was made is the game's own, or out of a save.
            let made = |b: Built| (b.body(), b.collider());
            let (old_body, old_collider) = before.map_or((unmade_body(), unmade_collider()), made);
            if body.mass == old_body.mass && body.center_of_mass == old_body.center_of_mass {
                let new = wants.body();
                (body.mass, body.center_of_mass) = (new.mass, new.center_of_mass);
            }
            if *collider == old_collider {
                *collider = wants.collider();
            }
            if vehicle.wheel_count == 0 || before.is_some() {
                *vehicle = wants.vehicle(car, *vehicle);
            }
            built.insert(e, wants);
        });
    if built.len() > cars {
        spare.clear();
        spare.extend(built.keys().filter(|&&e| !world.has::<Car>(e)));
        for e in spare.drain(..) {
            built.remove(&e);
            garage.parts.remove(&e);
        }
    }
}

/// Stands a car on its wheels, a little over where it lies.
fn right(car: &mut Car, at: &mut Transform3D, velocity: &mut Velocity3D) {
    let ahead = at.rotation * Vec3::NEG_Z;
    // Standing on its nose or its tail it faces up or down.
    let ahead = if ahead.with_y(0.0).length_squared() > 0.05 {
        ahead
    } else {
        at.rotation * Vec3::Y
    };
    at.rotation = Quat::from_rotation_y((-ahead.x).atan2(-ahead.z));
    at.position.y += 0.3;
    (*velocity, car.state) = (Velocity3D::default(), CarState::default());
}

/// The wheel a thing called `name` is: `wheel_fl`, `Wheel.FL`, `wheel fl`.
fn wheel_named(name: &str) -> Option<u32> {
    let rest = name.get(..5).filter(|w| w.eq_ignore_ascii_case("wheel"))?.len();
    let place = name[rest..].strip_prefix(['_', '.', '-', ' ']).unwrap_or(&name[rest..]);
    let place = |of: &&str| place.eq_ignore_ascii_case(of);
    ["fl", "fr", "rl", "rr"].iter().position(place).map(|i| i as u32)
}

/// See [`find_wheels`].
#[doc(hidden)]
pub type NodeName = fn(&World, Entity) -> Option<&str>;

/// Before a tick: finds the wheels among what hangs from the cars that got
/// more of it.
///
/// `node` gives the name an entity has in the model file it came from.
#[doc(hidden)]
pub fn find_wheels(physics: &mut Physics3D, world: &mut World, node: NodeName) {
    let Garage { parts, spare, .. } = &mut physics.garage;
    spare.clear();
    (world.query::<(Entity, &Car, &Children)>()).for_each(|(e, _, children)| {
        if parts.get(&e) != Some(&children.len()) {
            parts.insert(e, children.len());
            spare.push(e);
        }
    });
    for car in spare.drain(..) {
        take_wheels(world, car, node);
    }
}

/// Takes what has the names of wheels for them: it is drawn as the car's
/// wheels, and where the model has them, the car has them.
fn take_wheels(world: &mut World, car: Entity, node: NodeName) {
    let mut found = [None; 4];
    for e in world.descendants(car) {
        let named = |name: Option<&str>| name.and_then(wheel_named);
        let wheel = named(world.get::<EntityName>(e).map(EntityName::as_str)).or_else(|| named(node(world, e)));
        if let Some(wheel) = wheel
            && let Some((_, at)) = below(world, e, |up| up == car)
        {
            found[wheel as usize].get_or_insert((e, at));
        }
    }
    for (wheel, found) in found.iter().enumerate() {
        if let Some((e, at)) = *found
            && !world.has::<WheelModel>(e)
        {
            world.insert(e, WheelModel::new(wheel as u32).turned(at.rotation));
        }
    }
    let scale = world.get::<Transform3D>(car).map_or(Vec3::ONE, |t| t.scale);
    if let [Some(a), Some(b), Some(c), Some(d)] = found
        && let Some(car) = world.get_mut::<Car>(car)
        && car.wheel_count == 0
    {
        *car = car.wheels([a, b, c, d].map(|(_, at)| at.position * scale));
    }
}

/// The nearest entity above `e` that is a `car`, and where `e` is in its space.
fn below(world: &World, e: Entity, car: impl Fn(Entity) -> bool) -> Option<(Entity, Transform3D)> {
    let mut link = *world.get::<Attached3D>(e)?;
    let mut at = link.offset;
    for _ in 0..64 {
        if car(link.to) {
            return Some((link.to, at));
        }
        link = *world.get::<Attached3D>(link.to)?;
        at = compose3d(&link.offset, &at);
    }
    None
}

/// Turns what the driver does into what the wheels do, before they push.
pub(super) fn drive(world: &mut World, garage: &Garage, dt: f32) {
    world
        .query::<(Entity, &mut Car, &mut Vehicle3D, &Transform3D)>()
        .for_each(|(e, car, vehicle, at)| {
            let Some(built) = garage.built.get(&e) else { return };
            let one = |x: f32| if x.is_nan() { 0.0 } else { x.clamp(-1.0, 1.0) };
            let (throttle, steer) = (one(car.input.throttle), one(car.input.steer));
            let speed = car.state.speed;
            let wanted = steer * Car::sane(car.steering, 0.0) / (1.0 + speed.abs() * 0.08);
            let turn = (wanted - car.state.steer).clamp(-2.0 * dt, 2.0 * dt);
            car.state.steer = if car.state.steer.is_finite() {
                car.state.steer + turn
            } else {
                0.0
            };

            let middle = built.middle();
            let is_front = |wheel: &Wheel3D| wheel.position.z < middle;
            let wheels = vehicle.wheels_mut();
            let fronts = wheels.iter().filter(|w| is_front(w)).count();
            let backs = wheels.len() - fronts;
            let driven = match car.driven {
                DrivenWheels::Front if fronts > 0 => fronts,
                DrivenWheels::Back if backs > 0 => backs,
                _ => wheels.len(),
            };
            // Against the way it rolls it brakes, and drives from standing.
            let brakes = throttle != 0.0 && throttle * speed < 0.0 && speed.abs() > 0.5;
            let parked = throttle == 0.0 && speed.abs() < 0.5;
            let top = Car::sane(car.top_speed, 0.1) * if throttle < 0.0 { 1.0 / 3.0 } else { 1.0 };
            let full = built.mass * Car::sane(car.braking, 0.0);
            // Uphill it changes down: it pulls the car's weight as well.
            let up = (at.rotation * Vec3::NEG_Z).y * throttle.signum();
            let pull = Car::sane(car.acceleration, 0.0) + if up.is_finite() { up.max(0.0) * 9.81 } else { 0.0 };
            let slowing = match (brakes, parked) {
                (true, _) => full * throttle.abs(),
                (_, true) => built.mass * 20.0,
                _ if throttle == 0.0 => built.mass * 0.6, // the engine
                _ => 0.0,
            };
            for wheel in wheels {
                let front = is_front(wheel);
                wheel.steer_angle = if front { car.state.steer } else { 0.0 };
                // No more than the tyre can hold: wheels that spin or slide hold less.
                let hold = |force: f32| match wheel.grounded {
                    true => force.min(wheel.suspension_force * built.grip * 0.9),
                    // One in the air would race.
                    false => force * 0.05,
                };
                let drives = match car.driven {
                    DrivenWheels::Front => front || fronts == 0,
                    DrivenWheels::Back => !front || backs == 0,
                    DrivenWheels::All => true,
                };
                let rolls = (wheel.angular_velocity * wheel.radius).abs().max(speed.abs()) / top;
                // And one that spins gets less, until it holds again.
                let spins = wheel.forward_slip * throttle.signum();
                let holds = (1.0 - (spins - 0.5) * 4.0).clamp(0.1, 1.0);
                let push = built.mass * pull * throttle.abs() * (1.0 - rolls * rolls).max(0.0);
                wheel.motor_torque = if drives && !brakes && !(car.input.handbrake && !front) {
                    hold(push / driven as f32) * holds * wheel.radius * throttle.signum()
                } else {
                    0.0
                };
                // The front takes more of it: the weight goes there.
                let share = match (front, fronts == 0 || backs == 0) {
                    (_, true) => 1.0 / (fronts + backs) as f32,
                    (true, _) => 0.6 / fronts as f32,
                    (false, _) => 0.4 / backs as f32,
                };
                wheel.brake_torque = hold(slowing * share) * wheel.radius;
                // Held wheels slide, and what slides doesn't keep its line.
                let held = car.input.handbrake && !front;
                if held {
                    wheel.brake_torque = built.mass * 20.0 * wheel.radius / backs.max(1) as f32;
                }
                let grip = built.grip * if held && speed.abs() > 2.0 { 0.45 } else { 1.0 };
                let sideways = &mut wheel.sideways_friction.stiffness;
                *sideways = if grip < *sideways {
                    grip
                } else {
                    (*sideways + built.grip * dt * 2.0).min(grip)
                };
            }
        });
}

/// After the step: how the cars go now, and their wheels where they are.
pub(super) fn after_step(world: &mut World, garage: &mut Garage, dt: f32) {
    let models = &mut garage.models;
    let mut any = false;
    let mut cars = world.query::<(&mut Car, &Vehicle3D, &Velocity3D, &Transform3D)>();
    cars.for_each(|(car, vehicle, velocity, at)| {
        any = true;
        let speed = velocity.linear.dot(at.rotation * Vec3::NEG_Z);
        let moves = velocity.linear.length();
        car.state.speed = if speed.is_finite() { speed } else { 0.0 };
        let slide = |wheel: &Wheel3D| {
            let part = |slip: f32, from: f32, to: f32| ((slip.abs() - from) / (to - from)).clamp(0.0, 1.0);
            part(wheel.sideways_slip, 0.22, 0.5).max(part(wheel.forward_slip, 0.5, 1.0))
        };
        let slides = vehicle
            .wheels()
            .iter()
            .filter(|w| w.grounded)
            .map(slide)
            .fold(0.0, f32::max);
        car.state.drifting = slides * ((moves - 1.0) / 2.0).clamp(0.0, 1.0);
        let lies = (at.rotation * Vec3::Y).y < 0.35 && moves < 0.5;
        car.state.fallen = if lies { car.state.fallen + dt } else { 0.0 };
    });
    if !any {
        return;
    }
    models.clear();
    world
        .query::<(Entity, &WheelModel)>()
        .for_each(|(e, w)| models.push((e, *w)));
    for &(e, model) in models.iter() {
        let Some((car, at)) = below(world, e, |up| world.has::<Car>(up)) else {
            continue;
        };
        let (Some(vehicle), Some(place)) = (world.get::<Vehicle3D>(car), world.get::<Transform3D>(car)) else {
            continue;
        };
        let Some(wheel) = vehicle.wheels().get(model.wheel as usize) else {
            continue;
        };
        let scale = place.scale;
        let wanted = Transform3D {
            position: wheel.local_position / scale,
            rotation: (wheel.local_rotation * model.turned).normalize(),
            scale: at.scale,
        };
        let above = world.get::<Attached3D>(e).map(|a| a.to).filter(|&up| up != car);
        let above = above.and_then(|up| below(world, up, |c| c == car)).map(|(_, at)| at);
        let offset = above.map_or(wanted, |above| relative3d(&above, &wanted));
        if let Some(own) = world.get_mut::<Attached3D>(e)
            && own.offset != offset
        {
            own.offset = offset;
        }
    }
}
