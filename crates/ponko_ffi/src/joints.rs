//! The physics joints, 2D and 3D: the same words for both.

use crate::three::{PonkoTransform3D, PonkoVec3};
use crate::{PonkoTransform2D, PonkoVec2};

/// How one axis of a joint may move.
/// ```
/// let _ = ponko_ffi::PonkoJointMotionKind::PONKO_JOINT_LIMITED;
/// ```
#[repr(C)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PonkoJointMotionKind {
    /// Moves freely.
    PONKO_JOINT_FREE = 0,
    /// Doesn't move.
    PONKO_JOINT_LOCKED = 1,
    /// Moves between `min` and `max` (a distance, or radians for turning axes).
    PONKO_JOINT_LIMITED = 2,
}

/// One axis of a joint (Rust `JointMotion`).
/// ```
/// let m = ponko_ffi::ponko_joint3d_fixed(0, 0).axes[0];
/// assert_eq!(m.kind, ponko_ffi::PonkoJointMotionKind::PONKO_JOINT_LOCKED);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoJointMotion {
    /// Free, locked or limited.
    pub kind: PonkoJointMotionKind,
    /// The lower limit, when limited.
    pub min: f32,
    /// The upper limit, when limited.
    pub max: f32,
}

/// A motor on one axis of a joint (Rust `JointDrive`): a spring toward
/// `target_position` (`stiffness`), and toward `target_velocity` (`damping`).
/// ```
/// assert!(!ponko_ffi::ponko_joint3d_fixed(0, 0).drives[0].enabled);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoJointDrive {
    /// Whether this axis has a motor.
    pub enabled: bool,
    /// Where the spring pulls to (a distance or radians).
    pub target_position: f32,
    /// The speed the motor aims for.
    pub target_velocity: f32,
    /// Spring strength toward the target position.
    pub stiffness: f32,
    /// Strength toward the target velocity.
    pub damping: f32,
    /// The most force (or torque) it uses; infinity for no cap.
    pub max_force: f32,
}

/// The built-in `Joint2D` component: put it on its own entity to join two
/// bodies. Axes and drives are in the order linear X, linear Y, angular.
/// Start from `ponko_joint2d_hinge`, `_fixed`, `_slider`, `_distance`,
/// `_rope` or `_generic`. A frame that isn't set is worked out when the joint
/// starts to hold, from the `PonkoTransform2D` of its entity or else the
/// middle of body B. Despawning it or either body removes the joint. Not a
/// query column.
/// ```
/// let j = ponko_ffi::ponko_joint2d_hinge(1, 2);
/// assert_eq!(j.axes[2].kind, ponko_ffi::PonkoJointMotionKind::PONKO_JOINT_FREE);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoJoint2D {
    /// The first body's entity.
    pub body_a: u64,
    /// The second body's entity.
    pub body_b: u64,
    /// The joint's frame in body A's space, if `has_frame_a`.
    pub frame_a: PonkoTransform2D,
    /// The joint's frame in body B's space, if `has_frame_b`.
    pub frame_b: PonkoTransform2D,
    /// Whether `frame_a` counts.
    pub has_frame_a: bool,
    /// Whether `frame_b` counts.
    pub has_frame_b: bool,
    /// The way of the X axis in the frames: where a slider slides.
    pub axis: PonkoVec2,
    /// How each axis may move.
    pub axes: [PonkoJointMotion; 3],
    /// Motors, per axis.
    pub drives: [PonkoJointDrive; 3],
    /// How far apart the frames may be, in any direction. Free: the axes
    /// say. Locked: as far as when the joint starts to hold.
    pub distance: PonkoJointMotion,
    /// Whether the two joined bodies still collide with each other. Default false.
    pub contacts_enabled: bool,
}

/// The built-in `Joint3D` component: put it on its own entity to join two
/// bodies. Axes and drives are in the order linear X, Y, Z, then angular X,
/// Y, Z. Start from `ponko_joint3d_hinge`, `_ball`, `_fixed`, `_slider`,
/// `_distance`, `_rope` or `_generic`. A frame that isn't set is worked out
/// when the joint starts to hold, from the `PonkoTransform3D` of its entity
/// or else the middle of body B. Despawning it or either body removes the
/// joint. Not a query column.
/// ```
/// let j = ponko_ffi::ponko_joint3d_hinge(1, 2);
/// assert_eq!(j.axes[3].kind, ponko_ffi::PonkoJointMotionKind::PONKO_JOINT_FREE);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoJoint3D {
    /// The first body's entity.
    pub body_a: u64,
    /// The second body's entity.
    pub body_b: u64,
    /// The joint's frame in body A's space, if `has_frame_a`.
    pub frame_a: PonkoTransform3D,
    /// The joint's frame in body B's space, if `has_frame_b`.
    pub frame_b: PonkoTransform3D,
    /// Whether `frame_a` counts.
    pub has_frame_a: bool,
    /// Whether `frame_b` counts.
    pub has_frame_b: bool,
    /// The way of the X axis in the frames: what a hinge turns around, where
    /// a slider slides, what a ball joint twists around.
    pub axis: PonkoVec3,
    /// How each axis may move.
    pub axes: [PonkoJointMotion; 6],
    /// Motors, per axis.
    pub drives: [PonkoJointDrive; 6],
    /// How far apart the frames may be, in any direction. Free: the axes
    /// say. Locked: as far as when the joint starts to hold.
    pub distance: PonkoJointMotion,
    /// Whether the two joined bodies still collide with each other. Default false.
    pub contacts_enabled: bool,
    /// A cone limit on swinging (angular Y and Z together), in radians;
    /// negative for none (the default).
    pub swing_cone: f32,
}

