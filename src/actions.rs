//! Named, rebindable input. Configuration allocates; evaluating input does not.
//!
//! See [Actions](https://ponko.dev/guide/actions.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `actions.md`. Game: Coin Dash and Ember Hop,
//! packaged and played by the list of checks (recorded on macOS) (Coin Dash rebinds its controls).
//! Tests: `tests/actions.rs`, `tests/action_ids.rs`, `tests/input_scenario.rs`. Platforms: Linux,
//! macOS and Windows, headless (the workspace tests in the list of checks). Graphics: not involved.
//! Missing: a run on Linux and Windows recorded under `check-results/` for this release (#500,
//! #528); the level is tested until it lands (#474).

#![deny(missing_docs)]

use crate::input::Gamepad;
use crate::input::GamepadAxis;
use crate::input::GamepadButton;
use crate::input::GamepadStick;
use crate::input::joystick::Joysticks;
use crate::input::since::{Button, Reader};
use crate::input::touch::{Gesture, GestureAxis, TouchState, ZoneKind};
use crate::input::{ButtonStates, MouseMotion, PadState, WheelAxis, WheelStep};
use crate::input::{InputDevice, MAX_PLAYERS};
use crate::input::{Joystick, JoystickInfo, JoystickKind};
use crate::input::{Key, MAX_GAMEPADS, MouseButton};
use glam::{IVec2, Vec2};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod groups;
mod saved;
pub use groups::ActionGroup;
pub use saved::SharedBinding;

/// Which gamepads a binding reads.
///
/// A single-player game wants [`Any`](Self::Any): whichever controller the
/// player picks up works, also after they swap it for another. In local
/// multiplayer, [`Player`](Self::Player) follows the pad
/// [`Input::assign_player`](crate::input::Input::assign_player) gave the player.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::actions::InputEvent;
/// use ponko::input::InputDevice;
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let south = |pad| Action::Button(vec![ButtonBinding::Gamepad { pad, button: GamepadButton::South }]);
///     ctx.input.set_action("jump", south(GamepadSelector::Any));
///     ctx.input.set_action("jump.p2", south(GamepadSelector::Player(1)));
///     let second = Gamepad::from_slot(1).unwrap();
///     ctx.input.feed(InputEvent::GamepadButton(second, GamepadButton::South, true));
///     assert!(ctx.input.action_down("jump") && !ctx.input.action_down("jump.p2"));
///     ctx.input.assign_player(1, InputDevice::Gamepad(second));
///     assert!(ctx.input.action_down("jump.p2"));
/// });
/// ```
///
/// In a saved map it is `"any"`, `{"player": 1}`, or the slot's number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum GamepadSelector {
    /// Every connected pad: a button is down while it is on any of them, and
    /// of axes and sticks the one pushed farthest counts.
    Any,
    /// The pad this player holds (`0..MAX_PLAYERS`). Reads nothing while the
    /// player holds none, or the keyboard and mouse.
    Player(usize),
    /// The pad in this slot. Slots belong to devices: a different controller
    /// gets a different slot.
    #[serde(untagged)]
    Slot(Gamepad),
}

impl From<Gamepad> for GamepadSelector {
    fn from(pad: Gamepad) -> Self {
        Self::Slot(pad)
    }
}

impl GamepadSelector {
    /// Whether it reads `pad`, with these devices held by the players.
    pub(crate) fn matches(self, pad: Gamepad, players: &Players) -> bool {
        match self {
            Self::Any => true,
            Self::Player(player) => players.get(player) == Some(&Some(InputDevice::Gamepad(pad))),
            Self::Slot(slot) => slot == pad,
        }
    }
}

/// The device each player holds.
pub(crate) type Players = [Option<InputDevice>; MAX_PLAYERS];

/// Selects the joystick model or category a binding applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum JoystickSelector {
    /// Any joystick of this kind.
    Kind(JoystickKind),
    /// A specific USB vendor and product.
    Usb {
        /// USB vendor ID.
        vendor_id: u16,
        /// USB product ID.
        product_id: u16,
    },
}

impl JoystickSelector {
    fn matches(self, info: &JoystickInfo) -> bool {
        match self {
            Self::Kind(kind) => info.kind == kind,
            Self::Usb { vendor_id, product_id } => {
                info.vendor_id == Some(vendor_id) && info.product_id == Some(product_id)
            }
        }
    }
}

/// How a joystick axis is mapped before dead zone and saturation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum JoystickAxisRange {
    /// Signed travel, from -1 to 1.
    Full,
    /// Only the positive half of the travel, from 0 to 1.
    Positive,
    /// Only the negative half, as a positive magnitude.
    Negative,
    /// The entire travel remapped to 0..=1, for a pedal that rests at -1.
    Unipolar,
}

/// A direction of a joystick hat. Diagonals match both of their directions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum HatDirection {
    /// Up.
    Up,
    /// Right.
    Right,
    /// Down.
    Down,
    /// Left.
    Left,
}

impl HatDirection {
    fn matches(self, value: IVec2) -> bool {
        match self {
            Self::Up => value.y < 0,
            Self::Right => value.x > 0,
            Self::Down => value.y > 0,
            Self::Left => value.x < 0,
        }
    }
}

/// Two presses at most this far apart, in seconds, are a
/// [`DoubleTap`](ButtonBinding::DoubleTap).
pub const DOUBLE_TAP: f32 = 0.3;

/// A digital source.
/// ```
/// use ponko::prelude::{ButtonBinding, GamepadButton, Key};
/// let key = ButtonBinding::Key(Key::Space);
/// let on_any_pad = ButtonBinding::from(GamepadButton::South);
/// ```
///
/// External matches must handle future variants:
/// ```compile_fail,E0004
/// use ponko::actions::ButtonBinding;
/// fn exhaustive(value: ButtonBinding) {
///     match value { ButtonBinding::Key(_) => (), ButtonBinding::Mouse(_) => (), ButtonBinding::Gamepad { .. } => () }
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ButtonBinding {
    /// Physical keyboard key.
    Key(Key),
    /// Mouse button.
    Mouse(MouseButton),
    /// Gamepad button.
    Gamepad {
        /// Which gamepads to read.
        pad: GamepadSelector,
        /// Button to read.
        button: GamepadButton,
    },
    /// A touch gesture: down while it holds (drag, long press, pinch,
    /// rotate) or for the frame it happens in (tap, double tap, swipes).
    /// ```
    /// use ponko::prelude::*;
    /// let jump = Action::Button(vec![ButtonBinding::Key(Key::Space), ButtonBinding::Gesture(Gesture::SwipeUp)]);
    /// ```
    Gesture(Gesture),
    /// A step of the mouse's wheel, pressed in the frame it happens in.
    /// See [`WheelStep`] for an example.
    Wheel(WheelStep),
    /// An indexed button on matching joysticks.
    Joystick {
        /// Which devices to read.
        device: JoystickSelector,
        /// Button index.
        button: usize,
    },
    /// A direction of an indexed hat on matching joysticks.
    JoystickHat {
        /// Which devices to read.
        device: JoystickSelector,
        /// Hat index.
        hat: usize,
        /// Direction to read.
        direction: HatDirection,
    },
    /// Both at once, such as Ctrl and S. What is bound to `press` alone is
    /// down too.
    /// ```
    /// use ponko::prelude::*;
    /// let quick_save = ButtonBinding::Together { hold: Box::new(Key::LeftCtrl.into()), press: Box::new(Key::S.into()) };
    /// ```
    Together {
        /// What is held meanwhile.
        hold: Box<ButtonBinding>,
        /// What is pressed then.
        press: Box<ButtonBinding>,
    },
    /// A key, mouse button or gamepad button that has been down for a while:
    /// pressed once it has, and down until it is let go. Never, for sources
    /// that can't be held.
    /// ```
    /// use ponko::prelude::*;
    /// let skip = ButtonBinding::Hold { button: Box::new(Key::Space.into()), seconds: 1.0 };
    /// ```
    Hold {
        /// What is held.
        button: Box<ButtonBinding>,
        /// For how long.
        seconds: f32,
    },
    /// The second of two presses of a key, mouse button or gamepad button
    /// within [`DOUBLE_TAP`] seconds, down until it is let go.
    /// ```
    /// use ponko::prelude::*;
    /// let dash = ButtonBinding::DoubleTap(Box::new(Key::D.into()));
    /// ```
    DoubleTap(Box<ButtonBinding>),
}

impl ButtonBinding {
    /// The button itself, without how it is pressed: `S` of Ctrl and S, or
    /// of holding S.
    /// ```
    /// use ponko::prelude::*;
    /// let hold = ButtonBinding::Hold { button: Box::new(Key::Space.into()), seconds: 1.0 };
    /// assert_eq!(*hold.pressed(), ButtonBinding::Key(Key::Space));
    /// ```
    pub fn pressed(&self) -> &ButtonBinding {
        let mut at = self;
        loop {
            at = match at {
                Self::Together { press: next, .. } | Self::Hold { button: next, .. } | Self::DoubleTap(next) => next,
                _ => return at,
            };
        }
    }

    /// [`pressed`](Self::pressed), to put another in its place.
    pub(crate) fn pressed_mut(&mut self) -> &mut ButtonBinding {
        match self {
            Self::Together { press: next, .. } | Self::Hold { button: next, .. } | Self::DoubleTap(next) => {
                next.pressed_mut()
            }
            _ => self,
        }
    }

    /// Whether it, or what it is made of, is one that `is` tells.
    fn any(&self, is: &impl Fn(&Self) -> bool) -> bool {
        is(self)
            || match self {
                Self::Together { hold, press } => hold.any(is) || press.any(is),
                Self::Hold { button, .. } | Self::DoubleTap(button) => button.any(is),
                _ => false,
            }
    }
}

