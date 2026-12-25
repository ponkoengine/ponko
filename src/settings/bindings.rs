//! The player's own keys and buttons: which slot of an action holds what,
//! what is taken, and the changes that are saved.

use super::Settings;
use crate::actions::{Action, ActionMap, Axis2Binding, AxisBinding, ButtonBinding, GamepadSelector, PressedInput};
use crate::input::{GamepadAxis, GamepadStick, InputDevice, Key};

/// Which part of an action a key is for.
///
/// A button action has one part, [`Whole`](Self::Whole). An axis has a key
/// for each end, and a vector four, so an options page shows "Move" as four
/// rows.
/// ```
/// use ponko::prelude::*;
/// use ponko::settings::BindingPart;
/// assert_eq!(BindingPart::of(&Action::button(Key::Space)), [BindingPart::Whole]);
/// assert_eq!(BindingPart::of(&Action::move2d()).len(), 4);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BindingPart {
    /// All of a button action.
    Whole,
    /// The end of an axis that counts down.
    Negative,
    /// The end that counts up.
    Positive,
    /// Up, of a vector.
    Up,
    /// Left, of a vector.
    Left,
    /// Down, of a vector.
    Down,
    /// Right, of a vector.
    Right,
}

impl BindingPart {
    /// The parts of `action`, in the order a page shows them.
    pub fn of(action: &Action) -> &'static [Self] {
        match action {
            Action::Button(_) => &[Self::Whole],
            Action::Axis(_) => &[Self::Negative, Self::Positive],
            Action::Axis2(_) => &[Self::Up, Self::Left, Self::Down, Self::Right],
            _ => &[],
        }
    }
}

/// What a binding is on: an options page has a column for each.
/// ```
/// use ponko::settings::BindingDevice;
/// assert_ne!(BindingDevice::Keyboard, BindingDevice::Controller);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BindingDevice {
    /// The keyboard and the mouse.
    Keyboard,
    /// A gamepad.
    Controller,
}

impl BindingDevice {
    /// Whether `binding` is on it.
    fn has(self, binding: &ButtonBinding) -> bool {
        match binding.pressed() {
            ButtonBinding::Key(_) | ButtonBinding::Mouse(_) | ButtonBinding::Wheel(_) => self == Self::Keyboard,
            ButtonBinding::Gamepad { .. } => self == Self::Controller,
            _ => false,
        }
    }
}

/// Why [`Settings::rebind`] left everything as it was.
/// ```
/// use ponko::prelude::*;
/// use ponko::settings::RebindError;
/// Game::new("t", 1, 1).setup(|ctx| {
///     ctx.input.set_action("dash", Action::button(Key::K));
///     ctx.input.set_action("jump", Action::button(Key::Space));
/// }).run_headless_with(0, |ctx| {
///     let error = ctx.settings.rebind("jump", Key::K).unwrap_err();
///     assert!(matches!(&error, RebindError::Taken { by, .. } if by == &["dash"]));
///     assert_eq!(error.to_string(), "K is already \"dash\"");
/// });
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum RebindError {
    /// Other actions use it.
    Taken {
        /// The key or button.
        input: ButtonBinding,
        /// The actions that have it, by name.
        by: Vec<String>,
    },
    /// The game keeps it for itself ([`Settings::reserve`]).
    Reserved(ButtonBinding),
    /// There is no action of this name, or it has no such part.
    NoSuchAction(String),
    /// This part of the action takes a key, or a controller's button, and got
    /// something else: a movement direction can't be a mouse button.
    WrongKind(ButtonBinding),
}

impl std::fmt::Display for RebindError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names = crate::input::binding_names::BindingNames::default();
        match self {
            Self::Taken { input, by } => {
                write!(f, "{} is already \"{}\"", names.button(input), by.join("\", \""))
            }
            Self::Reserved(input) => write!(f, "{} can't be changed", names.button(input)),
            Self::NoSuchAction(name) => write!(f, "there is no action \"{name}\" with this part"),
            Self::WrongKind(input) => write!(f, "{} can't be used for this", names.button(input)),
        }
    }
}

impl std::error::Error for RebindError {}

/// The game's bindings, and what the player changed.
#[derive(Debug, Default)]
pub(super) struct Bindings {
    /// What the game set.
    defaults: ActionMap,
    /// What the player bound otherwise: what is saved.
    pub(super) changes: ActionMap,
    /// Both together: what is installed.
    now: ActionMap,
    /// What no action may take.
    reserved: Vec<ButtonBinding>,
    /// `now` changed and isn't installed yet.
    pub(super) changed: bool,
}

