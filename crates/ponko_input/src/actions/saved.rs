//! A player's own bindings: what they changed, laid over the game's defaults,
//! and which actions use the same key or button.

use super::{Action, ActionMap, Axis2Binding, AxisBinding, ButtonBinding, GamepadSelector, PressedInput};
use crate::input::{GamepadAxis, GamepadButton, GamepadStick, GestureAxis};
use std::collections::BTreeMap;

/// One key, button or stick that several actions use, from
/// [`ActionMap::shared_bindings`].
/// ```
/// use ponko::prelude::*;
/// let mut map = ActionMap::default();
/// map.button("dash", Key::K);
/// map.button("jump", (Key::Space, Key::K));
/// let shared = map.shared_bindings();
/// assert_eq!(shared[0].input, PressedInput::Button(ButtonBinding::Key(Key::K)));
/// assert_eq!(shared[0].actions, ["dash", "jump"]);
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct SharedBinding {
    /// What they share.
    pub input: PressedInput,
    /// The actions, by name: two or more.
    pub actions: Vec<String>,
}

impl ActionMap {
    /// Lays the bindings a player saved over these, the game's defaults. An
    /// action the save has is bound as the player left it, to nothing if they
    /// unbound it. An action the save doesn't have, because an update added
    /// it, keeps its default.
    ///
    /// Gives back the names in the save that were left out: actions the game
    /// no longer has, or that are of another kind now (an axis that was a
    /// button). Save with [`changes_from`](Self::changes_from), so that a
    /// better default reaches everyone who never changed that action.
    /// ```
    /// use ponko::prelude::*;
    /// let mut saved = ActionMap::default();
    /// saved.button("jump", Key::J);
    /// saved.button("taunt", ()); // the player wants no key for it
    /// saved.button("fly", Key::F); // no longer in the game
    ///
    /// let mut map = ActionMap::default();
    /// map.button("jump", Key::Space);
    /// map.button("taunt", Key::T);
    /// map.button("dash", Key::K); // new in this update
    /// assert_eq!(map.apply_saved(&saved), ["fly"]);
    ///
    /// assert_eq!(map.get("jump"), Some(&Action::button(Key::J)));
    /// assert_eq!(map.get("taunt"), Some(&Action::button(())));
    /// assert_eq!(map.get("dash"), Some(&Action::button(Key::K)));
    /// ```
    pub fn apply_saved(&mut self, saved: &ActionMap) -> Vec<String> {
        let mut left_out = Vec::new();
        let takes = |map: &ActionMap, name: &str, action: &Action| {
            let default = map.bindings.get(name);
            default.is_some_and(|d| std::mem::discriminant(d) == std::mem::discriminant(action))
        };
        for (name, action) in &saved.bindings {
            if takes(self, name, action) {
                self.set(name.clone(), action.clone());
            } else {
                left_out.push(name.clone());
            }
        }
        for (&player, own) in &saved.players {
            for (name, action) in own {
                if takes(self, name, action) {
                    self.for_player(player).set(name.clone(), action.clone());
                } else if !left_out.contains(name) {
                    left_out.push(name.clone());
                }
            }
        }
        left_out
    }

    /// Only the actions that are bound otherwise than in `defaults`: what to
    /// save for a player. [`apply_saved`](Self::apply_saved) puts them back.
    /// ```
    /// use ponko::prelude::*;
    /// let mut defaults = ActionMap::default();
    /// defaults.button("jump", Key::Space);
    /// defaults.button("dash", Key::K);
    /// let mut map = defaults.clone();
    /// map.button("jump", Key::J);
    /// let changes = map.changes_from(&defaults);
    /// assert_eq!(changes.iter().map(|(name, _)| name).collect::<Vec<_>>(), ["jump"]);
    /// ```
    #[must_use]
    pub fn changes_from(&self, defaults: &ActionMap) -> ActionMap {
        let mut changes = ActionMap::default();
        for (name, action) in &self.bindings {
            if defaults.get(name) != Some(action) {
                changes.set(name.clone(), action.clone());
            }
        }
        // An action that was taken out is one without a key.
        for (name, default) in &defaults.bindings {
            if !self.bindings.contains_key(name) {
                changes.set(name.clone(), default.unbound());
            }
        }
        for (&player, own) in &self.players {
            let usual = defaults.players.get(&player);
            let own: BTreeMap<_, _> = own
                .iter()
                .filter(|(name, action)| usual.and_then(|u| u.get(*name)) != Some(action))
                .map(|(name, action)| (name.clone(), action.clone()))
                .collect();
            if !own.is_empty() {
                changes.players.insert(player, own);
            }
        }
        changes
    }

