//! What the water kit works out on the CPU: the waves and the sea from a
//! spectrum, which the shaders work out as well, and the contact ripples of
//! GPUs without compute shaders. The engine's `src/water/` has the water of
//! a game, its shaders and the page of the module.

#[doc(hidden)]
pub mod ripples;
#[doc(hidden)]
pub mod spectrum;
#[doc(hidden)]
pub mod waves;

pub use spectrum::{SPECTRUM_PERIOD, WaveSpectrum};
pub use waves::{MAX_WAVES, WAVE_GRAVITY, Wave, WaveSample, Waves};