/// A scalar source. Gamepad values inside the deadzone read zero; outside
/// they are rescaled continuously to full range. Invalid deadzones read zero.
/// ```
/// use ponko::prelude::{AxisBinding, Key};
/// let binding = AxisBinding::Keys { negative: Key::A, positive: Key::D };
/// ```
///
/// External matches must handle future variants:
/// ```compile_fail,E0004
/// use ponko::actions::AxisBinding;
/// fn exhaustive(value: AxisBinding) {
///     match value { AxisBinding::Keys { .. } => (), AxisBinding::Gamepad { .. } => () }
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum AxisBinding {
    /// Opposing keys cancel.
    Keys {
        /// Key for -1.
        negative: Key,
        /// Key for +1.
        positive: Key,
    },
    /// Stick component or trigger, with a deadzone in `0..1`.
    Gamepad {
        /// Which gamepads to read.
        pad: GamepadSelector,
        /// Component or trigger.
        axis: GamepadAxis,
        /// Deadzone in `0..1`.
        deadzone: f32,
    },
    /// Two opposing gamepad buttons, such as the d-pad's left and right.
    Buttons {
        /// Which gamepads to read.
        pad: GamepadSelector,
        /// Button for -1.
        negative: GamepadButton,
        /// Button for +1.
        positive: GamepadButton,
    },
    /// A touch gesture's change this frame (pinch, rotation or drag),
    /// times `scale`. Not clamped: like the mouse wheel, it is an amount
    /// per frame, zero in a frame where the fingers didn't move.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::input::GestureAxis;
    /// // Spreading two fingers by 10 % zooms in by one step.
    /// let zoom = Action::Axis(vec![AxisBinding::Gesture { axis: GestureAxis::Pinch, scale: 10.0 }]);
    /// ```
    Gesture {
        /// Which amount.
        axis: GestureAxis,
        /// What it is multiplied by.
        scale: f32,
    },
    /// How many steps the mouse's wheel turned this frame, times `scale`; a
    /// negative one turns it round. Not clamped: an amount per frame, zero
    /// while the wheel is at rest. Turn a zoom by it, and don't multiply it
    /// by the frame's time.
    /// ```
    /// use ponko::prelude::*;
    /// // Away from the player zooms out, half a step at a time.
    /// let zoom = Action::axis(AxisBinding::Wheel { axis: WheelAxis::Vertical, scale: -0.5 });
    /// ```
    Wheel {
        /// Which way it turns.
        axis: WheelAxis,
        /// What it is multiplied by.
        scale: f32,
    },
    /// An indexed, calibrated axis on matching joysticks. The strongest reading wins.
    Joystick {
        /// Which devices to read.
        device: JoystickSelector,
        /// Axis index.
        axis: usize,
        /// How to map the axis after inversion.
        range: JoystickAxisRange,
        /// Reverse the raw value before mapping the range.
        invert: bool,
        /// Magnitudes at or below this value read zero.
        deadzone: f32,
        /// Magnitudes at or above this value read full scale. Must exceed the dead zone and be at
        /// most 1; otherwise the binding reads zero.
        saturation: f32,
    },
}

/// A vector source. Keyboard diagonals are normalized; sticks use a radial
/// deadzone and retain their direction. Y is positive down.
/// ```
/// use ponko::prelude::{Axis2Binding, Key};
/// let binding = Axis2Binding::Keys { left: Key::A, right: Key::D, up: Key::W, down: Key::S };
/// ```
///
/// External matches must handle future variants:
/// ```compile_fail,E0004
/// use ponko::actions::Axis2Binding;
/// fn exhaustive(value: Axis2Binding) {
///     match value { Axis2Binding::Keys { .. } => (), Axis2Binding::Gamepad { .. } => () }
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Axis2Binding {
    /// Four physical keys (for example WASD).
    Keys {
        /// Negative x.
        left: Key,
        /// Positive x.
        right: Key,
        /// Negative y.
        up: Key,
        /// Positive y.
        down: Key,
    },
    /// Gamepad stick with a radial deadzone in `0..1`.
    Gamepad {
        /// Which gamepads to read.
        pad: GamepadSelector,
        /// Stick to read.
        stick: GamepadStick,
        /// Deadzone in `0..1`.
        deadzone: f32,
    },
    /// Four gamepad buttons (for example the d-pad).
    Buttons {
        /// Which gamepads to read.
        pad: GamepadSelector,
        /// Negative x.
        left: GamepadButton,
        /// Positive x.
        right: GamepadButton,
        /// Negative y.
        up: GamepadButton,
        /// Positive y.
        down: GamepadButton,
    },
    /// A one-finger touch drag's movement this frame, in window pixels,
    /// times `scale` (y down). Not clamped: an amount per frame, like
    /// [`Input::mouse_delta`](crate::input::Input::mouse_delta), for
    /// turning a camera.
    /// ```
    /// use ponko::prelude::*;
    /// let look = Action::Axis2(vec![Axis2Binding::Drag { scale: 0.01 }]);
    /// ```
    Drag {
        /// What the movement is multiplied by.
        scale: f32,
    },
    /// The mouse's movement as a speed, so that one line of game code turns
    /// a camera with the mouse and with a stick: at `scale` 1 a mouse moved by
    /// 1000 units a second reads 1, like a stick pushed all the way. A hand
    /// is often faster than that, so it isn't clamped. Multiply by the
    /// frame's time, as for a stick. Y is positive down, and while a menu has
    /// taken the mouse of a game that captures it, it is zero.
    /// ```
    /// use ponko::prelude::*;
    /// let mut map = ActionMap::default();
    /// // Twice as fast, and up looks down.
    /// let mouse = Axis2Binding::Mouse { scale: 2.0, invert_x: false, invert_y: true };
    /// map.axis2("aim", (mouse, GamepadStick::Right));
    /// # fn aim(ctx: &mut Ctx, angles: &mut Vec2) {
    /// *angles += ctx.input.action_axis2("aim") * 3.0 * ctx.time.dt();
    /// # }
    /// ```
    Mouse {
        /// How fast: the player's sensitivity.
        scale: f32,
        /// Left is right.
        invert_x: bool,
        /// Up is down.
        invert_y: bool,
    },
}

/// The mouse's movement that reads like a stick pushed all the way, in its own
/// units a second ([`Axis2Binding::Mouse`]).
const MOUSE_FULL_SPEED: f32 = 1000.0;

/// The axis value a stick or trigger must reach to count as "pressed" in
/// [`Input::pressed_this_frame`](crate::input::Input::pressed_this_frame).
pub const PRESS_THRESHOLD: f32 = 0.5;

/// The deadzone of the [`AxisBinding`] that
/// [`Input::pressed_this_frame`](crate::input::Input::pressed_this_frame)
/// reports for a gamepad axis: under the [`PRESS_THRESHOLD`], so a bound axis
/// still reaches full range.
pub const DEFAULT_DEADZONE: f32 = 0.15;

/// One thing that went down this frame, as a binding an [`ActionMap`] accepts:
/// what [`Input::pressed_this_frame`](crate::input::Input::pressed_this_frame)
/// yields, for a rebinding screen to bind directly.
/// ```
/// use ponko::prelude::*;
/// let pressed = PressedInput::Button(ButtonBinding::Key(Key::Space));
/// assert_eq!(pressed.button(), Some(&ButtonBinding::Key(Key::Space)));
/// assert_eq!(pressed.axis(), None);
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum PressedInput {
    /// A key, mouse button or gamepad button: the source of an `Action::Button`.
    Button(ButtonBinding),
    /// A gamepad stick axis or trigger past the threshold: the source of an
    /// `Action::Axis`.
    Axis(AxisBinding),
}
impl PressedInput {
    /// The button binding, for a key, mouse button or gamepad button.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let pressed = PressedInput::Button(ButtonBinding::Key(Key::Space));
    /// assert_eq!(pressed.button(), Some(&ButtonBinding::Key(Key::Space)));
    /// ```
    pub fn button(&self) -> Option<&ButtonBinding> {
        match self {
            PressedInput::Button(b) => Some(b),
            _ => None,
        }
    }
    /// The axis binding, for a stick or trigger.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let pressed = PressedInput::Button(ButtonBinding::Key(Key::Space));
    /// assert!(pressed.axis().is_none()); // a key is not an axis
    /// ```
    pub fn axis(&self) -> Option<&AxisBinding> {
        match self {
            PressedInput::Axis(a) => Some(a),
            _ => None,
        }
    }
}

impl<T: Into<ButtonBinding>> From<T> for PressedInput {
    fn from(button: T) -> Self {
        Self::Button(button.into())
    }
}