    /// The actions that use `input`, by name: a rebinding page asks before it
    /// gives a key to another one. A key counts wherever it is, also as one
    /// of the four of a movement action, and a binding for any controller
    /// uses that button of each. So does a key that is held, tapped twice or
    /// pressed with another. Bindings of [one player](Self::for_player) don't
    /// count.
    /// ```
    /// use ponko::prelude::*;
    /// let mut map = ActionMap::default();
    /// map.move2d("move");
    /// map.button("jump", (Key::Space, GamepadButton::South));
    /// assert_eq!(map.actions_using(Key::W), ["move"]);
    /// assert_eq!(map.actions_using(GamepadButton::South), ["jump"]);
    /// assert!(map.actions_using(Key::K).is_empty());
    /// ```
    pub fn actions_using(&self, input: impl Into<PressedInput>) -> Vec<&str> {
        let input = one_name(input.into());
        self.iter()
            .filter(|(_, action)| action.inputs().iter().any(|used| has(used, &input)))
            .map(|(name, _)| name)
            .collect()
    }

    /// Every key, button and stick that two or more actions of the same
    /// [`group`](Self::group) use, for a rebinding page to point out. It may
    /// be what the game wants: one key that opens a door and picks things up.
    /// A press, a [`Hold`](ButtonBinding::Hold) and a
    /// [`DoubleTap`](ButtonBinding::DoubleTap) of one key are different
    /// things. Mouse movement isn't listed, and neither are bindings of [one
    /// player](Self::for_player).
    ///
    /// See [`SharedBinding`] for an example.
    pub fn shared_bindings(&self) -> Vec<SharedBinding> {
        let mut used: Vec<(Option<&str>, SharedBinding)> = Vec::new();
        for (name, action) in self.iter() {
            let group = self.group_of(name);
            for input in action.inputs() {
                let there = used.iter_mut().find(|(of, s)| *of == group && same(&s.input, &input));
                match there {
                    Some((_, shared)) if shared.actions.iter().any(|a| a == name) => {}
                    Some((_, shared)) => shared.actions.push(name.to_string()),
                    None => {
                        let actions = vec![name.to_string()];
                        used.push((group, SharedBinding { input, actions }));
                    }
                }
            }
        }
        let shared = used.into_iter().map(|(_, shared)| shared);
        shared.filter(|shared| shared.actions.len() > 1).collect()
    }
}

impl Action {
    /// An action of the same kind with nothing bound to it.
    pub(crate) fn unbound(&self) -> Action {
        match self {
            Action::Button(_) => Action::Button(Vec::new()),
            Action::Axis(_) => Action::Axis(Vec::new()),
            Action::Axis2(_) => Action::Axis2(Vec::new()),
        }
    }

