//! How keys, d-pads and sticks drive the retained UI: the player's settings
//! ([`UiNavigation`]), the held state a frame's input carries
//! ([`UiHeldInput`]), the repeat of what is held, and which control the
//! focus goes to in a direction ([`UiDirection`]).
//!
//! The repeat lives here and not in the window's key events: it runs on the
//! UI clock over held state, so the keyboard, every gamepad and a headless
//! test repeat alike, whatever the operating system is set to.

use super::Ui;
use super::retained::{UiId, UiInput, UiWidget, intersect};
use crate::camera::Rect;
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

/// How the player's devices drive a [`Ui`]: how held keys repeat, which
/// gamepad buttons confirm, cancel and open a context menu, and how far the
/// mouse or a finger moves until a press is a drag. Set it with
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
    /// The right stick as it stands (-1..1 per axis, y down): it scrolls the
    /// scroll area or list the focus is on or in, faster the further it is
    /// pushed.
    /// ```
    /// assert_eq!(ponko::ui::UiHeldInput::default().right_stick, glam::Vec2::ZERO);
    /// ```
    pub right_stick: Vec2,
    /// Page Down (1) or Page Up (-1) is down.
    /// ```
    /// assert_eq!(ponko::ui::UiHeldInput::default().page, 0.0);
    /// ```
    pub page: f32,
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
    /// The same with the [`right_stick`](Self::right_stick) there.
    /// ```
    /// use ponko::prelude::*;
    /// let down = ponko::ui::UiHeldInput::default().with_right_stick(vec2(0.0, 1.0));
    /// assert_eq!(down.right_stick.y, 1.0);
    /// ```
    #[must_use]
    pub fn with_right_stick(mut self, stick: Vec2) -> Self {
        self.right_stick = stick;
        self
    }
    /// The same with Page Down (1) or Page Up (-1) held.
    /// ```
    /// assert_eq!(ponko::ui::UiHeldInput::default().with_page(-1.0).page, -1.0);
    /// ```
    #[must_use]
    pub fn with_page(mut self, page: f32) -> Self {
        self.page = page;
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
    /// Pages down (up when negative).
    pub page: f32,
    /// Held, not pressed again.
    pub repeated: bool,
}

/// The keys that repeat, as signed amounts: right, down, Backspace, Delete,
/// Page Down.
type Keys = [f32; 5];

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
        let held = [
            direction.x,
            direction.y,
            key(down.backspace),
            key(down.delete),
            down.page,
        ];
        let pressed = [
            input.direction.x,
            input.direction.y,
            key(input.backspace),
            key(input.delete),
            0.0,
        ];
        let before = std::mem::replace(&mut self.held, held);
        if std::mem::replace(&mut self.screen, screen) != screen {
            self.stop();
        }
        let mut now = Keys::default();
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
        if now != Keys::default() {
            // The newest key repeats, once it is held long enough.
            for i in 0..now.len() {
                self.repeating[i] = if sign(now[i]) == sign(held[i]) { held[i] } else { 0.0 };
            }
            self.wait = nav.repeat_delay.max(0.0);
        } else if self.repeating != Keys::default() && nav.repeat_rate > 0.0 {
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
            page: now[4],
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
        self.repeating = Keys::default();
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

/// Which way the focus moves, for [`Ui::set_neighbor`].
/// ```
/// use ponko::ui::{Ui, UiDirection};
/// let mut ui = Ui::default();
/// let root = ui.root().id();
/// assert_eq!(ui.neighbor(root, UiDirection::Down), None);
/// ```
///
/// Exhaustive on purpose, so a `match` on it needs no `_` arm: it is a
/// closed set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UiDirection {
    /// Up: the Up arrow, d-pad up, the stick pushed up.
    Up,
    /// Down.
    Down,
    /// Left.
    Left,
    /// Right.
    Right,
}

impl UiDirection {
    /// The direction `v` points along most; `None` for zero.
    fn of(v: Vec2) -> Option<Self> {
        if v == Vec2::ZERO {
            None
        } else if v.x.abs() > v.y.abs() {
            Some(if v.x < 0.0 { Self::Left } else { Self::Right })
        } else {
            Some(if v.y < 0.0 { Self::Up } else { Self::Down })
        }
    }

