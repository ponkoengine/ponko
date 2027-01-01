//! How a joint's axes move and are driven, the same in 2D and 3D.

use serde::{Deserialize, Serialize};

/// What one axis of a joint lets the bodies do. Distances are in the world's
/// units (pixels in 2D, meters in 3D), angles in radians.
/// ```
/// use ponko::collision::JointMotion;
/// let swing = JointMotion::Limited(-0.5, 0.5);
/// assert_ne!(swing, JointMotion::Locked);
/// ```
#[derive(ponko_macros::Describe, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum JointMotion {
    /// Unconstrained.
    Free,
    /// No relative movement.
    Locked,
    /// Between a least and a most, both included.
    Limited(f32, f32),
}

/// A motor or a spring on one axis of a joint. It pushes as hard as the
/// bodies are heavy, so the same numbers move a crate and a truck alike;
/// `max_force` caps it.
/// ```
/// use ponko::collision::JointDrive;
/// let wheel = JointDrive::velocity(12.0, 20.0);
/// assert_eq!(wheel.target_velocity, 12.0);
/// ```
#[derive(ponko_macros::Describe, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct JointDrive {
    /// Where the spring pulls to: a distance or an angle, 0 the rest pose.
    pub target_position: f32,
    /// The speed the motor aims for.
    pub target_velocity: f32,
    /// How hard the spring pulls to `target_position`. 0: a motor only.
    #[field(range = 0.0..)]
    pub stiffness: f32,
    /// How hard it holds `target_velocity`; for a spring, how soon it stops
    /// swinging.
    #[field(range = 0.0..)]
    pub damping: f32,
    /// The most force (or torque) it uses; infinity for no cap (`null` in
    /// JSON).
    #[serde(with = "unlimited")]
    #[field(range = 0.0..)]
    pub max_force: f32,
}

impl Default for JointDrive {
    /// Holds the axis at speed 0.
    fn default() -> Self {
        Self::velocity(0.0, MOTOR_DAMPING)
    }
}

/// What [`JointDrive::velocity`] of a joint's `motor` holds its speed with:
/// it is at speed in a few hundredths of a second and keeps it under load.
#[doc(hidden)]
pub const MOTOR_DAMPING: f32 = 100.0;

/// What a drive holds a rod's length with, instead of a hard limit.
#[doc(hidden)]
pub const HARD: f32 = 1.0e8;

/// Infinity as JSON `null`, which is what JSON writes for it anyway, so
/// that it reads back.
mod unlimited {
    pub fn serialize<S: serde::Serializer>(v: &f32, s: S) -> Result<S::Ok, S::Error> {
        serde::Serialize::serialize(&v.is_finite().then_some(*v), s)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
        Ok(<Option<f32> as serde::Deserialize>::deserialize(d)?.unwrap_or(f32::INFINITY))
    }
}

impl JointDrive {
    /// A motor: aims for a speed, the harder the more `damping`.
    /// ```
    /// use ponko::collision::JointDrive;
    /// assert_eq!(JointDrive::velocity(3.0, 5.0).stiffness, 0.0);
    /// ```
    #[must_use]
    pub const fn velocity(target_velocity: f32, damping: f32) -> Self {
        Self {
            target_position: 0.0,
            target_velocity,
            stiffness: 0.0,
            damping,
            max_force: f32::INFINITY,
        }
    }
    /// A spring that pulls to a distance or an angle and comes to rest there.
    /// ```
    /// use ponko::collision::JointDrive;
    /// assert_eq!(JointDrive::spring(0.5, 100.0, 20.0).target_position, 0.5);
    /// ```
    #[must_use]
    pub const fn spring(target_position: f32, stiffness: f32, damping: f32) -> Self {
        Self {
            target_position,
            target_velocity: 0.0,
            stiffness,
            damping,
            max_force: f32::INFINITY,
        }
    }
    /// The same drive with at most this much force (or torque).
    #[must_use]
    pub const fn max_force(self, max_force: f32) -> Self {
        Self { max_force, ..self }
    }
}

/// The least and most a distance joint allows.
#[doc(hidden)]
pub fn distance_limits(distance: JointMotion) -> Option<[f32; 2]> {
    match distance {
        JointMotion::Limited(min, max) => Some([min.max(0.0), max.max(min).max(1.0e-4)]),
        JointMotion::Free | JointMotion::Locked => None,
    }
}
