//! How keys, d-pads and sticks drive the retained UI: the player's settings
//! ([`UiNavigation`]), the held state a frame's input carries
//! ([`UiHeldInput`]) and the repeat of what is held.
//!
//! The repeat lives here and not in the window's key events: it runs on the
//! UI clock over held state, so the keyboard, every gamepad and a headless
//! test repeat alike, whatever the operating system is set to.

use super::Ui;
use super::retained::{UiId, UiInput};
use crate::input::GamepadButton;
use glam::Vec2;

/// How far the left stick is pushed (of its full travel) to count as a
/// direction, and how far back it goes to let it go: apart, so a stick held
/// near the edge of the dead zone doesn't press again and again.
const STICK_PRESS: f32 = 0.5;
const STICK_RELEASE: f32 = 0.35;
/// How much more the stick points along the other axis before the direction
/// turns: a stick held on a diagonal keeps the direction it had.
const STICK_TURN: f32 = 1.25;

/// How the keyboard and gamepads drive a [`Ui`]: how held keys repeat and
/// which gamepad buttons confirm, cancel and open a context menu. Set it with
/// [`Ui::set_navigation`], for example from an accessibility page.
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
#[non_exhaustive]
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
}

/// What the player holds down this frame, in [`UiInput::keys_held`]. The UI
/// turns it into steps by itself: one when it goes down, then repeats while
/// it stays down ([`UiNavigation`]). [`UiInput::direction`],
/// [`backspace`](UiInput::backspace) and [`delete`](UiInput::delete) are
/// steps the host counted; a key given both ways in one frame steps once.
/// ```
/// use ponko::prelude::*;
/// use ponko::ui::{Ui, UiHeldInput, UiInput, UiLayout};
/// let mut ui = Ui::default();
/// let root = ui.root().layout(UiLayout::fill()).id();
/// let volume = ui.slider(root).layout(UiLayout::fixed(200.0, 24.0)).id();
/// ui.push_modeless(root);
/// ui.set_focus(volume);
/// let right = UiInput {
///     keys_held: UiHeldInput::default().with_direction(vec2(1.0, 0.0)),
///     dt: 0.1,
///     ..Default::default()
/// };
/// for _ in 0..10 {
///     ui.frame(vec2(320.0, 240.0), &right); // held for a second
/// }
/// assert!(ui.value(volume).unwrap() > 0.1);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct UiHeldInput {
    /// The arrow keys' and d-pads' direction (-1..1 per axis, y down).
    /// ```
    /// assert_eq!(ponko::ui::UiHeldInput::default().direction, glam::Vec2::ZERO);
    /// ```
    pub direction: Vec2,
    /// The left stick as it stands (-1..1 per axis, y down). Pushed half way
    /// or more it is a direction, the axis it points along most.
    /// ```
    /// assert_eq!(ponko::ui::UiHeldInput::default().stick, glam::Vec2::ZERO);
    /// ```
    pub stick: Vec2,
    /// Backspace is down.
    /// ```
    /// assert!(!ponko::ui::UiHeldInput::default().backspace);
    /// ```
    pub backspace: bool,
    /// Delete is down.
    /// ```
    /// assert!(!ponko::ui::UiHeldInput::default().delete);
    /// ```
    pub delete: bool,
}

impl UiHeldInput {
    /// The same with this [`direction`](Self::direction) held.
    /// ```
    /// use ponko::prelude::*;
    /// let down = ponko::ui::UiHeldInput::default().with_direction(vec2(0.0, 1.0));
    /// assert_eq!(down.direction.y, 1.0);
    /// ```
    #[must_use]
    pub fn with_direction(mut self, direction: Vec2) -> Self {
        self.direction = direction;
        self
    }
    /// The same with the left [`stick`](Self::stick) there.
    /// ```
    /// use ponko::prelude::*;
    /// let up = ponko::ui::UiHeldInput::default().with_stick(vec2(0.1, -0.9));
    /// assert_eq!(up.stick.y, -0.9);
    /// ```
    #[must_use]
    pub fn with_stick(mut self, stick: Vec2) -> Self {
        self.stick = stick;
        self
    }
    /// The same with [`backspace`](Self::backspace) down or up.
    /// ```
    /// assert!(ponko::ui::UiHeldInput::default().with_backspace(true).backspace);
    /// ```
    #[must_use]
    pub fn with_backspace(mut self, down: bool) -> Self {
        self.backspace = down;
        self
    }
    /// The same with [`delete`](Self::delete) down or up.
    /// ```
    /// assert!(ponko::ui::UiHeldInput::default().with_delete(true).delete);
    /// ```
    #[must_use]
    pub fn with_delete(mut self, down: bool) -> Self {
        self.delete = down;
        self
    }
}

/// The steps a frame's keys take: what went down this frame, or what is held
/// and repeats now.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct KeySteps {
    pub direction: Vec2,
    pub backspace: bool,
    pub delete: bool,
    /// Held, not pressed again.
    pub repeated: bool,
}

/// The keys that repeat, as signed amounts: right, down, Backspace, Delete.
type Keys = [f32; 4];

