//! Button prompts: which glyph shows an action's binding on the device the
//! player uses ([`Input::action_glyphs`]). Drawing them is the engine's.

use super::controller::{ControllerFamily, InputDevice};
use super::{GamepadAxis, GamepadButton, GamepadStick, Input, Key, MouseButton, WheelStep};
use crate::actions::{Action, ActionRef, Axis2Binding, AxisBinding, ButtonBinding, GamepadSelector};

/// One button-prompt image: a key, a mouse button, or a gamepad button,
/// stick or axis as a controller family labels it.
///
/// More kinds may be added, so a `match` needs a `_` arm.
///
/// ```
/// use ponko::input::{ControllerFamily, GamepadButton, Glyph};
/// use ponko::prelude::*;
/// assert_eq!(Glyph::Button(ControllerFamily::Xbox, GamepadButton::South).label(), "A");
/// assert_eq!(Glyph::Button(ControllerFamily::PlayStation, GamepadButton::South).label(), "Cross");
/// assert_eq!(Glyph::Key(Key::Space).label(), "Space");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Glyph {
    /// A keyboard key.
    Key(Key),
    /// A mouse button.
    Mouse(MouseButton),
    /// A gamepad button, labelled for a family.
    Button(ControllerFamily, GamepadButton),
    /// A whole stick (a movement or aim action).
    Stick(ControllerFamily, GamepadStick),
    /// One stick direction or a trigger's travel (an axis action).
    Axis(ControllerFamily, GamepadAxis),
    /// A turn of the mouse's wheel.
    Wheel(WheelStep),
    /// The mouse moved about (a look or aim action).
    MouseMotion,
}

/// Cells per family in the atlas: buttons, then sticks, then axes.
const PER_FAMILY: usize = GamepadButton::COUNT + 2 + GamepadAxis::COUNT;
/// Where the gamepad cells start.
const PAD_START: usize = Key::COUNT + MouseButton::COUNT;
/// Every glyph's cell count.
#[doc(hidden)]
pub const GLYPH_COUNT: usize = WHEEL_START + WheelStep::ALL.len() + 1;
/// Where the wheel's cells start; the moving mouse is after them.
const WHEEL_START: usize = PAD_START + ControllerFamily::ALL.len() * PER_FAMILY;

fn family_index(family: ControllerFamily) -> usize {
    ControllerFamily::ALL.iter().position(|&f| f == family).unwrap_or(0)
}

impl Glyph {
    /// Every glyph, in atlas order: keys, mouse buttons, then each family's
    /// buttons, sticks and axes, then the wheel's steps and the moving mouse.
    ///
    /// ```
    /// let n = ponko::input::Glyph::all().count();
    /// assert!(n > 150);
    /// ```
    pub fn all() -> impl Iterator<Item = Glyph> {
        let keys = Key::ALL.into_iter().map(Glyph::Key);
        let mouse = MouseButton::ALL.into_iter().map(Glyph::Mouse);
        let pads = ControllerFamily::ALL.into_iter().flat_map(|f| {
            GamepadButton::ALL
                .into_iter()
                .map(move |b| Glyph::Button(f, b))
                .chain([GamepadStick::Left, GamepadStick::Right].map(|s| Glyph::Stick(f, s)))
                .chain(GamepadAxis::ALL.into_iter().map(move |a| Glyph::Axis(f, a)))
        });
        let wheel = WheelStep::ALL.into_iter().map(Glyph::Wheel);
        keys.chain(mouse).chain(pads).chain(wheel).chain([Glyph::MouseMotion])
    }

    /// The glyph's cell number in a `GlyphAtlas` (its place in [`all`](Self::all)).
    #[doc(hidden)]
    pub fn index(self) -> usize {
        match self {
            Glyph::Key(k) => k as usize,
            Glyph::Mouse(b) => Key::COUNT + b as usize,
            Glyph::Button(f, b) => PAD_START + family_index(f) * PER_FAMILY + b as usize,
            Glyph::Stick(f, s) => {
                PAD_START + family_index(f) * PER_FAMILY + GamepadButton::COUNT + usize::from(s == GamepadStick::Right)
            }
            Glyph::Axis(f, a) => PAD_START + family_index(f) * PER_FAMILY + GamepadButton::COUNT + 2 + a as usize,
            Glyph::Wheel(step) => WHEEL_START + step as usize,
            Glyph::MouseMotion => WHEEL_START + WheelStep::ALL.len(),
        }
    }

