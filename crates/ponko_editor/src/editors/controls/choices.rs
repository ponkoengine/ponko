//! What can be chosen for an action without pressing it: from lists of the
//! keyboard, the mouse, a controller and fingers.

use ponko::actions::{Action, Axis2Binding, AxisBinding, ButtonBinding, WheelDirection};
use ponko::input::{GamepadAxis, GamepadButton, GamepadStick, Gesture, GestureAxis, Key, MouseButton};
use ponko::prelude::vec2;

use super::names::{self, Art, stick_name};
use crate::icons;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Device {
    Keyboard,
    Mouse,
    Controller,
    Touch,
}

impl Device {
    pub const ALL: [Self; 4] = [Self::Keyboard, Self::Mouse, Self::Controller, Self::Touch];

    pub const fn icon(self) -> &'static str {
        match self {
            Self::Keyboard => icons::KEYBOARD,
            Self::Mouse => icons::MOUSE,
            Self::Controller => icons::GAME_CONTROLLER,
            Self::Touch => icons::HAND,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Keyboard => "Keyboard",
            Self::Mouse => "Mouse",
            Self::Controller => "Controller",
            Self::Touch => "Fingers",
        }
    }
}

/// One line of a list: its name, a word of help, and what it binds, as an
/// action with that alone.
pub struct Choice {
    pub name: String,
    pub about: &'static str,
    pub action: Action,
}

/// How far the mouse turns the eye: radians for each count it moves.
pub const LOOK: f32 = 0.002;

/// What `device` has for an action like `now`.
pub fn of(device: Device, now: &Action, art: &Art) -> Vec<Choice> {
    match now {
        Action::Axis(_) => axis(device, art),
        Action::Axis2(_) => axis2(device, art),
        _ => buttons(device, art),
    }
}

fn buttons(device: Device, art: &Art) -> Vec<Choice> {
    let choice = |name: String, about, binding: ButtonBinding| Choice {
        name,
        about,
        action: Action::Button(vec![binding]),
    };
    match device {
        Device::Keyboard => {
            let mut keys = names::keys();
            // Escape can't be pressed for it: it ends the listening.
            keys.sort_by_key(|key| *key != Key::Escape);
            let about = |key| {
                if key == Key::Escape {
                    "Pressed, it ends the listening"
                } else {
                    ""
                }
            };
            let list = keys.into_iter();
            list.map(|key| choice(art.key_in_words(key), about(key), key.into()))
                .collect()
        }
        Device::Mouse => {
            use MouseButton::{Back, Forward, Left, Middle, Right};
            let buttons = [
                (Left, "Left button"),
                (Right, "Right button"),
                (Middle, "Middle button"),
                (Back, "Back button"),
                (Forward, "Forward button"),
            ];
            let wheel = [
                (WheelDirection::Up, "Wheel up"),
                (WheelDirection::Down, "Wheel down"),
                (WheelDirection::Left, "Wheel left"),
                (WheelDirection::Right, "Wheel right"),
            ];
            let buttons = buttons.map(|(button, name)| choice(name.into(), "", button.into()));
            let wheel = wheel.map(|(way, name)| choice(name.into(), "each step is a press", way.into()));
            buttons.into_iter().chain(wheel).collect()
        }
        Device::Controller => Vec::new(),
        Device::Touch => Gesture::ALL
            .into_iter()
            .map(|gesture| choice(names::gesture(gesture).into(), "", gesture.into()))
            .collect(),
    }
}