    /// Every single key, button and stick direction it reads.
    #[doc(hidden)]
    pub fn inputs(&self) -> Vec<PressedInput> {
        let mut out = Vec::new();
        let mut add = |input: PressedInput| out.push(one_name(input));
        let pad_button = |pad, button| PressedInput::Button(ButtonBinding::Gamepad { pad, button });
        let pad_axis = |pad, axis, deadzone| PressedInput::Axis(AxisBinding::Gamepad { pad, axis, deadzone });
        match self {
            Action::Button(list) => list.iter().for_each(|b| add(b.clone().into())),
            Action::Axis(list) => {
                for binding in list {
                    match *binding {
                        AxisBinding::Keys { negative, positive } => {
                            add(negative.into());
                            add(positive.into());
                        }
                        AxisBinding::Buttons {
                            pad,
                            negative,
                            positive,
                        } => {
                            add(pad_button(pad, negative));
                            add(pad_button(pad, positive));
                        }
                        ref other => add(PressedInput::Axis(other.clone())),
                    }
                }
            }
            Action::Axis2(list) => {
                for binding in list {
                    match *binding {
                        Axis2Binding::Keys { left, right, up, down } => {
                            [left, right, up, down].into_iter().for_each(|k| add(k.into()));
                        }
                        Axis2Binding::Buttons {
                            pad,
                            left,
                            right,
                            up,
                            down,
                        } => [left, right, up, down]
                            .into_iter()
                            .for_each(|b| add(pad_button(pad, b))),
                        Axis2Binding::Gamepad { pad, stick, deadzone } => {
                            let (x, y) = match stick {
                                GamepadStick::Left => (GamepadAxis::LeftStickX, GamepadAxis::LeftStickY),
                                GamepadStick::Right => (GamepadAxis::RightStickX, GamepadAxis::RightStickY),
                            };
                            add(pad_axis(pad, x, deadzone));
                            add(pad_axis(pad, y, deadzone));
                        }
                        Axis2Binding::Drag { scale } => {
                            for axis in [GestureAxis::DragX, GestureAxis::DragY] {
                                add(PressedInput::Axis(AxisBinding::Gesture { axis, scale }));
                            }
                        }
                        // The mouse's movement has no single input of its own.
                        Axis2Binding::Mouse { .. } => {}
                    }
                }
            }
        }
        out
    }
}

/// A trigger is a button and an axis: here it is always the button.
fn one_name(input: PressedInput) -> PressedInput {
    if let PressedInput::Axis(AxisBinding::Gamepad { pad, axis, .. }) = input {
        let button = match axis {
            GamepadAxis::LeftTrigger => GamepadButton::LeftTrigger,
            GamepadAxis::RightTrigger => GamepadButton::RightTrigger,
            _ => return input,
        };
        return PressedInput::Button(ButtonBinding::Gamepad { pad, button });
    }
    input
}

/// Whether `input` is what is read, or a part of it: `S` of `Ctrl+S`.
fn has(used: &PressedInput, input: &PressedInput) -> bool {
    let part = |button: &ButtonBinding| has(&PressedInput::Button(button.clone()), input);
    same(used, input)
        || match used {
            PressedInput::Button(ButtonBinding::Together { hold, press }) => part(hold) || part(press),
            PressedInput::Button(ButtonBinding::Hold { button, .. } | ButtonBinding::DoubleTap(button)) => part(button),
            _ => false,
        }
}

/// Whether both are read from the same key, button or stick, whatever their
/// dead zones and scales.
fn same(a: &PressedInput, b: &PressedInput) -> bool {
    let pads =
        |a: GamepadSelector, b: GamepadSelector| a == b || a == GamepadSelector::Any || b == GamepadSelector::Any;
    match (a, b) {
        (
            PressedInput::Button(ButtonBinding::Gamepad { pad, button }),
            PressedInput::Button(ButtonBinding::Gamepad {
                pad: other_pad,
                button: other,
            }),
        ) => button == other && pads(*pad, *other_pad),
        (PressedInput::Button(a), PressedInput::Button(b)) => a == b,
        (PressedInput::Axis(a), PressedInput::Axis(b)) => match (a, b) {
            (
                AxisBinding::Gamepad { pad, axis, .. },
                AxisBinding::Gamepad {
                    pad: other_pad,
                    axis: other,
                    ..
                },
            ) => axis == other && pads(*pad, *other_pad),
            (AxisBinding::Gesture { axis, .. }, AxisBinding::Gesture { axis: other, .. }) => axis == other,
            (AxisBinding::Wheel { axis, .. }, AxisBinding::Wheel { axis: other, .. }) => axis == other,
            (
                AxisBinding::Joystick {
                    device, axis, range, ..
                },
                AxisBinding::Joystick {
                    device: other_device,
                    axis: other,
                    range: other_range,
                    ..
                },
            ) => device == other_device && axis == other && range == other_range,
            _ => a == b,
        },
        _ => false,
    }
}