/// An action's kind and sources. Buttons OR together; axes select the source
/// with greatest magnitude (first wins ties), avoiding doubled movement.
/// ```
/// use ponko::prelude::{Action, ButtonBinding, Key};
/// let jump = Action::Button(vec![ButtonBinding::Key(Key::Space)]);
/// ```
///
/// External matches must handle future variants:
/// ```compile_fail,E0004
/// use ponko::actions::Action;
/// fn exhaustive(value: Action) {
///     match value { Action::Button(_) => (), Action::Axis(_) => (), Action::Axis2(_) => () }
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Action {
    /// Digital sources.
    Button(Vec<ButtonBinding>),
    /// Scalar sources.
    Axis(Vec<AxisBinding>),
    /// Vector sources.
    Axis2(Vec<Axis2Binding>),
}
impl Action {
    /// A button action from anything that is one: a key, a mouse button, a
    /// gamepad button (on any controller), a gesture, or several in a tuple.
    /// [`ActionMap::button`] binds one to a name.
    /// ```
    /// # use ponko::prelude::*;
    /// let jump = Action::button((Key::Space, Key::W, GamepadButton::South));
    /// assert_eq!(jump.buttons().len(), 3);
    /// ```
    pub fn button(sources: impl Bindings<ButtonBinding>) -> Action {
        Action::Button(collect(sources))
    }
    /// A scalar action, from -1 to 1: `[negative, positive]` pairs of keys or
    /// gamepad buttons and gamepad axes, or several in a tuple.
    /// [`ActionMap::axis`] binds one to a name.
    /// ```
    /// # use ponko::prelude::*;
    /// let steer = Action::axis(([Key::A, Key::D], GamepadAxis::LeftStickX));
    /// assert_eq!(steer.axes().len(), 2);
    /// ```
    pub fn axis(sources: impl Bindings<AxisBinding>) -> Action {
        Action::Axis(collect(sources))
    }
    /// A vector action: `[left, right, up, down]` keys or gamepad buttons and
    /// gamepad sticks, or several in a tuple. [`ActionMap::axis2`] binds one to
    /// a name.
    /// ```
    /// # use ponko::prelude::*;
    /// let look = Action::axis2((GamepadStick::Right, [Key::J, Key::L, Key::I, Key::K]));
    /// assert_eq!(look.axes2().len(), 2);
    /// ```
    pub fn axis2(sources: impl Bindings<Axis2Binding>) -> Action {
        Action::Axis2(collect(sources))
    }
    /// The vector action nearly every game walks with: WASD, the arrow keys,
    /// the left stick and the d-pad of any controller.
    /// ```
    /// # use ponko::prelude::*;
    /// assert_eq!(Action::move2d().axes2().len(), 4);
    /// ```
    pub fn move2d() -> Action {
        Action::axis2((
            [Key::A, Key::D, Key::W, Key::S],
            [Key::Left, Key::Right, Key::Up, Key::Down],
            GamepadStick::Left,
            [
                GamepadButton::DPadLeft,
                GamepadButton::DPadRight,
                GamepadButton::DPadUp,
                GamepadButton::DPadDown,
            ],
        ))
    }
    /// The sources of a button action; empty for an axis.
    /// ```
    /// # use ponko::prelude::*;
    /// let jump = Action::Button(vec![ButtonBinding::Key(Key::Space)]);
    /// assert_eq!(jump.buttons(), [ButtonBinding::Key(Key::Space)]);
    /// assert!(jump.axes().is_empty());
    /// ```
    pub fn buttons(&self) -> &[ButtonBinding] {
        match self {
            Action::Button(b) => b,
            _ => &[],
        }
    }
    /// The same action with every gamepad binding reading `pad`: a slot's
    /// [`Gamepad`], or a [`GamepadSelector`]. Write the bindings once, then
    /// install a copy per player. A rebinding screen for one player puts
    /// [`GamepadSelector::Any`] in what
    /// [`Input::pressed_this_frame`](crate::input::Input::pressed_this_frame)
    /// reports. Keyboard and mouse bindings stay as they are.
    /// ```
    /// # use ponko::prelude::*;
    /// let jump = Action::button(GamepadButton::South);
    /// let p2 = GamepadSelector::Player(1);
    /// assert_eq!(jump.for_pad(p2).buttons(), [ButtonBinding::Gamepad { pad: p2, button: GamepadButton::South }]);
    /// ```
    #[must_use]
    pub fn for_pad(&self, pad: impl Into<GamepadSelector>) -> Action {
        let pad = pad.into();
        let mut out = self.clone();
        match &mut out {
            Action::Button(bindings) => {
                for b in bindings {
                    if let ButtonBinding::Gamepad { pad: p, .. } = b {
                        *p = pad;
                    }
                }
            }
            Action::Axis(bindings) => {
                for b in bindings {
                    if let AxisBinding::Gamepad { pad: p, .. } | AxisBinding::Buttons { pad: p, .. } = b {
                        *p = pad;
                    }
                }
            }
            Action::Axis2(bindings) => {
                for b in bindings {
                    if let Axis2Binding::Gamepad { pad: p, .. } | Axis2Binding::Buttons { pad: p, .. } = b {
                        *p = pad;
                    }
                }
            }
        }
        out
    }
    /// The sources of a scalar axis action; empty for the other kinds.
    /// ```
    /// # use ponko::prelude::*;
    /// let steer = Action::Axis(vec![AxisBinding::Keys { negative: Key::A, positive: Key::D }]);
    /// assert_eq!(steer.axes().len(), 1);
    /// ```
    pub fn axes(&self) -> &[AxisBinding] {
        match self {
            Action::Axis(a) => a,
            _ => &[],
        }
    }
    /// The sources of a vector axis action; empty for the other kinds.
    /// ```
    /// # use ponko::prelude::*;
    /// let walk = Action::Axis2(vec![Axis2Binding::Keys { left: Key::A, right: Key::D, up: Key::W, down: Key::S }]);
    /// assert_eq!(walk.axes2().len(), 1);
    /// ```
    pub fn axes2(&self) -> &[Axis2Binding] {
        match self {
            Action::Axis2(a) => a,
            _ => &[],
        }
    }
}

impl From<Key> for ButtonBinding {
    fn from(key: Key) -> Self {
        Self::Key(key)
    }
}
impl From<MouseButton> for ButtonBinding {
    fn from(button: MouseButton) -> Self {
        Self::Mouse(button)
    }
}
/// The button on any controller.
impl From<GamepadButton> for ButtonBinding {
    fn from(button: GamepadButton) -> Self {
        Self::Gamepad {
            pad: GamepadSelector::Any,
            button,
        }
    }
}
impl From<Gesture> for ButtonBinding {
    fn from(gesture: Gesture) -> Self {
        Self::Gesture(gesture)
    }
}
impl From<WheelStep> for ButtonBinding {
    fn from(step: WheelStep) -> Self {
        Self::Wheel(step)
    }
}
impl From<WheelAxis> for AxisBinding {
    fn from(axis: WheelAxis) -> Self {
        Self::Wheel { axis, scale: 1.0 }
    }
}
impl From<MouseMotion> for Axis2Binding {
    fn from(_: MouseMotion) -> Self {
        Self::Mouse {
            scale: 1.0,
            invert_x: false,
            invert_y: false,
        }
    }
}
/// `[negative, positive]`.
impl From<[Key; 2]> for AxisBinding {
    fn from([negative, positive]: [Key; 2]) -> Self {
        Self::Keys { negative, positive }
    }
}
/// `[negative, positive]`, on any controller.
impl From<[GamepadButton; 2]> for AxisBinding {
    fn from([negative, positive]: [GamepadButton; 2]) -> Self {
        Self::Buttons {
            pad: GamepadSelector::Any,
            negative,
            positive,
        }
    }
}
/// The axis of any controller, with the [`DEFAULT_DEADZONE`].
impl From<GamepadAxis> for AxisBinding {
    fn from(axis: GamepadAxis) -> Self {
        Self::Gamepad {
            pad: GamepadSelector::Any,
            axis,
            deadzone: DEFAULT_DEADZONE,
        }
    }
}
/// `[left, right, up, down]`.
impl From<[Key; 4]> for Axis2Binding {
    fn from([left, right, up, down]: [Key; 4]) -> Self {
        Self::Keys { left, right, up, down }
    }
}
/// `[left, right, up, down]`, on any controller.
impl From<[GamepadButton; 4]> for Axis2Binding {
    fn from([left, right, up, down]: [GamepadButton; 4]) -> Self {
        Self::Buttons {
            pad: GamepadSelector::Any,
            left,
            right,
            up,
            down,
        }
    }
}
/// The stick of any controller, with the [`DEFAULT_DEADZONE`].
impl From<GamepadStick> for Axis2Binding {
    fn from(stick: GamepadStick) -> Self {
        Self::Gamepad {
            pad: GamepadSelector::Any,
            stick,
            deadzone: DEFAULT_DEADZONE,
        }
    }
}

/// What [`ActionMap::button`], [`axis`](ActionMap::axis) and
/// [`axis2`](ActionMap::axis2) bind: one source, or several in a tuple (up to
/// eight, and tuples nest), a `Vec` or an `Option`. `()` is none.
///
/// | For | A source is |
/// |---|---|
/// | `button` | [`Key`], [`MouseButton`], [`WheelStep`], [`GamepadButton`], [`Gesture`], [`ButtonBinding`] |
/// | `axis` | `[Key; 2]` or `[GamepadButton; 2]` (negative, positive), [`GamepadAxis`], [`WheelAxis`], [`AxisBinding`] |
/// | `axis2` | `[Key; 4]` or `[GamepadButton; 4]` (left, right, up, down), [`GamepadStick`], [`MouseMotion`], [`Axis2Binding`] |
///
/// Gamepad sources read any controller with the [`DEFAULT_DEADZONE`]. Write the
/// binding itself for a certain pad or dead zone, or [`Action::for_pad`].
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a source of a `{B}`",
    note = "`button` takes keys, mouse buttons, wheel steps, gamepad buttons and gestures; `axis` takes `[negative, \
            positive]` keys, gamepad axes and the wheel; `axis2` takes `[left, right, up, down]` keys, gamepad sticks \
            and `MouseMotion`",
    note = "several sources go in a tuple: `(Key::Space, GamepadButton::South)`"
)]
pub trait Bindings<B> {
    #[doc(hidden)]
    fn add_to(self, list: &mut Vec<B>);
}
fn collect<B>(sources: impl Bindings<B>) -> Vec<B> {
    let mut list = Vec::new();
    sources.add_to(&mut list);
    list
}
macro_rules! single_bindings {
    ($($binding:ty: $($source:ty),+;)+) => {$($(
        impl Bindings<$binding> for $source {
            fn add_to(self, list: &mut Vec<$binding>) {
                list.push(self.into());
            }
        }
    )+)+};
}
single_bindings! {
    ButtonBinding: ButtonBinding, Key, MouseButton, WheelStep, GamepadButton, Gesture;
    AxisBinding: AxisBinding, [Key; 2], [GamepadButton; 2], GamepadAxis, WheelAxis;
    Axis2Binding: Axis2Binding, [Key; 4], [GamepadButton; 4], GamepadStick, MouseMotion;
}
impl<B, S: Bindings<B>> Bindings<B> for Vec<S> {
    fn add_to(self, list: &mut Vec<B>) {
        self.into_iter().for_each(|s| s.add_to(list));
    }
}
impl<B, S: Bindings<B>> Bindings<B> for Option<S> {
    fn add_to(self, list: &mut Vec<B>) {
        self.into_iter().for_each(|s| s.add_to(list));
    }
}
macro_rules! tuple_bindings {
    ($($name:ident)+) => {
        impl<B, $($name: Bindings<B>),+> Bindings<B> for ($($name,)+) {
            #[allow(non_snake_case)]
            fn add_to(self, list: &mut Vec<B>) {
                let ($($name,)+) = self;
                $($name.add_to(list);)+
            }
        }
    };
}
/// `()`: nothing, an action without a key.
impl<B> Bindings<B> for () {
    fn add_to(self, _: &mut Vec<B>) {}
}
tuple_bindings!(S1);
tuple_bindings!(S1 S2);
tuple_bindings!(S1 S2 S3);
tuple_bindings!(S1 S2 S3 S4);
tuple_bindings!(S1 S2 S3 S4 S5);
tuple_bindings!(S1 S2 S3 S4 S5 S6);
tuple_bindings!(S1 S2 S3 S4 S5 S6 S7);
tuple_bindings!(S1 S2 S3 S4 S5 S6 S7 S8);

