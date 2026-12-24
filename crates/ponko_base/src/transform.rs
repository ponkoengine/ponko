//! Where an entity is.

use glam::{Mat3, Mat4, Quat, Vec2, Vec3};
use ponko_ecs::Component;

/// Where an entity is: position, rotation and scale.
///
/// Positions are in 2D world units. The default camera maps them to logical
/// window pixels, with `(0, 0)` at the top left and y increasing downward.
///
/// ```
/// # use ponko_base as ponko;
/// # use ponko::prelude::*;
/// let t = ponko::d2::Transform::at(vec2(100.0, 50.0)).rotated(0.5);
/// assert_eq!(t.position, vec2(100.0, 50.0));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, Component)]
#[serde(default)]
#[repr(C)] // shared with C/C++ (`PonkoTransform2D`)
pub struct Transform2D {
    /// Where the entity is, in 2D world units (window pixels while the
    /// camera is at its default position and zoom).
    pub position: Vec2,
    /// Radians, clockwise on screen.
    #[field(angle)]
    pub rotation: f32,
    /// Size multiplier; negative flips. Default `(1, 1)`.
    pub scale: Vec2,
}

impl Default for Transform2D {
    fn default() -> Self {
        Self {
            position: Vec2::ZERO,
            rotation: 0.0,
            scale: Vec2::ONE,
        }
    }
}

impl Transform2D {
    /// Places an entity at `position` in 2D world units, with zero rotation
    /// and unit scale.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// use ponko::{d2::Transform, prelude::*};
    ///
    /// let transform = Transform::at(vec2(32.0, 16.0));
    /// assert_eq!(transform.position, vec2(32.0, 16.0));
    /// assert_eq!(transform.scale, Vec2::ONE);
    /// ```
    #[must_use]
    pub fn at(position: Vec2) -> Self {
        Self {
            position,
            ..Default::default()
        }
    }

    /// Same transform, rotated to `rotation` radians.
    #[must_use]
    pub fn rotated(self, rotation: f32) -> Self {
        Self { rotation, ..self }
    }

    /// The same, `scale` times as large as it is made.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// use ponko::prelude::*;
    /// assert_eq!(ponko::d2::Transform::default().scaled(2.0).scale, Vec2::splat(2.0));
    /// ```
    #[must_use]
    pub fn scaled(self, scale: f32) -> Self {
        self.stretched(Vec2::splat(scale))
    }

    /// The same, with its own `scale` along each axis; a negative one mirrors
    /// it.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// use ponko::prelude::*;
    /// assert_eq!(ponko::d2::Transform::default().stretched(vec2(-1.0, 1.0)).scale.x, -1.0);
    /// ```
    #[must_use]
    pub fn stretched(self, scale: Vec2) -> Self {
        Self { scale, ..self }
    }

    /// `local`, given as seen from this transform, in the world: turned,
    /// stretched and (by a negative scale) mirrored with it. A muzzle on a
    /// gun, a part of a prefab.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let hero = ponko::d2::Transform::at(vec2(100.0, 0.0)).stretched(vec2(-1.0, 1.0)); // faces left
    /// let muzzle = hero.to_world(&ponko::d2::Transform::at(vec2(20.0, -4.0)).rotated(0.5));
    /// assert_eq!((muzzle.position, muzzle.rotation), (vec2(80.0, -4.0), -0.5));
    /// ```
    #[must_use]
    pub fn to_world(&self, local: &Self) -> Self {
        Self {
            position: self.position + Vec2::from_angle(self.rotation).rotate(local.position * self.scale),
            rotation: self.rotation + self.mirrored(local.rotation),
            scale: self.scale * local.scale,
        }
    }

