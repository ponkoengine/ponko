//! What a player bound otherwise, kept apart from the game's own bindings;
//! and which actions share a key.

use super::{
    Action, ActionMap, Axis2Binding, AxisBinding, ButtonBinding, DEFAULT_DEADZONE, GamepadSelector, PressedInput,
};
use crate::input::{GamepadAxis, GamepadStick};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Actions that belong together, such as "On foot" and "Menu", from
/// [`ActionMap::groups`]: for lists of the controls, and for
/// [`ActionMap::clashes`], since a key may do one thing in each group. They
/// don't switch anything on or off by themselves.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ActionGroup {
    /// What it is called.
    pub name: String,
    /// The names of its actions, in the order they are shown in.
    #[serde(default)]
    pub actions: Vec<String>,
}

/// A key or button that does several things at once, from
/// [`ActionMap::clashes`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Clash {
    /// What is pressed or pushed.
    pub by: PressedInput,
    /// The names of the actions it is bound to: two or more.
    pub actions: Vec<String>,
}

impl ActionMap {
    /// Puts actions into the group `name`, in this order, and takes them out
    /// of the groups they were in. Actions without a group belong together
    /// too.
    /// ```
    /// # use ponko::prelude::*;
    /// let mut map = ActionMap::default();
    /// map.button("jump", (Key::Space, GamepadButton::South));
    /// map.button("confirm", (Key::Enter, GamepadButton::South));
    /// assert_eq!(map.clashes().len(), 1);
    /// map.group("Menu", ["confirm"]);
    /// assert!(map.clashes().is_empty(), "never at the same time");
    /// ```
    pub fn group(&mut self, name: impl Into<String>, actions: impl IntoIterator<Item = impl Into<String>>) {
        let name = name.into();
        let actions: Vec<String> = actions.into_iter().map(Into::into).collect();
        for group in &mut self.groups {
            group.actions.retain(|action| !actions.contains(action));
        }
        match self.groups.iter_mut().find(|group| group.name == name) {
            Some(group) => group.actions.extend(actions),
            None => self.groups.push(ActionGroup { name, actions }),
        }
        self.groups.retain(|group| !group.actions.is_empty());
    }

    /// The groups, in the order they are shown in.
    /// ```
    /// # use ponko::prelude::*;
    /// let mut map = ActionMap::default();
    /// map.group("Menu", ["confirm", "back"]);
    /// assert_eq!(map.groups()[0].actions, ["confirm", "back"]);
    /// ```
    pub fn groups(&self) -> &[ActionGroup] {
        &self.groups
    }

    /// The group that has action `name`, if one does.
    /// ```
    /// # use ponko::prelude::*;
    /// let mut map = ActionMap::default();
    /// map.group("Menu", ["confirm"]);
    /// assert_eq!(map.group_of("confirm"), Some("Menu"));
    /// assert_eq!(map.group_of("jump"), None);
    /// ```
    pub fn group_of(&self, name: &str) -> Option<&str> {
        let group = self.groups.iter().find(|g| g.actions.iter().any(|a| a == name))?;
        Some(&group.name)
    }

    /// Every key, button, trigger and stick that does more than one thing in
    /// the same [`group`](Self::group), for a rebinding page to point out.
    /// Two bindings of different [`ButtonBinding`] kinds are different
    /// things: a tap and a [`Hold`](ButtonBinding::Hold) of one key don't
    /// clash.
    /// ```
    /// # use ponko::prelude::*;
    /// let mut map = ActionMap::default();
    /// map.button("attack", Key::E);
    /// map.button("use", (Key::E, Key::F));
    /// let clashes = map.clashes();
    /// assert_eq!(clashes[0].by, PressedInput::Button(ButtonBinding::Key(Key::E)));
    /// assert_eq!(clashes[0].actions, ["attack", "use"]);
    /// ```
    pub fn clashes(&self) -> Vec<Clash> {
        let mut found: Vec<(Option<&str>, Clash)> = Vec::new();
        for (name, action) in self.iter() {
            let group = self.group_of(name);
            for by in action.sources() {
                let same = found
                    .iter_mut()
                    .find(|(of, clash)| *of == group && same_source(&clash.by, &by));
                match same {
                    Some((_, clash)) if clash.actions.iter().any(|a| a == name) => {}
                    Some((_, clash)) => clash.actions.push(name.to_string()),
                    None => {
                        let actions = vec![name.to_string()];
                        found.push((group, Clash { by, actions }));
                    }
                }
            }
        }
        let clashes = found.into_iter().map(|(_, clash)| clash);
        clashes.filter(|clash| clash.actions.len() > 1).collect()
    }

