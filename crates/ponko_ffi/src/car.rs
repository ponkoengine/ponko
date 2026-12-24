//! Cars that drive, from C (Rust `d3::Car`): the `Car` component with its
//! four kinds, and `WheelModel` for what draws its wheels.
#![cfg_attr(not(feature = "physics3d"), allow(unused_variables))]

use crate::{PonkoQuat, PonkoStatus, PonkoVec3, PonkoWorld};

/// What the driver of a car does (Rust `d3::CarInput`). Set it each tick.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PonkoCarInput {
    /// 1 is full throttle, -1 brakes and then drives backwards.
    pub throttle: f32,
    /// -1 is all the way to the left, 1 to the right.
    pub steer: f32,
    /// Holds the back wheels.
    pub handbrake: bool,
}

/// The wheels the engine of a car turns (Rust `d3::DrivenWheels`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum PonkoDrivenWheels {
    /// The front ones.
    PONKO_DRIVEN_FRONT = 0,
    /// The back ones.
    PONKO_DRIVEN_BACK = 1,
    /// All of them.
    PONKO_DRIVEN_ALL = 2,
}

/// The built-in `Car` component (Rust `d3::Car`): a car that drives, with the
/// numbers of its kind. Start from `ponko_car_road`, `ponko_car_sports`,
/// `ponko_car_kart` or `ponko_car_truck`, spawn it with a transform on the
/// ground, and set its `input` each tick. The physics step gives it its body,
/// collider and wheels.
/// ```
/// use ponko_ffi::*;
/// let size = PonkoVec3 { x: 1.8, y: 1.4, z: 4.2 };
/// assert_eq!(ponko_car_road(size).top_speed, 45.0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoCar {
    /// What the driver does.
    pub input: PonkoCarInput,
    /// Width, height and length of the whole car, in meters.
    pub size: PonkoVec3,
    /// How heavy it is, in kg.
    pub mass: f32,
    /// As fast as it gets on flat ground, m/s. Backwards a third of that.
    pub top_speed: f32,
    /// How fast it gets faster from a standstill, m/s².
    pub acceleration: f32,
    /// How fast the brakes slow it down, m/s².
    pub braking: f32,
    /// How far the front wheels turn at a standstill, radians.
    pub steering: f32,
    /// How well the tyres hold: 1 for ordinary ones on a dry road.
    pub grip: f32,
    /// The wheels the engine turns, a `PonkoDrivenWheels`.
    pub driven: u32,
    /// The radius of its wheels, in meters.
    pub wheel_radius: f32,
    /// How many of `wheels` there are, up to 8. 0: those of its model, else
    /// one in each corner.
    pub wheel_count: u32,
    /// Where the middles of its wheels are, as they stand on the ground: front
    /// left, front right, rear left, rear right.
    pub wheels: [PonkoVec3; 8],
    /// Its speed along itself as of the last step, m/s: negative backwards.
    pub speed: f32,
    /// How much its tyres slide, from 0 to 1.
    pub drifting: f32,
    /// How far its front wheels are turned now, radians.
    pub steer: f32,
    /// How long it has been lying on its roof or its side, in seconds. From
    /// 2 on, Rust's `Car::upside_down` says so.
    pub fallen: f32,
    /// Set it to put the car on its wheels at the next step (Rust
    /// `Car::right_itself`).
    pub righting: bool,
}

/// The built-in `WheelModel` component (Rust `d3::WheelModel`): the entity,
/// attached to a car, is drawn as its wheel number `wheel`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoWheelModel {
    /// 0 front left, 1 front right, 2 rear left, 3 rear right.
    pub wheel: u32,
    /// How its model is turned to stand like a wheel, its axle along X.
    pub turned: PonkoQuat,
}

