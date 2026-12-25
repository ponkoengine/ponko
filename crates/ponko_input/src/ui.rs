//! What the UI tells the input, and the input the UI: the player's device,
//! how held buttons drive the menus, and what a frame's UI used up.

use crate::input::GamepadButton;

pub mod touch;

/// What the player uses, for the rules of UI files
/// (`Ui::set_device`).
/// ```
/// use ponko::ui::{Ui, UiDevice};
/// let mut ui = Ui::default();
/// ui.set_device(UiDevice::Touch);
/// assert_eq!(ui.device(), UiDevice::Touch);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum UiDevice {
    /// A mouse and a keyboard.
    #[default]
    Pointer,
    /// Fingers on the screen.
    Touch,
    /// A gamepad.
    Controller,
}

/// How the player's devices drive a `Ui`: how held keys repeat, which
/// gamepad buttons confirm, cancel and open a context menu, and how far the
/// mouse or a finger moves until a press is a drag. Set it with
/// `Ui::set_navigation`, for example from an accessibility page.
///
/// Arrow keys, d-pads, the left stick, Backspace and Delete repeat while
/// held. Confirm and cancel never do.
/// ```
/// use ponko::input::GamepadButton;
/// use ponko::ui::{Ui, UiNavigation};
/// let mut ui = Ui::default();
/// // Slower repeats, and East confirms.
/// ui.set_navigation(
///     UiNavigation::default()
///         .with_repeat_delay(0.8)
///         .with_repeat_rate(4.0)
///         .with_confirm(GamepadButton::East)
///         .with_cancel(GamepadButton::South),
/// );
/// assert_eq!(ui.navigation().repeat_delay, 0.8);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiNavigation {
    /// Seconds a key, d-pad direction or stick is held before it repeats.
    /// ```
    /// assert_eq!(ponko::ui::UiNavigation::default().repeat_delay, 0.4);
    /// ```
    pub repeat_delay: f32,
    /// Repeats per second after the delay, at most one a frame. Zero: held
    /// keys don't repeat.
    /// ```
    /// assert_eq!(ponko::ui::UiNavigation::default().repeat_rate, 12.0);
    /// ```
    pub repeat_rate: f32,
    /// The gamepad button that activates the focused control.
    /// ```
    /// use ponko::input::GamepadButton;
    /// assert_eq!(ponko::ui::UiNavigation::default().confirm, GamepadButton::South);
    /// ```
    pub confirm: GamepadButton,
    /// The gamepad button that closes the top screen, as Escape does.
    /// ```
    /// use ponko::input::GamepadButton;
    /// assert_eq!(ponko::ui::UiNavigation::default().cancel, GamepadButton::East);
    /// ```
    pub cancel: GamepadButton,
    /// The gamepad button that opens the focused node's context menu.
    /// ```
    /// use ponko::input::GamepadButton;
    /// assert_eq!(ponko::ui::UiNavigation::default().menu, GamepadButton::North);
    /// ```
    pub menu: GamepadButton,
    /// Whether the left stick moves the focus as the d-pad does. Turn it off
    /// in a game that steers with the stick while a menu is open.
    /// ```
    /// assert!(ponko::ui::UiNavigation::default().left_stick);
    /// ```
    pub left_stick: bool,
    /// How far the mouse moves with its button held, in UI units, until it
    /// drags what is under it instead of clicking it: the content of a scroll
    /// area, an item.
    /// ```
    /// assert_eq!(ponko::ui::UiNavigation::default().drag_distance, 6.0);
    /// ```
    pub drag_distance: f32,
    /// The same for a finger, which is never quite still.
    /// ```
    /// assert_eq!(ponko::ui::UiNavigation::default().finger_drag_distance, 12.0);
    /// ```
    pub finger_drag_distance: f32,
}

impl Default for UiNavigation {
    fn default() -> Self {
        Self {
            repeat_delay: 0.4,
            repeat_rate: 12.0,
            confirm: GamepadButton::South,
            cancel: GamepadButton::East,
            menu: GamepadButton::North,
            left_stick: true,
            drag_distance: 6.0,
            finger_drag_distance: 12.0,
        }
    }
}