    /// What is bound otherwise here than in `defaults`: the part of a
    /// player's bindings worth saving. Actions that `defaults` doesn't have
    /// are left out. [`apply`](Self::apply) lays it over them again.
    /// ```
    /// # use ponko::prelude::*;
    /// let mut game = ActionMap::default();
    /// game.button("jump", Key::Space);
    /// game.button("fire", Key::F);
    /// let mut player = game.clone();
    /// player.button("jump", Key::K);
    /// let changes = player.changes_since(&game);
    /// assert_eq!(changes.len(), 1);
    /// ```
    #[must_use]
    pub fn changes_since(&self, defaults: &ActionMap) -> ActionMap {
        let mut changes = ActionMap::default();
        for (name, action) in self.iter() {
            if defaults.get(name).is_some_and(|there| there != action) {
                changes.set(name, action.clone());
            }
        }
        for (&player, own) in &self.players {
            for (name, action) in own.iter().filter(|(name, _)| defaults.get(name).is_some()) {
                if defaults.players.get(&player).and_then(|own| own.get(name)) != Some(action) {
                    let own = changes.players.entry(player).or_default();
                    own.insert(name.clone(), action.clone());
                }
            }
        }
        changes
    }

    /// Lays a player's saved bindings over the game's own. Actions they
    /// didn't change keep theirs, also those an update added; one they left
    /// without a key stays without. Returns the names it has no use for:
    /// actions the game no longer has, or that are of another kind now.
    ///
    /// For the bindings in use, call
    /// [`Input::change_actions`](crate::input::Input::change_actions).
    /// ```
    /// # use ponko::prelude::*;
    /// let saved = ActionMap::from_json(r#"{"bindings":{"jump":{"Button":[{"Key":"K"}]},"fly":{"Button":[]}}}"#).unwrap();
    /// let mut map = ActionMap::default();
    /// map.button("jump", Key::Space);
    /// map.button("dash", Key::X); // new in this version
    /// assert_eq!(map.apply(&saved), ["fly"]);
    /// assert_eq!(map.get("jump"), Some(&Action::button(Key::K)));
    /// assert_eq!(map.get("dash"), Some(&Action::button(Key::X)));
    /// ```
    pub fn apply(&mut self, saved: &ActionMap) -> Vec<String> {
        let mut unused = Vec::new();
        for (name, action) in saved.iter() {
            match self.get(name) {
                Some(there) if there.is_like(action) => self.set(name, action.clone()),
                _ => unused.push(name.to_string()),
            }
        }
        for (&player, own) in &saved.players {
            for (name, action) in own {
                match self.get(name) {
                    Some(there) if there.is_like(action) => self.for_player(player).set(name.clone(), action.clone()),
                    _ if unused.contains(name) => {}
                    _ => unused.push(name.clone()),
                }
            }
        }
        unused
    }

    /// These bindings with those of `other` over them, also its new actions.
    pub(crate) fn overlay(&mut self, other: &ActionMap) {
        for (name, action) in other.iter() {
            self.set(name, action.clone());
        }
        for (&player, own) in &other.players {
            for (name, action) in own {
                self.for_player(player).set(name.clone(), action.clone());
            }
        }
        for group in &other.groups {
            self.group(group.name.clone(), group.actions.iter().cloned());
        }
    }