    /// `world` as seen from this transform: undoes
    /// [`to_world`](Self::to_world), exactly unless a scale is zero, or
    /// uneven and turned.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let tank = ponko::d2::Transform::at(vec2(10.0, 0.0)).scaled(2.0);
    /// let local = tank.to_local(&ponko::d2::Transform::at(vec2(14.0, 0.0)));
    /// assert_eq!(local.position, vec2(2.0, 0.0));
    /// ```
    #[must_use]
    pub fn to_local(&self, world: &Self) -> Self {
        let scale = Vec2::select(self.scale.cmpeq(Vec2::ZERO), Vec2::ONE, self.scale);
        Self {
            position: Vec2::from_angle(-self.rotation).rotate(world.position - self.position) / scale,
            rotation: self.mirrored(world.rotation - self.rotation),
            scale: world.scale / scale,
        }
    }

    /// `turn` as it turns seen through this transform's scale: the other way
    /// round when that flips one axis. Its own inverse.
    fn mirrored(&self, turn: f32) -> f32 {
        if (self.scale.x < 0.0) == (self.scale.y < 0.0) {
            turn
        } else {
            -turn
        }
    }
}

impl From<Vec2> for Transform2D {
    /// [`Transform2D::at`].
    fn from(position: Vec2) -> Self {
        Self::at(position)
    }
}

/// Position, rotation and scale of a 3D entity. The position is in world
/// units.
///
/// For an entity attached to another
/// (`Attached3D`),
/// the game (`systems::follow_attachments`) writes its world pose here from the parent's transform and the
/// offset.
///
/// ```
/// # use ponko_base as ponko;
/// # use ponko::prelude::*;
/// let crate_box = ponko::d3::Transform::at(vec3(0.0, 0.5, -3.0)).rotated(Quat::from_rotation_y(0.3));
/// assert_eq!(crate_box.position, vec3(0.0, 0.5, -3.0));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, Component)]
#[serde(default)]
#[repr(C, align(16))] // shared with C/C++ (`PonkoTransform3D`): 48 bytes everywhere
pub struct Transform3D {
    /// Which way it faces. The identity faces -Z with +Y up;
    /// [`forward`](Self::forward) is the turned -Z axis.
    pub rotation: Quat,
    /// Where it is, in world units.
    #[field(unit = "m")]
    pub position: Vec3,
    /// Size along its own axes. Default `(1, 1, 1)`.
    pub scale: Vec3,
}

impl Default for Transform3D {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }
}

impl From<Vec3> for Transform3D {
    /// [`Transform3D::at`].
    fn from(position: Vec3) -> Self {
        Self::at(position)
    }
}

impl Transform3D {
    /// Places the entity at `position` with identity rotation and unit scale.
    /// The position is in 3D world units.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let t = ponko::d3::Transform::at(vec3(1.0, 2.0, 3.0));
    /// assert_eq!(t.scale, Vec3::ONE);
    /// ```
    #[must_use]
    pub fn at(position: Vec3) -> Self {
        Self {
            position,
            ..Self::default()
        }
    }

    /// The same, rotated by `rotation`.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let t = ponko::d3::Transform::default().rotated(Quat::from_rotation_y(1.0));
    /// # let _ = t;
    /// ```
    #[must_use]
    pub fn rotated(self, rotation: Quat) -> Self {
        Self { rotation, ..self }
    }

    /// The same, scaled by `scale` on every axis.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// assert_eq!(ponko::d3::Transform::default().scaled(2.0).scale, Vec3::splat(2.0));
    /// ```
    #[must_use]
    pub fn scaled(self, scale: f32) -> Self {
        self.stretched(Vec3::splat(scale))
    }

    /// The same, with its own `scale` along each axis; a negative one mirrors
    /// it.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let plank = ponko::d3::Transform::default().stretched(vec3(4.0, 0.2, 1.0));
    /// assert_eq!(plank.scale.x, 4.0);
    /// ```
    #[must_use]
    pub fn stretched(self, scale: Vec3) -> Self {
        Self { scale, ..self }
    }