fn axis(device: Device, art: &Art) -> Vec<Choice> {
    let choice = |name: &str, about, binding: AxisBinding| Choice {
        name: name.into(),
        about,
        action: Action::Axis(vec![binding]),
    };
    let pair = |a, b| choice(&format!("{} and {}", art.key(a), art.key(b)), "", [a, b].into());
    match device {
        Device::Keyboard => vec![
            pair(Key::A, Key::D),
            pair(Key::Left, Key::Right),
            pair(Key::S, Key::W),
            pair(Key::Down, Key::Up),
            pair(Key::Q, Key::E),
            pair(Key::Minus, Key::Equal),
        ],
        Device::Mouse => vec![choice(
            "The wheel",
            "up is more, in steps",
            AxisBinding::Wheel { scale: 1.0 },
        )],
        Device::Controller => vec![
            choice("Left stick, left and right", "", GamepadAxis::LeftStickX.into()),
            choice("Left stick, up and down", "", GamepadAxis::LeftStickY.into()),
            choice("Right stick, left and right", "", GamepadAxis::RightStickX.into()),
            choice("Right stick, up and down", "", GamepadAxis::RightStickY.into()),
            choice(
                "Arrows, left and right",
                "",
                [GamepadButton::DPadLeft, GamepadButton::DPadRight].into(),
            ),
            choice(
                "Arrows, up and down",
                "",
                [GamepadButton::DPadUp, GamepadButton::DPadDown].into(),
            ),
            choice("Left trigger", "from 0 to 1", GamepadAxis::LeftTrigger.into()),
            choice("Right trigger", "from 0 to 1", GamepadAxis::RightTrigger.into()),
            choice(
                "Both triggers",
                "the left one is less",
                [GamepadButton::LeftTrigger, GamepadButton::RightTrigger].into(),
            ),
        ],
        Device::Touch => {
            let drag = |axis, scale| AxisBinding::Gesture { axis, scale };
            vec![
                choice("Pinch", "two fingers, to zoom", drag(GestureAxis::Pinch, 10.0)),
                choice("Turn two fingers", "", drag(GestureAxis::Rotate, 1.0)),
                choice("Drag across", "", drag(GestureAxis::DragX, 0.05)),
                choice("Drag up and down", "", drag(GestureAxis::DragY, 0.05)),
            ]
        }
    }
}

fn axis2(device: Device, art: &Art) -> Vec<Choice> {
    let choice = |name: String, about, binding: Axis2Binding| Choice {
        name,
        about,
        action: Action::Axis2(vec![binding]),
    };
    // Left, right, up, down; read as they lie.
    let keys = |[l, r, u, d]: [Key; 4]| {
        let name = [u, l, d, r].map(|key| art.key(key)).join(" ");
        choice(name, "", [l, r, u, d].into())
    };
    match device {
        Device::Keyboard => vec![
            keys([Key::A, Key::D, Key::W, Key::S]),
            keys([Key::Left, Key::Right, Key::Up, Key::Down]),
            keys([Key::J, Key::L, Key::I, Key::K]),
        ],
        Device::Mouse => {
            let scale = vec2(LOOK, LOOK);
            vec![choice(
                "Moving the mouse".into(),
                "to look around",
                Axis2Binding::Mouse { scale },
            )]
        }
        Device::Controller => {
            let arrows = [
                GamepadButton::DPadLeft,
                GamepadButton::DPadRight,
                GamepadButton::DPadUp,
                GamepadButton::DPadDown,
            ];
            vec![
                choice(stick_name(GamepadStick::Left).into(), "", GamepadStick::Left.into()),
                choice(stick_name(GamepadStick::Right).into(), "", GamepadStick::Right.into()),
                choice("The four arrows".into(), "", arrows.into()),
            ]
        }
        Device::Touch => vec![choice(
            "Dragging a finger".into(),
            "",
            Axis2Binding::Drag { scale: 0.004 },
        )],
    }
}

/// `now` with the bindings of `new` too, if they are of one kind and it
/// doesn't have them.
pub fn with(now: &Action, new: &Action) -> Option<Action> {
    let mut now = now.clone();
    match (&mut now, new) {
        (Action::Button(list), Action::Button(new)) => add(list, new),
        (Action::Axis(list), Action::Axis(new)) => add(list, new),
        (Action::Axis2(list), Action::Axis2(new)) => add(list, new),
        _ => false,
    }
    .then_some(now)
}

fn add<B: Clone + PartialEq>(list: &mut Vec<B>, new: &[B]) -> bool {
    let before = list.len();
    for one in new {
        if !list.contains(one) {
            list.push(one.clone());
        }
    }
    list.len() > before
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_has_something_on_every_device() {
        let art = Art::default();
        for now in [Action::Button(vec![]), Action::Axis(vec![]), Action::Axis2(vec![])] {
            for device in Device::ALL {
                let list = of(device, &now, &art);
                // The buttons of a controller are in a picture.
                let drawn = device == Device::Controller && now == Action::Button(vec![]);
                assert_eq!(list.is_empty(), drawn, "{device:?}");
                for choice in list {
                    let new = with(&now, &choice.action).expect("of the same kind");
                    assert_eq!(with(&new, &choice.action), None, "{} is there", choice.name);
                }
            }
        }
    }
}