/// An action resolved once, so a query is an array index instead of a string
/// lookup. Get one from [`Input::action_id`](crate::input::Input::action_id) (or
/// [`actions!`](crate::actions!) for a set), keep it, and pass it where the
/// `&str` forms take a name.
///
/// An id stays valid when bindings are replaced with
/// [`Input::set_actions`](crate::input::Input::set_actions) (rebinding, loading a file):
/// the name keeps its slot. [`ActionId::NONE`] is what resolving an unknown
/// name gives; it reads false/zero. An id belongs to the context it came from.
/// ```
/// # use ponko::prelude::*;
/// Game::new("ids", 1, 1).run_headless_with(0, |ctx| {
///     let mut map = ActionMap::default();
///     map.set("jump", Action::Button(vec![ButtonBinding::Key(Key::Space)]));
///     ctx.input.set_actions(map);
///     let jump = ctx.input.action_id("jump");
///     ctx.input.feed(ponko::actions::InputEvent::Key(Key::Space, true));
///     assert!(ctx.input.action_down(jump));
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ActionId(u32);
impl ActionId {
    /// The id of no action: reads false/zero. Resolving an unknown name
    /// returns it (after logging an error).
    pub const NONE: ActionId = ActionId(u32::MAX);
    /// Whether this is [`NONE`](Self::NONE).
    ///
    /// ```
    /// use ponko::actions::ActionId;
    /// use ponko::prelude::*;
    /// let map = ActionMap::default();
    /// assert!(ActionId::NONE.is_none());
    /// assert!(ActionId::default().is_none());
    /// assert!(map.resolve("jump").is_err());
    /// ```
    pub fn is_none(self) -> bool {
        self == Self::NONE
    }
    /// The id as a number, for the C ABI. Not a stable format.
    #[doc(hidden)]
    pub fn to_bits(self) -> u32 {
        self.0
    }
    /// An id from [`to_bits`](Self::to_bits). A number that names no action
    /// of the context reads false/zero, like [`NONE`](Self::NONE).
    #[doc(hidden)]
    pub fn from_bits(bits: u32) -> Self {
        Self(bits)
    }
}
impl Default for ActionId {
    fn default() -> Self {
        Self::NONE
    }
}

/// Resolving a name that no installed action has. Its message names the
/// known actions, which is usually enough to spot the typo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownAction {
    name: String,
    known: Vec<String>,
}
impl UnknownAction {
    /// The name that was asked for.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let err = ActionMap::default().resolve("jmup").unwrap_err();
    /// assert_eq!(err.name(), "jmup");
    /// ```
    pub fn name(&self) -> &str {
        &self.name
    }
}
impl std::fmt::Display for UnknownAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "unknown action {:?}", self.name)?;
        if self.known.is_empty() {
            write!(f, " (no actions are installed; see Input::set_actions)")
        } else {
            write!(f, " (known: {})", self.known.join(", "))
        }
    }
}
impl std::error::Error for UnknownAction {}

/// Something that names an action in a query: an [`ActionId`] (resolved once,
/// the fast form) or a name (`&str`, `&String`, `&Arc<str>`, ...: a lookup
/// per call). Implemented for both so `ctx.input.action_down("jump")` and
/// `ctx.input.action_down(jump)` work.
pub trait ActionRef: sealed::Sealed + Copy {
    #[doc(hidden)]
    fn slot(self, map: &ActionMap) -> Option<usize>;
    /// Whether this names the action `name` whose state slot is `slot`
    /// (`None` before the map has it), for things kept by action name, such
    /// as on-screen controls.
    #[doc(hidden)]
    fn names(self, map: &ActionMap, name: &str, slot: Option<u32>) -> bool;
}
mod sealed {
    pub trait Sealed {}
    impl Sealed for super::ActionId {}
    impl<T: AsRef<str> + ?Sized> Sealed for &T {}
}
impl ActionRef for ActionId {
    #[inline]
    fn slot(self, map: &ActionMap) -> Option<usize> {
        let i = self.0 as usize;
        (i < map.states.len()).then_some(i)
    }
    #[inline]
    fn names(self, map: &ActionMap, name: &str, slot: Option<u32>) -> bool {
        !self.is_none() && slot.or_else(|| map.slots.get(name).copied()) == Some(self.0)
    }
}
impl<T: AsRef<str> + ?Sized> ActionRef for &T {
    #[inline]
    fn slot(self, map: &ActionMap) -> Option<usize> {
        map.slots.get(self.as_ref()).map(|&i| i as usize)
    }
    #[inline]
    fn names(self, _: &ActionMap, name: &str, _: Option<u32>) -> bool {
        self.as_ref() == name
    }
}

/// Declares a set of actions once: a `Copy` struct with one [`ActionId`] per
/// field, resolved in one call, and the names as a constant. No proc macro,
/// and a mistyped field is a compile error instead of a silent `false`.
/// ```
/// # use ponko::prelude::*;
/// actions! {
///     /// The game's actions.
///     pub struct Act { jump = "jump", steer = "steer" }
/// }
/// Game::new("act", 1, 1).run_headless_with(0, |ctx| {
///     let mut map = ActionMap::default();
///     for name in Act::NAMES {
///         map.set(*name, Action::Button(vec![]));
///     }
///     ctx.input.set_actions(map);
///     let act = Act::resolve(ctx);
///     assert!(!ctx.input.action_down(act.jump));
/// });
/// ```
#[doc(hidden)]
#[macro_export]
macro_rules! actions {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident { $($field:ident = $text:literal),+ $(,)? }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy)]
        $vis struct $name {
            $(
                #[doc = concat!("The action `", $text, "`.")]
                $vis $field: $crate::actions::ActionId,
            )+
        }
        impl $name {
            /// The action names, in declaration order.
            $vis const NAMES: &'static [&'static str] = &[$($text),+];
            /// Resolves every action once; each unknown name logs an error
            /// and reads false/zero.
            $vis fn resolve(ctx: &$crate::prelude::Ctx) -> Self {
                Self { $($field: ctx.input.action_id($text)),+ }
            }
        }
    };
}

#[derive(Debug, Clone, Default)]
struct State {
    button: Button,
    axis: f32,
    axis2: Vec2,
    /// `axis2` from everything but the mouse.
    without_mouse: Vec2,
    /// For an action that a press starts and the next one stops: whether its
    /// sources are held.
    sources: Option<bool>,
}

/// Serializable bindings, ordered by name. Runtime state is never serialized.
/// Equality compares bindings only, ignoring runtime edges and context-local ids.
/// Unknown names and queries of the wrong kind return false/zero; resolve a
/// name once with [`ActionMap::resolve`] or `Input::action_id` to learn of a typo.
///
/// The bindings read back with [`get`](Self::get) and [`iter`](Self::iter),
/// so a rebinding screen can show `ctx.input.actions()` instead of keeping
/// its own copy; [`Input::set_action`](crate::input::Input::set_action) changes one
/// installed action in place.
/// ```
/// use ponko::prelude::*;
/// let mut map = ActionMap::default();
/// map.button("jump", (Key::Space, GamepadButton::South));
/// map.axis("steer", ([Key::A, Key::D], GamepadAxis::LeftStickX));
/// map.move2d("move"); // WASD, arrows, left stick and d-pad
/// let json = map.to_json().unwrap();
/// let restored = ActionMap::from_json(&json).unwrap();
/// assert_eq!(restored, map);
/// assert!(restored.get("jump").is_some());
/// ```
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ActionMap {
    bindings: BTreeMap<String, Action>,
    /// What single players bound otherwise ([`for_player`](Self::for_player)).
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "known_players"
    )]
    players: BTreeMap<usize, BTreeMap<String, Action>>,
    /// Which belong together ([`group`](Self::group)).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    groups: Vec<ActionGroup>,
    // Runtime state lives in `states`, one slot per name ever installed (an
    // `ActionId` is the slot). `order` is the slot of each binding, in
    // `bindings` order, so refreshing needs no name lookups.
    #[serde(skip)]
    slots: BTreeMap<String, u32>,
    #[serde(skip)]
    states: Vec<State>,
    #[serde(skip)]
    order: Vec<u32>,
    /// Each player's own state of every action, by slot; empty until they
    /// hold a device.
    #[serde(skip)]
    own: [Vec<State>; MAX_PLAYERS],
    /// An action is bound to the wheel or the mouse's movement.
    #[serde(skip)]
    reads_movement: bool,
    /// The actions that a press starts and the next one stops.
    #[serde(skip)]
    press_once: BTreeSet<String>,
    /// One is bound to how long a button is held.
    #[serde(skip)]
    reads_time: bool,
}