    /// The name a player reads: "A", "Cross", "Space", "Left Mouse", "LB",
    /// "Left Stick". Text-only prompts and screen readers use it.
    ///
    /// ```
    /// use ponko::input::{ControllerFamily, GamepadButton, Glyph};
    /// assert_eq!(Glyph::Button(ControllerFamily::Nintendo, GamepadButton::South).label(), "B");
    /// assert_eq!(Glyph::Button(ControllerFamily::Generic, GamepadButton::South).label(), "South");
    /// ```
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Glyph::Key(k) => key_label(k).0,
            Glyph::Mouse(b) => match b {
                MouseButton::Left => "Left Mouse",
                MouseButton::Right => "Right Mouse",
                MouseButton::Middle => "Middle Mouse",
                MouseButton::Back => "Mouse Back",
                MouseButton::Forward => "Mouse Forward",
            },
            Glyph::Wheel(step) => match step {
                WheelStep::Up => "Wheel Up",
                WheelStep::Down => "Wheel Down",
                WheelStep::Left => "Wheel Left",
                WheelStep::Right => "Wheel Right",
            },
            Glyph::MouseMotion => "Mouse",
            Glyph::Button(f, b) => button_label(f, b).0,
            Glyph::Stick(_, GamepadStick::Left) => "Left Stick",
            Glyph::Stick(_, GamepadStick::Right) => "Right Stick",
            Glyph::Axis(f, a) => match a {
                GamepadAxis::LeftStickX => "Left Stick X",
                GamepadAxis::LeftStickY => "Left Stick Y",
                GamepadAxis::RightStickX => "Right Stick X",
                GamepadAxis::RightStickY => "Right Stick Y",
                GamepadAxis::LeftTrigger => button_label(f, GamepadButton::LeftTrigger).0,
                GamepadAxis::RightTrigger => button_label(f, GamepadButton::RightTrigger).0,
            },
        }
    }

    /// A stable name for the glyph, usable as a rich-text image name:
    /// `key.space`, `mouse.left`, `pad.xbox.south`, `stick.generic.left`,
    /// `axis.playstation.right_trigger`, `wheel.up`, `mouse.move`.
    ///
    /// ```
    /// use ponko::input::{ControllerFamily, GamepadButton, Glyph};
    /// assert_eq!(Glyph::Button(ControllerFamily::Xbox, GamepadButton::South).name(), "pad.xbox.south");
    /// ```
    #[must_use]
    pub fn name(self) -> String {
        let snake = |debug: String| {
            let mut out = String::new();
            for (i, ch) in debug.chars().enumerate() {
                if ch.is_ascii_uppercase() && i > 0 {
                    out.push('_');
                }
                out.push(ch.to_ascii_lowercase());
            }
            out
        };
        match self {
            Glyph::Key(k) => format!("key.{}", snake(format!("{k:?}"))),
            Glyph::Mouse(b) => format!("mouse.{}", snake(format!("{b:?}"))),
            Glyph::Wheel(step) => format!("wheel.{}", snake(format!("{step:?}"))),
            Glyph::MouseMotion => "mouse.move".to_string(),
            Glyph::Button(f, b) => format!("pad.{}.{}", f.name(), snake(format!("{b:?}"))),
            Glyph::Stick(f, s) => format!("stick.{}.{}", f.name(), snake(format!("{s:?}"))),
            Glyph::Axis(f, a) => format!("axis.{}.{}", f.name(), snake(format!("{a:?}"))),
        }
    }
}