const FREE: PonkoJointMotion = motion(PonkoJointMotionKind::PONKO_JOINT_FREE, 0.0, 0.0);
const LOCKED: PonkoJointMotion = motion(PonkoJointMotionKind::PONKO_JOINT_LOCKED, 0.0, 0.0);
const NO_DRIVE: PonkoJointDrive = PonkoJointDrive {
    enabled: false,
    target_position: 0.0,
    target_velocity: 0.0,
    stiffness: 0.0,
    damping: 0.0,
    max_force: f32::INFINITY,
};

const fn motion(kind: PonkoJointMotionKind, min: f32, max: f32) -> PonkoJointMotion {
    PonkoJointMotion { kind, min, max }
}

fn joint2d(body_a: u64, body_b: u64, locked: [bool; 3]) -> PonkoJoint2D {
    PonkoJoint2D {
        body_a,
        body_b,
        frame_a: PonkoTransform2D::default(),
        frame_b: PonkoTransform2D::default(),
        has_frame_a: false,
        has_frame_b: false,
        axis: PonkoVec2 { x: 1.0, y: 0.0 },
        axes: locked.map(|l| if l { LOCKED } else { FREE }),
        drives: [NO_DRIVE; 3],
        distance: FREE,
        contacts_enabled: false,
    }
}

fn joint3d(body_a: u64, body_b: u64, locked: [bool; 6]) -> PonkoJoint3D {
    let identity = crate::three::transform_to_c(ponko::d3::Transform::default());
    PonkoJoint3D {
        body_a,
        body_b,
        frame_a: identity,
        frame_b: identity,
        has_frame_a: false,
        has_frame_b: false,
        axis: PonkoVec3 { x: 1.0, y: 0.0, z: 0.0 },
        axes: locked.map(|l| if l { LOCKED } else { FREE }),
        drives: [NO_DRIVE; 6],
        distance: FREE,
        contacts_enabled: false,
        swing_cone: -1.0,
    }
}

/// A 2D joint that leaves every axis free: set the axes yourself.
/// ```
/// assert!(!ponko_ffi::ponko_joint2d_generic(1, 2).has_frame_a);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_joint2d_generic(body_a: u64, body_b: u64) -> PonkoJoint2D {
    joint2d(body_a, body_b, [false; 3])
}

/// Glues two 2D bodies together, as they are when it starts to hold.
/// ```
/// assert_eq!(ponko_ffi::ponko_joint2d_fixed(1, 2).body_b, 2);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_joint2d_fixed(body_a: u64, body_b: u64) -> PonkoJoint2D {
    joint2d(body_a, body_b, [true; 3])
}

/// Two 2D bodies that turn around one point (doors, wheels, chain links).
/// ```
/// let j = ponko_ffi::ponko_joint2d_hinge(1, 2);
/// assert_eq!(j.axes[0].kind, ponko_ffi::PonkoJointMotionKind::PONKO_JOINT_LOCKED);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_joint2d_hinge(body_a: u64, body_b: u64) -> PonkoJoint2D {
    joint2d(body_a, body_b, [true, true, false])
}

/// Two 2D bodies that slide along `axis` without turning (lifts, pistons).
/// ```
/// let j = ponko_ffi::ponko_joint2d_slider(1, 2);
/// assert_eq!(j.axes[0].kind, ponko_ffi::PonkoJointMotionKind::PONKO_JOINT_FREE);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_joint2d_slider(body_a: u64, body_b: u64) -> PonkoJoint2D {
    joint2d(body_a, body_b, [false, true, true])
}

/// Keeps the middles of two 2D bodies as far apart as they are when it
/// starts to hold, like a rod. `distance` sets another distance.
/// ```
/// let j = ponko_ffi::ponko_joint2d_distance(1, 2);
/// assert_eq!(j.distance.kind, ponko_ffi::PonkoJointMotionKind::PONKO_JOINT_LOCKED);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_joint2d_distance(body_a: u64, body_b: u64) -> PonkoJoint2D {
    PonkoJoint2D {
        distance: LOCKED,
        ..joint2d(body_a, body_b, [false; 3])
    }
}