/// A saved map's players, without numbers no player can have.
fn known_players<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<usize, BTreeMap<String, Action>>, D::Error> {
    let mut players = BTreeMap::<usize, BTreeMap<String, Action>>::deserialize(d)?;
    players.retain(|&player, _| player < MAX_PLAYERS);
    Ok(players)
}
// Compare persistent configuration, not cached edges or context-local ids.
impl PartialEq for ActionMap {
    fn eq(&self, other: &Self) -> bool {
        self.bindings == other.bindings && self.players == other.players && self.groups == other.groups
    }
}
impl ActionMap {
    /// Binds a button action: it is down while any of its sources is. A
    /// source is a key, a mouse button, a gamepad button (on any controller)
    /// or a gesture; several go in a tuple.
    /// ```
    /// # use ponko::prelude::*;
    /// let mut map = ActionMap::default();
    /// map.button("jump", (Key::Space, Key::W, GamepadButton::South));
    /// map.button("fire", MouseButton::Left);
    /// ```
    pub fn button(&mut self, name: impl Into<String>, sources: impl Bindings<ButtonBinding>) {
        self.set(name, Action::button(sources));
    }
    /// Binds a scalar action, from -1 to 1. A source is a `[negative, positive]`
    /// pair of keys or gamepad buttons, or a gamepad axis; several go in a tuple.
    /// ```
    /// # use ponko::prelude::*;
    /// let mut map = ActionMap::default();
    /// map.axis("walk", ([Key::Left, Key::Right], [Key::A, Key::D], GamepadAxis::LeftStickX));
    /// map.axis("throttle", GamepadAxis::RightTrigger);
    /// ```
    pub fn axis(&mut self, name: impl Into<String>, sources: impl Bindings<AxisBinding>) {
        self.set(name, Action::axis(sources));
    }
    /// Binds a vector action. A source is `[left, right, up, down]` keys or
    /// gamepad buttons, or a gamepad stick; several go in a tuple. For walking,
    /// [`move2d`](Self::move2d) has them all.
    /// ```
    /// # use ponko::prelude::*;
    /// let mut map = ActionMap::default();
    /// map.axis2("look", ([Key::J, Key::L, Key::I, Key::K], GamepadStick::Right));
    /// ```
    pub fn axis2(&mut self, name: impl Into<String>, sources: impl Bindings<Axis2Binding>) {
        self.set(name, Action::axis2(sources));
    }
    /// Binds the vector action nearly every game walks with: WASD, the arrow
    /// keys, the left stick and the d-pad of any controller. Read it with
    /// [`Input::action_axis2`](crate::input::Input::action_axis2) (y is down).
    /// ```
    /// # use ponko::prelude::*;
    /// let mut map = ActionMap::default();
    /// map.move2d("move");
    /// ```
    pub fn move2d(&mut self, name: impl Into<String>) {
        self.set(name, Action::move2d());
    }
    /// Add or replace an action. Installation on a context starts with no edges.
    /// ```
    /// # use ponko::prelude::*;
    /// let mut map = ActionMap::default();
    /// map.set("jump", Action::Button(vec![]));
    /// ```
    pub fn set(&mut self, name: impl Into<String>, action: Action) {
        let name = name.into();
        self.bindings.insert(name.clone(), action);
        self.sync();
        let slot = self.slots[&name] as usize;
        self.forget(slot);
    }
    /// Starts one action's state again, for everybody.
    fn forget(&mut self, slot: usize) {
        for states in std::iter::once(&mut self.states).chain(&mut self.own) {
            if let Some(state) = states.get_mut(slot) {
                *state = State::default();
            }
        }
    }
    /// The bindings of one player (from 0) on a shared screen, to change
    /// some of them for that player only. Without this every player has the
    /// same, each on [their own device](crate::input::Input::assign_player).
    /// They are saved with the rest.
    /// ```
    /// # use ponko::prelude::*;
    /// let mut map = ActionMap::default();
    /// map.button("jump", (Key::Space, GamepadButton::South));
    /// map.for_player(1).button("jump", GamepadButton::East);
    /// ```
    pub fn for_player(&mut self, player: usize) -> PlayerActions<'_> {
        PlayerActions { map: self, player }
    }
    /// What `name` is bound to for one player: their own bindings, or
    /// everybody's.
    /// ```
    /// # use ponko::prelude::*;
    /// let mut map = ActionMap::default();
    /// map.button("jump", Key::Space);
    /// assert!(map.player_action(3, "jump").is_some());
    /// ```
    pub fn player_action(&self, player: usize, name: &str) -> Option<&Action> {
        let own = self.players.get(&player).and_then(|own| own.get(name));
        own.or_else(|| self.get(name))
    }
    /// Remove a binding.
    /// ```
    /// # use ponko::prelude::*;
    /// let mut map = ActionMap::default();
    /// map.remove("jump");
    /// ```
    pub fn remove(&mut self, name: &str) {
        self.bindings.remove(name);
        self.players.retain(|_, own| {
            own.remove(name);
            !own.is_empty()
        });
        for group in &mut self.groups {
            group.actions.retain(|action| action != name);
        }
        self.groups.retain(|group| !group.actions.is_empty());
        if let Some(&slot) = self.slots.get(name) {
            self.forget(slot as usize);
        }
        self.sync();
    }
    /// The bindings of one action, or `None` for an unknown name.
    /// ```
    /// # use ponko::prelude::*;
    /// let mut map = ActionMap::default();
    /// map.set("jump", Action::Button(vec![ButtonBinding::Key(Key::Space)]));
    /// assert_eq!(map.get("jump").unwrap().buttons(), [ButtonBinding::Key(Key::Space)]);
    /// assert!(map.get("fire").is_none());
    /// ```
    pub fn get(&self, name: &str) -> Option<&Action> {
        self.bindings.get(name)
    }
    /// Every action and its bindings, ordered by name (the order the JSON
    /// file stores them in, whatever order they were set in).
    /// ```
    /// # use ponko::prelude::*;
    /// let mut map = ActionMap::default();
    /// map.set("jump", Action::Button(vec![]));
    /// map.set("fire", Action::Button(vec![]));
    /// let names: Vec<&str> = map.iter().map(|(name, _)| name).collect();
    /// assert_eq!(names, ["fire", "jump"]);
    /// ```
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &Action)> + '_ {
        self.bindings.iter().map(|(name, action)| (name.as_str(), action))
    }
    /// The number of actions.
    /// ```
    /// # use ponko::prelude::*;
    /// assert_eq!(ActionMap::default().len(), 0);
    /// ```
    pub fn len(&self) -> usize {
        self.bindings.len()
    }
    /// Whether the map has no actions.
    /// ```
    /// # use ponko::prelude::*;
    /// assert!(ActionMap::default().is_empty());
    /// ```
    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }
    /// The state slot of an action the map has.
    pub(crate) fn slot_of(&self, name: &str) -> Option<u32> {
        self.bindings
            .contains_key(name)
            .then(|| self.slots.get(name).copied())
            .flatten()
    }
    /// Resolves an action name once, for the id-based queries. An unknown
    /// name is an error that lists the known actions.
    ///
    /// # Errors
    /// [`UnknownAction`] if `name` is not bound in this map.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let mut map = ActionMap::default();
    /// map.set("jump", Action::Button(vec![]));
    /// assert!(map.resolve("jump").is_ok());
    /// assert!(map.resolve("jmup").is_err());
    /// ```
    pub fn resolve(&self, name: &str) -> Result<ActionId, UnknownAction> {
        match self.slots.get(name) {
            Some(&slot) if self.bindings.contains_key(name) => Ok(ActionId(slot)),
            _ => Err(UnknownAction {
                name: name.to_string(),
                known: self.bindings.keys().cloned().collect(),
            }),
        }
    }
    /// Gives every binding a state slot (new names get the next free one)
    /// and rebuilds the per-binding slot order.
    fn sync(&mut self) {
        for name in self.bindings.keys() {
            if !self.slots.contains_key(name) {
                self.slots.insert(name.clone(), self.states.len() as u32);
                self.states.push(State::default());
            }
        }
        self.order = self.bindings.keys().map(|n| self.slots[n]).collect();
        self.find_movement();
    }
    /// Save bindings to JSON. Use `std::fs::write` to persist them.
    ///
    /// # Errors
    /// [`ErrorKind::Json`](crate::error::ErrorKind::Json) with encoding context.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let json = ActionMap::default().to_json().unwrap();
    /// ```
    pub fn to_json(&self) -> Result<String, crate::error::Error> {
        serde_json::to_string_pretty(self).map_err(|e| crate::error::Error::from(e).context("encoding action map"))
    }
    /// Load bindings from JSON. A malformed document returns
    /// [`ErrorKind::Json`](crate::error::ErrorKind::Json), preserving the decoder
    /// message (including line and column) with action-map context.
    ///
    /// # Errors
    /// [`ErrorKind::Json`](crate::error::ErrorKind::Json) if `json` is not a
    /// valid action map.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let map = ActionMap::from_json(r#"{"bindings":{}}"#).unwrap();
    /// ```
    pub fn from_json(json: &str) -> Result<Self, crate::error::Error> {
        serde_json::from_str(json).map_err(|e| crate::error::Error::from(e).context("decoding action map"))
    }
    /// Installs over `old`: names that had a slot keep it (so ids resolved
    /// earlier stay valid), new names get the next ones; all state restarts.
    pub(crate) fn prepare_after(&mut self, old: &ActionMap) {
        self.slots = old.slots.clone();
        self.states = vec![State::default(); old.states.len()];
        self.own = Default::default();
        self.press_once = old.press_once.clone();
        self.sync();
    }
    /// The bindings of the action in state slot `slot` (an `ActionId`), for
    /// everybody or for one player.
    pub(crate) fn binding_at(&self, slot: usize, player: Option<usize>) -> Option<&Action> {
        let i = self.order.iter().position(|&o| o as usize == slot)?;
        let (name, action) = self.bindings.iter().nth(i)?;
        let own = player.and_then(|p| self.players.get(&p)?.get(name));
        Some(own.unwrap_or(action))
    }
    /// Which actions a press starts and the next one stops. Whether that is new.
    pub(crate) fn set_press_once(&mut self, actions: &BTreeSet<String>) -> bool {
        let new = self.press_once != *actions;
        if new {
            self.press_once = actions.clone();
        }
        new
    }
    /// Clears one action's edges, so changing its bindings fires none.
    pub(crate) fn clear_edges(&mut self, name: &str) {
        if let Some(&slot) = self.slots.get(name) {
            for states in std::iter::once(&mut self.states).chain(&mut self.own) {
                if let Some(state) = states.get_mut(slot as usize) {
                    state.button.clear_edges();
                }
            }
        }
    }
    /// Everybody's states and each player's.
    fn all_states(&mut self) -> impl Iterator<Item = &mut State> {
        self.states.iter_mut().chain(self.own.iter_mut().flatten())
    }
    /// Frame systems have seen the edges.
    pub(crate) fn end_frame(&mut self) {
        for s in self.all_states() {
            s.button.end_frame();
        }
    }
    /// Simulation systems have seen the edges.
    pub(crate) fn end_tick(&mut self) {
        for s in self.all_states() {
            s.button.end_tick();
        }
    }
    /// The simulation is paused ([`Button::paused`]).
    pub(crate) fn paused(&mut self) {
        for s in self.all_states() {
            s.button.paused();
        }
    }
    /// The UI used a press or release of the buttons `used` names, on the
    /// device of one player or on any.
    pub(crate) fn taken(&mut self, players: &Players, used: impl Fn(&ButtonBinding, Option<InputDevice>) -> bool) {
        for ((name, action), &slot) in self.bindings.iter().zip(&self.order) {
            let own = |player: usize| self.players.get(&player).and_then(|own| own.get(name));
            let uses = |action: &Action, device| action.buttons().iter().any(|b| used(b.pressed(), device));
            if uses(action, None) || (0..MAX_PLAYERS).any(|p| own(p).is_some_and(|a| uses(a, players[p]))) {
                self.states[slot as usize].taken();
            }
            for (player, states) in self.own.iter_mut().enumerate() {
                if let Some(state) = states.get_mut(slot as usize)
                    && uses(own(player).unwrap_or(action), players[player])
                {
                    state.taken();
                }
            }
        }
    }
    /// The states `player` reads: everybody's for `None`.
    #[inline]
    fn states_of(&self, player: Option<usize>) -> &[State] {
        match player {
            None => &self.states,
            Some(player) => self.own.get(player).map_or(&[], |states| states),
        }
    }
    #[inline]
    fn state(&self, action: impl ActionRef, player: Option<usize>) -> Option<&State> {
        self.states_of(player).get(action.slot(self)?)
    }
    #[inline]
    pub(crate) fn down(&self, action: impl ActionRef, player: Option<usize>, reader: Reader) -> bool {
        self.state(action, player).is_some_and(|s| s.button.down_for(reader))
    }
    #[inline]
    pub(crate) fn pressed(&self, action: impl ActionRef, player: Option<usize>, reader: Reader) -> bool {
        self.state(action, player)
            .is_some_and(|s| s.button.edge(reader).pressed)
    }
    #[inline]
    pub(crate) fn released(&self, action: impl ActionRef, player: Option<usize>, reader: Reader) -> bool {
        self.state(action, player)
            .is_some_and(|s| s.button.edge(reader).released)
    }
    #[inline]
    pub(crate) fn axis_value(&self, action: impl ActionRef, player: Option<usize>) -> f32 {
        self.state(action, player).map_or(0.0, |s| s.axis)
    }
    #[inline]
    pub(crate) fn axis2_value(&self, action: impl ActionRef, player: Option<usize>) -> Vec2 {
        self.state(action, player).map_or(Vec2::ZERO, |s| s.axis2)
    }
    /// [`axis2_value`](Self::axis2_value) of everything but the mouse.
    pub(crate) fn axis2_without_mouse(&self, action: impl ActionRef, player: Option<usize>) -> Vec2 {
        self.state(action, player).map_or(Vec2::ZERO, |s| s.without_mouse)
    }
    /// What `player` has bound to `name`, or everybody.
    fn bound(&self, name: &str, player: Option<usize>) -> Option<&Action> {
        let own = player.and_then(|p| self.players.get(&p)?.get(name));
        own.or_else(|| self.bindings.get(name))
    }
    /// How `name` turns the mouse's movement, if the mouse is one of its sources.
    pub(crate) fn mouse_factor(&self, name: &str, player: Option<usize>) -> Option<Vec2> {
        let bindings = self.bound(name, player)?.axes2();
        bindings.iter().find_map(mouse_factor)
    }
    /// Whether an action is bound to the wheel or the mouse's movement.
    pub(crate) fn reads_movement(&self) -> bool {
        self.reads_movement
    }
    /// Whether an action is bound to how long a button is held.
    pub(crate) fn reads_time(&self) -> bool {
        self.reads_time
    }
    fn find_movement(&mut self) {
        let own = self.players.values().flat_map(BTreeMap::values);
        let mut all = self.bindings.values().chain(own);
        let buttons = |action: &Action, is: fn(&ButtonBinding) -> bool| action.buttons().iter().any(|b| b.any(&is));
        self.reads_time = all
            .clone()
            .any(|action| buttons(action, |b| matches!(b, ButtonBinding::Hold { .. })));
        self.reads_movement = all.any(|action| {
            buttons(action, |b| matches!(b, ButtonBinding::Wheel(_)))
                || action.axes().iter().any(|a| matches!(a, AxisBinding::Wheel { .. }))
                || action.axes2().iter().any(|a| matches!(a, Axis2Binding::Mouse { .. }))
        });
    }
    /// Reads the devices: every action for everybody, and for each player
    /// that holds a device. With `new_players`, a device just changed hands:
    /// what is held on it is held, not pressed.
    pub(crate) fn refresh(&mut self, devices: &Devices<'_>, new_players: bool) {
        for ((name, action), &slot) in self.bindings.iter().zip(&self.order) {
            let mut reading = devices.read(action, slot, Who::Everybody);
            for (&player, own) in &self.players {
                if let (Some(action), Some(device)) = (own.get(name), devices.players[player]) {
                    reading = reading.or(devices.read(action, slot, Who::Player(player, device, true)));
                }
            }
            let once = !self.press_once.is_empty() && self.press_once.contains(name);
            self.states[slot as usize].read(reading, new_players, once);
        }
        for (player, states) in self.own.iter_mut().enumerate() {
            let device = devices.players[player];
            // Someone who left lets go of everything once.
            if device.is_none() && states.is_empty() {
                continue;
            }
            states.resize_with(self.states.len(), State::default);
            let own = self.players.get(&player);
            for ((name, action), &slot) in self.bindings.iter().zip(&self.order) {
                let reading = match device {
                    Some(device) => match own.and_then(|own| own.get(name)) {
                        Some(action) => devices.read(action, slot, Who::Player(player, device, true)),
                        None => devices.read(action, slot, Who::Player(player, device, false)),
                    },
                    None => Reading::nothing(action),
                };
                let once = !self.press_once.is_empty() && self.press_once.contains(name);
                states[slot as usize].read(reading, new_players, once);
            }
        }
    }
}