    /// What is here and isn't, or is otherwise, in `before`.
    pub(crate) fn new_since(&self, before: &ActionMap) -> ActionMap {
        let new = |now: &BTreeMap<String, Action>, before: Option<&BTreeMap<String, Action>>| {
            let new = now
                .iter()
                .filter(|(name, action)| before.and_then(|b| b.get(*name)) != Some(action));
            new.map(|(name, action)| (name.clone(), action.clone())).collect()
        };
        let mut out = ActionMap {
            bindings: new(&self.bindings, Some(&before.bindings)),
            groups: self
                .groups
                .iter()
                .filter(|g| !before.groups.contains(g))
                .cloned()
                .collect(),
            ..ActionMap::default()
        };
        for (&player, own) in &self.players {
            let own: BTreeMap<_, _> = new(own, before.players.get(&player));
            if !own.is_empty() {
                out.players.insert(player, own);
            }
        }
        out.sync();
        out
    }
}

impl Action {
    /// Whether both are buttons, or axes, or vectors.
    fn is_like(&self, other: &Action) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }

    /// Everything that can be pressed or pushed for it, one by one: the keys
    /// of an axis, both axes of a stick. What moves and is never held (the
    /// mouse, the wheel as an axis, fingers) and joysticks' axes aren't in it.
    /// ```
    /// # use ponko::prelude::*;
    /// assert_eq!(Action::axis([Key::A, Key::D]).sources().len(), 2);
    /// ```
    pub fn sources(&self) -> Vec<PressedInput> {
        let key = |key| PressedInput::Button(ButtonBinding::Key(key));
        let on = |pad, button| PressedInput::Button(ButtonBinding::Gamepad { pad, button });
        let axis = |pad, axis| {
            PressedInput::Axis(AxisBinding::Gamepad {
                pad,
                axis,
                deadzone: DEFAULT_DEADZONE,
            })
        };
        let mut out = Vec::new();
        match self {
            Action::Button(list) => out.extend(list.iter().cloned().map(PressedInput::Button)),
            Action::Axis(list) => {
                for binding in list {
                    match *binding {
                        AxisBinding::Keys { negative, positive } => out.extend([negative, positive].map(key)),
                        AxisBinding::Buttons {
                            pad,
                            negative,
                            positive,
                        } => {
                            out.extend([negative, positive].map(|b| on(pad, b)));
                        }
                        AxisBinding::Gamepad { pad, axis: which, .. } => out.push(axis(pad, which)),
                        AxisBinding::Gesture { .. } | AxisBinding::Joystick { .. } | AxisBinding::Wheel { .. } => {}
                    }
                }
            }
            Action::Axis2(list) => {
                for binding in list {
                    match *binding {
                        Axis2Binding::Keys { left, right, up, down } => out.extend([left, right, up, down].map(key)),
                        Axis2Binding::Buttons {
                            pad,
                            left,
                            right,
                            up,
                            down,
                        } => {
                            out.extend([left, right, up, down].map(|b| on(pad, b)));
                        }
                        Axis2Binding::Gamepad { pad, stick, .. } => {
                            let both = match stick {
                                GamepadStick::Left => [GamepadAxis::LeftStickX, GamepadAxis::LeftStickY],
                                GamepadStick::Right => [GamepadAxis::RightStickX, GamepadAxis::RightStickY],
                            };
                            out.extend(both.map(|a| axis(pad, a)));
                        }
                        Axis2Binding::Drag { .. } | Axis2Binding::Mouse { .. } => {}
                    }
                }
            }
        }
        out
    }
}

/// Whether one press can be both.
fn same_source(a: &PressedInput, b: &PressedInput) -> bool {
    let pads = |a: GamepadSelector, b| a == b || a == GamepadSelector::Any || b == GamepadSelector::Any;
    match (a, b) {
        (
            PressedInput::Button(ButtonBinding::Gamepad { pad: p, button: a }),
            PressedInput::Button(ButtonBinding::Gamepad { pad: q, button: b }),
        ) => a == b && pads(*p, *q),
        (
            PressedInput::Axis(AxisBinding::Gamepad { pad: p, axis: a, .. }),
            PressedInput::Axis(AxisBinding::Gamepad { pad: q, axis: b, .. }),
        ) => a == b && pads(*p, *q),
        _ => a == b,
    }
}
