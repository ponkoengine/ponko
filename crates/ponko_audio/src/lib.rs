#![doc = include_str!("../README.md")]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]
// The docs of hidden modules are for who works on them.
#![allow(rustdoc::private_intra_doc_links)]
// Without the feature `audio` nothing is played; what a mixer is made of stays.
#![cfg_attr(not(feature = "audio"), allow(dead_code))]
// Much is public only for the engine's own files, which ask for no more.
#![allow(clippy::new_without_default, clippy::should_implement_trait)]
// What only this crate's own tests use is built for the engine's as well.
#![cfg_attr(all(feature = "test-support", not(test)), allow(dead_code))]

#[cfg(feature = "audio")]
#[doc(hidden)]
pub mod backend;
#[cfg(not(feature = "audio"))]
#[doc(hidden)]
#[path = "silent.rs"]
pub mod backend;
#[doc(hidden)]
pub mod bus;
mod bus_effects;
#[doc(hidden)]
pub mod music;
mod off;
mod snapshots;
mod types;

// Streams decoded a packet at a time, for the web (tested natively), and
// for a video's soundtrack (feature `video`).
#[cfg(all(feature = "audio", any(target_arch = "wasm32", test, feature = "video", fuzzing)))]
#[doc(hidden)]
pub mod chunked;
#[cfg(feature = "audio")]
#[doc(hidden)]
pub mod dsp;
#[cfg(feature = "audio")]
#[doc(hidden)]
pub mod loop_points;
#[cfg(feature = "audio")]
#[doc(hidden)]
pub mod slices;
#[cfg(feature = "audio")]
mod sound_file;
// Streams on the desktop: the decoder Kira's decoder thread runs, guarded.
#[cfg(all(feature = "audio", not(target_arch = "wasm32")))]
#[doc(hidden)]
pub mod stream_decoder;
#[cfg(all(feature = "audio", any(test, feature = "test-support")))]
#[doc(hidden)]
pub mod test_files;
#[cfg(feature = "audio")]
mod tracks;
#[cfg(feature = "audio")]
mod unlock;
#[cfg(all(feature = "audio", any(target_arch = "wasm32", test)))]
mod web_output;

use bus::BusRegistry;
pub use bus::{AudioBus, AudioEffects};
pub use bus_effects::{
    BusEffect, CompressorEffect, DelayEffect, Ducking, FilterEffect, FilterMode, PitchShiftEffect, ReverbEffect,
};
pub use music::Quantize;
pub use snapshots::{BusSnapshot, EffectOverride, MixerSnapshot};
pub use types::*;

/// Says what went wrong with a sound: on stderr, or in the browser's console.
#[cfg(feature = "audio")]
fn warn(message: &str) {
    ponko_base::say!(Warn, "{message}");
}

/// Ends the sound of a web page whose game stopped (it quit or failed).
#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
pub fn silence_page() {
    #[cfg(feature = "audio")]
    web_output::silence();
}