    /// How a rectangle lies along this direction: its span along it, near
    /// edge first, and its span across it.
    fn spans(self, r: Rect) -> ([f32; 2], [f32; 2]) {
        let (x, y) = ([r.min.x, r.max.x], [r.min.y, r.max.y]);
        match self {
            Self::Down => (y, x),
            Self::Up => ([-y[1], -y[0]], x),
            Self::Right => (x, y),
            Self::Left => ([-x[1], -x[0]], y),
        }
    }
}

/// How much of two spans is shared; negative: the gap between them.
fn shared(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[1].min(b[1]) - a[0].max(b[0])
}

fn middle(a: [f32; 2]) -> f32 {
    (a[0] + a[1]) * 0.5
}

impl Ui {
    /// Names the node the focus goes to from `id` in `direction`, for a
    /// layout where the nearest control isn't the one the player expects;
    /// `None` goes back to choosing by position. Naming `id` itself keeps
    /// the focus where it is. One way only: name both nodes to go back and
    /// forth. While the named node can't take the focus (hidden, disabled,
    /// removed), the choice is by position. A widget that uses a direction
    /// itself (left and right on a slider) keeps it.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiDirection, UiInput, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let first = ui.button(root, "First").layout(UiLayout::row(30.0)).id();
    /// ui.button(root, "Second").layout(UiLayout::row(30.0));
    /// let last = ui.button(root, "Last").layout(UiLayout::row(30.0)).id();
    /// ui.set_neighbor(first, UiDirection::Up, Some(last)); // wraps around
    /// ui.push_modeless(root);
    /// ui.set_focus(first);
    /// ui.frame(vec2(320.0, 240.0), &UiInput { direction: vec2(0.0, -1.0), ..Default::default() });
    /// assert_eq!(ui.focus(), Some(last));
    /// ```
    pub fn set_neighbor(&mut self, id: UiId, direction: UiDirection, neighbor: Option<UiId>) {
        if self.node(id).is_some()
            && (neighbor.is_some() || self.extra(id).is_some())
            && let Some(e) = self.extra_mut(id)
        {
            e.neighbors[direction as usize] = neighbor;
        }
    }

    /// The node named as `id`'s neighbour in `direction`
    /// ([`set_neighbor`](Self::set_neighbor)).
    /// ```
    /// use ponko::ui::{Ui, UiDirection};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let (a, b) = (ui.button(root, "A").id(), ui.button(root, "B").id());
    /// ui.set_neighbor(a, UiDirection::Right, Some(b));
    /// assert_eq!(ui.neighbor(a, UiDirection::Right), Some(b));
    /// ```
    pub fn neighbor(&self, id: UiId, direction: UiDirection) -> Option<UiId> {
        self.extra(id)?.neighbors[direction as usize]
    }

    /// Moves the focus from the focused node `direction`'s way: to its named
    /// neighbour, else to the nearest control in line with it (sharing some
    /// of its width when going up or down, of its height when going
    /// sideways), else to the nearest one off to the side.
    pub(super) fn navigate(&mut self, direction: Vec2) {
        let Some(way) = UiDirection::of(direction) else { return };
        let Some(focus) = self.focus.filter(|&id| self.rect(id).is_some()) else {
            self.tab_focus(false);
            return;
        };
        if let Some(named) = self.named_neighbor(focus, way) {
            self.focus = Some(named);
            return;
        }
        let best = self.nearest(focus, way);
        // In a list drawn by a file the next row may not be on screen yet.
        if self.step_rows(way, best) {
            return;
        }
        if best.is_some() {
            self.focus = best;
        }
    }