    /// `local`, given as seen from this transform, in the world: turned,
    /// stretched and (by a negative scale) mirrored with it.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let cart = ponko::d3::Transform::at(vec3(10.0, 0.0, 0.0)).scaled(2.0);
    /// let lamp = cart.to_world(&ponko::d3::Transform::at(vec3(0.0, 1.0, 0.0)));
    /// assert_eq!((lamp.position, lamp.scale), (vec3(10.0, 2.0, 0.0), Vec3::splat(2.0)));
    /// ```
    #[must_use]
    pub fn to_world(&self, local: &Self) -> Self {
        compose3d(self, local)
    }

    /// `world` as seen from this transform: undoes
    /// [`to_world`](Self::to_world), exactly unless a scale is zero, or
    /// uneven and turned.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let cart = ponko::d3::Transform::at(vec3(10.0, 0.0, 0.0)).scaled(2.0);
    /// let local = cart.to_local(&ponko::d3::Transform::at(vec3(10.0, 2.0, 0.0)));
    /// assert_eq!((local.position, local.scale), (vec3(0.0, 1.0, 0.0), Vec3::splat(0.5)));
    /// ```
    #[must_use]
    pub fn to_local(&self, world: &Self) -> Self {
        relative3d(self, world)
    }

    /// For a glTF character use [`face`](Self::face): a model's front is its
    /// +Z, and this turns -Z, the way cameras and lights look, to `target`
    /// (with +Y as up).
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let t = ponko::d3::Transform::at(vec3(0.0, 0.0, 5.0)).looking_at(Vec3::ZERO);
    /// assert!((t.forward() - vec3(0.0, 0.0, -1.0)).length() < 1e-5);
    /// ```
    #[must_use]
    pub fn looking_at(self, target: Vec3) -> Self {
        Self {
            rotation: look_rotation(target - self.position),
            ..self
        }
    }

    /// Its -Z axis: the way a camera or a light looks. A glTF character looks
    /// the other way: [`model_forward`](Self::model_forward).
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// assert_eq!(ponko::d3::Transform::default().forward(), vec3(0.0, 0.0, -1.0));
    /// ```
    #[must_use]
    pub fn forward(&self) -> Vec3 {
        self.rotation * Vec3::NEG_Z
    }

    /// The way a glTF model looks: its +Z axis, as the glTF format has it and
    /// Blender exports it.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// assert_eq!(ponko::d3::Transform::default().model_forward(), Vec3::Z);
    /// ```
    #[must_use]
    pub fn model_forward(&self) -> Vec3 {
        self.rotation * Vec3::Z
    }

    /// Turns a character to look at `target`, at once: its
    /// [front](Self::model_forward) points there, and it stands upright, so
    /// a target above or below doesn't tip it over. Right above, or where it
    /// stands, there is nowhere to turn, and it stays as it is.
    ///
    /// It turns the transform itself, like [`looking_at`](Self::looking_at):
    /// for an entity attached to another, that is the turn in the world.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let mut enemy = ponko::d3::Transform::at(vec3(0.0, 0.0, 5.0));
    /// let player = vec3(3.0, 1.0, 5.0);
    /// enemy.face(player);
    /// assert!((enemy.model_forward() - Vec3::X).length() < 1e-5);
    /// ```
    pub fn face(&mut self, target: Vec3) {
        self.turn_towards(target - self.position, std::f32::consts::PI);
    }

    /// Turns a character's [front](Self::model_forward) towards `direction`
    /// by at most `max_radians`, the shorter way round and upright. Call it
    /// every tick with the way it walks and `speed * dt` radians: 10 a second
    /// is brisk. Without a direction (the stick is let go) it stays as it is.
    /// To something exactly behind it turns left.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let mut t = ponko::d3::Transform::default(); // looks along +Z
    /// t.turn_towards(Vec3::X, 0.5);
    /// assert!((t.model_forward().angle_between(Vec3::Z) - 0.5).abs() < 1e-3);
    /// t.turn_towards(Vec3::X, 10.0); // no further than asked
    /// assert!((t.model_forward() - Vec3::X).length() < 1e-5);
    /// ```
    pub fn turn_towards(&mut self, direction: Vec3, max_radians: f32) {
        use std::f32::consts::{PI, TAU};
        let flat = Vec2::new(direction.x, direction.z);
        if !direction.is_finite() || flat.length_squared() < 1e-8 {
            return;
        }
        let wanted = crate::same_maths::atan2(flat.x, flat.y);
        let front = self.model_forward();
        let now = crate::same_maths::atan2(front.x, front.z);
        // Within half a turn; just short of half a turn right is behind.
        let mut turn = (wanted - now + PI).rem_euclid(TAU) - PI;
        if turn < 1e-3 - PI {
            turn += TAU;
        }
        let yaw = if turn.abs() <= max_radians {
            wanted
        } else {
            now + turn.signum() * max_radians.max(0.0)
        };
        self.rotation = Quat::from_rotation_y(yaw);
    }

