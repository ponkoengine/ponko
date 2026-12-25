//! [`Input`], the input service at `ctx.input`: keyboard, mouse, gamepads,
//! named actions, typed text and the cursor lock.
//!
//! See [Input](https://ponko.dev/guide/input.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `input.md`. Game: Coin Dash and Ember Hop read
//! keys, the mouse and gamepads, with scripted input. Tests: `tests/input_recording.rs`,
//! `tests/pressed_this_frame.rs`, `tests/ui_fed_input.rs`. Platforms: Linux, macOS and Windows,
//! headless (the workspace tests in the list of checks). Graphics: not involved. Missing: a
//! recorded run with real devices: the smoke runs script their input.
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

use glam::Vec2;
#[cfg(feature = "window")]
use winit::keyboard::KeyCode;

pub(crate) mod backend;
pub(crate) mod binding_names;
pub(crate) mod controller;
pub(crate) mod gamepad_extras;
pub(crate) mod glyphs;
pub(crate) mod ime;
pub(crate) mod joystick;
pub(crate) mod key_labels;
pub(crate) mod look;
mod mute;
mod player;
pub(crate) mod since;
mod tester;
pub use backend::{DeviceKey, FakeGamepads, GamepadBackend, GamepadEvents};
pub use controller::{
    ControllerFamily, GamepadCapabilities, GamepadInfo, GamepadMotion, InputDevice, MAX_PLAYERS, MotorLevels, Rumble,
};
pub use gamepad_extras::{GamepadTouchpadFinger, TriggerEffect};
pub use glyphs::{Glyph, GlyphAtlas, Glyphs};
pub use ime::ImeEvent;
pub use joystick::{
    ForceFeedback, ForceFeedbackSupport, ForceRamp, ForceWaveform, Joystick, JoystickInfo, JoystickKind,
    MAX_JOYSTICK_AXES, MAX_JOYSTICK_BUTTONS, MAX_JOYSTICK_HATS, MAX_JOYSTICKS, PeriodicForce, Vibration, hat_from_bits,
};
pub use key_labels::KeyLabels;
pub use look::LookSettings;
pub(crate) use player::warn_player;
pub use player::{KeyboardHalf, PlayerInput};
pub use tester::InputTester;
pub(crate) mod touch;
mod touch_desktop;
mod ui_seen;
use since::{Reader, Since};
pub use touch::{Gesture, GestureAxis, GestureEvent, GestureSettings, Touch, TouchPhase};