/// What the devices say now.
pub(crate) struct Devices<'a> {
    pub(crate) keys: &'a ButtonStates<{ Key::COUNT }>,
    pub(crate) mouse: &'a ButtonStates<{ MouseButton::COUNT }>,
    pub(crate) pads: &'a [PadState; MAX_GAMEPADS],
    pub(crate) touch: &'a TouchState,
    pub(crate) joysticks: &'a Joysticks,
    pub(crate) players: &'a Players,
    /// Whether the wheel made a step each way ([`WheelStep`]), for frames and
    /// for ticks.
    pub(crate) wheel: [[bool; 4]; 2],
    /// How many steps it turned: up and to the right.
    pub(crate) turned: Vec2,
    /// The mouse's movement in its own units a second.
    pub(crate) mouse_speed: Vec2,
    /// The time, in seconds, that [`ButtonStates`] count in.
    pub(crate) now: f64,
}

/// What a mouse binding multiplies the movement by.
fn mouse_factor(binding: &Axis2Binding) -> Option<Vec2> {
    let Axis2Binding::Mouse {
        scale,
        invert_x,
        invert_y,
    } = *binding
    else {
        return None;
    };
    let way = |inverted| if inverted { -finite(scale) } else { finite(scale) };
    Some(Vec2::new(way(invert_x), way(invert_y)))
}

/// Whose devices count for a reading.
#[derive(Debug, Clone, Copy)]
enum Who {
    Everybody,
    /// This player, who holds this device; `true` for a binding made for
    /// them alone, which may use any key of a shared keyboard.
    Player(usize, InputDevice, bool),
}

impl Who {
    fn key(self, key: Key) -> bool {
        match self {
            Who::Everybody | Who::Player(_, InputDevice::KeyboardMouse, _) => true,
            Who::Player(_, InputDevice::KeyboardHalf(half), own) => own || half.has(key),
            Who::Player(..) => false,
        }
    }

    fn mouse(self) -> bool {
        matches!(self, Who::Everybody | Who::Player(_, InputDevice::KeyboardMouse, _))
    }

    fn pad(self, pad: Gamepad) -> bool {
        match self {
            Who::Everybody => true,
            Who::Player(_, device, _) => device == InputDevice::Gamepad(pad),
        }
    }

    /// Fingers and joysticks belong to nobody's device: the first player has them.
    fn rest(self) -> bool {
        matches!(self, Who::Everybody | Who::Player(0, ..))
    }
}

/// What an action's sources say together.
#[derive(Debug, Clone, Copy)]
enum Reading {
    /// Held, and held for ticks.
    Button(bool, bool),
    Axis(f32),
    /// With the mouse, and without.
    Axis2(Vec2, Vec2),
}

impl Reading {
    fn nothing(action: &Action) -> Self {
        match action {
            Action::Button(_) => Self::Button(false, false),
            Action::Axis(_) => Self::Axis(0.0),
            Action::Axis2(_) => Self::Axis2(Vec2::ZERO, Vec2::ZERO),
        }
    }

    /// Both together, as two sources of one action.
    fn or(self, other: Self) -> Self {
        match (self, other) {
            (Self::Button(a, b), Self::Button(c, d)) => Self::Button(a || c, b || d),
            (Self::Axis(a), Self::Axis(b)) if b.abs() > a.abs() => other,
            (Self::Axis2(a, c), Self::Axis2(b, d)) => Self::Axis2(longer(a, b), longer(c, d)),
            _ => self,
        }
    }
}

/// The longer one; the first when they are as long.
fn longer(a: Vec2, b: Vec2) -> Vec2 {
    if b.length_squared() > a.length_squared() { b } else { a }
}

impl State {
    /// The UI used the press: one that started or stopped the action didn't.
    fn taken(&mut self) {
        if self.sources.is_some() {
            self.button.undo_since_tick();
        } else {
            self.button.taken();
        }
    }

    /// With `once`, a press starts the action and the next one stops it.
    fn read(&mut self, reading: Reading, new_players: bool, once: bool) {
        match reading {
            // What is held already, as the player chooses this, goes on.
            Reading::Button(_, in_ticks) if once => {
                let before = self.sources.replace(in_ticks).unwrap_or(in_ticks);
                if in_ticks && !before && !new_players {
                    self.button.set(!self.button.down());
                }
            }
            Reading::Button(down, in_ticks) => {
                self.sources = None;
                if down && new_players {
                    self.button.hold();
                } else {
                    self.button.set_both(down, in_ticks);
                }
            }
            Reading::Axis(v) => self.axis = v,
            Reading::Axis2(v, without_mouse) => {
                self.axis2 = v;
                self.without_mouse = without_mouse;
            }
        }
    }
}

