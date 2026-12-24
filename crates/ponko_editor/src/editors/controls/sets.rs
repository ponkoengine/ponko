//! Controls that many games have, to start with; and the names of the
//! actions as code.

use std::fmt::Write as _;

use ponko::actions::{Action, Axis2Binding, AxisBinding, WheelDirection};
use ponko::input::{GamepadAxis, GamepadButton, GamepadStick, Gesture, Key, MouseButton};
use ponko::prelude::vec2;

use crate::icons;

pub struct Set {
    pub icon: &'static str,
    pub name: &'static str,
    /// What is in it.
    pub about: &'static str,
    /// The group they go into.
    pub group: &'static str,
    pub actions: fn() -> Vec<(&'static str, Action)>,
}

pub const ALL: [Set; 5] = [
    Set {
        icon: icons::PERSON,
        name: "Walk and Jump",
        about: "move left and right, jump, run",
        group: "On foot",
        actions: walk_and_jump,
    },
    Set {
        icon: icons::ARROWS_OUT_CARDINAL,
        name: "Walk All Ways, Seen from Above",
        about: "move, attack, use",
        group: "On foot",
        actions: from_above,
    },
    Set {
        icon: icons::EYE,
        name: "Look Around in First Person",
        about: "move, look, jump, run, use, shoot",
        group: "On foot",
        actions: first_person,
    },
    Set {
        icon: icons::MAP_TRIFOLD,
        name: "A Map to Move Over",
        about: "move, zoom, choose",
        group: "Map",
        actions: map,
    },
    Set {
        icon: icons::LIST,
        name: "Menu",
        about: "go through it, confirm, go back, pause",
        group: "Menu",
        actions: menu,
    },
];

fn walk_and_jump() -> Vec<(&'static str, Action)> {
    let sides = Action::axis((
        [Key::A, Key::D],
        [Key::Left, Key::Right],
        GamepadAxis::LeftStickX,
        [GamepadButton::DPadLeft, GamepadButton::DPadRight],
    ));
    vec![
        ("move", sides),
        (
            "jump",
            Action::button((Key::Space, Key::W, Key::Up, GamepadButton::South, Gesture::Tap)),
        ),
        ("run", Action::button((Key::LeftShift, GamepadButton::West))),
    ]
}

fn from_above() -> Vec<(&'static str, Action)> {
    vec![
        ("move", Action::move2d()),
        (
            "attack",
            Action::button((Key::Space, MouseButton::Left, GamepadButton::West, Gesture::Tap)),
        ),
        (
            "use",
            Action::button((Key::E, GamepadButton::South, Gesture::LongPress)),
        ),
    ]
}

fn first_person() -> Vec<(&'static str, Action)> {
    let look = Action::axis2((
        Axis2Binding::Mouse {
            scale: vec2(0.002, 0.002),
        },
        GamepadStick::Right,
        Axis2Binding::Drag { scale: 0.004 },
    ));
    vec![
        ("move", Action::move2d()),
        ("look", look),
        (
            "jump",
            Action::button((Key::Space, GamepadButton::South, Gesture::DoubleTap)),
        ),
        ("run", Action::button((Key::LeftShift, GamepadButton::LeftStick))),
        ("use", Action::button((Key::E, GamepadButton::West))),
        (
            "shoot",
            Action::button((MouseButton::Left, GamepadButton::RightTrigger, Gesture::Tap)),
        ),
    ]
}

fn map() -> Vec<(&'static str, Action)> {
    let zoom = Action::axis((
        AxisBinding::Wheel { scale: 1.0 },
        [Key::Minus, Key::Equal],
        [GamepadButton::LeftTrigger, GamepadButton::RightTrigger],
        AxisBinding::Gesture {
            axis: ponko::input::GestureAxis::Pinch,
            scale: 10.0,
        },
    ));
    let mut over = Action::move2d();
    if let Action::Axis2(list) = &mut over {
        list.push(Axis2Binding::Drag { scale: -1.0 });
    }
    vec![
        ("pan", over),
        ("zoom", zoom),
        (
            "choose",
            Action::button((MouseButton::Left, GamepadButton::South, Gesture::Tap)),
        ),
    ]
}

fn menu() -> Vec<(&'static str, Action)> {
    vec![
        ("go", Action::move2d()),
        (
            "confirm",
            Action::button((Key::Enter, Key::Space, GamepadButton::South, Gesture::Tap)),
        ),
        ("back", Action::button((Key::Backspace, GamepadButton::East))),
        (
            "next page",
            Action::button((Key::E, WheelDirection::Down, GamepadButton::RightBumper)),
        ),
        (
            "last page",
            Action::button((Key::Q, WheelDirection::Up, GamepadButton::LeftBumper)),
        ),
        ("pause", Action::button((Key::Escape, GamepadButton::Start))),
    ]
}

/// The name of action `name` as a constant: `NEXT_PAGE`.
fn constant(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            // `nextPage` is two words.
            if c.is_ascii_uppercase() && out.ends_with(|before: char| before.is_ascii_lowercase()) {
                out.push('_');
            }
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('_') {
            out.push('_');
        }
    }
    let out = out.trim_end_matches('_').to_uppercase();
    if out.is_empty() || out.starts_with(|c: char| c.is_ascii_digit()) {
        format!("ACTION_{out}")
    } else {
        out
    }
}

/// Code with a constant for each of the names: a typing mistake doesn't
/// compile then.
pub fn code<'n>(names: impl IntoIterator<Item = &'n str>, file: &str) -> String {
    let mut out = format!("/// The actions of assets/{file}, for `ctx.input.action_pressed(action::JUMP)`.\n");
    out.push_str("pub mod action {\n");
    let mut there: Vec<String> = Vec::new();
    for name in names {
        let mut called = constant(name);
        while there.contains(&called) {
            called.push('_');
        }
        let _ = writeln!(out, "    pub const {called}: &str = {name:?};");
        there.push(called);
    }
    out.push_str("}\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ponko::prelude::ActionMap;

    #[test]
    fn no_set_clashes_and_all_are_files() {
        let mut whole = ActionMap::default();
        for set in &ALL {
            let mut map = ActionMap::default();
            for (name, action) in (set.actions)() {
                map.set(name, action);
            }
            assert_eq!(map.clashes(), [], "{}", set.name);
            assert_eq!(ActionMap::from_json(&map.to_json().unwrap()).unwrap(), map);
            whole.apply(&map);
        }
    }

    #[test]
    fn names_are_constants() {
        assert_eq!(constant("jump"), "JUMP");
        assert_eq!(constant("next page"), "NEXT_PAGE");
        assert_eq!(constant("menu.openMap"), "MENU_OPEN_MAP");
        assert_eq!(constant("2nd weapon"), "ACTION_2ND_WEAPON");
        let code = code(["use it", "use-it"], "input.json");
        assert!(code.contains("USE_IT: &str = \"use it\"") && code.contains("USE_IT_: &str = \"use-it\""));
    }
}