/// A key's long label and the short one drawn on its cap.
pub(crate) fn key_label(k: Key) -> (&'static str, &'static str) {
    use Key as K;
    macro_rules! same {
        ($s:literal) => {
            ($s, $s)
        };
    }
    match k {
        K::A => same!("A"),
        K::B => same!("B"),
        K::C => same!("C"),
        K::D => same!("D"),
        K::E => same!("E"),
        K::F => same!("F"),
        K::G => same!("G"),
        K::H => same!("H"),
        K::I => same!("I"),
        K::J => same!("J"),
        K::K => same!("K"),
        K::L => same!("L"),
        K::M => same!("M"),
        K::N => same!("N"),
        K::O => same!("O"),
        K::P => same!("P"),
        K::Q => same!("Q"),
        K::R => same!("R"),
        K::S => same!("S"),
        K::T => same!("T"),
        K::U => same!("U"),
        K::V => same!("V"),
        K::W => same!("W"),
        K::X => same!("X"),
        K::Y => same!("Y"),
        K::Z => same!("Z"),
        K::Num0 => same!("0"),
        K::Num1 => same!("1"),
        K::Num2 => same!("2"),
        K::Num3 => same!("3"),
        K::Num4 => same!("4"),
        K::Num5 => same!("5"),
        K::Num6 => same!("6"),
        K::Num7 => same!("7"),
        K::Num8 => same!("8"),
        K::Num9 => same!("9"),
        K::F1 => same!("F1"),
        K::F2 => same!("F2"),
        K::F3 => same!("F3"),
        K::F4 => same!("F4"),
        K::F5 => same!("F5"),
        K::F6 => same!("F6"),
        K::F7 => same!("F7"),
        K::F8 => same!("F8"),
        K::F9 => same!("F9"),
        K::F10 => same!("F10"),
        K::F11 => same!("F11"),
        K::F12 => same!("F12"),
        K::Up => ("Up", ""),
        K::Down => ("Down", ""),
        K::Left => ("Left", ""),
        K::Right => ("Right", ""),
        K::Space => same!("Space"),
        K::Enter => same!("Enter"),
        K::Escape => ("Escape", "Esc"),
        K::Tab => same!("Tab"),
        K::Backspace => ("Backspace", "Bksp"),
        K::CapsLock => ("Caps Lock", "Caps"),
        K::Insert => ("Insert", "Ins"),
        K::Delete => ("Delete", "Del"),
        K::Home => same!("Home"),
        K::End => same!("End"),
        K::PageUp => ("Page Up", "PgUp"),
        K::PageDown => ("Page Down", "PgDn"),
        K::LeftShift => ("Left Shift", "Shift"),
        K::RightShift => ("Right Shift", "Shift"),
        K::LeftCtrl => ("Left Ctrl", "Ctrl"),
        K::RightCtrl => ("Right Ctrl", "Ctrl"),
        K::LeftAlt => ("Left Alt", "Alt"),
        K::RightAlt => ("Right Alt", "Alt"),
        K::LeftSuper => ("Left Super", "Super"),
        K::RightSuper => ("Right Super", "Super"),
        K::Minus => same!("-"),
        K::Equal => same!("="),
        K::LeftBracket => same!("["),
        K::RightBracket => same!("]"),
        K::Backslash => same!("\\"),
        K::Semicolon => same!(";"),
        K::Apostrophe => same!("'"),
        K::Backquote => same!("`"),
        K::Comma => same!(","),
        K::Period => same!("."),
        K::Slash => same!("/"),
        K::Numpad0 => ("Numpad 0", "N0"),
        K::Numpad1 => ("Numpad 1", "N1"),
        K::Numpad2 => ("Numpad 2", "N2"),
        K::Numpad3 => ("Numpad 3", "N3"),
        K::Numpad4 => ("Numpad 4", "N4"),
        K::Numpad5 => ("Numpad 5", "N5"),
        K::Numpad6 => ("Numpad 6", "N6"),
        K::Numpad7 => ("Numpad 7", "N7"),
        K::Numpad8 => ("Numpad 8", "N8"),
        K::Numpad9 => ("Numpad 9", "N9"),
        K::NumpadAdd => ("Numpad +", "N+"),
        K::NumpadSubtract => ("Numpad -", "N-"),
        K::NumpadMultiply => ("Numpad *", "N*"),
        K::NumpadDivide => ("Numpad /", "N/"),
        K::NumpadDecimal => ("Numpad .", "N."),
        K::NumpadEnter => ("Numpad Enter", "NEnt"),
    }
}