impl Devices<'_> {
    /// The controllers `from` names, of those `who` has.
    fn pads(&self, from: GamepadSelector, who: Who) -> impl Iterator<Item = &PadState> {
        let numbered = self.pads.iter().zip(0..);
        numbered.filter_map(move |(s, slot)| {
            (who.pad(Gamepad(slot)) && from.matches(Gamepad(slot), self.players)).then_some(s)
        })
    }

    /// The joysticks `device` names, for everybody.
    fn matching(
        &self,
        device: JoystickSelector,
        who: Who,
    ) -> impl Iterator<Item = (&crate::input::joystick::JoystickState, &JoystickInfo)> {
        let connected = self.joysticks.connected();
        connected.filter(move |(_, info)| who.rest() && device.matches(info))
    }

    /// Whether one source of a button action is down.
    fn held(&self, binding: &ButtonBinding, who: Who, reader: Reader) -> bool {
        match binding {
            ButtonBinding::Key(k) => who.key(*k) && self.keys.down_for(*k as usize, reader),
            ButtonBinding::Mouse(b) => who.mouse() && self.mouse.down_for(*b as usize, reader),
            ButtonBinding::Gamepad { pad, button } => self
                .pads(*pad, who)
                .any(|s| s.buttons.down_for(*button as usize, reader)),
            ButtonBinding::Gesture(g) => who.rest() && self.touch.down(*g, reader),
            ButtonBinding::Joystick { device, button } => self
                .matching(*device, who)
                .any(|(state, _)| state.buttons.get(*button).is_some_and(|button| button.down())),
            ButtonBinding::JoystickHat { device, hat, direction } => self
                .matching(*device, who)
                .any(|(state, _)| state.hats.get(*hat).is_some_and(|&value| direction.matches(value))),
            ButtonBinding::Wheel(step) => {
                who.mouse() && self.wheel[usize::from(reader != Reader::Frame)][*step as usize]
            }
            ButtonBinding::Together { hold, press } => self.held(hold, who, reader) && self.held(press, who, reader),
            ButtonBinding::Hold { button, seconds } => {
                let long = |(since, _): (f64, f64)| self.now - since >= f64::from(*seconds);
                self.held(button, who, reader) && self.pressed_at(button, who).is_some_and(long)
            }
            ButtonBinding::DoubleTap(button) => {
                let quick = |(since, before): (f64, f64)| since - before <= f64::from(DOUBLE_TAP);
                self.held(button, who, reader) && self.pressed_at(button, who).is_some_and(quick)
            }
        }
    }

    /// When a source that is down was pressed, and when the time before.
    fn pressed_at(&self, binding: &ButtonBinding, who: Who) -> Option<(f64, f64)> {
        match binding {
            ButtonBinding::Key(k) => Some(self.keys.pressed_at(*k as usize)),
            ButtonBinding::Mouse(b) => Some(self.mouse.pressed_at(*b as usize)),
            ButtonBinding::Gamepad { pad, button } => {
                let on = self.pads(*pad, who).find(|s| s.buttons.down[*button as usize])?;
                Some(on.buttons.pressed_at(*button as usize))
            }
            ButtonBinding::Together { hold, press } => {
                let (hold, press) = (self.pressed_at(hold, who)?, self.pressed_at(press, who)?);
                Some((hold.0.max(press.0), f64::NEG_INFINITY))
            }
            _ => None,
        }
    }

    /// `action`, whose state slot is `slot`, on the devices `who` has.
    fn read(&self, action: &Action, slot: u32, who: Who) -> Reading {
        let key = |k: Key| f32::from(who.key(k) && self.keys.down[k as usize]);
        let pads = |from: GamepadSelector| self.pads(from, who);
        let pad_button = |from, b: GamepadButton| f32::from(pads(from).any(|s| s.buttons.down[b as usize]));
        let matching = |device: JoystickSelector| self.matching(device, who);
        let zones = || self.touch.zones_for(slot).filter(|_| who.rest());
        match action {
            Action::Button(bindings) => {
                let held = |reader| bindings.iter().any(|b| self.held(b, who, reader)) || zones().any(|z| z.held());
                let down = held(Reader::Frame);
                Reading::Button(down, down && held(Reader::Tick))
            }
            Action::Axis(bindings) => {
                let mut most = 0.0_f32;
                for b in bindings {
                    let v = match *b {
                        AxisBinding::Keys { negative, positive } => key(positive) - key(negative),
                        AxisBinding::Gamepad { pad, axis, deadzone } => pads(pad)
                            .map(|s| deadzone_value(s.axes[axis as usize], deadzone))
                            .fold(0.0_f32, |best, v| if v.abs() > best.abs() { v } else { best }),
                        AxisBinding::Buttons {
                            pad,
                            negative,
                            positive,
                        } => pad_button(pad, positive) - pad_button(pad, negative),
                        AxisBinding::Gesture { .. } if !who.rest() => 0.0,
                        AxisBinding::Gesture { axis, scale } => finite(self.touch.axis(axis) * scale),
                        AxisBinding::Wheel { .. } if !who.mouse() => 0.0,
                        AxisBinding::Wheel { axis, scale } => finite(
                            scale
                                * match axis {
                                    WheelAxis::Vertical => self.turned.y,
                                    WheelAxis::Horizontal => self.turned.x,
                                },
                        ),
                        AxisBinding::Joystick {
                            device,
                            axis,
                            range,
                            invert,
                            deadzone,
                            saturation,
                        } => matching(device)
                            .filter_map(|(state, info)| state.axes.get(axis).filter(|_| axis < info.axes))
                            .map(|&raw| joystick_axis_value(raw, range, invert, deadzone, saturation))
                            .fold(
                                0.0_f32,
                                |best, value| if value.abs() > best.abs() { value } else { best },
                            ),
                    };
                    if v.abs() > most.abs() {
                        most = v;
                    }
                }
                // An on-screen stick across, a button as 1.
                for zone in zones() {
                    let v = match zone.kind {
                        ZoneKind::Stick => zone.value.x,
                        ZoneKind::Button => f32::from(zone.held()),
                    };
                    if v.abs() > most.abs() {
                        most = v;
                    }
                }
                Reading::Axis(most)
            }
            Action::Axis2(bindings) => {
                let (mut most, mut mouse) = (Vec2::ZERO, Vec2::ZERO);
                for b in bindings {
                    let v = match *b {
                        Axis2Binding::Keys { left, right, up, down } => {
                            Vec2::new(key(right) - key(left), key(down) - key(up)).clamp_length_max(1.0)
                        }
                        Axis2Binding::Gamepad { pad, stick, deadzone } => {
                            let (x, y) = match stick {
                                GamepadStick::Left => (GamepadAxis::LeftStickX, GamepadAxis::LeftStickY),
                                GamepadStick::Right => (GamepadAxis::RightStickX, GamepadAxis::RightStickY),
                            };
                            let v = pads(pad)
                                .map(|s| Vec2::new(s.axes[x as usize], s.axes[y as usize]))
                                .fold(Vec2::ZERO, |best, v| {
                                    if v.length_squared() > best.length_squared() {
                                        v
                                    } else {
                                        best
                                    }
                                });
                            let len = v.length();
                            if len.is_finite() && len > 0.0 {
                                v / len * deadzone_value(len, deadzone)
                            } else {
                                Vec2::ZERO
                            }
                        }
                        Axis2Binding::Buttons {
                            pad,
                            left,
                            right,
                            up,
                            down,
                        } => {
                            let x = pad_button(pad, right) - pad_button(pad, left);
                            let y = pad_button(pad, down) - pad_button(pad, up);
                            Vec2::new(x, y).clamp_length_max(1.0)
                        }
                        Axis2Binding::Drag { .. } if !who.rest() => Vec2::ZERO,
                        Axis2Binding::Drag { scale } => {
                            let v = self.touch.drag_delta() * scale;
                            if v.is_finite() { v } else { Vec2::ZERO }
                        }
                        Axis2Binding::Mouse { .. } if !who.mouse() => Vec2::ZERO,
                        Axis2Binding::Mouse { .. } => {
                            let v = self.mouse_speed / MOUSE_FULL_SPEED * mouse_factor(b).unwrap_or_default();
                            mouse = longer(mouse, if v.is_finite() { v } else { Vec2::ZERO });
                            continue;
                        }
                    };
                    most = longer(most, v);
                }
                for zone in zones().filter(|z| z.kind == ZoneKind::Stick) {
                    most = longer(most, zone.value);
                }
                Reading::Axis2(longer(most, mouse), most)
            }
        }
    }
}

/// One player's own bindings in an [`ActionMap`], from
/// [`ActionMap::for_player`]: what they don't change here stays as it is for
/// everybody.
///
/// ```
/// # use ponko::prelude::*;
/// let mut map = ActionMap::default();
/// map.button("jump", (Key::Space, GamepadButton::South));
/// map.for_player(1).button("jump", GamepadButton::East);
/// assert_eq!(map.player_action(1, "jump"), Some(&Action::button(GamepadButton::East)));
/// assert_eq!(map.player_action(0, "jump"), map.get("jump"));
/// ```
#[derive(Debug)]
pub struct PlayerActions<'a> {
    map: &'a mut ActionMap,
    player: usize,
}

impl PlayerActions<'_> {
    /// [`ActionMap::button`] for this player.
    /// ```
    /// # use ponko::prelude::*;
    /// ActionMap::default().for_player(1).button("jump", Key::Enter);
    /// ```
    pub fn button(&mut self, name: impl Into<String>, sources: impl Bindings<ButtonBinding>) {
        self.set(name, Action::button(sources));
    }

    /// [`ActionMap::axis`] for this player.
    /// ```
    /// # use ponko::prelude::*;
    /// ActionMap::default().for_player(1).axis("walk", [Key::J, Key::L]);
    /// ```
    pub fn axis(&mut self, name: impl Into<String>, sources: impl Bindings<AxisBinding>) {
        self.set(name, Action::axis(sources));
    }

    /// [`ActionMap::axis2`] for this player.
    /// ```
    /// # use ponko::prelude::*;
    /// ActionMap::default().for_player(1).axis2("move", [Key::J, Key::L, Key::I, Key::K]);
    /// ```
    pub fn axis2(&mut self, name: impl Into<String>, sources: impl Bindings<Axis2Binding>) {
        self.set(name, Action::axis2(sources));
    }

    /// Replaces an action for this player. An action the map doesn't have
    /// yet is there for the others too, bound to nothing.
    /// ```
    /// # use ponko::prelude::*;
    /// ActionMap::default().for_player(1).set("jump", Action::button(Key::Enter));
    /// ```
    pub fn set(&mut self, name: impl Into<String>, action: Action) {
        if self.player >= MAX_PLAYERS {
            crate::input::warn_player(self.player);
            return;
        }
        let name = name.into();
        if !self.map.bindings.contains_key(&name) {
            self.map.set(name.clone(), action.unbound());
        }
        self.map.players.entry(self.player).or_default().insert(name, action);
        self.map.sync();
    }

    /// This player's `name` is everybody's again.
    /// ```
    /// # use ponko::prelude::*;
    /// ActionMap::default().for_player(1).reset("jump");
    /// ```
    pub fn reset(&mut self, name: &str) {
        if let Some(own) = self.map.players.get_mut(&self.player) {
            own.remove(name);
            if own.is_empty() {
                self.map.players.remove(&self.player);
            }
        }
    }
}