macro_rules! define_keys {
    ($($(#[$meta:meta])* $name:ident => $code:ident),* $(,)?) => {
        /// A keyboard key, identified by its **physical position** on a US layout.
        ///
        /// Physical keys keep controls in the same place on every keyboard layout:
        /// `Key::W` is the key above `S` on QWERTY, AZERTY and Dvorak alike.
        ///
        /// ```
        /// use ponko::actions::InputEvent;
        /// use ponko::prelude::*;
        /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        ///     ctx.input.feed(InputEvent::Key(Key::W, true));
        ///     assert!(ctx.input.key_down(Key::W));
        ///     assert!(!ctx.input.key_down(Key::S));
        /// });
        /// ```
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
        #[non_exhaustive]
        #[allow(missing_docs)] // named after the keys
        pub enum Key {
            $($(#[$meta])* $name),*
        }

        impl Key {
            pub(crate) const COUNT: usize = [$(Key::$name),*].len();
            /// Every key, in discriminant order (the index of `key as usize`).
            pub(crate) const ALL: [Key; Key::COUNT] = [$(Key::$name),*];

            #[cfg(feature = "window")]
            pub(crate) fn from_winit(code: KeyCode) -> Option<Key> {
                match code {
                    $(KeyCode::$code => Some(Key::$name),)*
                    _ => None,
                }
            }

            /// The key a browser's `KeyboardEvent.code` names (the names
            /// winit's key codes take after).
            #[cfg(all(target_arch = "wasm32", feature = "window"))]
            pub(crate) fn from_dom_code(code: &str) -> Option<Key> {
                match code {
                    $(stringify!($code) => Some(Key::$name),)*
                    "MetaLeft" | "OSLeft" => Some(Key::LeftSuper),
                    "MetaRight" | "OSRight" => Some(Key::RightSuper),
                    _ => None,
                }
            }
        }
    };
}

define_keys! {
    A => KeyA, B => KeyB, C => KeyC, D => KeyD, E => KeyE, F => KeyF, G => KeyG,
    H => KeyH, I => KeyI, J => KeyJ, K => KeyK, L => KeyL, M => KeyM, N => KeyN,
    O => KeyO, P => KeyP, Q => KeyQ, R => KeyR, S => KeyS, T => KeyT, U => KeyU,
    V => KeyV, W => KeyW, X => KeyX, Y => KeyY, Z => KeyZ,

    /// The `0` key in the number row (not the numpad).
    Num0 => Digit0, Num1 => Digit1, Num2 => Digit2, Num3 => Digit3, Num4 => Digit4,
    Num5 => Digit5, Num6 => Digit6, Num7 => Digit7, Num8 => Digit8, Num9 => Digit9,

    F1 => F1, F2 => F2, F3 => F3, F4 => F4, F5 => F5, F6 => F6,
    F7 => F7, F8 => F8, F9 => F9, F10 => F10, F11 => F11, F12 => F12,

    Up => ArrowUp, Down => ArrowDown, Left => ArrowLeft, Right => ArrowRight,

    Space => Space, Enter => Enter, Escape => Escape, Tab => Tab,
    Backspace => Backspace, CapsLock => CapsLock,
    Insert => Insert, Delete => Delete, Home => Home, End => End,
    PageUp => PageUp, PageDown => PageDown,

    LeftShift => ShiftLeft, RightShift => ShiftRight,
    LeftCtrl => ControlLeft, RightCtrl => ControlRight,
    LeftAlt => AltLeft, RightAlt => AltRight,
    /// Cmd on macOS, the Windows key on Windows.
    LeftSuper => SuperLeft,
    /// Cmd on macOS, the Windows key on Windows.
    RightSuper => SuperRight,

    Minus => Minus, Equal => Equal,
    LeftBracket => BracketLeft, RightBracket => BracketRight, Backslash => Backslash,
    Semicolon => Semicolon, Apostrophe => Quote, Backquote => Backquote,
    Comma => Comma, Period => Period, Slash => Slash,

    Numpad0 => Numpad0, Numpad1 => Numpad1, Numpad2 => Numpad2, Numpad3 => Numpad3,
    Numpad4 => Numpad4, Numpad5 => Numpad5, Numpad6 => Numpad6, Numpad7 => Numpad7,
    Numpad8 => Numpad8, Numpad9 => Numpad9,
    NumpadAdd => NumpadAdd, NumpadSubtract => NumpadSubtract,
    NumpadMultiply => NumpadMultiply, NumpadDivide => NumpadDivide,
    NumpadDecimal => NumpadDecimal, NumpadEnter => NumpadEnter,
}

/// A mouse button.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::actions::InputEvent;
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     ctx.input.feed(InputEvent::Mouse(MouseButton::Left, true));
///     assert!(ctx.input.mouse_down(MouseButton::Left));
///     assert!(!ctx.input.mouse_down(MouseButton::Right));
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub enum MouseButton {
    /// The left (primary) button.
    Left,
    /// The right (secondary) button.
    Right,
    /// The wheel, pressed.
    Middle,
    /// The "back" side button found on many mice.
    Back,
    /// The "forward" side button found on many mice.
    Forward,
}

impl MouseButton {
    pub(crate) const COUNT: usize = 5;
    /// Every button, in discriminant order.
    pub(crate) const ALL: [MouseButton; Self::COUNT] = [
        MouseButton::Left,
        MouseButton::Right,
        MouseButton::Middle,
        MouseButton::Back,
        MouseButton::Forward,
    ];

    #[cfg(feature = "window")]
    pub(crate) fn from_winit(button: winit::event::MouseButton) -> Option<MouseButton> {
        use winit::event::MouseButton as W;
        match button {
            W::Left => Some(MouseButton::Left),
            W::Right => Some(MouseButton::Right),
            W::Middle => Some(MouseButton::Middle),
            W::Back => Some(MouseButton::Back),
            W::Forward => Some(MouseButton::Forward),
            W::Other(_) => None,
        }
    }
}

/// The wheel turned one step: as a button of an action
/// ([`ButtonBinding::Wheel`](crate::actions::ButtonBinding::Wheel)), the
/// next weapon on the wheel for instance.
///
/// It is pressed for the moment it happens and let go at once. A step is one
/// notch of a mouse's wheel, or as much movement of a trackpad.
/// ```
/// use ponko::prelude::*;
/// use ponko::actions::InputEvent;
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     ctx.input.set_action("next_weapon", Action::button((WheelStep::Up, Key::E)));
///     ctx.input.feed(InputEvent::MouseWheel(vec2(0.0, 1.0)));
///     assert!(ctx.input.action_pressed("next_weapon"));
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum WheelStep {
    /// Away from the player.
    Up,
    /// Towards the player.
    Down,
    /// Tilted to the left, or a trackpad's sideways scroll.
    Left,
    /// To the right.
    Right,
}

impl WheelStep {
    /// Every step, in discriminant order.
    pub(crate) const ALL: [Self; 4] = [Self::Up, Self::Down, Self::Left, Self::Right];
}

/// One of the wheel's two axes: how far it turned, as an amount
/// ([`AxisBinding::Wheel`](crate::actions::AxisBinding::Wheel)), to zoom by
/// for instance.
/// ```
/// use ponko::prelude::*;
/// use ponko::actions::InputEvent;
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     ctx.input.set_action("zoom", Action::axis((WheelAxis::Vertical, [Key::Minus, Key::Equal])));
///     ctx.input.feed(InputEvent::MouseWheel(vec2(0.0, 2.0)));
///     assert_eq!(ctx.input.action_axis("zoom"), 2.0);
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum WheelAxis {
    /// Up is positive.
    Vertical,
    /// Right is positive.
    Horizontal,
}

impl WheelAxis {
    /// Its steps, the one that counts down first.
    pub(crate) fn steps(self) -> [WheelStep; 2] {
        match self {
            Self::Vertical => [WheelStep::Down, WheelStep::Up],
            Self::Horizontal => [WheelStep::Left, WheelStep::Right],
        }
    }
}

/// The mouse's movement, as a source of a vector action:
/// [`Axis2Binding::Mouse`](crate::actions::Axis2Binding::Mouse) with nothing
/// changed.
/// ```
/// use ponko::prelude::*;
/// let mut map = ActionMap::default();
/// map.axis2("look", (MouseMotion, GamepadStick::Right));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MouseMotion;

/// A gamepad button, named by its position, so it means the same on every
/// brand of controller.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::actions::InputEvent;
/// use ponko::input::{Gamepad, GamepadAxis, GamepadButton, GamepadStick};
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let pad = Gamepad::from_slot(0).unwrap();
///     ctx.input.feed(InputEvent::GamepadButton(pad, GamepadButton::South, true));
///     assert!(ctx.input.gamepad_down(pad, GamepadButton::South));
///     assert!(!ctx.input.gamepad_down(pad, GamepadButton::East));
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub enum GamepadButton {
    /// The bottom face button: A on Xbox, Cross on PlayStation, B on Nintendo.
    South,
    /// The right face button: B on Xbox, Circle on PlayStation, A on Nintendo.
    East,
    /// The top face button: Y on Xbox, Triangle on PlayStation, X on Nintendo.
    North,
    /// The left face button: X on Xbox, Square on PlayStation, Y on Nintendo.
    West,
    /// The upper shoulder button on the left (LB, L1, L).
    LeftBumper,
    /// The upper shoulder button on the right (RB, R1, R).
    RightBumper,
    /// The lower shoulder trigger on the left (LT, L2, ZL), pulled more than
    /// halfway. For how far, read [`GamepadAxis::LeftTrigger`].
    LeftTrigger,
    /// The lower shoulder trigger on the right (RT, R2, ZR), pulled more than
    /// halfway. For how far, read [`GamepadAxis::RightTrigger`].
    RightTrigger,
    /// The small button left of center (View, Share, Minus).
    Select,
    /// The small button right of center (Menu, Options, Plus).
    Start,
    /// Pressing the left stick in.
    LeftStick,
    /// Pressing the right stick in.
    RightStick,
    /// The d-pad, up.
    DPadUp,
    /// The d-pad, down.
    DPadDown,
    /// The d-pad, left.
    DPadLeft,
    /// The d-pad, right.
    DPadRight,
    /// Pressing the controller's touch surface in.
    Touchpad,
}

impl GamepadButton {
    pub(crate) const COUNT: usize = 17;
    /// Every button, in discriminant order.
    pub(crate) const ALL: [GamepadButton; Self::COUNT] = [
        GamepadButton::South,
        GamepadButton::East,
        GamepadButton::North,
        GamepadButton::West,
        GamepadButton::LeftBumper,
        GamepadButton::RightBumper,
        GamepadButton::LeftTrigger,
        GamepadButton::RightTrigger,
        GamepadButton::Select,
        GamepadButton::Start,
        GamepadButton::LeftStick,
        GamepadButton::RightStick,
        GamepadButton::DPadUp,
        GamepadButton::DPadDown,
        GamepadButton::DPadLeft,
        GamepadButton::DPadRight,
        GamepadButton::Touchpad,
    ];
}

/// One axis of a gamepad: a stick's x or y (`-1.0..=1.0`, y down is
/// positive like screen coordinates) or a trigger (`0.0..=1.0`).
///
/// ```
/// use ponko::prelude::*;
/// use ponko::actions::InputEvent;
/// use ponko::input::{Gamepad, GamepadAxis, GamepadButton, GamepadStick};
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let pad = Gamepad::from_slot(0).unwrap();
///     ctx.input.feed(InputEvent::GamepadAxis(pad, GamepadAxis::LeftStickX, 0.5));
///     assert_eq!(ctx.input.gamepad_axis(pad, GamepadAxis::LeftStickX), 0.5);
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub enum GamepadAxis {
    /// Left stick, left (-1) to right (1).
    LeftStickX,
    /// Left stick, up (-1) to down (1).
    LeftStickY,
    /// Right stick, left (-1) to right (1).
    RightStickX,
    /// Right stick, up (-1) to down (1).
    RightStickY,
    /// Left trigger, released (0) to fully pulled (1).
    LeftTrigger,
    /// Right trigger, released (0) to fully pulled (1).
    RightTrigger,
}

impl GamepadAxis {
    pub(crate) const COUNT: usize = 6;
    /// Every axis, in discriminant order.
    pub(crate) const ALL: [GamepadAxis; Self::COUNT] = [
        GamepadAxis::LeftStickX,
        GamepadAxis::LeftStickY,
        GamepadAxis::RightStickX,
        GamepadAxis::RightStickY,
        GamepadAxis::LeftTrigger,
        GamepadAxis::RightTrigger,
    ];
}

/// Which stick, for [`Input::gamepad_stick`](crate::input::Input::gamepad_stick).
///
/// ```
/// use ponko::prelude::*;
/// use ponko::actions::InputEvent;
/// use ponko::input::{Gamepad, GamepadAxis, GamepadButton, GamepadStick};
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let pad = Gamepad::from_slot(0).unwrap();
///     ctx.input.feed(InputEvent::GamepadAxis(pad, GamepadAxis::LeftStickX, 1.0));
///     let left = ctx.input.gamepad_stick(pad, GamepadStick::Left);
///     assert_eq!(left.x, 1.0);
///     assert_eq!(ctx.input.gamepad_stick(pad, GamepadStick::Right), Vec2::ZERO);
/// });
/// ```
///
/// Exhaustive on purpose, so a `match` on it needs no `_` arm: it is a
/// closed set (a standard gamepad has two sticks).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum GamepadStick {
    /// The left stick.
    Left,
    /// The right stick.
    Right,
}

/// A connected gamepad, from [`Input::gamepads`](crate::input::Input::gamepads). It
/// keeps its slot while connected, so `pads[0]` stays player one; a pad that
/// reconnects gets its old slot back if it is free, and a new pad takes the
/// lowest slot no unplugged pad is waiting for.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::actions::InputEvent;
/// use ponko::input::{Gamepad, GamepadAxis, GamepadButton, GamepadStick};
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     // A pad is named by its slot; queries on a slot with nothing connected
///     // read as nothing pressed.
///     let pad = Gamepad::from_slot(2).unwrap();
///     assert_eq!(pad.slot(), 2);
///     assert!(ctx.input.gamepads().is_empty());
///     assert!(!ctx.input.gamepad_down(pad, GamepadButton::South));
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct Gamepad(pub(crate) u8);
impl TryFrom<u8> for Gamepad {
    type Error = &'static str;
    fn try_from(slot: u8) -> Result<Self, Self::Error> {
        Self::from_slot(usize::from(slot)).ok_or("gamepad slot out of range")
    }
}
impl From<Gamepad> for u8 {
    fn from(pad: Gamepad) -> u8 {
        pad.0
    }
}

impl Gamepad {
    /// The pad's slot, `0..MAX_GAMEPADS`: a stable number for "player 1, 2, ...".
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// for pad in ctx.input.gamepads() {
    ///     println!("player {} is connected", pad.slot() + 1);
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn slot(self) -> usize {
        usize::from(self.0)
    }

    /// The pad in `slot`, whether or not one is connected there (queries
    /// on an empty slot read as nothing pressed). `None` past
    /// [`MAX_GAMEPADS`].
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let player_two = ponko::input::Gamepad::from_slot(1).unwrap();
    /// assert_eq!(player_two.slot(), 1);
    /// assert_eq!(ponko::input::Gamepad::from_slot(ponko::input::MAX_GAMEPADS), None);
    /// ```
    #[must_use]
    pub fn from_slot(slot: usize) -> Option<Gamepad> {
        (slot < MAX_GAMEPADS).then_some(Gamepad(slot as u8))
    }
}

/// How many gamepads the engine tracks at once.
pub const MAX_GAMEPADS: usize = 8;

/// How far the mouse must move in one event to count as using it, for
/// [`Input::last_device`]: a nudged desk doesn't flip the prompts.
const MOUSE_USE_DISTANCE: f32 = 4.0;

/// The finger that a click is where a game is played as on a phone
/// ([`Input::pretend`]): a number that no screen gives.
const FINGER_OF_THE_MOUSE: u64 = u64::MAX;

/// One gamepad's buttons and axes.
#[derive(Debug, Clone)]
pub(super) struct PadState {
    pub(super) buttons: ButtonStates<{ GamepadButton::COUNT }>,
    pub(super) axes: [f32; GamepadAxis::COUNT],
    axes_seen: Since<AxesSeen>,
}

/// How far a pad's axes went since the last frame or tick.
#[derive(Debug, Clone, Copy)]
struct AxesSeen {
    /// The axes when it started: what "went past a threshold" is measured
    /// against.
    before: [f32; GamepadAxis::COUNT],
    /// The value of greatest magnitude each axis had since, so a stick
    /// flicked out and back in between still counts.
    peak: [f32; GamepadAxis::COUNT],
}

impl AxesSeen {
    /// Starting now, with the axes at `axes`.
    const fn from(axes: [f32; GamepadAxis::COUNT]) -> Self {
        Self {
            before: axes,
            peak: axes,
        }
    }
}

impl PadState {
    const fn new() -> Self {
        Self {
            buttons: ButtonStates::new(),
            axes: [0.0; GamepadAxis::COUNT],
            axes_seen: Since::new(AxesSeen::from([0.0; GamepadAxis::COUNT])),
        }
    }

    fn end_frame(&mut self) {
        self.buttons.end_frame();
        self.axes_seen.frame = AxesSeen::from(self.axes);
    }

    fn end_tick(&mut self) {
        self.buttons.end_tick();
        self.axes_seen.tick = AxesSeen::from(self.axes);
    }

    fn paused(&mut self) {
        self.buttons.paused();
        self.axes_seen.tick.peak = self.axes;
    }
}

/// Which of `N` buttons went down and which came up.
#[derive(Debug, Clone, Copy)]
pub(super) struct Edges<const N: usize> {
    pressed: [bool; N],
    released: [bool; N],
}

impl<const N: usize> Edges<N> {
    const NONE: Self = Self {
        pressed: [false; N],
        released: [false; N],
    };
}

/// Which of `N` buttons are down, and what changed since the last frame
/// and the last tick.
#[derive(Debug, Clone)]
pub(super) struct ButtonStates<const N: usize> {
    pub(super) down: [bool; N],
    /// Which the UI used and has until they are let go: up for ticks.
    pub(super) taken: [bool; N],
    /// Which were down, for ticks, when the last tick ended.
    down_at_tick: [bool; N],
    edges: Since<Edges<N>>,
    /// The time, in seconds, of what is set now.
    now: f64,
    /// When each was last pressed, and when the time before.
    pressed_at: [(f64, f64); N],
}

impl<const N: usize> ButtonStates<N> {
    const fn new() -> Self {
        Self {
            down: [false; N],
            taken: [false; N],
            down_at_tick: [false; N],
            edges: Since::new(Edges::NONE),
            now: 0.0,
            pressed_at: [(f64::NEG_INFINITY, f64::NEG_INFINITY); N],
        }
    }

    fn set(&mut self, i: usize, is_down: bool) {
        match (self.down[i], is_down) {
            (false, true) => {
                self.edges.both(|e| e.pressed[i] = true);
                self.pressed_at[i] = (self.now, self.pressed_at[i].0);
            }
            (true, false) if self.taken[i] => self.edges.frame.released[i] = true,
            (true, false) => self.edges.both(|e| e.released[i] = true),
            _ => {}
        }
        self.down[i] = is_down;
        self.taken[i] &= is_down;
    }

    /// Button `i` is down, as before: not pressed.
    fn hold(&mut self, i: usize) {
        self.down[i] = true;
        self.down_at_tick[i] = true;
    }

    /// When button `i` was last pressed, and when the time before, in seconds.
    pub(super) fn pressed_at(&self, i: usize) -> (f64, f64) {
        self.pressed_at[i]
    }

    /// Whether button `i` is down for `reader`.
    #[inline]
    pub(super) fn down_for(&self, i: usize, reader: Reader) -> bool {
        self.down[i] && (reader == Reader::Frame || !self.taken[i])
    }

    /// The UI used button `i`: ticks see neither its press nor its release,
    /// and see it up until it is let go and pressed again.
    fn take(&mut self, i: usize) {
        self.taken[i] = self.down[i];
        if !self.down[i] {
            self.down_at_tick[i] = false;
        }
        self.edges.tick.pressed[i] = false;
        // Held since before (another press): for ticks it ended here.
        self.edges.tick.released[i] = self.down_at_tick[i];
    }

    fn release_all(&mut self) {
        for i in 0..N {
            self.set(i, false);
        }
    }

    fn end_frame(&mut self) {
        self.edges.frame = Edges::NONE;
    }

    fn end_tick(&mut self) {
        self.edges.tick = Edges::NONE;
        for i in 0..N {
            self.down_at_tick[i] = self.down[i] && !self.taken[i];
        }
    }

    /// The simulation is paused: as [`since::Button::paused`].
    fn paused(&mut self) {
        for i in 0..N {
            let down = self.down[i] && !self.taken[i];
            self.edges.tick.pressed[i] = down && !self.down_at_tick[i];
            self.edges.tick.released[i] = !down && self.down_at_tick[i];
        }
    }
}

/// Keyboard, mouse, gamepads and named actions this frame: `ctx.input`.
///
/// Every read is spelled here: `ctx.input.key_down(..)`, `key_pressed`,
/// `key_released`, `mouse_pos()`.
///
/// - **What lives here:** what is held (`key_down`, `mouse_down`,
///   `gamepad_down`), what changed this frame (`*_pressed`, `*_released`),
///   the pointer, gamepad axes, the [`ActionMap`](crate::actions::ActionMap) and its
///   queries, text typed this frame and the cursor lock.
/// - **When to call it:** in any system. A press or release is seen once by
///   each kind of system: frame systems see it in one frame, simulation
///   systems in one tick, whatever the frame rate. In a simulation system,
///   read "this frame" in this module as "since the last tick": a press
///   in a frame that runs no tick waits for the next one, and the second
///   tick of a frame doesn't see it again. After a pause, the next tick sees
///   how the pause ended: a key still held is pressed, one let go is
///   released, and what was pressed and let go meanwhile (a click on
///   "Resume") is not seen. A button, key or click the retained UI used (it
///   pressed the focused button, closed a screen) is not seen by simulation
///   systems at all: for them it is up until it is let go and pressed again.
///   A system that runs [`every`](crate::game::IntoSystem::every) few ticks
///   sees only the presses of its own ticks.
///   Install bindings with [`set_actions`](Self::set_actions) in setup.
/// - **What it needs:** a window for live input (feature `window`) and the
///   `gamepad` feature for controllers. Headless it is silent unless you
///   [`feed`](Self::feed) it, which is how tests and replays drive a game.
///
/// ```
/// use ponko::prelude::*;
///
/// Game::new("t", 1, 1).run_headless_with(1, |ctx| {
///     ctx.input.feed(ponko::actions::InputEvent::Key(Key::Space, true));
///     assert!(ctx.input.key_pressed(Key::Space));
///     assert!(ctx.input.key_down(Key::Space));
/// });
/// ```
#[derive(Debug, Clone)]
pub struct Input {
    pub(super) keys: ButtonStates<{ Key::COUNT }>,
    pub(super) mouse: ButtonStates<{ MouseButton::COUNT }>,
    mouse_pos: Vec2,
    /// The mouse is over the window.
    pointer_inside: bool,
    /// Everything was let go this frame, not by the player: the window lost
    /// the focus.
    dropped_all: bool,
    /// The bindings the game set since the player's were laid over them.
    pub(crate) game_bindings: GameBindings,
    /// Where the wheel is between two steps.
    wheel_rest: WheelRest,
    /// Game time at the start of the frame, in seconds.
    now: f64,
    moved: Since<Moved>,
    typed_text: Since<String>,
    /// Which kind of system reads now: what the queries answer with.
    reader: Reader,
    /// Real seconds ticks were due but none ran (`tick_skipped`).
    stalled: f32,
    /// This frame ran no tick because the simulation is paused.
    paused: bool,
    pub(super) pads: [PadState; MAX_GAMEPADS],
    /// Connected pads, sorted by slot.
    connected: Vec<Gamepad>,
    pub(crate) actions: crate::actions::ActionMap,
    /// What the file of actions said when it was last read.
    pub(crate) actions_file: Option<crate::actions::ActionMap>,
    /// How the player likes to look around, for the camera rigs'
    /// `look_input`: speeds and inversion, for an options page.
    pub look: LookSettings,
    /// Who has the mouse ([`capture_mouse`](Self::capture_mouse)).
    pub(crate) capture: look::Capture,
    look_asked: look::Asked,
    /// Seconds a frame and a tick take.
    steps: (f32, f32),
    /// Running input scenario and whether tools may start one.
    pub(crate) scenarios: crate::scenario::Scenarios,
    /// A key the engine follows after the frame's systems, when a window's
    /// frame has forgotten its presses, and whether it was pressed.
    pub(crate) followed: Option<Key>,
    pub(crate) followed_pressed: bool,
    /// IME composition and the requests for the window system.
    pub(crate) ime: ime::ImeState,
    /// Controller identity, rumble, motion, last used device, players.
    pub(crate) controllers: controller::Controllers,
    /// Wheels, flight sticks and other joysticks, and their force feedback.
    pub(crate) joysticks: joystick::Joysticks,
    /// Touches, gestures and the on-screen controls' zones.
    pub(crate) touch: touch::TouchState,
    /// What the retained UI took of this frame's input.
    ui_seen: ui_seen::UiSeen,
    /// Input doesn't reach the game now: what is held once it does again.
    muted: Option<Vec<crate::actions::InputEvent>>,
    /// What each key is labelled on the player's layout.
    key_labels: key_labels::KeyLabelState,
}

/// How far the mouse moved and its wheel turned since the last frame or tick.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Moved {
    /// Where the pointer was when it started.
    from: Vec2,
    wheel: Vec2,
    /// The wheel in steps to zoom by: less of a trackpad, which scrolls far.
    steps: Vec2,
    /// Whether it turned a whole step, each way ([`WheelStep`]).
    stepped: [bool; 4],
    /// Raw mouse movement (also while the cursor is locked).
    motion: Vec2,
}

/// What the wheel turned past its last whole step.
#[derive(Debug, Clone, Copy, Default)]
struct WheelRest {
    /// Along x and y: how much of the last step is still to come.
    ahead: Vec2,
    /// Which way it turned last.
    way: Vec2,
    /// When.
    at: f64,
}

/// A wheel at rest this long starts a new step, in seconds.
const WHEEL_REST: f64 = 0.3;

impl WheelRest {
    /// How many whole steps `turned` makes. The first bit of a turn is a step
    /// at once, and the rest of that step then counts for nothing: a wheel
    /// that reports a notch in eight parts, or as a tenth of a line, makes one
    /// step of it like any other.
    fn steps(&mut self, turned: Vec2, now: f64) -> [bool; 4] {
        if now - self.at > WHEEL_REST {
            self.ahead = Vec2::ZERO;
        }
        self.at = now;
        let mut out = [false; 4];
        for (axis, [back, on]) in [
            (0, [WheelStep::Right, WheelStep::Left]),
            (1, [WheelStep::Down, WheelStep::Up]),
        ] {
            let turn = turned[axis];
            if turn == 0.0 || !turn.is_finite() {
                continue;
            }
            if self.way[axis] != turn.signum() {
                self.way[axis] = turn.signum();
                self.ahead[axis] = 0.0;
            }
            let far = turn.abs() - self.ahead[axis];
            // A hair over a step is rounding.
            let steps = (far - 1e-3).ceil().max(0.0);
            self.ahead[axis] = steps - far;
            if steps > 0.0 {
                out[if turn > 0.0 { on } else { back } as usize] = true;
            }
        }
        out
    }
}

/// Which actions the game bound anew, for the player's own keys
/// ([`Settings`](crate::settings::Settings)) to be laid over.
#[derive(Debug, Clone, Default)]
pub(crate) struct GameBindings {
    all: bool,
    names: Vec<String>,
}

impl GameBindings {
    #[inline]
    pub(crate) fn is_set(&self) -> bool {
        self.all || !self.names.is_empty()
    }

    /// `Some(None)`: all of them.
    pub(crate) fn take(&mut self) -> Option<Option<Vec<String>>> {
        let was = std::mem::take(self);
        was.is_set().then_some((!was.all).then_some(was.names))
    }
}

/// How much of a step of the wheel a line scrolled by a trackpad is.
const FINE_WHEEL: f32 = 0.25;

/// While ticks are due and can't run (a lockstep peer waits for another),
/// movement is kept for the next tick this long, in seconds. A longer wait
/// is a pause: what the mouse did in it is not one tick's movement.
const STALL_KEEPS_MOVEMENT: f32 = 0.25;

impl Moved {
    /// Whether the wheel or the mouse moved at all.
    fn turned(&self) -> bool {
        self.wheel != Vec2::ZERO || self.motion != Vec2::ZERO
    }
}

impl Input {
    pub(crate) fn new() -> Self {
        Self {
            keys: ButtonStates::new(),
            mouse: ButtonStates::new(),
            mouse_pos: Vec2::ZERO,
            pointer_inside: false,
            dropped_all: false,
            game_bindings: Default::default(),
            wheel_rest: Default::default(),
            now: 0.0,
            moved: Default::default(),
            typed_text: Default::default(),
            reader: Reader::Frame,
            stalled: 0.0,
            paused: false,
            pads: [const { PadState::new() }; MAX_GAMEPADS],
            connected: Vec::with_capacity(MAX_GAMEPADS),
            actions: crate::actions::ActionMap::default(),
            actions_file: None,
            look: LookSettings::default(),
            capture: Default::default(),
            look_asked: Default::default(),
            steps: (0.0, 0.0),
            scenarios: Default::default(),
            followed: None,
            followed_pressed: false,
            ime: Default::default(),
            controllers: Default::default(),
            joysticks: Default::default(),
            touch: Default::default(),
            ui_seen: Default::default(),
            muted: None,
            key_labels: Default::default(),
        }
    }

    // --- event recording (engine side) ---

    pub(crate) fn set_key(&mut self, key: Key, is_down: bool) {
        let event = crate::actions::InputEvent::Key(key, is_down);
        self.record(event);
        if self.mutes(&event) {
            return;
        }
        if is_down && !self.keys.down[key as usize] {
            self.controllers.used(InputDevice::KeyboardMouse);
        }
        self.keys.set(key as usize, is_down);
        self.refresh_actions();
    }

    /// Plays as with other controls: with a controller, prompts show its
    /// buttons whatever is pressed; with fingers, the mouse is one.
    pub(crate) fn pretend(&mut self, device: crate::ui::UiDevice) {
        use crate::ui::UiDevice;
        self.controllers.pretend = Some(device);
        match device {
            UiDevice::Controller => {
                let first = Gamepad::from_slot(0).expect("there are gamepad slots");
                self.controllers.used(InputDevice::Gamepad(first));
                self.touch.platform = Some(false);
            }
            UiDevice::Touch => self.touch.platform = Some(true),
            UiDevice::Pointer => self.touch.platform = Some(false),
        }
    }

    /// Whether the mouse is a finger here.
    fn mouse_is_a_finger(&self) -> bool {
        self.controllers.pretend == Some(crate::ui::UiDevice::Touch)
    }

    pub(crate) fn set_mouse_button(&mut self, button: MouseButton, is_down: bool) {
        if self.mouse_is_a_finger() {
            let phase = if is_down {
                TouchPhase::Started
            } else {
                TouchPhase::Ended
            };
            if button == MouseButton::Left {
                self.feed_touch(FINGER_OF_THE_MOUSE, phase, self.mouse_pos);
            }
            return;
        }
        // A press the system made up for a finger is not the mouse's (nor
        // is the release of a button not held: the made-up press's).
        if button == MouseButton::Left
            && (!self.touch_mouse_button(is_down) || (!is_down && !self.mouse.down[button as usize]))
        {
            return;
        }
        let event = crate::actions::InputEvent::Mouse(button, is_down);
        self.record(event);
        if self.mutes(&event) {
            return;
        }
        if is_down {
            self.controllers.used(InputDevice::KeyboardMouse);
        }
        self.touch.pointer_is_touch = false;
        self.mouse.set(button as usize, is_down);
        self.refresh_actions();
    }

    pub(crate) fn set_mouse_pos(&mut self, pos: Vec2) {
        if self.mouse_is_a_finger() {
            self.mouse_pos = pos;
            if self.touches().iter().any(|t| t.id() == FINGER_OF_THE_MOUSE) {
                self.feed_touch(FINGER_OF_THE_MOUSE, TouchPhase::Moved, pos);
            }
            return;
        }
        // The system moves the cursor with a finger: that's no mouse use.
        let mouse = self.touch_mouse_moved(pos);
        if pos != self.mouse_pos && mouse {
            self.touch.pointer_is_touch = false;
        }
        self.record(crate::actions::InputEvent::MouseMove(pos));
        if mouse && pos.distance_squared(self.mouse_pos) >= MOUSE_USE_DISTANCE * MOUSE_USE_DISTANCE {
            self.controllers.used(InputDevice::KeyboardMouse);
        }
        self.mouse_pos = pos;
        self.pointer_inside |= mouse;
    }

    pub(crate) fn add_text(&mut self, text: &str) {
        if self.muted.is_some() {
            return;
        }
        self.typed_text.both(|typed| typed.push_str(text));
    }

    /// Types `text`, as [`feed`](Self::feed) presses keys: for a program
    /// around the game, and for tests.
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("t", 320, 240).run_headless_with(0, |ctx| {
    ///     ctx.input.feed_text("Ada");
    ///     assert_eq!(ctx.input.typed_text(), "Ada");
    /// });
    /// ```
    pub fn feed_text(&mut self, text: &str) {
        self.add_text(text);
        self.fed_after_ui();
    }

    /// Committed Unicode typed this frame, also readable when UI has focus.
    /// Cleared with other input after frame systems. Text committed from an
    /// IME composition arrives here too; the composition before that is
    /// [`preedit`](Self::preedit). Physical keys remain separate.
    /// ```
    /// use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx) {
    /// let text = ctx.input.typed_text();
    /// # let _ = text;
    /// # }
    /// ```
    #[must_use]
    pub fn typed_text(&self) -> &str {
        self.typed_text.of(self.reader)
    }

    pub(crate) fn add_mouse_wheel(&mut self, delta: Vec2) {
        self.turn_wheel(delta, 1.0);
    }

    /// The wheel turned by `delta` lines, each `step` of a step.
    fn turn_wheel(&mut self, delta: Vec2, step: f32) {
        let event = crate::actions::InputEvent::MouseWheel(delta);
        self.record(event);
        if self.mutes(&event) {
            return;
        }
        if delta != Vec2::ZERO {
            self.controllers.used(InputDevice::KeyboardMouse);
        }
        let steps = self.wheel_rest.steps(delta * step, self.now);
        self.moved.both(|m| {
            m.wheel += delta;
            m.steps += delta * step;
            m.stepped.iter_mut().zip(steps).for_each(|(s, now)| *s |= now);
        });
        self.movement_actions();
    }

    /// Actions bound to the wheel or the mouse's movement read them anew.
    fn movement_actions(&mut self) {
        if self.actions.reads_movement() {
            self.refresh_actions();
        }
    }

    /// A trackpad scrolled, or a wheel that counts in pixels.
    pub(crate) fn add_fine_wheel(&mut self, delta: Vec2) {
        self.turn_wheel(delta, FINE_WHEEL);
    }

    /// How far the wheel or a trackpad turned, in steps to zoom by.
    pub(crate) fn wheel_steps(&self) -> f32 {
        self.moved.of(self.reader).steps.y
    }

    /// Whether the mouse is over the window: not before it first moved
    /// there, nor for a finger.
    pub(crate) fn pointer_in_window(&self) -> bool {
        self.pointer_inside && !self.touch.pointer_is_touch && !self.capture.menu && !self.is_away()
    }

    /// Whether everything was let go this frame, not by the player.
    pub(crate) fn dropped_all(&self) -> bool {
        self.dropped_all
    }

    /// The mouse left the window.
    pub(crate) fn pointer_left(&mut self) {
        self.pointer_inside = false;
    }

    pub(crate) fn add_mouse_motion(&mut self, delta: Vec2) {
        let event = crate::actions::InputEvent::MouseMotion(delta);
        self.record(event);
        if self.mutes(&event) {
            return;
        }
        if delta.length_squared() >= MOUSE_USE_DISTANCE * MOUSE_USE_DISTANCE {
            self.controllers.used(InputDevice::KeyboardMouse);
        }
        self.moved.both(|m| m.motion += delta);
        self.movement_actions();
    }

    /// A pad was plugged in: it takes the lowest free slot. `None` when all
    /// [`MAX_GAMEPADS`] slots are taken.
    #[cfg(test)]
    pub(crate) fn connect_gamepad(&mut self) -> Option<Gamepad> {
        let slot = (0..MAX_GAMEPADS as u8).find(|&s| !self.connected.contains(&Gamepad(s)))?;
        let pad = Gamepad(slot);
        self.connect_gamepad_at(pad, GamepadInfo::default());
        Some(pad)
    }

    /// A pad was unplugged: its held buttons count as released this frame.
    pub(crate) fn disconnect_gamepad(&mut self, pad: Gamepad) {
        let event = crate::actions::InputEvent::GamepadDisconnected(pad);
        self.record(event);
        self.mutes(&event);
        if self.connected.contains(&pad) {
            self.controllers.disconnected(pad);
        }
        self.connected.retain(|&p| p != pad);
        let state = &mut self.pads[pad.slot()];
        state.buttons.release_all();
        state.axes = [0.0; GamepadAxis::COUNT];
        state.axes_seen.both(|a| a.peak = [0.0; GamepadAxis::COUNT]);
        self.refresh_actions();
    }

    pub(crate) fn set_gamepad_button(&mut self, pad: Gamepad, button: GamepadButton, is_down: bool) {
        let event = crate::actions::InputEvent::GamepadButton(pad, button, is_down);
        self.record(event);
        if self.mutes(&event) {
            return;
        }
        if is_down && !self.pads[pad.slot()].buttons.down[button as usize] {
            self.controllers.used(InputDevice::Gamepad(pad));
        }
        self.pads[pad.slot()].buttons.set(button as usize, is_down);
        self.refresh_actions();
    }

    pub(crate) fn set_gamepad_axis(&mut self, pad: Gamepad, axis: GamepadAxis, value: f32) {
        let event = crate::actions::InputEvent::GamepadAxis(pad, axis, value);
        self.record(event);
        if self.mutes(&event) {
            return;
        }
        if controller::axis_crossed(self.axis_before(pad, axis), value) {
            self.controllers.used(InputDevice::Gamepad(pad));
        }
        let state = &mut self.pads[pad.slot()];
        state.axes[axis as usize] = value;
        state.axes_seen.both(|a| {
            if value.abs() > a.peak[axis as usize].abs() {
                a.peak[axis as usize] = value;
            }
        });
        self.refresh_actions();
    }

    /// Called when the window loses focus: we will never see the matching
    /// key-up events, so treat everything as released to avoid stuck keys.
    pub(crate) fn release_all(&mut self) {
        self.record(crate::actions::InputEvent::FocusLost);
        self.mutes(&crate::actions::InputEvent::FocusLost);
        self.dropped_all = true;
        self.keys.release_all();
        self.mouse.release_all();
        self.controllers.stop_all_rumble();
        self.touch.cancel_all();
        self.refresh_actions();
    }

    /// The frame starts at game time `now` (seconds): touches held still
    /// long enough become long presses.
    pub(crate) fn begin_frame(&mut self, now: f64) {
        self.now = now;
        self.keys.now = now;
        self.mouse.now = now;
        for pad in &mut self.pads {
            pad.buttons.now = now;
        }
        if self.touch.begin_frame(now) || self.actions.reads_time() {
            self.refresh_actions();
        }
    }

    /// What is held now, as the events that hold it again (an input
    /// recording's tick 0).
    pub(crate) fn held_as_events(&self) -> Vec<crate::actions::InputEvent> {
        use crate::actions::InputEvent;
        let mut held = Vec::new();
        if self.mouse_pos != Vec2::ZERO {
            held.push(InputEvent::MouseMove(self.mouse_pos));
        }
        held.extend(
            Key::ALL
                .into_iter()
                .filter(|&k| self.keys.down[k as usize])
                .map(|k| InputEvent::Key(k, true)),
        );
        held.extend(
            MouseButton::ALL
                .into_iter()
                .filter(|&b| self.mouse.down[b as usize])
                .map(|b| InputEvent::Mouse(b, true)),
        );
        for &pad in &self.connected {
            let state = &self.pads[pad.slot()];
            held.extend(
                GamepadButton::ALL
                    .into_iter()
                    .filter(|&b| state.buttons.down[b as usize])
                    .map(|b| InputEvent::GamepadButton(pad, b, true)),
            );
            held.extend(
                GamepadAxis::ALL
                    .into_iter()
                    .filter(|&a| state.axes[a as usize] != 0.0)
                    .map(|a| InputEvent::GamepadAxis(pad, a, state.axes[a as usize])),
            );
        }
        held
    }

    /// Which kind of system runs from now on (`Ctx::set_in_sim`).
    pub(crate) fn set_reader(&mut self, reader: Reader) {
        if self.reader == reader {
            return;
        }
        self.reader = reader;
        // Gesture amounts bound to axes are per frame or per tick too.
        let moved = self.moved.frame != self.moved.tick && self.actions.reads_movement();
        if self.touch.set_reader(reader) || moved {
            self.refresh_actions();
        }
    }

    /// Frame systems have seen this frame's input. Called after the game's
    /// update for the frame.
    pub(crate) fn end_frame(&mut self) {
        self.followed_pressed |= self.followed.is_some_and(|key| self.key_pressed(key));
        self.actions.end_frame();
        self.dropped_all = false;
        self.keys.end_frame();
        self.mouse.end_frame();
        for pad in &mut self.pads {
            pad.end_frame();
        }
        self.typed_text.frame.clear();
        self.ime.end_frame();
        self.controllers.end_frame();
        self.joysticks.end_frame();
        self.key_labels.end_frame();
        self.moved.frame = self.unmoved();
        // One-frame gestures are over: their actions see the release next frame.
        self.touch.end_frame();
        self.end_ui_frame();
        self.refresh_actions();
        if std::mem::take(&mut self.paused) {
            self.end_paused_frame();
        }
    }

    /// Simulation systems have seen the input up to now: called after each
    /// tick that ran.
    pub(crate) fn end_tick(&mut self) {
        self.stalled = 0.0;
        self.actions.end_tick();
        self.keys.end_tick();
        self.mouse.end_tick();
        for pad in &mut self.pads {
            pad.end_tick();
        }
        self.ime.end_tick();
        self.controllers.end_tick();
        self.joysticks.end_tick();
        self.key_labels.end_tick();
        self.touch.end_tick();
        self.drop_tick_movement();
    }

    /// No tick ran this frame, which took `dt` real seconds. The next one
    /// sees the presses and releases made meanwhile; what moved counts only
    /// when the next tick just isn't `due` yet, or the wait is short.
    /// `paused`: the simulation doesn't run at all.
    pub(crate) fn tick_skipped(&mut self, paused: bool, due: bool, dt: f32) {
        self.paused = paused;
        if due {
            self.stalled += dt;
        }
        if self.stalled > STALL_KEEPS_MOVEMENT {
            self.drop_tick_movement();
        }
    }

    /// A frame of a paused simulation is over. What the player did in it is
    /// for the pause menu, so the next tick sees only how the pause ended: a
    /// key still held reads as pressed, one let go as released, and a click
    /// on "Resume" is no click in the world. Also called while a run without
    /// a window waits, paused, for a tool.
    pub(crate) fn end_paused_frame(&mut self) {
        self.recording_paused();
        self.actions.paused();
        self.keys.paused();
        self.mouse.paused();
        for pad in &mut self.pads {
            pad.paused();
        }
        self.joysticks.paused();
        self.ime.end_tick();
        self.touch.end_tick();
        self.drop_tick_movement();
    }

    /// Movement, wheel, text and gesture amounts for the next tick start now.
    fn drop_tick_movement(&mut self) {
        let moved = self.moved.tick.turned() && self.actions.reads_movement();
        self.moved.tick = self.unmoved();
        self.typed_text.tick.clear();
        self.controllers.touchpad_events.tick.clear();
        if self.touch.end_tick_amounts() || moved {
            self.refresh_actions();
        }
    }

    /// After a tick of a run without a window that a state pauses: it counts
    /// ticks there too, but none ran. False if this one did.
    pub(crate) fn end_paused_tick(&mut self) -> bool {
        let paused = std::mem::take(&mut self.paused);
        if paused {
            self.end_paused_frame();
        }
        paused
    }

    fn unmoved(&self) -> Moved {
        Moved {
            from: self.mouse_pos,
            ..Default::default()
        }
    }

    /// Which actions a press starts and the next one stops.
    pub(crate) fn set_press_once(&mut self, actions: &std::collections::BTreeSet<String>) {
        if self.actions.set_press_once(actions) {
            self.refresh_actions();
        }
    }

    pub(crate) fn refresh_actions(&mut self) {
        self.refresh_actions_for(false);
    }

    /// With `new_players`, a pad was given to a player or taken from one.
    fn refresh_actions_for(&mut self, new_players: bool) {
        self.touch.resolve_slots(&self.actions);
        let devices = crate::actions::Devices {
            keys: &self.keys,
            mouse: &self.mouse,
            pads: &self.pads,
            touch: &self.touch,
            joysticks: &self.joysticks,
            players: &self.controllers.players,
            wheel: self.moved.each().map(|m| m.stepped),
            // The wheel's own x counts to the left.
            turned: self.moved.of(self.reader).steps * Vec2::new(-1.0, 1.0),
            mouse_speed: self.mouse_speed(),
            now: self.now,
        };
        self.actions.refresh(&devices, new_players);
    }

    /// How fast the mouse moves, in its own units a second; not at all while
    /// a menu has it.
    fn mouse_speed(&self) -> Vec2 {
        let seconds = match self.reader {
            Reader::Frame => self.steps.0,
            Reader::Tick | Reader::Again => self.steps.1,
        };
        if seconds <= 0.0 || self.capture_given_away() {
            return Vec2::ZERO;
        }
        self.moved.of(self.reader).motion / seconds
    }

    // --- queries (exposed through Ctx) ---

    /// `true` while `key` is held down.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx, pos: &mut Vec2) {
    /// if ctx.input.key_down(Key::Right) { pos.x += 200.0 * ctx.time.dt(); }
    /// # }
    /// ```
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::actions::InputEvent;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     assert!(!ctx.input.key_down(Key::Right));
    ///     ctx.input.feed(InputEvent::Key(Key::Right, true));
    ///     assert!(ctx.input.key_down(Key::Right));
    /// });
    /// ```
    #[must_use]
    pub fn key_down(&self, key: Key) -> bool {
        self.keys.down_for(key as usize, self.reader)
    }

    /// `true` only on the frame `key` went down. Good for jumps, menus, toggles.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx, paused: &mut bool) {
    /// if ctx.input.key_pressed(Key::P) { *paused = !*paused; }
    /// # }
    /// ```
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::actions::InputEvent;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.input.feed(InputEvent::Key(Key::P, true));
    ///     assert!(ctx.input.key_pressed(Key::P)); // once: the frame or tick it went down
    /// });
    /// ```
    #[must_use]
    pub fn key_pressed(&self, key: Key) -> bool {
        self.keys.edges.of(self.reader).pressed[key as usize]
    }

    /// `true` only on the frame `key` was let go.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx, charging: &mut bool) {
    /// if ctx.input.key_released(Key::Space) { *charging = false; }
    /// # }
    /// ```
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::actions::InputEvent;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.input.feed(InputEvent::Key(Key::Space, true));
    ///     assert!(!ctx.input.key_released(Key::Space));
    ///     ctx.input.feed(InputEvent::Key(Key::Space, false));
    ///     assert!(ctx.input.key_released(Key::Space));
    /// });
    /// ```
    #[must_use]
    pub fn key_released(&self, key: Key) -> bool {
        self.keys.edges.of(self.reader).released[key as usize]
    }

    /// `true` while `button` is held down.
    ///
    /// ```
    /// use ponko::{actions::InputEvent, prelude::*};
    ///
    /// Game::new("Drag", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.input.feed(InputEvent::Mouse(MouseButton::Left, true));
    ///     assert!(ctx.input.mouse_down(MouseButton::Left));
    ///     assert!(!ctx.input.mouse_down(MouseButton::Right));
    /// });
    /// ```
    #[must_use]
    pub fn mouse_down(&self, button: MouseButton) -> bool {
        self.mouse.down_for(button as usize, self.reader)
    }

    /// `true` only on the frame `button` went down; on the next frame it is
    /// `false` again while [`mouse_down`](Self::mouse_down) stays `true`.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx) {
    /// if ctx.input.mouse_pressed(MouseButton::Left) { println!("click at {}", ctx.input.mouse_pos()); }
    /// # }
    /// ```
    ///
    /// ```
    /// use ponko::{actions::InputEvent, prelude::*};
    ///
    /// Game::new("Click", 1, 1).run_headless_with(0, |ctx| {
    ///     assert!(!ctx.input.mouse_pressed(MouseButton::Left));
    ///     ctx.input.feed(InputEvent::Mouse(MouseButton::Left, true));
    ///     assert!(ctx.input.mouse_pressed(MouseButton::Left));
    /// });
    /// ```
    #[must_use]
    pub fn mouse_pressed(&self, button: MouseButton) -> bool {
        self.mouse.edges.of(self.reader).pressed[button as usize]
    }

    /// `true` only on the frame `button` was let go.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx) {
    /// if ctx.input.mouse_released(MouseButton::Left) { println!("drop"); }
    /// # }
    /// ```
    #[must_use]
    pub fn mouse_released(&self, button: MouseButton) -> bool {
        self.mouse.edges.of(self.reader).released[button as usize]
    }

    /// Mouse position in window pixels. `(0, 0)` is the top-left corner,
    /// `y` grows downward.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx) {
    /// let target = ctx.input.mouse_pos();
    /// # }
    /// ```
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::actions::InputEvent;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     // Before any mouse event the pointer is at the top-left corner.
    ///     assert_eq!(ctx.input.mouse_pos(), Vec2::ZERO);
    /// });
    /// ```
    #[must_use]
    pub fn mouse_pos(&self) -> Vec2 {
        self.mouse_pos
    }

    /// How far the mouse moved since the previous frame, in window pixels.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx, camera: &mut Vec2) {
    /// if ctx.input.mouse_down(MouseButton::Right) { *camera -= ctx.input.mouse_delta(); }
    /// # }
    /// ```
    #[must_use]
    pub fn mouse_delta(&self) -> Vec2 {
        match self.reader {
            Reader::Again => Vec2::ZERO,
            reader => self.mouse_pos - self.moved.of(reader).from,
        }
    }

    /// Scroll wheel movement this frame. `y > 0` means scrolled up / away from
    /// the user, `x > 0` to the left. Roughly one unit per wheel notch.
    /// For the wheel as part of the controls a player can change, see
    /// [`WheelStep`] and [`WheelAxis`].
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx, zoom: &mut f32) {
    /// *zoom *= 1.1_f32.powf(ctx.input.mouse_wheel().y);
    /// # }
    /// ```
    #[must_use]
    pub fn mouse_wheel(&self) -> Vec2 {
        self.moved.of(self.reader).wheel
    }

    /// How far the mouse itself moved this frame, in the system's raw
    /// mouse units (about a pixel each, without pointer acceleration). Unlike
    /// [`mouse_delta`](Self::mouse_delta) it keeps coming while the cursor is
    /// locked and at the window's edge: use it to turn a first-person camera.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn look(ctx: &mut Ctx, yaw: &mut f32, pitch: &mut f32) {
    /// let turn = ctx.input.mouse_motion() * 0.002; // radians per unit
    /// *yaw -= turn.x;
    /// *pitch = (*pitch - turn.y).clamp(-1.5, 1.5);
    /// # }
    /// ```
    #[must_use]
    pub fn mouse_motion(&self) -> Vec2 {
        self.moved.of(self.reader).motion
    }

    /// The connected gamepads, by slot (player one first). Empty when none
    /// are plugged in, in headless runs, and without the `gamepad` feature.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx, pos: &mut Vec2) {
    /// if let Some(&pad) = ctx.input.gamepads().first() {
    ///     *pos += ctx.input.gamepad_stick(pad, ponko::input::GamepadStick::Left) * 300.0 * ctx.time.dt();
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn gamepads(&self) -> &[Gamepad] {
        &self.connected
    }

    /// `true` while `button` is held on `pad`.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx, pad: ponko::input::Gamepad) {
    /// let running = ctx.input.gamepad_down(pad, ponko::input::GamepadButton::West);
    /// # }
    /// ```
    #[must_use]
    pub fn gamepad_down(&self, pad: Gamepad, button: GamepadButton) -> bool {
        self.pads[pad.slot()].buttons.down_for(button as usize, self.reader)
    }

    /// `true` only on the frame `button` went down on `pad`.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx, pad: ponko::input::Gamepad) {
    /// if ctx.input.gamepad_pressed(pad, ponko::input::GamepadButton::South) { println!("jump"); }
    /// # }
    /// ```
    #[must_use]
    pub fn gamepad_pressed(&self, pad: Gamepad, button: GamepadButton) -> bool {
        self.pads[pad.slot()].buttons.edges.of(self.reader).pressed[button as usize]
    }

    /// `true` only on the frame `button` was let go on `pad` (or `pad` was
    /// unplugged while it was held).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx, pad: ponko::input::Gamepad) {
    /// if ctx.input.gamepad_released(pad, ponko::input::GamepadButton::RightTrigger) { println!("fire!"); }
    /// # }
    /// ```
    #[must_use]
    pub fn gamepad_released(&self, pad: Gamepad, button: GamepadButton) -> bool {
        self.pads[pad.slot()].buttons.edges.of(self.reader).released[button as usize]
    }

    /// One axis of `pad`: sticks from `-1.0` to `1.0` (y down is positive,
    /// like screen coordinates), triggers from `0.0` to `1.0`. Small
    /// movements around the center read as `0.0`.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx, pad: ponko::input::Gamepad) {
    /// let throttle = ctx.input.gamepad_axis(pad, ponko::input::GamepadAxis::RightTrigger);
    /// # }
    /// ```
    #[must_use]
    pub fn gamepad_axis(&self, pad: Gamepad, axis: GamepadAxis) -> f32 {
        self.pads[pad.slot()].axes[axis as usize]
    }
}

impl Input {
    /// Everything that went down this frame, as the bindings an
    /// [`ActionMap`](crate::actions::ActionMap) takes: keys, mouse buttons, steps of the wheel,
    /// gamepad buttons, and gamepad axes that moved past
    /// [`PRESS_THRESHOLD`](crate::actions::PRESS_THRESHOLD) this frame. A
    /// rebinding screen asks "what did the player just press?" with this
    /// instead of polling every key it is willing to offer.
    ///
    /// - **Edges only.** A held key does not appear again next frame. A tap
    ///   that goes down and up within one frame still appears, as with
    ///   [`key_pressed`](Self::key_pressed). A stick or trigger counts when it
    ///   was below the threshold when the frame started and reached it during
    ///   the frame.
    /// - **Order.** Keys, then mouse buttons and steps of the wheel, then each gamepad slot's
    ///   buttons, then axes, then touch gestures that happened this frame
    ///   ([`ButtonBinding::Gesture`](crate::actions::ButtonBinding::Gesture)): the same order every run, so the first item is
    ///   a stable answer. Within a kind it is the order of the enum.
    /// - **Bindable as is.** Items are [`PressedInput::Button`](crate::actions::PressedInput::Button) (put it in an
    ///   `Action::Button`) or [`PressedInput::Axis`](crate::actions::PressedInput::Axis) (an `Action::Axis`, with
    ///   the deadzone [`DEFAULT_DEADZONE`](crate::actions::DEFAULT_DEADZONE)).
    /// - **No allocation.** It is a scan of fixed arrays.
    ///
    /// Like every edge, a simulation system sees it in one tick: what went
    /// down since the last one.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::actions::InputEvent;
    ///
    /// Game::new("rebind", 1, 1).run_headless_with(1, |ctx| {
    ///     ctx.input.feed(InputEvent::Key(Key::J, true));
    ///     let pressed: Vec<PressedInput> = ctx.input.pressed_this_frame().collect();
    ///     assert_eq!(pressed, [PressedInput::Button(ButtonBinding::Key(Key::J))]);
    ///
    ///     // Bind it directly.
    ///     if let Some(PressedInput::Button(binding)) = pressed.into_iter().next() {
    ///         ctx.input.set_action("jump", Action::Button(vec![binding]));
    ///     }
    ///     assert!(ctx.input.action_down("jump"));
    /// });
    /// ```
    pub fn pressed_this_frame(&self) -> impl Iterator<Item = crate::actions::PressedInput> + '_ {
        self.pressed_this_frame_with_threshold(crate::actions::PRESS_THRESHOLD)
    }

    /// [`pressed_this_frame`](Self::pressed_this_frame) with your own axis
    /// threshold, in `0.0..=1.0` (a value at or below zero reports any axis
    /// that left zero). Buttons and keys do not depend on it.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::actions::InputEvent;
    /// use ponko::input::{Gamepad, GamepadAxis};
    ///
    /// Game::new("trigger", 1, 1).run_headless_with(1, |ctx| {
    ///     let pad = Gamepad::from_slot(0).unwrap();
    ///     ctx.input.feed(InputEvent::GamepadAxis(pad, GamepadAxis::RightTrigger, 0.3));
    ///     assert_eq!(ctx.input.pressed_this_frame().count(), 0, "under the default 0.5");
    ///     assert_eq!(ctx.input.pressed_this_frame_with_threshold(0.25).count(), 1);
    /// });
    /// ```
    pub fn pressed_this_frame_with_threshold(
        &self,
        axis_threshold: f32,
    ) -> impl Iterator<Item = crate::actions::PressedInput> + '_ {
        use crate::actions::{AxisBinding, ButtonBinding, DEFAULT_DEADZONE, PressedInput};
        let keys = Key::ALL
            .into_iter()
            .filter(|&k| self.keys.edges.of(self.reader).pressed[k as usize])
            .map(|k| PressedInput::Button(ButtonBinding::Key(k)));
        let mouse = MouseButton::ALL
            .into_iter()
            .filter(|&b| self.mouse.edges.of(self.reader).pressed[b as usize])
            .map(|b| PressedInput::Button(ButtonBinding::Mouse(b)));
        let wheel = WheelStep::ALL
            .into_iter()
            .filter(|&step| self.moved.of(self.reader).stepped[step as usize])
            .map(|step| PressedInput::Button(ButtonBinding::Wheel(step)));
        let pad_buttons = self.pads.iter().enumerate().flat_map(|(slot, state)| {
            GamepadButton::ALL
                .into_iter()
                .filter(|&b| state.buttons.edges.of(self.reader).pressed[b as usize])
                .map(move |button| {
                    PressedInput::Button(ButtonBinding::Gamepad {
                        pad: Gamepad(slot as u8).into(),
                        button,
                    })
                })
        });
        let pad_axes = self.pads.iter().enumerate().flat_map(move |(slot, state)| {
            GamepadAxis::ALL
                .into_iter()
                .filter(move |&a| {
                    let seen = state.axes_seen.of(self.reader);
                    seen.peak[a as usize].abs() >= axis_threshold && seen.before[a as usize].abs() < axis_threshold
                })
                .map(move |axis| {
                    PressedInput::Axis(AxisBinding::Gamepad {
                        pad: Gamepad(slot as u8).into(),
                        axis,
                        deadzone: DEFAULT_DEADZONE,
                    })
                })
        });
        let gestures = touch::Gesture::ALL
            .into_iter()
            .filter(|&g| self.touch.fired(g, self.reader))
            .map(|g| PressedInput::Button(ButtonBinding::Gesture(g)));
        keys.chain(mouse)
            .chain(wheel)
            .chain(pad_buttons)
            .chain(pad_axes)
            .chain(gestures)
    }
}

impl Input {
    /// Current binding configuration.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn example(ctx: &Ctx) {
    /// let value = ctx.input.actions();
    /// # }
    /// ```
    pub fn actions(&self) -> &crate::actions::ActionMap {
        &self.actions
    }

    /// Resolves an action name once into a `Copy` [`ActionId`](crate::actions::ActionId)
    /// for the queries below, which then skip the string lookup. An unknown
    /// name logs an error (naming the known actions) and gives
    /// [`ActionId::NONE`](crate::actions::ActionId::NONE), which reads false/zero.
    /// Resolve in setup, after installing the bindings with
    /// [`set_actions`](Self::set_actions); later rebinding keeps the id valid.
    ///
    /// The queries take an id or a `&str` name. They are meant to move to the
    /// `ctx.input` service of the API-friction work (#195).
    /// ```
    /// # use ponko::prelude::*;
    /// # fn example(ctx: &Ctx) {
    /// let jump = ctx.input.action_id("jump");
    /// if ctx.input.action_pressed(jump) { /* ... */ }
    /// # }
    /// ```
    pub fn action_id(&self, name: &str) -> crate::actions::ActionId {
        match self.actions.resolve(name) {
            Ok(id) => id,
            Err(e) => {
                ponko_base::say!(Warn, "{e}");
                crate::actions::ActionId::NONE
            }
        }
    }

    /// Like [`action_id`](Self::action_id), but returns the error instead of
    /// logging it.
    ///
    /// # Errors
    /// [`UnknownAction`](crate::actions::UnknownAction) if no action has that name.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn example(ctx: &Ctx) {
    /// let jump = ctx.input.try_action_id("jump");
    /// # }
    /// ```
    pub fn try_action_id(&self, name: &str) -> Result<crate::actions::ActionId, crate::actions::UnknownAction> {
        self.actions.resolve(name)
    }

    /// Resolves several actions at once; see also [`actions!`](crate::actions!),
    /// which keeps the names in one declaration.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn example(ctx: &Ctx) {
    /// let [jump, fire] = ctx.input.action_ids(&["jump", "fire"]);
    /// # }
    /// ```
    pub fn action_ids<const N: usize>(&self, names: &[&str; N]) -> [crate::actions::ActionId; N] {
        names.map(|n| self.action_id(n))
    }

    /// Whether a named button is held. Takes a name or an
    /// [`ActionId`](crate::actions::ActionId) from [`action_id`](Self::action_id).
    /// ```
    /// # use ponko::prelude::*;
    /// # fn example(ctx: &Ctx) {
    /// let value = ctx.input.action_down("move");
    /// # }
    /// ```
    pub fn action_down(&self, action: impl crate::actions::ActionRef) -> bool {
        self.actions.down(action, None, self.reader)
    }

    /// Whether a named button became held this frame. An unknown name, or
    /// an action that is not a button, reads `false`.
    /// ```
    /// use ponko::{actions::InputEvent, prelude::*};
    ///
    /// Game::new("Jump", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.input.set_action("jump", Action::Button(vec![ButtonBinding::Key(Key::Space)]));
    ///     ctx.input.feed(InputEvent::Key(Key::Space, true));
    ///     assert!(ctx.input.action_pressed("jump"));
    ///     assert!(!ctx.input.action_pressed("jupm")); // a typo reads false
    /// });
    /// ```
    pub fn action_pressed(&self, action: impl crate::actions::ActionRef) -> bool {
        self.actions.pressed(action, None, self.reader)
    }

    /// Whether all sources of a named button were released this frame.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn example(ctx: &Ctx) {
    /// let value = ctx.input.action_released("move");
    /// # }
    /// ```
    pub fn action_released(&self, action: impl crate::actions::ActionRef) -> bool {
        self.actions.released(action, None, self.reader)
    }

    /// A named scalar axis, or zero.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn example(ctx: &Ctx) {
    /// let value = ctx.input.action_axis("move");
    /// # }
    /// ```
    pub fn action_axis(&self, action: impl crate::actions::ActionRef) -> f32 {
        self.actions.axis_value(action, None)
    }

    /// A named vector axis, or zero.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn example(ctx: &Ctx) {
    /// let value = ctx.input.action_axis2("move");
    /// # }
    /// ```
    pub fn action_axis2(&self, action: impl crate::actions::ActionRef) -> Vec2 {
        self.actions.axis2_value(action, None)
    }

    /// Replace bindings at runtime. Held sources establish a baseline;
    /// rebinding itself generates no pressed/released edges.
    /// ```
    /// use ponko::{actions::InputEvent, prelude::*};
    ///
    /// Game::new("Rebind", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.input.feed(InputEvent::Key(Key::Space, true));
    ///     let mut map = ActionMap::default();
    ///     map.set("jump", Action::Button(vec![ButtonBinding::Key(Key::Space)]));
    ///     ctx.input.set_actions(map);
    ///     // Space was already held: the new binding sees it held, not pressed.
    ///     assert!(ctx.input.action_down("jump"));
    ///     assert!(!ctx.input.action_pressed("jump"));
    /// });
    /// ```
    pub fn set_actions(&mut self, actions: crate::actions::ActionMap) {
        self.install_actions(actions);
        self.game_bindings.all = true;
    }

    /// [`set_actions`](Self::set_actions) with the player's own keys in it.
    pub(crate) fn install_actions(&mut self, mut actions: crate::actions::ActionMap) {
        actions.prepare_after(&self.actions);
        self.actions = actions;
        self.refresh_actions();
        self.actions.end_frame();
        self.actions.end_tick();
    }

    /// Adds or replaces one installed action, leaving the others alone: the
    /// name keeps its slot (ids resolved earlier stay valid), the other
    /// actions keep their state and edges, and, as with
    /// [`set_actions`](Self::set_actions), sources already held are the
    /// baseline, so the change fires no pressed/released edge. Read the
    /// current bindings with [`actions`](Self::actions).
    /// ```
    /// # use ponko::prelude::*;
    /// # fn example(ctx: &mut Ctx) {
    /// let mut jump = ctx.input.actions().get("jump").cloned().unwrap_or(Action::Button(vec![]));
    /// if let Action::Button(sources) = &mut jump {
    ///     sources.push(ButtonBinding::Key(Key::K));
    /// }
    /// ctx.input.set_action("jump", jump);
    /// # }
    /// ```
    pub fn set_action(&mut self, name: impl Into<String>, action: crate::actions::Action) {
        let name = name.into();
        self.actions.set(name.clone(), action);
        self.refresh_actions();
        self.actions.clear_edges(&name);
        self.game_bindings.names.push(name);
    }

    /// [`set_action`](Self::set_action) for one player (from 0) only: the
    /// rebinding page of a game on a shared screen. The others keep theirs
    /// ([`ActionMap::for_player`](crate::actions::ActionMap::for_player)).
    /// ```
    /// # use ponko::prelude::*;
    /// # fn example(ctx: &mut Ctx) {
    /// ctx.input.set_player_action(1, "jump", Action::button(GamepadButton::East));
    /// # }
    /// ```
    pub fn set_player_action(&mut self, player: usize, name: impl Into<String>, action: crate::actions::Action) {
        let name = name.into();
        self.actions.for_player(player).set(name.clone(), action);
        self.refresh_actions();
        self.actions.clear_edges(&name);
        self.game_bindings.all = true;
    }

    /// Feed input by hand for tests/replay; live input uses the same state.
    /// Edges clear after each headless or windowed frame.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn example(ctx: &mut Ctx) {
    /// ctx.input.feed(ponko::actions::InputEvent::Key(Key::Space, true));
    /// # }
    /// ```
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::actions::InputEvent;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.input.feed(InputEvent::Key(Key::Space, true));
    ///     assert!(ctx.input.key_down(Key::Space));
    ///     ctx.input.feed(InputEvent::FocusLost); // releases everything held
    ///     assert!(!ctx.input.key_down(Key::Space));
    /// });
    /// ```
    ///
    /// A headless run's pointer rests at the window's top-left corner until
    /// something moves it; [`MouseMove`](crate::actions::InputEvent::MouseMove)
    /// puts it on a point (the UI's hover follows it too), and
    /// [`MouseWheel`](crate::actions::InputEvent::MouseWheel) turns the wheel
    /// for this frame:
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::actions::InputEvent;
    /// Game::new("t", 800, 600).run_headless_with(0, |ctx| {
    ///     ctx.input.feed(InputEvent::MouseMove(vec2(400.0, 300.0)));
    ///     ctx.input.feed(InputEvent::MouseWheel(vec2(0.0, 2.0)));
    ///     assert_eq!(ctx.input.mouse_pos(), vec2(400.0, 300.0));
    ///     assert_eq!(ctx.input.mouse_wheel(), vec2(0.0, 2.0));
    ///     assert_eq!(ctx.mouse_world(), ctx.camera.screen_to_world(vec2(400.0, 300.0)));
    /// });
    /// ```
    pub fn feed(&mut self, event: crate::actions::InputEvent) {
        use crate::actions::InputEvent;
        self.fed_after_ui();
        match event {
            InputEvent::Key(k, down) => self.set_key(k, down),
            InputEvent::Mouse(b, down) => self.set_mouse_button(b, down),
            InputEvent::GamepadButton(p, b, down) => self.set_gamepad_button(p, b, down),
            InputEvent::GamepadAxis(p, a, value) => self.set_gamepad_axis(p, a, value),
            InputEvent::FocusLost => self.release_all(),
            InputEvent::GamepadDisconnected(p) => self.disconnect_gamepad(p),
            InputEvent::GamepadConnected(p) => self.connect_gamepad_at(p, GamepadInfo::default()),
            InputEvent::JoystickConnected(j) => self.feed_joystick_connected(
                j,
                JoystickInfo::default().layout(MAX_JOYSTICK_AXES, MAX_JOYSTICK_BUTTONS, MAX_JOYSTICK_HATS),
            ),
            InputEvent::JoystickDisconnected(j) => self.disconnect_joystick(j),
            InputEvent::JoystickAxis(j, axis, value) => self.set_joystick_axis(j, axis, value),
            InputEvent::JoystickButton(j, button, down) => self.set_joystick_button(j, button, down),
            InputEvent::JoystickHat(j, hat, value) => self.set_joystick_hat(j, hat, value),
            InputEvent::GamepadMotion(p, motion) => self.set_gamepad_motion(p, motion),
            InputEvent::GamepadTouchpad(p, finger, contact) => self.set_gamepad_touchpad_finger(p, finger, contact),
            InputEvent::MouseMove(at) => self.set_mouse_pos(at),
            InputEvent::MouseWheel(lines) => self.add_mouse_wheel(lines),
            InputEvent::MouseMotion(delta) => self.add_mouse_motion(delta),
            InputEvent::Touch { id, phase, position } => self.feed_touch(id, phase, position),
            InputEvent::Trackpad { gesture, phase, amount } => self.feed_trackpad(gesture, phase, amount),
        }
    }

    /// A stick of `pad` as a vector, each part from `-1.0` to `1.0`, y down:
    /// add it to a position to move that way.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx, pad: ponko::input::Gamepad, aim: &mut Vec2) {
    /// let stick = ctx.input.gamepad_stick(pad, ponko::input::GamepadStick::Right);
    /// if stick.length() > 0.5 { *aim = stick.normalize(); }
    /// # }
    /// ```
    pub fn gamepad_stick(&self, pad: Gamepad, stick: GamepadStick) -> Vec2 {
        let (x, y) = match stick {
            GamepadStick::Left => (GamepadAxis::LeftStickX, GamepadAxis::LeftStickY),
            GamepadStick::Right => (GamepadAxis::RightStickX, GamepadAxis::RightStickY),
        };
        Vec2::new(self.gamepad_axis(pad, x), self.gamepad_axis(pad, y))
    }

    /// Feed committed Unicode text from a custom host or headless test. Native
    /// hosts should forward character events, rather than mapping physical keys.
    /// ```
    /// use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx) {
    /// ctx.input.insert_text("Hello");
    /// # }
    /// ```
    pub fn insert_text(&mut self, text: &str) {
        self.fed_after_ui();
        self.add_text(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn press_hold_release_cycle() {
        let mut input = Input::new();

        input.set_key(Key::Space, true);
        assert!(input.key_down(Key::Space));
        assert!(input.key_pressed(Key::Space));
        assert!(!input.key_released(Key::Space));
        input.end_frame();

        // Held: still down, no longer "pressed".
        assert!(input.key_down(Key::Space));
        assert!(!input.key_pressed(Key::Space));
        input.end_frame();

        input.set_key(Key::Space, false);
        assert!(!input.key_down(Key::Space));
        assert!(input.key_released(Key::Space));
        input.end_frame();
        assert!(!input.key_released(Key::Space));
    }

    #[test]
    fn tap_within_one_frame_is_not_lost() {
        let mut input = Input::new();
        input.set_key(Key::A, true);
        input.set_key(Key::A, false);
        assert!(input.key_pressed(Key::A));
        assert!(input.key_released(Key::A));
        assert!(!input.key_down(Key::A));
    }

    #[test]
    fn repeated_down_events_do_not_retrigger_pressed() {
        let mut input = Input::new();
        input.set_key(Key::W, true);
        input.end_frame();
        input.set_key(Key::W, true);
        assert!(!input.key_pressed(Key::W));
    }

    #[test]
    fn release_all_clears_held_keys_and_buttons() {
        let mut input = Input::new();
        input.set_key(Key::Left, true);
        input.set_mouse_button(MouseButton::Right, true);
        input.end_frame();

        input.release_all();
        assert!(!input.key_down(Key::Left));
        assert!(input.key_released(Key::Left));
        assert!(!input.mouse_down(MouseButton::Right));
        assert!(input.mouse_released(MouseButton::Right));
        // Keys that were never down are not reported as released.
        assert!(!input.key_released(Key::Right));
    }

    #[test]
    fn mouse_delta_and_wheel_reset_each_frame() {
        let mut input = Input::new();
        input.set_mouse_pos(Vec2::new(10.0, 20.0));
        input.end_frame();

        input.set_mouse_pos(Vec2::new(15.0, 18.0));
        input.add_mouse_wheel(Vec2::new(0.0, 1.0));
        input.add_mouse_wheel(Vec2::new(0.0, 2.0));
        assert_eq!(input.mouse_delta(), Vec2::new(5.0, -2.0));
        assert_eq!(input.mouse_wheel(), Vec2::new(0.0, 3.0));

        input.end_frame();
        assert_eq!(input.mouse_delta(), Vec2::ZERO);
        assert_eq!(input.mouse_wheel(), Vec2::ZERO);
        assert_eq!(input.mouse_pos(), Vec2::new(15.0, 18.0));
    }

    #[test]
    fn raw_mouse_motion_adds_up_and_resets_each_frame() {
        let mut input = Input::new();
        input.add_mouse_motion(Vec2::new(3.0, -1.0));
        input.add_mouse_motion(Vec2::new(2.0, 4.0));
        // The cursor didn't move (it's locked), but the mouse did.
        assert_eq!(input.mouse_delta(), Vec2::ZERO);
        assert_eq!(input.mouse_motion(), Vec2::new(5.0, 3.0));
        input.end_frame();
        assert_eq!(input.mouse_motion(), Vec2::ZERO);
    }

    #[test]
    fn gamepads_take_the_lowest_free_slot() {
        let mut input = Input::new();
        let a = input.connect_gamepad().unwrap();
        let b = input.connect_gamepad().unwrap();
        assert_eq!((a.slot(), b.slot()), (0, 1));
        input.disconnect_gamepad(a);
        assert_eq!(input.gamepads(), [b]);
        let c = input.connect_gamepad().unwrap();
        assert_eq!(c.slot(), 0, "a new pad fills the gap");
        assert_eq!(input.gamepads(), [c, b], "sorted by slot");
        for _ in 2..MAX_GAMEPADS {
            input.connect_gamepad().unwrap();
        }
        assert_eq!(input.connect_gamepad(), None, "all slots taken");
    }

    #[test]
    fn gamepad_buttons_and_axes() {
        let mut input = Input::new();
        let pad = input.connect_gamepad().unwrap();
        input.set_gamepad_button(pad, GamepadButton::South, true);
        input.set_gamepad_axis(pad, GamepadAxis::LeftStickX, -0.5);
        assert!(input.gamepad_pressed(pad, GamepadButton::South));
        assert!(input.gamepad_down(pad, GamepadButton::South));
        assert_eq!(input.gamepad_axis(pad, GamepadAxis::LeftStickX), -0.5);
        input.end_frame();
        assert!(!input.gamepad_pressed(pad, GamepadButton::South));
        assert!(input.gamepad_down(pad, GamepadButton::South));
        assert_eq!(input.gamepad_axis(pad, GamepadAxis::LeftStickX), -0.5, "axes hold");
    }

    #[test]
    fn unplugging_releases_buttons_and_centers_sticks() {
        let mut input = Input::new();
        let pad = input.connect_gamepad().unwrap();
        input.set_gamepad_button(pad, GamepadButton::Start, true);
        input.set_gamepad_axis(pad, GamepadAxis::RightTrigger, 1.0);
        input.end_frame();
        input.disconnect_gamepad(pad);
        assert!(input.gamepad_released(pad, GamepadButton::Start));
        assert!(!input.gamepad_down(pad, GamepadButton::Start));
        assert_eq!(input.gamepad_axis(pad, GamepadAxis::RightTrigger), 0.0);
        assert!(input.gamepads().is_empty());
    }

    use crate::actions::{AxisBinding, ButtonBinding, DEFAULT_DEADZONE, PressedInput};

    fn pressed(input: &Input) -> Vec<PressedInput> {
        input.pressed_this_frame().collect()
    }

    #[test]
    fn every_list_of_inputs_is_in_discriminant_order() {
        for (i, k) in Key::ALL.into_iter().enumerate() {
            assert_eq!(k as usize, i);
        }
        for (i, b) in MouseButton::ALL.into_iter().enumerate() {
            assert_eq!(b as usize, i);
        }
        for (i, b) in GamepadButton::ALL.into_iter().enumerate() {
            assert_eq!(b as usize, i);
        }
        for (i, a) in GamepadAxis::ALL.into_iter().enumerate() {
            assert_eq!(a as usize, i);
        }
    }

    #[test]
    fn pressed_this_frame_lists_new_presses_in_a_stable_order_and_clears() {
        let mut input = Input::new();
        let pad = input.connect_gamepad().unwrap();
        // Fed in the opposite order of the report.
        input.set_gamepad_button(pad, GamepadButton::South, true);
        input.set_mouse_button(MouseButton::Right, true);
        input.set_key(Key::Z, true);
        input.set_key(Key::A, true);
        assert_eq!(
            pressed(&input),
            [
                PressedInput::Button(ButtonBinding::Key(Key::A)),
                PressedInput::Button(ButtonBinding::Key(Key::Z)),
                PressedInput::Button(ButtonBinding::Mouse(MouseButton::Right)),
                PressedInput::Button(ButtonBinding::Gamepad {
                    pad: pad.into(),
                    button: GamepadButton::South
                }),
            ]
        );
        input.end_frame();
        assert!(pressed(&input).is_empty(), "held inputs are not new");
    }

    #[test]
    fn a_tap_inside_one_frame_is_still_reported() {
        let mut input = Input::new();
        input.set_key(Key::Q, true);
        input.set_key(Key::Q, false);
        assert_eq!(pressed(&input), [PressedInput::Button(ButtonBinding::Key(Key::Q))]);
    }

    #[test]
    fn a_release_is_not_a_press() {
        let mut input = Input::new();
        input.set_key(Key::Q, true);
        input.end_frame();
        input.set_key(Key::Q, false);
        assert!(pressed(&input).is_empty());
    }

    #[test]
    fn axes_report_when_they_cross_the_threshold_not_while_held() {
        let mut input = Input::new();
        let pad = input.connect_gamepad().unwrap();
        input.set_gamepad_axis(pad, GamepadAxis::LeftStickX, 0.4);
        assert!(pressed(&input).is_empty(), "under the threshold");
        input.end_frame();
        input.set_gamepad_axis(pad, GamepadAxis::LeftStickX, -0.9);
        assert_eq!(
            pressed(&input),
            [PressedInput::Axis(AxisBinding::Gamepad {
                pad: pad.into(),
                axis: GamepadAxis::LeftStickX,
                deadzone: DEFAULT_DEADZONE
            })]
        );
        input.end_frame();
        input.set_gamepad_axis(pad, GamepadAxis::LeftStickX, -1.0);
        assert!(pressed(&input).is_empty(), "still held past the threshold");
        input.end_frame();
        // Back to center, then out again: a new press.
        input.set_gamepad_axis(pad, GamepadAxis::LeftStickX, 0.0);
        input.end_frame();
        input.set_gamepad_axis(pad, GamepadAxis::LeftStickX, 0.6);
        assert_eq!(pressed(&input).len(), 1);
    }

    #[test]
    fn a_flick_out_and_back_in_one_frame_is_reported() {
        let mut input = Input::new();
        let pad = input.connect_gamepad().unwrap();
        input.set_gamepad_axis(pad, GamepadAxis::RightTrigger, 1.0);
        input.set_gamepad_axis(pad, GamepadAxis::RightTrigger, 0.0);
        assert_eq!(pressed(&input).len(), 1);
    }

    #[test]
    fn the_axis_threshold_can_be_chosen_and_unplugging_reports_nothing() {
        let mut input = Input::new();
        let pad = input.connect_gamepad().unwrap();
        input.set_gamepad_axis(pad, GamepadAxis::RightTrigger, 0.3);
        assert_eq!(input.pressed_this_frame().count(), 0);
        assert_eq!(input.pressed_this_frame_with_threshold(0.25).count(), 1);
        assert_eq!(input.pressed_this_frame_with_threshold(0.5).count(), 0);
        input.set_gamepad_axis(pad, GamepadAxis::RightTrigger, 1.0);
        input.disconnect_gamepad(pad);
        assert_eq!(
            input.pressed_this_frame().count(),
            0,
            "an unplugged stick is not a press"
        );
    }

    #[test]
    fn nan_axis_values_are_never_reported() {
        let mut input = Input::new();
        let pad = input.connect_gamepad().unwrap();
        input.set_gamepad_axis(pad, GamepadAxis::LeftStickY, f32::NAN);
        assert_eq!(input.pressed_this_frame().count(), 0);
    }

    #[test]
    #[cfg(feature = "window")]
    fn winit_mapping() {
        assert_eq!(Key::from_winit(KeyCode::KeyW), Some(Key::W));
        assert_eq!(Key::from_winit(KeyCode::ArrowLeft), Some(Key::Left));
        assert_eq!(Key::from_winit(KeyCode::Digit5), Some(Key::Num5));
        assert_eq!(Key::from_winit(KeyCode::MediaPlayPause), None);
        assert_eq!(
            MouseButton::from_winit(winit::event::MouseButton::Middle),
            Some(MouseButton::Middle)
        );
    }
}