/// A gamepad button's label for a family, and the text drawn on it ("" for
/// buttons drawn as shapes).
#[doc(hidden)]
pub fn button_label(f: ControllerFamily, b: GamepadButton) -> (&'static str, &'static str) {
    use ControllerFamily as F;
    use GamepadButton as B;
    match (f, b) {
        (F::Xbox, B::South) => ("A", "A"),
        (F::Xbox, B::East) => ("B", "B"),
        (F::Xbox, B::North) => ("Y", "Y"),
        (F::Xbox, B::West) => ("X", "X"),
        (F::PlayStation, B::South) => ("Cross", ""),
        (F::PlayStation, B::East) => ("Circle", ""),
        (F::PlayStation, B::North) => ("Triangle", ""),
        (F::PlayStation, B::West) => ("Square", ""),
        (F::Nintendo, B::South) => ("B", "B"),
        (F::Nintendo, B::East) => ("A", "A"),
        (F::Nintendo, B::North) => ("X", "X"),
        (F::Nintendo, B::West) => ("Y", "Y"),
        (_, B::South) => ("South", ""),
        (_, B::East) => ("East", ""),
        (_, B::North) => ("North", ""),
        (_, B::West) => ("West", ""),
        (F::PlayStation, B::LeftBumper) => ("L1", "L1"),
        (F::PlayStation, B::RightBumper) => ("R1", "R1"),
        (F::PlayStation, B::LeftTrigger) => ("L2", "L2"),
        (F::PlayStation, B::RightTrigger) => ("R2", "R2"),
        (F::Nintendo, B::LeftBumper) => ("L", "L"),
        (F::Nintendo, B::RightBumper) => ("R", "R"),
        (F::Nintendo, B::LeftTrigger) => ("ZL", "ZL"),
        (F::Nintendo, B::RightTrigger) => ("ZR", "ZR"),
        (_, B::LeftBumper) => ("LB", "LB"),
        (_, B::RightBumper) => ("RB", "RB"),
        (_, B::LeftTrigger) => ("LT", "LT"),
        (_, B::RightTrigger) => ("RT", "RT"),
        (F::Xbox, B::Select) => ("View", "View"),
        (F::Xbox, B::Start) => ("Menu", "Menu"),
        (F::PlayStation, B::Select) => ("Share", "Share"),
        (F::PlayStation, B::Start) => ("Options", "Opts"),
        (F::Nintendo, B::Select) => ("Minus", "-"),
        (F::Nintendo, B::Start) => ("Plus", "+"),
        (_, B::Select) => ("Select", "Sel"),
        (_, B::Start) => ("Start", "Start"),
        (F::PlayStation, B::LeftStick) => ("L3", "L3"),
        (F::PlayStation, B::RightStick) => ("R3", "R3"),
        (_, B::LeftStick) => ("Left Stick Press", "LS"),
        (_, B::RightStick) => ("Right Stick Press", "RS"),
        (_, B::DPadUp) => ("D-Pad Up", ""),
        (_, B::DPadDown) => ("D-Pad Down", ""),
        (_, B::DPadLeft) => ("D-Pad Left", ""),
        (_, B::DPadRight) => ("D-Pad Right", ""),
        (_, B::Touchpad) => ("Touchpad", ""),
    }
}

/// The glyphs of one action's binding: at most four (a WASD movement
/// action is four keys; most actions are one glyph). A fixed-size value,
/// so looking prompts up every frame allocates nothing.
///
/// ```
/// use ponko::input::{Glyph, Glyphs};
/// use ponko::prelude::*;
/// let none = Glyphs::default();
/// assert!(none.is_empty());
/// assert_eq!(none.to_string(), "");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Glyphs {
    items: [Option<Glyph>; 4],
}

impl Glyphs {
    fn push(&mut self, glyph: Glyph) {
        if let Some(slot) = self.items.iter_mut().find(|s| s.is_none()) {
            *slot = Some(glyph);
        }
    }