    /// Where the focus would go from `id` in `direction` now: to its
    /// [`neighbor`](Self::neighbor), else to the control that lies nearest
    /// that way. `None` if it stays, or if the widget uses that direction
    /// itself, as a slider does with left and right. For tools that show the
    /// way of a controller through a screen.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiDirection, UiInput, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let play = ui.button(root, "Play").layout(UiLayout::row(30.0)).id();
    /// let quit = ui.button(root, "Quit").layout(UiLayout::row(30.0)).id();
    /// ui.push_modeless(root);
    /// ui.frame(vec2(320.0, 240.0), &UiInput::default());
    /// assert_eq!(ui.focus_after(play, UiDirection::Down), Some(quit));
    /// assert_eq!(ui.focus_after(quit, UiDirection::Down), None);
    /// ```
    #[must_use]
    pub fn focus_after(&self, id: UiId, direction: UiDirection) -> Option<UiId> {
        let sideways = matches!(direction, UiDirection::Left | UiDirection::Right);
        let own = match self.widget(id)? {
            UiWidget::Slider | UiWidget::NumberField | UiWidget::TextInput => sideways,
            UiWidget::ColorArea => true,
            UiWidget::ColorSlider => !sideways,
            _ => false,
        };
        if own {
            return None;
        }
        self.named_neighbor(id, direction)
            .or_else(|| self.nearest(id, direction))
    }

    /// What can have the focus in `screen` now, in the order it was laid out:
    /// that of the Tab key.
    pub fn focus_order(&self, screen: UiId) -> impl Iterator<Item = UiId> + '_ {
        let inside = move |id: &UiId| self.is_inside(*id, screen) && self.focusable(*id);
        self.visible.iter().copied().filter(inside)
    }

    fn named_neighbor(&self, id: UiId, way: UiDirection) -> Option<UiId> {
        self.neighbor(id, way).filter(|&named| self.focusable(named))
    }

    /// The control that is nearest to `focus` that way.
    fn nearest(&self, focus: UiId, way: UiDirection) -> Option<UiId> {
        let (along, across) = way.spans(self.rect(focus)?);
        // Two controls whose edges merely touch are not in line.
        let touch = self.scale;
        // A candidate's span along the way, how far its middle is along and
        // across, and whether it is in line.
        let place = |ui: &Self, id: UiId| {
            if id == focus || !ui.focusable(id) {
                return None;
            }
            let n = ui.node(id)?;
            // The area the focus is in isn't a step away from it.
            if n.widget == UiWidget::Scroll && ui.is_inside(focus, id) {
                return None;
            }
            // Scrolled out of an area the focus isn't in: not on screen.
            if ui.scroll_around(id).is_some_and(|a| !ui.is_inside(focus, a))
                && intersect(n.motion.hit.map_rect(n.rect), n.clip)
                    .size()
                    .cmple(Vec2::ZERO)
                    .any()
            {
                return None;
            }
            let (mut span, side) = way.spans(n.rect);
            let hidden = ui.hidden_before(focus, id, way);
            span = span.map(|v| v + hidden);
            let ahead = middle(span) - middle(along);
            let aside = (middle(side) - middle(across)).abs();
            let in_line = shared(across, side) > touch;
            // Boxes that lie on each other, as cards in a hand: the next one
            // is beside this one, even when it lies a little higher.
            if in_line && aside > ahead && shared(along, span) > touch {
                return None;
            }
            (ahead > 0.0).then_some((span, ahead, aside, in_line))
        };
        // The nearest control in line, whose row (or column) is the next one.
        let mut row: Option<([f32; 2], f32)> = None;
        for &id in &self.visible {
            if let Some((span, ahead, _, true)) = place(self, id)
                && row.is_none_or(|(_, best)| ahead < best)
            {
                row = Some((span, ahead));
            }
        }
        let mut best = None;
        let mut score = f32::INFINITY;
        for &id in &self.visible {
            let Some((span, ahead, aside, in_line)) = place(self, id) else {
                continue;
            };
            // Of the controls in line, only those beside the nearest one.
            if row.is_some_and(|(r, _)| !in_line || shared(r, span) <= touch) {
                continue;
            }
            let cost = ahead + aside * 4.0;
            if cost < score {
                (best, score) = (Some(id), cost);
            }
        }
        best
    }

    /// How far the scroll areas around `focus` that `id` isn't in still
    /// scroll `way`: what they hide there comes before `id`.
    fn hidden_before(&self, focus: UiId, id: UiId, way: UiDirection) -> f32 {
        let mut hidden = 0.0;
        let mut at = self.scroll_around(focus);
        while let Some(area) = at.filter(|&a| !self.is_inside(id, a))
            && let Some(n) = self.node(area)
        {
            let left = n.max_scroll - n.scroll;
            hidden += match way {
                UiDirection::Up => n.scroll.y,
                UiDirection::Down => left.y,
                UiDirection::Left => n.scroll.x,
                UiDirection::Right => left.x,
            };
            at = self.scroll_around(area);
        }
        hidden * self.scale
    }

    /// The nearest scroll area around `id`.
    fn scroll_around(&self, id: UiId) -> Option<UiId> {
        let mut at = self.parent(id);
        while let Some(a) = at {
            if self.widget(a).is_some_and(super::widgets::scrolls_nodes) {
                return Some(a);
            }
            at = self.parent(a);
        }
        None
    }
}