impl Bindings {
    pub(super) fn defaults(&self) -> &ActionMap {
        &self.defaults
    }

    pub(super) fn now(&self) -> &ActionMap {
        &self.now
    }

    /// The game set `map`, all of it or only the actions in `names`. Gives
    /// back what to install when the player changed some of it.
    pub(super) fn game_set(&mut self, map: &ActionMap, names: Option<&[String]>) -> Option<&ActionMap> {
        match names {
            None => {
                let old = std::mem::replace(&mut self.defaults, map.clone());
                // A map the game took from the input service holds the
                // player's keys too: those aren't the game's own.
                for (name, action) in self.changes.iter() {
                    if map.get(name) == Some(action)
                        && let Some(default) = old.get(name)
                    {
                        self.defaults.set(name, default.clone());
                    }
                }
            }
            Some(names) => {
                for name in names {
                    match map.get(name) {
                        Some(action) => self.defaults.set(name.clone(), action.clone()),
                        None => self.defaults.remove(name),
                    }
                }
            }
        }
        self.lay_over();
        (self.now != *map).then_some(&self.now)
    }

    fn lay_over(&mut self) {
        self.now = self.defaults.clone();
        // A name the game doesn't have (yet) stays in the file.
        self.now.apply_saved(&self.changes);
    }

    fn set(&mut self, name: &str, action: Action) {
        if self.defaults.get(name) == Some(&action) {
            self.changes.remove(name);
        } else {
            self.changes.set(name, action.clone());
        }
        self.now.set(name, action);
        self.changed = true;
    }

    /// Back to the game's own keys: of one action, or of all.
    pub(super) fn reset(&mut self, name: Option<&str>) {
        match name {
            Some(name) => {
                self.changes.remove(name);
            }
            None => self.changes = ActionMap::default(),
        }
        self.lay_over();
        self.changed = true;
    }
}

/// What `action` has for `part` on `device`.
fn bound(action: &Action, part: BindingPart, device: BindingDevice) -> Option<PressedInput> {
    let pad_button = |pad, button| ButtonBinding::Gamepad { pad, button }.into();
    let keyboard = device == BindingDevice::Keyboard;
    match action {
        Action::Button(list) => list.iter().find(|b| device.has(b)).cloned().map(Into::into),
        Action::Axis(list) => list.iter().find_map(|b| match *b {
            AxisBinding::Keys { negative, positive } if keyboard => match part {
                BindingPart::Negative => Some(negative.into()),
                BindingPart::Positive => Some(positive.into()),
                _ => None,
            },
            AxisBinding::Buttons {
                pad,
                negative,
                positive,
            } if !keyboard => match part {
                BindingPart::Negative => Some(pad_button(pad, negative)),
                BindingPart::Positive => Some(pad_button(pad, positive)),
                _ => None,
            },
            AxisBinding::Gamepad { .. } if !keyboard => Some(PressedInput::Axis(b.clone())),
            _ => None,
        }),
        Action::Axis2(list) => list.iter().find_map(|b| match *b {
            Axis2Binding::Keys { left, right, up, down } if keyboard => {
                Some(four(part, [up, left, down, right])?.into())
            }
            Axis2Binding::Buttons {
                pad,
                left,
                right,
                up,
                down,
            } if !keyboard => Some(pad_button(pad, four(part, [up, left, down, right])?)),
            Axis2Binding::Gamepad { pad, stick, deadzone } if !keyboard => {
                let axis = match (stick, part) {
                    (GamepadStick::Left, BindingPart::Left | BindingPart::Right) => GamepadAxis::LeftStickX,
                    (GamepadStick::Left, _) => GamepadAxis::LeftStickY,
                    (GamepadStick::Right, BindingPart::Left | BindingPart::Right) => GamepadAxis::RightStickX,
                    (GamepadStick::Right, _) => GamepadAxis::RightStickY,
                };
                Some(PressedInput::Axis(AxisBinding::Gamepad { pad, axis, deadzone }))
            }
            _ => None,
        }),
        _ => None,
    }
}

