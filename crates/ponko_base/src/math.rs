//! Math types: vectors, quaternions and matrices, with their constructors.

pub use glam::{EulerRot, IVec2, IVec3, Mat4, Quat, UVec2, Vec2, Vec3, Vec4, ivec2, ivec3, uvec2, vec2, vec3, vec4};

/// Absolute positions in a large world, in `f64`: what
/// `ponko::origin::WorldOrigin` converts the game's `f32`
/// coordinates to and from (feature `3d`).
pub use glam::{DVec3, dvec3};

/// Places on a planet and the flat map laid over it, in `f64`: map
/// coordinates, camera turns and frames of the
/// `ponko::planet` module (feature `3d`).
pub use glam::{DMat3, DQuat, DVec2, dvec2};

/// More for `f32`: `move_towards`, `remap`, `lerp` and others.
///
/// ```
/// use ponko_base::math::FloatExt;
///
/// // Speed up by at most 2 in this step.
/// assert_eq!(5.0_f32.move_towards(10.0, 2.0), 7.0);
/// ```
pub use glam::FloatExt;