/// Keeps the middles of two 2D bodies at most `length` apart, like a rope.
/// ```
/// assert_eq!(ponko_ffi::ponko_joint2d_rope(1, 2, 80.0).distance.max, 80.0);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_joint2d_rope(body_a: u64, body_b: u64, length: f32) -> PonkoJoint2D {
    PonkoJoint2D {
        distance: motion(PonkoJointMotionKind::PONKO_JOINT_LIMITED, 0.0, length),
        ..joint2d(body_a, body_b, [false; 3])
    }
}

/// A 3D joint that leaves every axis free: set the axes yourself.
/// ```
/// assert_eq!(ponko_ffi::ponko_joint3d_generic(1, 2).swing_cone, -1.0);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_joint3d_generic(body_a: u64, body_b: u64) -> PonkoJoint3D {
    joint3d(body_a, body_b, [false; 6])
}

/// Glues two 3D bodies together, as they are when it starts to hold.
/// ```
/// assert_eq!(ponko_ffi::ponko_joint3d_fixed(1, 2).body_b, 2);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_joint3d_fixed(body_a: u64, body_b: u64) -> PonkoJoint3D {
    joint3d(body_a, body_b, [true; 6])
}

/// Two 3D bodies that turn every way around one point (shoulders, chain links).
/// ```
/// let j = ponko_ffi::ponko_joint3d_ball(1, 2);
/// assert_eq!(j.axes[5].kind, ponko_ffi::PonkoJointMotionKind::PONKO_JOINT_FREE);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_joint3d_ball(body_a: u64, body_b: u64) -> PonkoJoint3D {
    joint3d(body_a, body_b, [true, true, true, false, false, false])
}

/// Two 3D bodies that turn around `axis` (doors, wheels, levers).
/// ```
/// let j = ponko_ffi::ponko_joint3d_hinge(1, 2);
/// assert_eq!(j.axes[4].kind, ponko_ffi::PonkoJointMotionKind::PONKO_JOINT_LOCKED);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_joint3d_hinge(body_a: u64, body_b: u64) -> PonkoJoint3D {
    joint3d(body_a, body_b, [true, true, true, false, true, true])
}

/// Two 3D bodies that slide along `axis` without turning (pistons, drawers).
/// ```
/// let j = ponko_ffi::ponko_joint3d_slider(1, 2);
/// assert_eq!(j.axes[0].kind, ponko_ffi::PonkoJointMotionKind::PONKO_JOINT_FREE);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_joint3d_slider(body_a: u64, body_b: u64) -> PonkoJoint3D {
    joint3d(body_a, body_b, [false, true, true, true, true, true])
}

/// Keeps the middles of two 3D bodies as far apart as they are when it
/// starts to hold, like a rod. `distance` sets another distance.
/// ```
/// let j = ponko_ffi::ponko_joint3d_distance(1, 2);
/// assert_eq!(j.distance.kind, ponko_ffi::PonkoJointMotionKind::PONKO_JOINT_LOCKED);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_joint3d_distance(body_a: u64, body_b: u64) -> PonkoJoint3D {
    PonkoJoint3D {
        distance: LOCKED,
        ..joint3d(body_a, body_b, [false; 6])
    }
}

/// Keeps the middles of two 3D bodies at most `length` apart, like a rope.
/// ```
/// assert_eq!(ponko_ffi::ponko_joint3d_rope(1, 2, 2.5).distance.max, 2.5);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_joint3d_rope(body_a: u64, body_b: u64, length: f32) -> PonkoJoint3D {
    PonkoJoint3D {
        distance: motion(PonkoJointMotionKind::PONKO_JOINT_LIMITED, 0.0, length),
        ..joint3d(body_a, body_b, [false; 6])
    }
}

#[cfg(any(feature = "physics", feature = "physics3d"))]
mod convert {
    use super::*;
    use crate::{Failure, invalid};
    use ponko::collision::{JointDrive, JointMotion};

    pub(crate) fn motion_from_c(m: PonkoJointMotion) -> Result<JointMotion, Failure> {
        Ok(match m.kind {
            PonkoJointMotionKind::PONKO_JOINT_FREE => JointMotion::Free,
            PonkoJointMotionKind::PONKO_JOINT_LOCKED => JointMotion::Locked,
            PonkoJointMotionKind::PONKO_JOINT_LIMITED => {
                if !(m.min.is_finite() && m.max.is_finite() && m.min <= m.max) {
                    return Err(invalid("joint limits must be finite, min <= max"));
                }
                JointMotion::Limited(m.min, m.max)
            }
        })
    }