/// The one of `[up, left, down, right]` that `part` names.
fn four<T: Copy>(part: BindingPart, [up, left, down, right]: [T; 4]) -> Option<T> {
    match part {
        BindingPart::Up => Some(up),
        BindingPart::Left => Some(left),
        BindingPart::Down => Some(down),
        BindingPart::Right => Some(right),
        _ => None,
    }
}

/// Puts `input` where `part` of `action` is on its device.
fn put(action: &mut Action, part: BindingPart, input: &ButtonBinding) -> bool {
    match action {
        Action::Button(list) => {
            let device = if BindingDevice::Controller.has(input) {
                BindingDevice::Controller
            } else {
                BindingDevice::Keyboard
            };
            match list.iter_mut().find(|b| device.has(b)) {
                // One that is held for a while stays so, with the new key.
                Some(there) => *there.pressed_mut() = input.clone(),
                // In front: the first is the one a prompt shows.
                None if device == BindingDevice::Keyboard => list.insert(0, input.clone()),
                None => list.push(input.clone()),
            }
            true
        }
        Action::Axis(list) => {
            for b in list.iter_mut() {
                let place = match (b, input) {
                    (AxisBinding::Keys { negative, positive }, ButtonBinding::Key(key)) => {
                        swap_in(part, negative, positive, *key)
                    }
                    (AxisBinding::Buttons { negative, positive, .. }, ButtonBinding::Gamepad { button, .. }) => {
                        swap_in(part, negative, positive, *button)
                    }
                    _ => false,
                };
                if place {
                    return true;
                }
            }
            false
        }
        Action::Axis2(list) => {
            for b in list.iter_mut() {
                match (b, input) {
                    (Axis2Binding::Keys { left, right, up, down }, ButtonBinding::Key(key)) => {
                        if let Some(place) = place(part, [up, left, down, right]) {
                            *place = *key;
                            return true;
                        }
                    }
                    (
                        Axis2Binding::Buttons {
                            left, right, up, down, ..
                        },
                        ButtonBinding::Gamepad { button, .. },
                    ) => {
                        if let Some(place) = place(part, [up, left, down, right]) {
                            *place = *button;
                            return true;
                        }
                    }
                    _ => {}
                }
            }
            false
        }
        _ => false,
    }
}

fn place<T>(part: BindingPart, [up, left, down, right]: [&mut T; 4]) -> Option<&mut T> {
    match part {
        BindingPart::Up => Some(up),
        BindingPart::Left => Some(left),
        BindingPart::Down => Some(down),
        BindingPart::Right => Some(right),
        _ => None,
    }
}

fn swap_in<T>(part: BindingPart, negative: &mut T, positive: &mut T, new: T) -> bool {
    match part {
        BindingPart::Negative => *negative = new,
        BindingPart::Positive => *positive = new,
        _ => return false,
    }
    true
}

/// Takes `input` out of `action`, with `instead` in its place if there is one.
fn take_out(action: &mut Action, input: &ButtonBinding, instead: Option<&ButtonBinding>) {
    if let Action::Button(list) = action {
        match (list.iter().position(|b| b.pressed() == input), instead) {
            (Some(at), Some(instead)) => *list[at].pressed_mut() = instead.clone(),
            (Some(at), None) => {
                list.remove(at);
            }
            _ => {}
        }
        return;
    }
    // A direction can't be without a key: it keeps this one when there is
    // nothing to give it.
    let Some(instead) = instead else { return };
    for &part in BindingPart::of(action) {
        for device in [BindingDevice::Keyboard, BindingDevice::Controller] {
            if bound(action, part, device) == Some(input.clone().into()) {
                put(action, part, instead);
                return;
            }
        }
    }
}

/// `input` on any controller: a press names the one it came from.
fn on_any_pad(input: ButtonBinding) -> ButtonBinding {
    match input {
        ButtonBinding::Gamepad { button, .. } => ButtonBinding::Gamepad {
            pad: GamepadSelector::Any,
            button,
        },
        other => other,
    }
}

/// Rebinding.
impl Settings {
    /// The key or button an action has on a device; `None` when it has none
    /// there. A movement that is on a stick gives the stick's axis, which
    /// can't be rebound.
    ///
    /// [`Ctx::binding_label`](crate::ctx::Ctx::binding_label) says what the
    /// player calls it.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::settings::{BindingDevice, BindingPart};
    /// Game::new("t", 1, 1).setup(|ctx| ctx.input.set_action("move", Action::move2d())).run_headless_with(0, |ctx| {
    ///     let up = ctx.settings.binding("move", BindingPart::Up, BindingDevice::Keyboard);
    ///     assert_eq!(up, Some(Key::W.into()));
    /// });
    /// ```
    pub fn binding(&self, action: &str, part: BindingPart, device: BindingDevice) -> Option<PressedInput> {
        bound(self.bindings.now.get(action)?, part, device)
    }