impl UiNavigation {
    /// The same with another [`repeat_delay`](Self::repeat_delay), in seconds.
    /// ```
    /// let slow = ponko::ui::UiNavigation::default().with_repeat_delay(1.0);
    /// assert_eq!(slow.repeat_delay, 1.0);
    /// ```
    #[must_use]
    pub fn with_repeat_delay(mut self, seconds: f32) -> Self {
        self.repeat_delay = seconds;
        self
    }
    /// The same with another [`repeat_rate`](Self::repeat_rate); zero turns
    /// repeating off.
    /// ```
    /// let once = ponko::ui::UiNavigation::default().with_repeat_rate(0.0);
    /// assert_eq!(once.repeat_rate, 0.0);
    /// ```
    #[must_use]
    pub fn with_repeat_rate(mut self, per_second: f32) -> Self {
        self.repeat_rate = per_second;
        self
    }
    /// The same with another [`confirm`](Self::confirm) button.
    /// ```
    /// use ponko::input::GamepadButton;
    /// let east = ponko::ui::UiNavigation::default().with_confirm(GamepadButton::East);
    /// assert_eq!(east.confirm, GamepadButton::East);
    /// ```
    #[must_use]
    pub fn with_confirm(mut self, button: GamepadButton) -> Self {
        self.confirm = button;
        self
    }
    /// The same with another [`cancel`](Self::cancel) button.
    /// ```
    /// use ponko::input::GamepadButton;
    /// let south = ponko::ui::UiNavigation::default().with_cancel(GamepadButton::South);
    /// assert_eq!(south.cancel, GamepadButton::South);
    /// ```
    #[must_use]
    pub fn with_cancel(mut self, button: GamepadButton) -> Self {
        self.cancel = button;
        self
    }
    /// The same with another [`menu`](Self::menu) button.
    /// ```
    /// use ponko::input::GamepadButton;
    /// let west = ponko::ui::UiNavigation::default().with_menu(GamepadButton::West);
    /// assert_eq!(west.menu, GamepadButton::West);
    /// ```
    #[must_use]
    pub fn with_menu(mut self, button: GamepadButton) -> Self {
        self.menu = button;
        self
    }
    /// The same with the [`left_stick`](Self::left_stick) on or off.
    /// ```
    /// assert!(!ponko::ui::UiNavigation::default().with_left_stick(false).left_stick);
    /// ```
    #[must_use]
    pub fn with_left_stick(mut self, on: bool) -> Self {
        self.left_stick = on;
        self
    }
    /// The same with another [`drag_distance`](Self::drag_distance) for the
    /// mouse and [`finger_drag_distance`](Self::finger_drag_distance) for a
    /// finger, in UI units.
    /// ```
    /// let calm = ponko::ui::UiNavigation::default().with_drag_distances(8.0, 20.0);
    /// assert_eq!((calm.drag_distance, calm.finger_drag_distance), (8.0, 20.0));
    /// ```
    #[must_use]
    pub fn with_drag_distances(mut self, mouse: f32, finger: f32) -> Self {
        (self.drag_distance, self.finger_drag_distance) = (mouse, finger);
        self
    }
}

/// What of a frame's input a `Ui` used: it pressed the focused button,
/// clicked something or closed a screen or pop-up.
#[derive(Debug, Clone, Default, PartialEq)]
#[doc(hidden)]
pub struct UiUsed {
    #[doc(hidden)]
    pub confirm: bool,
    #[doc(hidden)]
    pub cancel: bool,
    #[doc(hidden)]
    pub menu: bool,
    #[doc(hidden)]
    pub pointer: bool,
    #[doc(hidden)]
    pub secondary: bool,
    /// The on-screen keyboard is open: the controller's buttons are its own.
    #[doc(hidden)]
    pub typing: bool,
    /// What a listening key-binding field took.
    #[doc(hidden)]
    pub captured: Option<crate::actions::ButtonBinding>,
    /// Which gamepad buttons confirm, cancel and open menus.
    #[doc(hidden)]
    pub buttons: UiNavigation,
}

impl UiUsed {
    pub(crate) fn any(&self) -> bool {
        self.confirm
            || self.cancel
            || self.menu
            || self.pointer
            || self.secondary
            || self.typing
            || self.captured.is_some()
    }
}
