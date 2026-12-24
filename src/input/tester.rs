//! Input outside of a game: for tools that show what bindings do.

use super::Input;
use super::backend::{GamepadBackend, GamepadDriver};

/// An [`Input`] of its own, without a game or a window: a tool feeds it what
/// is pressed, gives it bindings, and shows which actions they hold. The
/// editor's page of controls works this way.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::actions::InputEvent;
/// use ponko::input::InputTester;
///
/// let mut tester = InputTester::new();
/// let mut map = ActionMap::default();
/// map.button("jump", Key::Space);
/// tester.input().set_actions(map);
/// tester.begin_frame(0.0);
/// tester.input().feed(InputEvent::Key(Key::Space, true));
/// assert!(tester.input().action_pressed("jump"));
/// tester.begin_frame(0.1);
/// assert!(!tester.input().action_pressed("jump") && tester.input().action_down("jump"));
/// ```
#[derive(Debug)]
pub struct InputTester {
    input: Input,
    pads: GamepadDriver,
    now: f64,
}

impl Default for InputTester {
    fn default() -> Self {
        Self::new()
    }
}

impl InputTester {
    /// One with nothing pressed and no controllers.
    pub fn new() -> Self {
        Self {
            input: Input::new(),
            pads: GamepadDriver::default(),
            now: 0.0,
        }
    }

    /// Reads the controllers of this computer from now on. Without the
    /// `gamepad` feature there are none.
    pub fn read_gamepads(&mut self) {
        #[cfg(all(feature = "gamepad", not(target_arch = "wasm32")))]
        self.pads
            .install(&mut self.input, Box::new(crate::gamepad::GilrsBackend::new()));
    }

    /// Reads controllers from `backend` from now on, such as
    /// [`FakeGamepads`](super::FakeGamepads) in a test.
    pub fn set_gamepad_backend(&mut self, backend: impl GamepadBackend) {
        self.pads.install(&mut self.input, Box::new(backend));
    }

    /// Ends the last frame and begins one at time `now`, in seconds: what was
    /// pressed is held from now on, and controllers are read.
    pub fn begin_frame(&mut self, now: f64) {
        self.input.end_frame();
        self.input.end_tick();
        let dt = (now - self.now).max(0.0) as f32;
        self.now = now;
        self.pads.update(&mut self.input, dt);
        self.input.set_steps(dt, dt);
        self.input.begin_frame(now);
    }

    /// What is pressed: feed it, and ask it for the actions.
    pub fn input(&mut self) -> &mut Input {
        &mut self.input
    }
}