    /// The bindings as they are now: the game's, with the player's changes.
    /// The same as [`ctx.input.actions()`](crate::input::Input::actions),
    /// and a change made here is in both when the system that made it is done.
    pub fn bindings(&self) -> &ActionMap {
        &self.bindings.now
    }

    /// Whether the player changed the keys of `action`.
    pub fn is_rebound(&self, action: &str) -> bool {
        self.bindings.changes.get(action).is_some()
    }

    /// Keeps `inputs` for the game: no action can be given them by the
    /// player. An action that has one from the start keeps it.
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("t", 1, 1).setup(|ctx| {
    ///     ctx.input.set_action("jump", Action::button(Key::Space));
    ///     ctx.settings.reserve((Key::F5, Key::F9)); // save and load
    /// }).run_headless_with(0, |ctx| {
    ///     assert!(ctx.settings.rebind("jump", Key::F5).is_err());
    /// });
    /// ```
    pub fn reserve(&mut self, inputs: impl crate::actions::Bindings<ButtonBinding>) {
        let Action::Button(inputs) = Action::button(inputs) else {
            return;
        };
        for input in inputs {
            let input = on_any_pad(input);
            if !self.bindings.reserved.contains(&input) {
                self.bindings.reserved.push(input);
            }
        }
    }

    /// Gives a button action another key, mouse button or controller button.
    /// It takes the place of the one the action had on the same device; its
    /// other sources stay.
    ///
    /// A key that another action of the same
    /// [group](crate::actions::ActionMap::group) has is refused, unless it is
    /// the game's own default for this one. [`rebind_and_swap`](Self::rebind_and_swap) gives
    /// the other action this one's old key.
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("t", 1, 1).setup(|ctx| {
    ///     ctx.input.set_action("jump", Action::button((Key::Space, GamepadButton::South)));
    /// }).run_headless_with(1, |ctx| {
    ///     ctx.settings.rebind("jump", Key::K).unwrap();
    ///     let now = ctx.settings.bindings().get("jump");
    ///     assert_eq!(now, Some(&Action::button((Key::K, GamepadButton::South))));
    /// });
    /// ```
    ///
    /// # Errors
    /// [`RebindError`] says why nothing changed.
    pub fn rebind(&mut self, action: &str, input: impl Into<ButtonBinding>) -> Result<(), RebindError> {
        self.rebind_part(action, BindingPart::Whole, input)
    }

    /// [`rebind`](Self::rebind) for one part of an axis or a movement: another
    /// key for up.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::settings::{BindingDevice, BindingPart};
    /// Game::new("t", 1, 1).setup(|ctx| ctx.input.set_action("move", Action::move2d())).run_headless_with(0, |ctx| {
    ///     ctx.settings.rebind_part("move", BindingPart::Up, Key::E).unwrap();
    ///     let up = ctx.settings.binding("move", BindingPart::Up, BindingDevice::Keyboard);
    ///     assert_eq!(up, Some(Key::E.into()));
    /// });
    /// ```
    ///
    /// # Errors
    /// [`RebindError`] says why nothing changed.
    pub fn rebind_part(
        &mut self,
        action: &str,
        part: BindingPart,
        input: impl Into<ButtonBinding>,
    ) -> Result<(), RebindError> {
        self.put_binding(action, part, on_any_pad(input.into()), false)
    }

    /// [`rebind_part`](Self::rebind_part) that takes the key from the action
    /// that has it, and gives that one the old key in exchange.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::settings::BindingPart;
    /// Game::new("t", 1, 1).setup(|ctx| {
    ///     ctx.input.set_action("dash", Action::button(Key::K));
    ///     ctx.input.set_action("jump", Action::button(Key::Space));
    /// }).run_headless_with(0, |ctx| {
    ///     ctx.settings.rebind_and_swap("jump", BindingPart::Whole, Key::K).unwrap();
    ///     assert_eq!(ctx.settings.bindings().get("dash"), Some(&Action::button(Key::Space)));
    /// });
    /// ```
    ///
    /// # Errors
    /// [`RebindError`], but never [`Taken`](RebindError::Taken).
    pub fn rebind_and_swap(
        &mut self,
        action: &str,
        part: BindingPart,
        input: impl Into<ButtonBinding>,
    ) -> Result<(), RebindError> {
        self.put_binding(action, part, on_any_pad(input.into()), true)
    }

    fn put_binding(
        &mut self,
        name: &str,
        part: BindingPart,
        input: ButtonBinding,
        swap: bool,
    ) -> Result<(), RebindError> {
        let no_such = || RebindError::NoSuchAction(name.to_string());
        let mut action = self.bindings.now.get(name).ok_or_else(no_such)?.clone();
        if !BindingPart::of(&action).contains(&part) {
            return Err(no_such());
        }
        let device = if BindingDevice::Controller.has(&input) {
            BindingDevice::Controller
        } else {
            BindingDevice::Keyboard
        };
        let old = bound(&action, part, device);
        if old == Some(input.clone().into()) {
            return Ok(());
        }
        let default = self.bindings.defaults.get(name);
        let usual = default.and_then(|d| bound(d, part, device));
        let usual = usual
            .as_ref()
            .and_then(PressedInput::button)
            .map(ButtonBinding::pressed)
            == Some(&input);
        if !usual && self.bindings.reserved.contains(&input) {
            return Err(RebindError::Reserved(input));
        }
        let old = old.and_then(|o| o.button().map(|b| b.pressed().clone()));
        // Two directions of one movement change places.
        if !matches!(action, Action::Button(_)) && action.inputs().contains(&input.clone().into()) {
            take_out(&mut action, &input, old.as_ref());
        }
        if !put(&mut action, part, &input) {
            return Err(RebindError::WrongKind(input));
        }
        let now = &self.bindings.now;
        let others = now.actions_using(input.clone()).into_iter();
        let others = others.filter(|&a| a != name && now.group_of(a) == now.group_of(name));
        let by: Vec<String> = others.map(String::from).collect();
        if !by.is_empty() && !usual && !swap {
            return Err(RebindError::Taken { input, by });
        }
        if swap {
            for other in by {
                if let Some(mut theirs) = self.bindings.now.get(&other).cloned() {
                    take_out(&mut theirs, &input, old.as_ref());
                    self.bindings.set(&other, theirs);
                }
            }
        }
        self.bindings.set(name, action);
        self.touched();
        Ok(())
    }

    /// Takes the keys off an action, or its controller's button.
    pub fn unbind(&mut self, action: &str, device: BindingDevice) {
        let Some(Action::Button(mut list)) = self.bindings.now.get(action).cloned() else {
            return;
        };
        list.retain(|b| !device.has(b));
        self.bindings.set(action, Action::Button(list));
        self.touched();
    }

    /// Gives one action the game's own keys back.
    pub fn reset_binding(&mut self, action: &str) {
        self.bindings.reset(Some(action));
        self.touched();
    }

    /// Gives every action the game's own keys back.
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("t", 1, 1).setup(|ctx| ctx.input.set_action("jump", Action::button(Key::Space)))
    ///     .run_headless_with(0, |ctx| {
    ///         ctx.settings.rebind("jump", Key::K).unwrap();
    ///         assert!(ctx.settings.is_rebound("jump"));
    ///         ctx.settings.reset_bindings();
    ///         assert!(!ctx.settings.is_rebound("jump"));
    ///     });
    /// ```
    pub fn reset_bindings(&mut self) {
        self.bindings.reset(None);
        self.touched();
    }

    /// The key or button that went down this frame, for `device`: what a
    /// page that listens for a key gives to [`rebind`](Self::rebind). Escape
    /// is never one, it stops listening.
    pub fn pressed_on(&self, input: &crate::input::Input, device: BindingDevice) -> Option<ButtonBinding> {
        let pressed = input.pressed_this_frame().filter_map(|p| p.button().cloned());
        let mut pressed = pressed.filter(|b| *b != ButtonBinding::Key(Key::Escape));
        pressed.find(|b| device.has(b)).map(on_any_pad)
    }
}

/// The column of an options page the device used last belongs to.
impl From<InputDevice> for BindingDevice {
    fn from(device: InputDevice) -> Self {
        match device {
            InputDevice::Gamepad(_) => Self::Controller,
            _ => Self::Keyboard,
        }
    }
}
