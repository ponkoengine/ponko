//! A video's pictures on the GPU.

#[cfg(not(target_arch = "wasm32"))]
pub mod yuv;