    /// Up to four glyphs from a list (the rest are dropped): a prompt
    /// for something that isn't an action.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::input::{Glyph, Glyphs};
    /// let g = Glyphs::from_slice(&[Glyph::Key(Key::LeftShift), Glyph::Key(Key::W)]);
    /// assert_eq!(g.to_string(), "Left Shift/W");
    /// ```
    #[must_use]
    pub fn from_slice(glyphs: &[Glyph]) -> Self {
        let mut out = Self::default();
        for &g in glyphs {
            out.push(g);
        }
        out
    }

    /// How many glyphs.
    ///
    /// ```
    /// assert_eq!(ponko::input::Glyphs::default().len(), 0);
    /// ```
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.iter().flatten().count()
    }

    /// Whether there are none: the action has no binding on that device.
    ///
    /// ```
    /// assert!(ponko::input::Glyphs::default().is_empty());
    /// ```
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items[0].is_none()
    }

    /// The glyphs, in reading order.
    ///
    /// ```
    /// assert_eq!(ponko::input::Glyphs::default().iter().count(), 0);
    /// ```
    pub fn iter(&self) -> impl Iterator<Item = Glyph> + '_ {
        self.items.iter().flatten().copied()
    }

    /// The first glyph, if any.
    ///
    /// ```
    /// assert_eq!(ponko::input::Glyphs::default().first(), None);
    /// ```
    #[must_use]
    pub fn first(&self) -> Option<Glyph> {
        self.items[0]
    }
}

/// The labels joined with `/` ("W/A/S/D", "A", "Left Mouse"): a text-only
/// prompt.
impl std::fmt::Display for Glyphs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (i, g) in self.iter().enumerate() {
            if i > 0 {
                f.write_str("/")?;
            }
            f.write_str(g.label())?;
        }
        Ok(())
    }
}

/// Button prompts: an action's binding as glyphs.
impl Input {
    /// The glyphs that show `action`'s binding on the device used last
    /// ([`last_device`](Self::last_device)): its key or mouse button after
    /// keyboard or mouse input, its gamepad button labelled for that pad's
    /// family after gamepad input. Empty when the action has no binding on
    /// that kind of device (or isn't installed). Allocates nothing.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::actions::InputEvent;
    /// use ponko::input::{Gamepad, GamepadButton};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let pad = Gamepad::from_slot(0).unwrap();
    ///     let mut map = ActionMap::default();
    ///     map.set("jump", Action::Button(vec![
    ///         ButtonBinding::Key(Key::Space),
    ///         ButtonBinding::Gamepad { pad: GamepadSelector::Any, button: GamepadButton::South },
    ///     ]));
    ///     ctx.input.set_actions(map);
    ///     assert_eq!(ctx.input.action_glyphs("jump").to_string(), "Space");
    ///     ctx.input.feed(InputEvent::GamepadButton(pad, GamepadButton::East, true));
    ///     assert_eq!(ctx.input.action_glyphs("jump").to_string(), "South", "an unnamed pad is generic");
    /// });
    /// ```
    #[must_use]
    pub fn action_glyphs(&self, action: impl ActionRef) -> Glyphs {
        self.action_glyphs_for(action, self.last_device())
    }

    /// The glyphs that show `action`'s binding on `device`: a player's own
    /// prompts in local multiplayer ([`player_device`](Self::player_device)).
    /// For a pad, a binding that reads it is preferred, then one for another
    /// pad (a map made for player one still shows the right button).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::input::InputDevice;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let mut map = ActionMap::default();
    ///     map.set("move", Action::Axis2(vec![Axis2Binding::Keys { left: Key::A, right: Key::D, up: Key::W, down: Key::S }]));
    ///     ctx.input.set_actions(map);
    ///     assert_eq!(ctx.input.action_glyphs_for("move", InputDevice::KeyboardMouse).to_string(), "W/A/S/D");
    /// });
    /// ```
    #[must_use]
    pub fn action_glyphs_for(&self, action: impl ActionRef, device: InputDevice) -> Glyphs {
        self.glyphs_on(action, device, None)
    }

