//! What a predicted step may ask: the level around it ([`LevelView`]), at the
//! moment its input was given; and ready characters to walk through it
//! ([`Mover2D`], [`Mover3D`]).

#[cfg(feature = "physics")]
use glam::Vec2;
#[cfg(feature = "physics3d")]
use glam::Vec3;
#[cfg(feature = "physics3d")]
use ponko_ecs::Entity;
#[cfg(any(feature = "physics", feature = "physics3d"))]
use ponko_ecs::World;

#[cfg(any(feature = "physics", feature = "physics3d"))]
use super::fields::{Fields, Quantize, Replicate};
#[cfg(feature = "physics")]
use crate::d2;
#[cfg(feature = "physics3d")]
use crate::d3;
#[cfg(any(feature = "physics", feature = "physics3d"))]
use ponko_ecs::Component;

/// The levels this machine's predicted steps ask, copied from its physics.
#[derive(Default)]
pub(crate) struct Grounds {
    #[cfg(feature = "physics")]
    flat: crate::physics::level::Level2D,
    #[cfg(feature = "physics3d")]
    solid: crate::physics3d_impl::level::Level3D,
}

impl Grounds {
    #[cfg(feature = "physics")]
    pub(crate) fn follow(&mut self, physics: &crate::physics::Physics, world: &mut World) {
        self.flat.follow(physics, world);
    }

    #[cfg(feature = "physics3d")]
    pub(crate) fn follow3d(&mut self, physics: &crate::physics3d_impl::Physics3D, world: &mut World) {
        self.solid.follow(physics, world);
    }

    /// The level in the tick `tick` of a game that runs `hz` a second.
    pub(crate) fn at(&mut self, tick: u32, hz: f64) -> LevelView<'_> {
        let time = f64::from(tick) / hz;
        let dt = (1.0 / hz) as f32;
        #[cfg(feature = "physics")]
        self.flat.at(time, dt);
        #[cfg(feature = "physics3d")]
        self.solid.at(time, dt);
        LevelView {
            dt,
            time,
            grounds: self,
        }
    }
}

/// The level around a predicted character, in a step declared with
/// [`Replication::predicted_in_level`](super::Replication::predicted_in_level):
/// every fixed collider that is no sensor (tilemaps, boxes, meshes, terrain)
/// and every [`MovingPlatform`](crate::moving_platform::MovingPlatform), each where
/// it is at the moment of the input.
///
/// Whatever else moves (other players, crates, cars) isn't in it: this
/// machine doesn't know yet where it will be. The server does, and what it
/// decides arrives as a correction.
///
/// The server and the client that predicts ask the same questions and get
/// the same answers, to the last bit, so nothing is corrected as long as the
/// character only meets the level.
pub struct LevelView<'a> {
    /// The length of the step in seconds.
    pub dt: f32,
    /// Seconds since the level began, as the server counts them: for what
    /// moves by the clock.
    pub time: f64,
    #[cfg_attr(not(any(feature = "physics", feature = "physics3d")), allow(dead_code))]
    grounds: &'a Grounds,
}

impl LevelView<'_> {
    /// Asks the 2D level what you would ask `ctx.physics`: rays, shapes,
    /// what overlaps.
    #[cfg(feature = "physics")]
    #[must_use]
    pub fn physics(&self) -> &crate::d2::Physics {
        &self.grounds.flat.physics
    }

    /// Asks the 3D level what you would ask `ctx.physics3d`.
    #[cfg(feature = "physics3d")]
    #[must_use]
    pub fn physics3d(&self) -> &crate::d3::Physics {
        &self.grounds.solid.physics
    }

    /// Moves `mover` for one step by its velocity and gravity, as the physics
    /// moves a [`d2::Character`](crate::d2::Character): along walls, up
    /// slopes and steps, onto one-way and moving platforms. `shape` is what
    /// it walks as, and `character` how (its slopes, steps, coyote time; what
    /// `mover` holds isn't read from it).
    #[cfg(feature = "physics")]
    pub fn move_2d(&self, mover: &mut Mover2D, shape: &d2::Collider, character: &d2::Character) {
        let mut c = d2::Character {
            velocity: mover.velocity,
            grounded: mover.grounded,
            ground_velocity: mover.ground_velocity,
            coyote_left: mover.coyote_left,
            jump_speed: mover.jump_speed,
            jump_left: if mover.jump_asked {
                character.jump_buffer.max(0.0)
            } else {
                mover.jump_left
            },
            push_mass: 0.0,
            ..*character
        };
        let physics = &self.grounds.flat.physics;
        mover.position = physics.walk(&mut c, shape, mover.position, &mut mover.drops, self.dt);
        *mover = Mover2D {
            position: mover.position,
            drops: mover.drops,
            velocity: c.velocity,
            grounded: c.grounded,
            landed: c.landed,
            jumped: c.jumped,
            wall: c.wall as i8,
            ground_velocity: c.ground_velocity,
            coyote_left: c.coyote_left,
            jump_speed: c.jump_speed,
            jump_left: c.jump_left,
            jump_asked: false,
        };
    }

    /// Moves `mover` for one step by its velocity and gravity, as the physics
    /// moves a [`d3::Character`](crate::d3::Character): along walls, up
    /// slopes and stairs, with the platform it stands on. `character` is its
    /// size and how it walks; its velocity isn't read. Before you make it
    /// larger, ask [`fits`](crate::d3::Character::fits).
    #[cfg(feature = "physics3d")]
    pub fn move_3d(&self, mover: &mut Mover3D, character: &d3::Character) {
        let mut c = d3::Character {
            velocity: mover.velocity,
            grounded: mover.grounded,
            ground_velocity: mover.ground_velocity,
            ..*character
        };
        let nobody = Entity::from_bits(u64::MAX);
        let physics = &self.grounds.solid.physics;
        *mover = Mover3D {
            position: physics.move_character(nobody, &mut c, mover.position, self.dt),
            velocity: c.velocity,
            grounded: c.grounded,
            ground_velocity: c.ground_velocity,
        };
    }
}

