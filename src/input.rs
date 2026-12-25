//! [`Input`], the input service at `ctx.input`: keyboard, mouse, gamepads,
//! named actions, typed text and the cursor lock.
//!
//! ```
//! use ponko::prelude::*;
//!
//! fn play(ctx: &mut Ctx) {
//!     if ctx.input.key_pressed(Key::Space) { /* once per press */ }
//!     if ctx.input.mouse_down(MouseButton::Left) {
//!         let at = ctx.camera.screen_to_world(ctx.input.mouse_pos());
//!     }
//! }
//! ```
//!
//! See [Input](https://ponko.dev/guide/input.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
//!
//! **What lives here:** what is held (`key_down`, `mouse_down`,
//! `gamepad_down`), what changed this frame (`*_pressed`, `*_released`),
//! pointer position and movement, gamepad axes, the
//! [`ActionMap`](crate::actions::ActionMap) and its queries (`action_down`,
//! `action_axis`, ...), text typed this frame, IME composition
//! ([`ImeEvent`], `preedit`, `set_ime_allowed`), and the cursor lock.
//!
//! **When to call it:** in any system. What changed (`pressed`, `released`,
//! the wheel, typed text) is seen once by each kind of system: by frame
//! systems in one frame, by simulation systems in one tick, whatever the
//! frame rate ([`Input`] has the details). Install bindings with
//! [`Input::set_actions`] in setup.
//!
//! **What it needs:** a window for live input (feature `window`), and the
//! `gamepad` feature for controllers. Headless it is silent unless you
//! [`feed`](Input::feed) it, which is how tests and replays drive a game.
//!
//! The engine records raw window events here. State lives in fixed-size
//! arrays indexed by enum discriminant, so lookups are O(1) and nothing
//! allocates per frame.
#![deny(missing_docs)]

pub(crate) mod binding_names;
pub(crate) mod glyphs;
mod pads;

pub use glyphs::GlyphAtlas;
#[cfg(all(target_arch = "wasm32", feature = "window"))]
pub(crate) use ponko_input::input::ime_web;
pub use ponko_input::input::{
    ControllerFamily, DeviceKey, FakeGamepads, ForceFeedback, ForceFeedbackSupport, ForceRamp, ForceWaveform, Gamepad,
    GamepadAxis, GamepadBackend, GamepadButton, GamepadCapabilities, GamepadEvents, GamepadInfo, GamepadMotion,
    GamepadStick, GamepadTouchpadFinger, Gesture, GestureAxis, GestureEvent, GestureSettings, Glyph, Glyphs, ImeEvent,
    Input, InputDevice, InputTester, Joystick, JoystickInfo, JoystickKind, Key, KeyLabels, KeyboardHalf, LookSettings,
    MAX_GAMEPADS, MAX_JOYSTICK_AXES, MAX_JOYSTICK_BUTTONS, MAX_JOYSTICK_HATS, MAX_JOYSTICKS, MAX_PLAYERS, MotorLevels,
    MouseButton, MouseMotion, PeriodicForce, PlayerInput, Rumble, Touch, TouchPhase, TriggerEffect, Vibration,
    WheelAxis, WheelStep, hat_from_bits,
};
#[allow(unused_imports)] // some only with a window or `3d`
pub(crate) use ponko_input::input::{backend, controller, glyphs as glyph, key_labels, look, since, touch};
