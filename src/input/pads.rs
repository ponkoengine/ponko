//! Where a game's controllers come from: the engine's side of
//! [`GamepadBackend`].

use super::GamepadBackend;
use crate::ctx::Ctx;

impl Ctx {
    /// Installs where gamepads come from, replacing the current backend: its
    /// pads disconnect first, and the new one is polled right away. Games
    /// choose one with `Game::gamepad_backend`;
    /// the window installs gilrs (the browser's gamepads on the web) when they didn't.
    #[cfg_attr(not(all(feature = "gamepad", feature = "window")), allow(dead_code))]
    pub(crate) fn set_gamepad_backend(&mut self, backend: impl GamepadBackend) {
        self.gamepad_driver.install(&mut self.input, Box::new(backend));
    }

    /// Whether a gamepad backend is installed.
    #[cfg_attr(not(all(feature = "gamepad", feature = "window")), allow(dead_code))]
    pub(crate) fn has_gamepad_backend(&self) -> bool {
        self.gamepad_driver.installed()
    }

    /// Polls the backend for this frame (called from `begin_frame`).
    pub(crate) fn poll_gamepads(&mut self, dt: f32) {
        self.gamepad_driver.update(&mut self.input, dt);
    }
}