/// An ordinary car: 1200 kg, front-wheel drive, 45 m/s (Rust `Car::road`).
/// `size` is width, height and length of the whole car in meters.
/// ```
/// assert_eq!(ponko_ffi::ponko_car_road(Default::default()).mass, 1200.0);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_car_road(size: PonkoVec3) -> PonkoCar {
    PonkoCar {
        input: PonkoCarInput::default(),
        size,
        mass: 1200.0,
        top_speed: 45.0,
        acceleration: 4.3,
        braking: 9.0,
        steering: 0.6,
        grip: 1.3,
        driven: PonkoDrivenWheels::PONKO_DRIVEN_FRONT as u32,
        wheel_radius: 0.35,
        wheel_count: 0,
        wheels: [PonkoVec3::default(); 8],
        speed: 0.0,
        drifting: 0.0,
        steer: 0.0,
        fallen: 0.0,
        righting: false,
    }
}

/// A fast one: 70 m/s, rear-wheel drive, wide tyres (Rust `Car::sports`).
/// ```
/// assert_eq!(ponko_ffi::ponko_car_sports(Default::default()).top_speed, 70.0);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_car_sports(size: PonkoVec3) -> PonkoCar {
    PonkoCar {
        mass: 1300.0,
        top_speed: 70.0,
        acceleration: 8.0,
        braking: 11.0,
        steering: 0.55,
        grip: 1.6,
        driven: PonkoDrivenWheels::PONKO_DRIVEN_BACK as u32,
        wheel_radius: 0.34,
        ..ponko_car_road(size)
    }
}

/// A small, light one: 180 kg, 22 m/s (Rust `Car::kart`).
/// ```
/// assert_eq!(ponko_ffi::ponko_car_kart(Default::default()).mass, 180.0);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_car_kart(size: PonkoVec3) -> PonkoCar {
    PonkoCar {
        mass: 180.0,
        top_speed: 22.0,
        acceleration: 7.0,
        braking: 9.0,
        steering: 0.5,
        grip: 1.6,
        driven: PonkoDrivenWheels::PONKO_DRIVEN_BACK as u32,
        wheel_radius: 0.15,
        ..ponko_car_road(size)
    }
}

/// A heavy, slow one: 6000 kg, 25 m/s (Rust `Car::truck`).
/// ```
/// assert_eq!(ponko_ffi::ponko_car_truck(Default::default()).mass, 6000.0);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_car_truck(size: PonkoVec3) -> PonkoCar {
    PonkoCar {
        mass: 6000.0,
        top_speed: 25.0,
        acceleration: 1.8,
        braking: 6.0,
        steering: 0.5,
        grip: 1.1,
        driven: PonkoDrivenWheels::PONKO_DRIVEN_BACK as u32,
        wheel_radius: 0.5,
        ..ponko_car_road(size)
    }
}

/// The id of the built-in `Car` component (`PonkoCar`), registering it if
/// needed.
/// # Safety
/// Live handle and writable output.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { let mut id = 99; assert_eq!(ponko_car_component(w, &mut id), PonkoStatus::PONKO_OK); ponko_world_free(w); }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_car_component(world: *mut PonkoWorld, out_id: *mut u32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::car(world, out_id) }
}

/// The id of the built-in `WheelModel` component (`PonkoWheelModel`),
/// registering it if needed.
/// # Safety
/// Live handle and writable output.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { let mut id = 99; assert_eq!(ponko_wheel_model_component(w, &mut id), PonkoStatus::PONKO_OK); ponko_world_free(w); }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_wheel_model_component(world: *mut PonkoWorld, out_id: *mut u32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::wheel_model(world, out_id) }
}

#[cfg(feature = "physics3d")]
pub(crate) mod imp {
    use ponko::d3::{Car, CarInput, CarState, DrivenWheels, WheelModel};
    use ponko::prelude::{Quat, Vec3};

    use super::*;
    use crate::{CMirror, Failure, Mirror, builtin, invalid, mirror};

    fn vec(v: PonkoVec3) -> Vec3 {
        Vec3::new(v.x, v.y, v.z)
    }
    fn to_c(v: Vec3) -> PonkoVec3 {
        PonkoVec3 { x: v.x, y: v.y, z: v.z }
    }