/// A 2D character whose player sees it move at once: everything
/// [`LevelView::move_2d`] needs to know from one step to the next. Declare it with
/// [`Replication::predicted_in_level`](super::Replication::predicted_in_level),
/// or have one in a component of your own and visit it in its
/// [`Replicate::fields`].
#[cfg(feature = "physics")]
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Mover2D {
    /// Where its collider is, in pixels.
    pub position: Vec2,
    /// Pixels per second, relative to what it stands on. Set `x` to walk.
    pub velocity: Vec2,
    /// It stands on something.
    pub grounded: bool,
    /// It landed in the last step.
    pub landed: bool,
    /// It jumped in the last step.
    pub jumped: bool,
    /// The side it pressed against a wall on: -1 left, 1 right, 0 none.
    pub wall: i8,
    /// How fast what it stands on moves.
    pub ground_velocity: Vec2,
    coyote_left: f32,
    jump_speed: f32,
    jump_left: f32,
    jump_asked: bool,
    drops: bool,
}

#[cfg(feature = "physics")]
impl Default for Mover2D {
    fn default() -> Self {
        Self::at(Vec2::ZERO)
    }
}

#[cfg(feature = "physics")]
impl Mover2D {
    /// One that stands still at `position`.
    #[must_use]
    pub fn at(position: Vec2) -> Self {
        Self {
            position,
            velocity: Vec2::ZERO,
            grounded: false,
            landed: false,
            jumped: false,
            wall: 0,
            ground_velocity: Vec2::ZERO,
            coyote_left: 0.0,
            jump_speed: 0.0,
            jump_left: -1.0,
            jump_asked: false,
            drops: false,
        }
    }

    /// Jumps at `speed` pixels per second in the next step, if it stands on
    /// something or did a moment ago, or else as soon as it lands, if that is
    /// soon: as [`d2::Character::jump`](crate::d2::Character::jump).
    pub fn jump(&mut self, speed: f32) {
        self.jump_speed = speed;
        self.jump_asked = true;
    }

    /// Falls through the one-way platform it stands on. On solid ground
    /// nothing happens.
    pub fn drop_through(&mut self) {
        self.drops = self.grounded;
    }
}

#[cfg(feature = "physics")]
impl Replicate for Mover2D {
    fn fields(&mut self, f: &mut Fields<'_>) {
        // As they are: rounding would lift it off the ground or sink it in.
        f.vec2("position", &mut self.position, Quantize::Exact);
        f.vec2("velocity", &mut self.velocity, Quantize::Exact);
        f.vec2("ground_velocity", &mut self.ground_velocity, Quantize::Exact);
        f.f32("coyote_left", &mut self.coyote_left, Quantize::Exact);
        f.f32("jump_speed", &mut self.jump_speed, Quantize::Exact);
        f.f32("jump_left", &mut self.jump_left, Quantize::Exact);
        f.i8("wall", &mut self.wall, Quantize::Bits(2));
        f.bool("grounded", &mut self.grounded);
        f.bool("landed", &mut self.landed);
        f.bool("jumped", &mut self.jumped);
        f.bool("drops", &mut self.drops);
    }
}

/// A 3D character whose player sees it move at once: everything
/// [`LevelView::move_3d`] needs to know from one step to the next. See
/// [`Mover2D`].
#[cfg(feature = "physics3d")]
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct Mover3D {
    /// Where its feet are, in meters.
    pub position: Vec3,
    /// Meters per second, relative to what it stands on. Set `x` and `z` to
    /// walk, and `y` to jump.
    pub velocity: Vec3,
    /// It stands on something.
    pub grounded: bool,
    /// How fast what it stands on moves.
    pub ground_velocity: Vec3,
}

#[cfg(feature = "physics3d")]
impl Mover3D {
    /// One that stands still with its feet at `position`.
    #[must_use]
    pub fn at(position: Vec3) -> Self {
        Self {
            position,
            ..Self::default()
        }
    }
}

#[cfg(feature = "physics3d")]
impl Replicate for Mover3D {
    fn fields(&mut self, f: &mut Fields<'_>) {
        f.vec3("position", &mut self.position, Quantize::Exact);
        f.vec3("velocity", &mut self.velocity, Quantize::Exact);
        f.vec3("ground_velocity", &mut self.ground_velocity, Quantize::Exact);
        f.bool("grounded", &mut self.grounded);
    }
}

/// When the inputs of a client were given, in ticks of its game since the
/// level began on the server: counted from the last one the server told.
#[derive(Clone, Copy, Debug)]
pub(crate) struct InputClock {
    pub(crate) hz: f64,
    told: (u16, u32),
}

impl Default for InputClock {
    fn default() -> Self {
        Self::new(60.0)
    }
}

impl InputClock {
    pub(crate) fn new(hz: f64) -> Self {
        Self { hz, told: (0, 0) }
    }

    /// The server applied input `seq` as tick `tick`.
    pub(crate) fn told(&mut self, seq: u16, tick: u32) {
        self.told = (seq, tick);
    }

    /// The tick of input `seq`.
    pub(crate) fn tick(&self, seq: u16) -> u32 {
        let (from, tick) = self.told;
        later(tick, from, seq)
    }
}

/// The tick of input `seq`, if input `from` was that of `tick`.
pub(crate) fn later(tick: u32, from: u16, seq: u16) -> u32 {
    tick.wrapping_add_signed(i32::from(seq.wrapping_sub(from).cast_signed()))
}
