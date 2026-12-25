#![doc = include_str!("../README.md")]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]
// The docs of hidden modules are for who works on them.
#![allow(rustdoc::private_intra_doc_links)]
// Much is public only for the engine's own files, which ask for no more.
#![allow(clippy::new_without_default)]

pub mod actions;
// The built-in controllers on the desktop: gilrs.
#[cfg(all(feature = "gamepad", not(target_arch = "wasm32")))]
#[doc(hidden)]
pub mod gamepad;
// The second desktop backend: SDL 3's gamepads (feature `gamepad-sdl`), and
// its tests with a scripted device layer in every test build.
#[cfg(any(test, all(feature = "gamepad-sdl", not(target_arch = "wasm32"))))]
#[doc(hidden)]
pub mod gamepad_sdl;
// The calls into SDL for it.
#[cfg(all(feature = "gamepad-sdl", not(target_arch = "wasm32")))]
#[doc(hidden)]
pub mod gamepad_sdl_sys;
// The built-in controllers of every web build (and its tests, natively): the
// browser's gamepads, read by the engine itself.
#[cfg(all(feature = "gamepad", any(test, target_arch = "wasm32")))]
#[doc(hidden)]
pub mod gamepad_web;
pub mod input;
pub mod scenario;
pub mod ui;
// Rumble through the browser's `vibrationActuator`, for `gamepad_web`.
#[cfg(all(feature = "gamepad", any(test, target_arch = "wasm32")))]
mod web_rumble;

use ponko_base::{color, error, rect, texture};