    /// The matrix from its local space to the world.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let m = ponko::d3::Transform::at(vec3(1.0, 0.0, 0.0)).matrix();
    /// assert_eq!(m.transform_point3(Vec3::ZERO), vec3(1.0, 0.0, 0.0));
    /// ```
    #[must_use]
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.position)
    }
}

/// The distance between two places on the ground: without the height. For
/// "is it close enough" with characters, whose feet and heads are at
/// different heights.
///
/// ```
/// # use ponko_base as ponko;
/// use ponko::prelude::*;
/// use ponko::d3::flat_distance;
///
/// assert_eq!(flat_distance(vec3(0.0, 9.0, 0.0), vec3(3.0, 0.0, 4.0)), 5.0);
/// ```
#[must_use]
pub fn flat_distance(a: Vec3, b: Vec3) -> f32 {
    Vec2::new(a.x - b.x, a.z - b.z).length()
}

/// The rotation that turns -Z towards `direction`, keeping +Y up (or +Z up
/// when looking straight up or down).
#[doc(hidden)]
#[must_use]
pub fn look_rotation(direction: Vec3) -> Quat {
    let forward = direction.try_normalize().unwrap_or(Vec3::NEG_Z);
    let up = if forward.y.abs() > 0.999 { Vec3::Z } else { Vec3::Y };
    let right = forward.cross(up).normalize();
    let up = right.cross(forward);
    Quat::from_mat3(&Mat3::from_cols(right, up, -forward))
}

/// `rotation` as it turns seen through a space scaled by `scale`: where that
/// mirrors (negative scales), it turns the other way round (a door ajar in
/// a mirrored house). Its own inverse.
fn mirrored3d(rotation: Quat, scale: Vec3) -> Quat {
    let sign = |s: f32| if s < 0.0 { -1.0 } else { 1.0 };
    let [x, y, z] = scale.to_array().map(sign);
    Quat::from_xyzw(rotation.x * y * z, rotation.y * x * z, rotation.z * x * y, rotation.w)
}

/// `local`, given in `parent`'s space, as a world transform.
#[doc(hidden)]
#[must_use]
pub fn compose3d(parent: &Transform3D, local: &Transform3D) -> Transform3D {
    Transform3D {
        position: parent.position + parent.rotation * (parent.scale * local.position),
        rotation: (parent.rotation * mirrored3d(local.rotation, parent.scale)).normalize(),
        scale: parent.scale * local.scale,
    }
}

/// `world` in `parent`'s space: the inverse of [`compose3d`] (exact unless
/// a scale is zero, or non-uniform and rotated).
#[doc(hidden)]
#[must_use]
pub fn relative3d(parent: &Transform3D, world: &Transform3D) -> Transform3D {
    let divide = |a: Vec3, b: Vec3| {
        Vec3::new(
            if b.x == 0.0 { a.x } else { a.x / b.x },
            if b.y == 0.0 { a.y } else { a.y / b.y },
            if b.z == 0.0 { a.z } else { a.z / b.z },
        )
    };
    let inverse = parent.rotation.inverse();
    Transform3D {
        position: divide(inverse * (world.position - parent.position), parent.scale),
        rotation: mirrored3d((inverse * world.rotation).normalize(), parent.scale),
        scale: divide(world.scale, parent.scale),
    }
}