    // Numbers that make no sense are the engine's to put right, as in Rust.
    impl CMirror for Car {
        type C = PonkoCar;
        fn from_c(c: &PonkoCar) -> Result<Self, Failure> {
            if c.wheel_count as usize > Car::MAX_WHEELS {
                return Err(invalid("a car has at most 8 wheels"));
            }
            let mut car = Car::road(vec(c.size));
            car.input = CarInput {
                throttle: c.input.throttle,
                steer: c.input.steer,
                handbrake: c.input.handbrake,
            };
            (car.mass, car.top_speed) = (c.mass, c.top_speed);
            (car.acceleration, car.braking) = (c.acceleration, c.braking);
            (car.steering, car.grip, car.wheel_radius) = (c.steering, c.grip, c.wheel_radius);
            car.driven = match c.driven {
                0 => DrivenWheels::Front,
                1 => DrivenWheels::Back,
                2 => DrivenWheels::All,
                _ => return Err(invalid("a car's driven wheels are not a PonkoDrivenWheels")),
            };
            (car.wheel_count, car.wheels) = (c.wheel_count, c.wheels.map(vec));
            car.state = CarState {
                speed: c.speed,
                drifting: c.drifting,
                steer: c.steer,
                fallen: c.fallen,
                righting: c.righting,
            };
            Ok(car)
        }
        fn to_c(&self) -> PonkoCar {
            PonkoCar {
                input: PonkoCarInput {
                    throttle: self.input.throttle,
                    steer: self.input.steer,
                    handbrake: self.input.handbrake,
                },
                size: to_c(self.size),
                mass: self.mass,
                top_speed: self.top_speed,
                acceleration: self.acceleration,
                braking: self.braking,
                steering: self.steering,
                grip: self.grip,
                driven: self.driven as u32,
                wheel_radius: self.wheel_radius,
                wheel_count: self.wheel_count,
                wheels: self.wheels.map(to_c),
                speed: self.state.speed,
                drifting: self.state.drifting,
                steer: self.state.steer,
                fallen: self.state.fallen,
                righting: self.state.righting,
            }
        }
    }

    impl CMirror for WheelModel {
        type C = PonkoWheelModel;
        fn from_c(c: &PonkoWheelModel) -> Result<Self, Failure> {
            let turned = Quat::from_xyzw(c.turned.x, c.turned.y, c.turned.z, c.turned.w);
            if !turned.is_finite() || turned.length_squared() < 1e-6 {
                return Err(invalid(
                    "a wheel model's turn is not a rotation: ponko_quat_identity() is none",
                ));
            }
            Ok(WheelModel::new(c.wheel).turned(turned.normalize()))
        }
        fn to_c(&self) -> PonkoWheelModel {
            let q = self.turned;
            PonkoWheelModel {
                wheel: self.wheel,
                turned: PonkoQuat {
                    x: q.x,
                    y: q.y,
                    z: q.z,
                    w: q.w,
                },
            }
        }
    }

    pub(crate) static CAR: Mirror = mirror::<Car>();
    pub(crate) static WHEEL_MODEL: Mirror = mirror::<WheelModel>();

    pub(super) unsafe fn car(world: *mut PonkoWorld, out_id: *mut u32) -> PonkoStatus {
        // SAFETY: forwarded caller contract.
        unsafe { builtin::<Car>(world, out_id) }
    }
    pub(super) unsafe fn wheel_model(world: *mut PonkoWorld, out_id: *mut u32) -> PonkoStatus {
        // SAFETY: forwarded caller contract.
        unsafe { builtin::<WheelModel>(world, out_id) }
    }
}

#[cfg(not(feature = "physics3d"))]
mod imp {
    use super::*;
    use crate::{boundary, invalid};

    pub(super) unsafe fn car(_: *mut PonkoWorld, _: *mut u32) -> PonkoStatus {
        boundary(|| Err(invalid("ponko_ffi was built without the `physics3d` feature")))
    }
    pub(super) unsafe fn wheel_model(_: *mut PonkoWorld, _: *mut u32) -> PonkoStatus {
        boundary(|| Err(invalid("ponko_ffi was built without the `physics3d` feature")))
    }
}
