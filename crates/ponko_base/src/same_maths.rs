//! Sine, arctangent and friends with the same bits on every machine.
//!
//! The standard library's ask the system or the processor, and the last bit
//! differs between a Mac and a PC. Whatever moves the simulation takes these
//! instead: everything else a float can do (`+`, `sqrt`, ...) is the same
//! everywhere anyway.

/// The sine and the cosine of `angle`.
pub fn sin_cos(angle: f32) -> (f32, f32) {
    libm::sincosf(angle)
}

pub fn cos(angle: f32) -> f32 {
    libm::cosf(angle)
}

pub fn tan(angle: f32) -> f32 {
    libm::tanf(angle)
}

/// The angle of the direction `(x, y)`.
pub fn atan2(y: f32, x: f32) -> f32 {
    libm::atan2f(y, x)
}

pub fn atan2_f64(y: f64, x: f64) -> f64 {
    libm::atan2(y, x)
}

pub fn powf(x: f32, n: f32) -> f32 {
    libm::powf(x, n)
}

pub fn exp(x: f32) -> f32 {
    libm::expf(x)
}
