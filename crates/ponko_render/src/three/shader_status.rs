//! The 3D side of shader status: stand-ins for effects and compute passes,
//! and GPU rejections that arrive after a shader was put in use.

/// What a screen effect that can't be built draws instead: the frame as it is.
#[doc(hidden)]
pub const EFFECT_STAND_IN: &str = "fn effect(p: Pixel) -> vec3<f32> { return p.color; }";
/// The compute pass a file that doesn't compile gets (it is skipped).
#[doc(hidden)]
pub const COMPUTE_STAND_IN: &str = "fn compute(c: Cell) -> vec4<f32> { return c.value; }";