/// How far an arrow scrolls a focused scroll area, in UI units: about two
/// lines of text.
const SCROLL_STEP: f32 = 40.0;
/// How much of what is seen Page Up and Page Down move by: the rest is seen
/// before and after, to find the place again.
const SCROLL_PAGE: f32 = 0.9;
/// How fast the right stick scrolls, fully pushed, in UI units a second.
const SCROLL_SPEED: f32 = 900.0;
/// How far the right stick is pushed before it scrolls.
const SCROLL_DEAD_ZONE: f32 = 0.2;

/// Scroll areas without a pointer.
impl Ui {
    /// Whether scroll area `id` takes the keyboard and gamepad focus, so the
    /// arrows and the d-pad scroll it. Unset, it does while nothing in it
    /// can take the focus (credits, a licence, quest text); one with
    /// controls in it scrolls as the focus moves through them. Either way
    /// only while its content doesn't fit. Nothing for other nodes.
    /// ```
    /// use ponko::ui::Ui;
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let log = ui.scroll_area(root).id();
    /// ui.set_scroll_focus(log, false); // the arrows pass it by
    /// ```
    pub fn set_scroll_focus(&mut self, id: UiId, on: bool) {
        if self.widget(id) == Some(UiWidget::Scroll)
            && let Some(e) = self.extra_mut(id)
        {
            e.scroll_focus = Some(on);
        }
    }

    /// Whether scroll area `n` takes the focus, scrolling or not.
    pub(super) fn scroll_takes_focus(&self, n: &super::retained::Node) -> bool {
        n.extra
            .as_ref()
            .and_then(|e| e.scroll_focus)
            .unwrap_or_else(|| !n.children.iter().any(|&c| self.holds_focus(c)))
    }

    /// Whether `id` or something in it can take the focus, scroll areas
    /// aside.
    fn holds_focus(&self, id: UiId) -> bool {
        let Some(n) = self.node(id).filter(|n| n.enabled) else {
            return false;
        };
        let hidden = self
            .tree
            .style(n.layout)
            .is_ok_and(|s| s.display == taffy::Display::None);
        !hidden
            && (n.widget != UiWidget::Scroll && self.takes_focus(n) || n.children.iter().any(|&c| self.holds_focus(c)))
    }

    /// The arrows on a focused scroll area: false at the end they point to,
    /// for the focus to leave.
    pub(super) fn scroll_direction(&mut self, id: UiId, steps: KeySteps) -> bool {
        let Some(n) = self.node_mut(id) else { return false };
        // The axes it scrolls along: the others move the focus.
        let along = Vec2::select(n.max_scroll.cmpgt(Vec2::ZERO), steps.direction, Vec2::ZERO);
        if along == Vec2::ZERO {
            return false;
        }
        let to = (n.scroll + along * SCROLL_STEP).clamp(Vec2::ZERO, n.max_scroll);
        let moved = to != n.scroll;
        n.scroll = to;
        // A held key stops at the end; the next press leaves.
        moved || steps.repeated
    }