    /// The glyphs of `action` on `device`, as everybody or one player has it bound.
    #[doc(hidden)]
    pub fn glyphs_on(&self, action: impl ActionRef, device: InputDevice, player: Option<usize>) -> Glyphs {
        let slot = action.slot(&self.actions);
        let Some(action) = slot.and_then(|slot| self.actions.binding_at(slot, player)) else {
            return Glyphs::default();
        };
        match device {
            InputDevice::Gamepad(pad) => {
                let mine = |p: GamepadSelector| p.matches(pad, &self.controllers.players);
                pad_glyphs(action, mine, self.gamepad_family(pad))
            }
            InputDevice::KeyboardHalf(half) => {
                // Their half's keys, or a key bound for this player alone.
                let shown = keyboard_glyphs(action, |k| half.has(k));
                if shown.is_empty() {
                    keyboard_glyphs(action, |_| true)
                } else {
                    shown
                }
            }
            InputDevice::KeyboardMouse => keyboard_glyphs(action, |_| true),
        }
    }
}

fn keyboard_glyphs(action: &Action, has: impl Fn(Key) -> bool) -> Glyphs {
    for b in action.buttons() {
        if let ButtonBinding::Together { hold, press } = b
            && let (ButtonBinding::Key(hold), ButtonBinding::Key(press)) = (&**hold, &**press)
            && has(*press)
        {
            return Glyphs::from_slice(&[Glyph::Key(*hold), Glyph::Key(*press)]);
        }
        match *b.pressed() {
            ButtonBinding::Key(k) if has(k) => return Glyphs::from_slice(&[Glyph::Key(k)]),
            ButtonBinding::Mouse(m) => return Glyphs::from_slice(&[Glyph::Mouse(m)]),
            ButtonBinding::Wheel(step) => return Glyphs::from_slice(&[Glyph::Wheel(step)]),
            _ => {}
        }
    }
    for a in action.axes() {
        if let AxisBinding::Keys { negative, positive } = *a
            && has(negative)
            && has(positive)
        {
            return Glyphs::from_slice(&[Glyph::Key(negative), Glyph::Key(positive)]);
        }
    }
    for a in action.axes2() {
        if let Axis2Binding::Keys { left, right, up, down } = *a
            && [left, right, up, down].into_iter().all(&has)
        {
            return Glyphs::from_slice(&[Glyph::Key(up), Glyph::Key(left), Glyph::Key(down), Glyph::Key(right)]);
        }
    }
    for a in action.axes() {
        if let AxisBinding::Wheel { axis, .. } = *a {
            return Glyphs::from_slice(&axis.steps().map(Glyph::Wheel));
        }
    }
    if action.axes2().iter().any(|a| matches!(a, Axis2Binding::Mouse { .. })) {
        return Glyphs::from_slice(&[Glyph::MouseMotion]);
    }
    Glyphs::default()
}

fn pad_glyphs(action: &Action, mine: impl Fn(GamepadSelector) -> bool, family: ControllerFamily) -> Glyphs {
    // A binding that reads this pad first, then one for another.
    for only_mine in [true, false] {
        for b in action.buttons() {
            if let ButtonBinding::Gamepad { pad: p, button } = *b.pressed()
                && (!only_mine || mine(p))
            {
                return Glyphs::from_slice(&[Glyph::Button(family, button)]);
            }
        }
        for a in action.axes() {
            if let AxisBinding::Gamepad { pad: p, axis, .. } = *a
                && (!only_mine || mine(p))
            {
                return Glyphs::from_slice(&[Glyph::Axis(family, axis)]);
            }
            if let AxisBinding::Buttons {
                pad: p,
                negative,
                positive,
            } = *a
                && (!only_mine || mine(p))
            {
                return Glyphs::from_slice(&[Glyph::Button(family, negative), Glyph::Button(family, positive)]);
            }
        }
        for a in action.axes2() {
            if let Axis2Binding::Gamepad { pad: p, stick, .. } = *a
                && (!only_mine || mine(p))
            {
                return Glyphs::from_slice(&[Glyph::Stick(family, stick)]);
            }
            if let Axis2Binding::Buttons {
                pad: p,
                left,
                right,
                up,
                down,
            } = *a
                && (!only_mine || mine(p))
            {
                return Glyphs::from_slice(&[up, left, down, right].map(|b| Glyph::Button(family, b)));
            }
        }
    }
    Glyphs::default()
}