/// What was held in the last frame and what repeats.
#[derive(Debug, Default)]
pub(super) struct KeyRepeat {
    held: Keys,
    /// What repeats: the keys that last went down, while they stay down.
    repeating: Keys,
    /// Seconds until the next repeat.
    wait: f32,
    /// The direction the left stick is pushed in.
    stick: Vec2,
    /// The top screen the keys went down on.
    screen: Option<UiId>,
}

/// -1, 0 or 1 (`f32::signum` of 0 is 1).
fn sign(v: f32) -> f32 {
    f32::from(i8::from(v > 0.0) - i8::from(v < 0.0))
}

impl KeyRepeat {
    /// The steps of a frame `dt` seconds after the last, with `screen` on
    /// top. A key held while another screen opens waits to be pressed again.
    fn step(&mut self, input: &UiInput, nav: &UiNavigation, dt: f32, screen: Option<UiId>) -> KeySteps {
        let down = &input.keys_held;
        let stick = self.stick_direction(if nav.left_stick { down.stick } else { Vec2::ZERO });
        let direction = if down.direction == Vec2::ZERO {
            stick
        } else {
            down.direction
        };
        let key = |on: bool| f32::from(u8::from(on));
        let held = [direction.x, direction.y, key(down.backspace), key(down.delete)];
        let pressed = [
            input.direction.x,
            input.direction.y,
            key(input.backspace),
            key(input.delete),
        ];
        let before = std::mem::replace(&mut self.held, held);
        if std::mem::replace(&mut self.screen, screen) != screen {
            self.stop();
        }
        let mut now = [0.0; 4];
        for i in 0..now.len() {
            if pressed[i] != 0.0 {
                now[i] = pressed[i];
            } else if held[i] != 0.0 && sign(held[i]) != sign(before[i]) {
                now[i] = held[i];
            }
            if sign(self.repeating[i]) != sign(held[i]) {
                self.repeating[i] = 0.0;
            }
        }
        let mut repeated = false;
        if now != [0.0; 4] {
            // The newest key repeats, once it is held long enough.
            for i in 0..now.len() {
                self.repeating[i] = if sign(now[i]) == sign(held[i]) { held[i] } else { 0.0 };
            }
            self.wait = nav.repeat_delay.max(0.0);
        } else if self.repeating != [0.0; 4] && nav.repeat_rate > 0.0 {
            self.wait -= dt;
            if self.wait <= 0.0 {
                // A slow frame repeats once, and makes up for nothing.
                self.wait = (self.wait + nav.repeat_rate.recip()).max(0.0);
                now = self.repeating;
                repeated = true;
            }
        }
        KeySteps {
            direction: Vec2::new(now[0], now[1]),
            backspace: now[2] != 0.0,
            delete: now[3] != 0.0,
            repeated,
        }
    }

    /// The stick's position as one direction along an axis, or zero.
    fn stick_direction(&mut self, stick: Vec2) -> Vec2 {
        let along = stick.dot(self.stick);
        let across = stick.perp_dot(self.stick).abs();
        if along < STICK_RELEASE || across > along * STICK_TURN {
            let size = stick.abs();
            self.stick = if size.max_element() < STICK_PRESS {
                Vec2::ZERO
            } else if size.x > size.y {
                Vec2::new(sign(stick.x), 0.0)
            } else {
                Vec2::new(0.0, sign(stick.y))
            };
        }
        self.stick
    }

    /// Nothing repeats until a key goes down again.
    fn stop(&mut self) {
        self.repeating = [0.0; 4];
    }
}

impl Ui {
    /// How the keyboard and gamepads drive this UI.
    /// ```
    /// assert_eq!(*ponko::ui::Ui::default().navigation(), ponko::ui::UiNavigation::default());
    /// ```
    pub fn navigation(&self) -> &UiNavigation {
        &self.navigation
    }

    /// Sets how the keyboard and gamepads drive this UI: the delay and rate
    /// of held keys, and the gamepad buttons for confirm, cancel and menu.
    /// World panels follow the screen's UI (`ctx.ui`).
    /// ```
    /// use ponko::ui::{Ui, UiNavigation};
    /// let mut ui = Ui::default();
    /// ui.set_navigation(UiNavigation::default().with_repeat_rate(0.0));
    /// assert_eq!(ui.navigation().repeat_rate, 0.0);
    /// ```
    pub fn set_navigation(&mut self, navigation: UiNavigation) {
        self.navigation = navigation;
    }

    /// This frame's key steps. While `ime_keys` or a listening key-binding
    /// field has the keys, there are none, and what is held then doesn't
    /// repeat afterwards.
    pub(super) fn key_steps(&mut self, input: &UiInput, ime_keys: bool) -> KeySteps {
        let (dt, screen) = (self.widgets.dt, self.top_screen());
        let steps = self.key_repeat.step(input, &self.navigation, dt, screen);
        if ime_keys || self.capturing() {
            self.key_repeat.stop();
            return KeySteps::default();
        }
        steps
    }
}