    pub(crate) fn motion_to_c(m: JointMotion) -> PonkoJointMotion {
        match m {
            JointMotion::Free => FREE,
            JointMotion::Locked => LOCKED,
            JointMotion::Limited(min, max) => motion(PonkoJointMotionKind::PONKO_JOINT_LIMITED, min, max),
        }
    }

    pub(crate) fn drive_from_c(d: PonkoJointDrive) -> Result<Option<JointDrive>, Failure> {
        if !d.enabled {
            return Ok(None);
        }
        let strong = |x: f32| x >= 0.0 && x.is_finite();
        if !(strong(d.stiffness) && strong(d.damping) && d.max_force >= 0.0) {
            return Err(invalid("joint drive strengths must not be negative"));
        }
        Ok(Some(JointDrive {
            target_position: d.target_position,
            target_velocity: d.target_velocity,
            stiffness: d.stiffness,
            damping: d.damping,
            max_force: d.max_force,
        }))
    }

    pub(crate) fn drive_to_c(d: Option<JointDrive>) -> PonkoJointDrive {
        d.map_or(NO_DRIVE, |d| PonkoJointDrive {
            enabled: true,
            target_position: d.target_position,
            target_velocity: d.target_velocity,
            stiffness: d.stiffness,
            damping: d.damping,
            max_force: d.max_force,
        })
    }
}

#[cfg(feature = "physics")]
impl crate::CMirror for ponko::d2::Joint {
    type C = PonkoJoint2D;
    fn from_c(c: &PonkoJoint2D) -> Result<Self, crate::Failure> {
        use crate::types::to_c;
        let mut j = Self::generic(
            ponko_ecs::Entity::from_bits(c.body_a),
            ponko_ecs::Entity::from_bits(c.body_b),
        );
        j.frame_a = c.has_frame_a.then(|| to_c(c.frame_a));
        j.frame_b = c.has_frame_b.then(|| to_c(c.frame_b));
        j.axis = to_c(c.axis);
        for i in 0..3 {
            j.axes[i] = convert::motion_from_c(c.axes[i])?;
            j.drives[i] = convert::drive_from_c(c.drives[i])?;
        }
        j.distance = convert::motion_from_c(c.distance)?;
        j.contacts_enabled = c.contacts_enabled;
        Ok(j)
    }
    fn to_c(&self) -> PonkoJoint2D {
        use crate::types::to_c;
        PonkoJoint2D {
            body_a: self.body_a.to_bits(),
            body_b: self.body_b.to_bits(),
            frame_a: to_c(self.frame_a.unwrap_or_default()),
            frame_b: to_c(self.frame_b.unwrap_or_default()),
            has_frame_a: self.frame_a.is_some(),
            has_frame_b: self.frame_b.is_some(),
            axis: to_c(self.axis),
            axes: self.axes.map(convert::motion_to_c),
            drives: self.drives.map(convert::drive_to_c),
            distance: convert::motion_to_c(self.distance),
            contacts_enabled: self.contacts_enabled,
        }
    }
}

#[cfg(feature = "physics3d")]
impl crate::CMirror for ponko::d3::Joint {
    type C = PonkoJoint3D;
    fn from_c(c: &PonkoJoint3D) -> Result<Self, crate::Failure> {
        use crate::three::transform_from_c;
        let mut j = Self::generic(
            ponko_ecs::Entity::from_bits(c.body_a),
            ponko_ecs::Entity::from_bits(c.body_b),
        );
        j.frame_a = c.has_frame_a.then(|| transform_from_c(c.frame_a));
        j.frame_b = c.has_frame_b.then(|| transform_from_c(c.frame_b));
        j.axis = crate::types::to_c(c.axis);
        for i in 0..6 {
            j.axes[i] = convert::motion_from_c(c.axes[i])?;
            j.drives[i] = convert::drive_from_c(c.drives[i])?;
        }
        j.distance = convert::motion_from_c(c.distance)?;
        j.contacts_enabled = c.contacts_enabled;
        j.swing_cone = (c.swing_cone >= 0.0).then_some(c.swing_cone);
        Ok(j)
    }
    fn to_c(&self) -> PonkoJoint3D {
        use crate::three::transform_to_c;
        PonkoJoint3D {
            body_a: self.body_a.to_bits(),
            body_b: self.body_b.to_bits(),
            frame_a: transform_to_c(self.frame_a.unwrap_or_default()),
            frame_b: transform_to_c(self.frame_b.unwrap_or_default()),
            has_frame_a: self.frame_a.is_some(),
            has_frame_b: self.frame_b.is_some(),
            axis: crate::types::to_c(self.axis),
            axes: self.axes.map(convert::motion_to_c),
            drives: self.drives.map(convert::drive_to_c),
            distance: convert::motion_to_c(self.distance),
            contacts_enabled: self.contacts_enabled,
            swing_cone: self.swing_cone.unwrap_or(-1.0),
        }
    }
}