    /// Page Up, Page Down, Home, End and the right stick: they scroll the
    /// area the focus is on or in, the keys else the one under the pointer.
    /// On a list the keys move the choice, in a pop-up the focus: true if the
    /// focus moved.
    pub(super) fn scroll_keys(&mut self, input: &UiInput, steps: KeySteps) -> bool {
        let focused = self.focus.and_then(|id| Some((id, self.widget(id)?)));
        let (mut home, mut end) = (input.home, input.end);
        if let Some((_, UiWidget::TextInput)) = focused {
            // The caret's.
            (home, end) = (false, false);
        }
        let stick = input.keys_held.right_stick;
        if stick.length() > SCROLL_DEAD_ZONE
            && let Some(area) = self.scrolling_area(self.focus)
            && let Some(n) = self.nodes.get_mut(area.slot())
        {
            n.scroll += stick * SCROLL_SPEED * self.widgets.dt;
            n.scroll = n.scroll.clamp(Vec2::ZERO, n.max_scroll);
        }
        if steps.page == 0.0 && !home && !end {
            return false;
        }
        if let Some((list, UiWidget::List)) = focused {
            self.page_list(list, steps.page, home, end);
            return false;
        }
        if let Some((entry, UiWidget::MenuItem)) = focused {
            return self.page_menu(entry, steps.page, home, end);
        }
        let area = self
            .scrolling_area(self.focus)
            .or_else(|| self.scrolling_area(self.hovered));
        let scale = self.scale;
        if let Some(n) = area.and_then(|id| self.node_mut(id)) {
            let page = n.rect.size().y / scale * SCROLL_PAGE;
            let to = if home {
                0.0
            } else if end {
                n.max_scroll.y
            } else {
                n.scroll.y + sign(steps.page) * page
            };
            n.scroll.y = to.clamp(0.0, n.max_scroll.y);
        }
        false
    }

    /// Moves the focus from pop-up entry `entry` by the entries seen at once,
    /// or to an end.
    fn page_menu(&mut self, entry: UiId, page: f32, home: bool, end: bool) -> bool {
        let (Some(from), Some(menu)) = (self.node(entry), self.parent(entry).and_then(|m| self.node(m))) else {
            return false;
        };
        let Some(at) = menu.children.iter().position(|&c| c == entry) else {
            return false;
        };
        let last = menu.children.len() - 1;
        let seen = (menu.rect.size().y / from.rect.size().y.max(1.0)).floor().max(1.0) as usize;
        let to = if home {
            0
        } else if end {
            last
        } else if page < 0.0 {
            at.saturating_sub(seen)
        } else {
            (at + seen).min(last)
        };
        self.focus = Some(menu.children[to]);
        self.widgets.focus_by_keys = true;
        true
    }

    /// The nearest of `id` and the nodes around it with something to scroll.
    fn scrolling_area(&self, id: Option<UiId>) -> Option<UiId> {
        let mut at = id;
        while let Some(id) = at {
            let n = self.node(id)?;
            if super::widgets::scrolls(n.widget) && n.max_scroll != Vec2::ZERO {
                return Some(id);
            }
            at = n.parent;
        }
        None
    }

    /// Moves `list`'s choice by the rows seen at once, or to an end.
    fn page_list(&mut self, list: UiId, page: f32, home: bool, end: bool) {
        let Some((n, e)) = self.node(list).and_then(|n| Some((n, n.extra.as_ref()?))) else {
            return;
        };
        let (len, columns, row) = (e.list.len, e.list.columns.max(1), e.list.row_height);
        if len == 0 {
            return;
        }
        let rows = (n.rect.size().y / self.scale / row.max(1.0)).floor().max(1.0) as usize;
        let current = e.selected.unwrap_or(0);
        // The same column, in the first or last row there is.
        let column = current % columns;
        let next = if home {
            0
        } else if end {
            len - 1
        } else if page < 0.0 {
            current.checked_sub(rows * columns).unwrap_or(column)
        } else {
            let last = (len - 1 - column) / columns * columns + column;
            (current + rows * columns).min(last.max(current))
        };
        self.choose(list, next);
        self.scroll_to_item(list, next);
    }
}