fn joystick_axis_value(raw: f32, range: JoystickAxisRange, invert: bool, deadzone: f32, saturation: f32) -> f32 {
    if !(0.0..saturation).contains(&deadzone) || saturation > 1.0 {
        return 0.0;
    }
    let raw = if invert { -raw } else { raw };
    let value = match range {
        JoystickAxisRange::Full => raw,
        JoystickAxisRange::Positive => raw.max(0.0),
        JoystickAxisRange::Negative => (-raw).max(0.0),
        JoystickAxisRange::Unipolar => (raw + 1.0) * 0.5,
    };
    value.signum() * ((value.abs() - deadzone) / (saturation - deadzone)).clamp(0.0, 1.0)
}

fn finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}
fn deadzone_value(value: f32, deadzone: f32) -> f32 {
    if !value.is_finite() || !(0.0..1.0).contains(&deadzone) {
        return 0.0;
    }
    value.signum() * ((value.abs().min(1.0) - deadzone).max(0.0) / (1.0 - deadzone))
}

/// The held state of a synthetic digital input, not a one-frame edge.
///
/// Exhaustive on purpose, so a `match` on it needs no `_` arm: it is a
/// closed set (a button is up or down).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ButtonState {
    /// The button is up.
    Released,
    /// The button remains down until released (or focus/device loss).
    Held,
}

/// Raw input for headless tests and replay. Feed before querying actions.
/// A transition from released to held generates a pressed-this-frame edge;
/// repeated held events do not generate another edge. A release generates a
/// released edge. Both edges survive a tap within a frame and clear at its end.
/// Axis events use ordinary float equality: NaN does not equal itself.
/// ```
/// use ponko::prelude::*;
/// use ponko::actions::{ButtonState, InputEvent};
/// let event = InputEvent::key(Key::Space, ButtonState::Held);
/// ```
///
/// External matches must handle future variants:
/// ```compile_fail,E0004
/// use ponko::actions::InputEvent;
/// fn exhaustive(value: InputEvent) {
///     match value { InputEvent::Key(..) => (), InputEvent::Mouse(..) => (), InputEvent::GamepadButton(..) => (), InputEvent::GamepadAxis(..) => (), InputEvent::FocusLost => (), InputEvent::GamepadDisconnected(_) => (), InputEvent::MouseMove(_) => (), InputEvent::MouseWheel(_) => (), InputEvent::GamepadConnected(_) => (), InputEvent::GamepadMotion(..) => () }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum InputEvent {
    /// Key and held state.
    Key(Key, bool),
    /// Mouse button and held state.
    Mouse(MouseButton, bool),
    /// Gamepad slot, button and held state.
    GamepadButton(Gamepad, GamepadButton, bool),
    /// Gamepad slot, axis and value.
    GamepadAxis(Gamepad, GamepadAxis, f32),
    /// Release all keyboard and mouse buttons (focus loss).
    FocusLost,
    /// Release a controller's buttons and center its axes.
    GamepadDisconnected(Gamepad),
    /// The pointer moves to this point of the window, in window pixels from
    /// the top-left corner (`ctx.input.mouse_pos()`). A headless run's
    /// pointer starts at `(0, 0)` and stays wherever this puts it.
    MouseMove(Vec2),
    /// The mouse moved by this much, in raw device units (+y is down):
    /// [`Input::mouse_motion`](crate::input::Input::mouse_motion), for
    /// looking around. The pointer stays where it is.
    MouseMotion(Vec2),
    /// The wheel turns by this much this frame, in lines (notches): `y > 0`
    /// is away from the user (`ctx.input.mouse_wheel()`). Several in one
    /// frame add up.
    MouseWheel(Vec2),
    /// A gamepad connects into this slot (no name, generic family): what
    /// makes it listed by `ctx.input.gamepads()` in a replay or a test
    /// without a backend. Connecting a connected slot does nothing.
    GamepadConnected(Gamepad),
    /// Connect a generic joystick in a slot. Use a scenario's
    /// [`connect_joystick`](crate::scenario::InputScenario::connect_joystick) to supply its identity.
    JoystickConnected(Joystick),
    /// Disconnect a joystick and reset its input state.
    JoystickDisconnected(Joystick),
    /// Joystick slot, indexed axis and value.
    JoystickAxis(Joystick, usize, f32),
    /// Joystick slot, indexed button and held state.
    JoystickButton(Joystick, usize, bool),
    /// Joystick slot, indexed hat and direction (positive right and down).
    JoystickHat(Joystick, usize, IVec2),
    /// A gyro and accelerometer reading of a gamepad
    /// (`ctx.input.gamepad_motion(pad)`).
    GamepadMotion(Gamepad, crate::input::GamepadMotion),
    /// One finger changed on a gamepad touchpad. Finger slots are 0 and 1.
    GamepadTouchpad(Gamepad, u8, crate::input::GamepadTouchpadFinger),
    /// A finger went down, moved, lifted or was cancelled, at `position`
    /// in window pixels (`ctx.input.touches()`). `id` tells fingers apart
    /// and stays the same from a touch's start to its end. Touches make
    /// gestures and press on-screen controls as the window's touches do.
    /// Non-finite positions are ignored.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::actions::InputEvent;
    /// use ponko::input::TouchPhase;
    /// let down = InputEvent::Touch { id: 1, phase: TouchPhase::Started, position: vec2(10.0, 20.0) };
    /// assert_eq!(down, InputEvent::touch_start(1, vec2(10.0, 20.0)));
    /// ```
    Touch {
        /// Which finger.
        id: u64,
        /// What it did.
        phase: crate::input::TouchPhase,
        /// Where, in window pixels.
        position: Vec2,
    },
    /// A desktop trackpad's gesture (a Mac's): [`Gesture::Pinch`]
    /// with how much it magnified (`0.1`: 10 % larger, negative smaller),
    /// [`Gesture::Rotate`] with how far it
    /// turned in radians, clockwise positive, or
    /// [`Gesture::DoubleTap`] (a
    /// two-finger double tap; `amount` unused). `phase` says whether it
    /// begins, goes on or ends. It feeds the same gestures and amounts as
    /// two fingers on a touch screen, at the mouse pointer; a trackpad
    /// makes no touches and no touch device. Other gestures are ignored.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::actions::InputEvent;
    /// use ponko::input::TouchPhase;
    /// Game::new("t", 320, 240).run_headless_with(0, |ctx| {
    ///     ctx.input.feed(InputEvent::Trackpad { gesture: Gesture::Pinch, phase: TouchPhase::Started, amount: 0.25 });
    ///     assert_eq!(ctx.input.pinch_scale(), 1.25);
    ///     assert!(!ctx.input.touch_device());
    /// });
    /// ```
    Trackpad {
        /// Which gesture.
        gesture: crate::input::Gesture,
        /// Begins, goes on, ends.
        phase: crate::input::TouchPhase,
        /// How much, this event.
        amount: f32,
    },
}

impl InputEvent {
    /// Set a key's held state. Repeating `Held` does not repeat its pressed edge.
    ///
    /// ```
    /// use ponko::actions::{ButtonState, InputEvent};
    /// use ponko::prelude::*;
    /// assert_eq!(InputEvent::key(Key::Space, ButtonState::Held), InputEvent::Key(Key::Space, true));
    /// assert_eq!(InputEvent::key(Key::Space, ButtonState::Released), InputEvent::Key(Key::Space, false));
    /// ```
    pub const fn key(key: Key, state: ButtonState) -> Self {
        Self::Key(key, matches!(state, ButtonState::Held))
    }
    /// Set a mouse button's held state, with the same edge rules as [`Self::key`].
    ///
    /// ```
    /// use ponko::actions::{ButtonState, InputEvent};
    /// use ponko::prelude::*;
    /// let down = InputEvent::mouse(MouseButton::Left, ButtonState::Held);
    /// assert_eq!(down, InputEvent::Mouse(MouseButton::Left, true));
    /// ```
    pub const fn mouse(button: MouseButton, state: ButtonState) -> Self {
        Self::Mouse(button, matches!(state, ButtonState::Held))
    }
    /// Finger `id` goes down at `position` (window pixels).
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::actions::InputEvent;
    /// Game::new("t", 320, 240).run_headless_with(0, |ctx| {
    ///     ctx.input.feed(InputEvent::touch_start(1, vec2(5.0, 5.0)));
    ///     assert_eq!(ctx.input.touches().len(), 1);
    /// });
    /// ```
    pub const fn touch_start(id: u64, position: Vec2) -> Self {
        Self::Touch {
            id,
            phase: crate::input::TouchPhase::Started,
            position,
        }
    }
    /// Finger `id` moves to `position`.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::actions::InputEvent;
    /// let to = InputEvent::touch_move(1, vec2(6.0, 5.0));
    /// ```
    pub const fn touch_move(id: u64, position: Vec2) -> Self {
        Self::Touch {
            id,
            phase: crate::input::TouchPhase::Moved,
            position,
        }
    }
    /// Finger `id` lifts at `position`.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::actions::InputEvent;
    /// let up = InputEvent::touch_end(1, vec2(6.0, 5.0));
    /// ```
    pub const fn touch_end(id: u64, position: Vec2) -> Self {
        Self::Touch {
            id,
            phase: crate::input::TouchPhase::Ended,
            position,
        }
    }
    /// Set a gamepad button's held state, with the same edge rules as [`Self::key`].
    pub const fn gamepad_button(pad: Gamepad, button: GamepadButton, state: ButtonState) -> Self {
        Self::GamepadButton(pad, button, matches!(state, ButtonState::Held))
    }
}
