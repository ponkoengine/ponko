//! Waiting for a key or a button to bind: what is asked for next, and what
//! comes of what was pressed.

use ponko::actions::{Action, Axis2Binding, AxisBinding, ButtonBinding, GamepadSelector, PressedInput};
use ponko::input::{GamepadAxis, GamepadStick, Key};

/// What is waited for.
#[derive(Debug, Clone, PartialEq)]
pub enum Wants {
    /// One button after another, until Escape.
    Buttons,
    /// Another button in place of the binding with this number.
    Instead(usize),
    /// What must be held for the binding with this number.
    With(usize),
    /// Left and right, or a stick.
    Axis,
    /// Left, right, up and down, or a stick.
    Axis2,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Listen {
    /// For which action.
    pub action: String,
    pub wants: Wants,
    /// The keys of an axis that were pressed so far.
    pub got: Vec<ButtonBinding>,
    /// How many bindings it made.
    pub made: usize,
    /// Why the last press was no use.
    pub refused: Option<String>,
    /// Shift, Ctrl or the like is held: alone it counts when it is let go,
    /// else with what is pressed next.
    held: Option<Key>,
}

/// What comes of a press.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// Go on listening.
    More,
    /// The action is this now, and it goes on.
    Set(Action),
    /// The action is this now, and that was all.
    Done(Action),
}

/// `binding` on any controller: the page is not about who plays.
fn anyones(binding: &ButtonBinding) -> ButtonBinding {
    match binding {
        ButtonBinding::Gamepad { button, .. } => ButtonBinding::Gamepad {
            pad: GamepadSelector::Any,
            button: *button,
        },
        other => other.clone(),
    }
}

impl Listen {
    pub fn new(action: &str, wants: Wants) -> Self {
        Self {
            action: action.to_string(),
            wants,
            got: Vec::new(),
            made: 0,
            refused: None,
            held: None,
        }
    }

    /// What `kind` of action wants first.
    pub fn first(action: &str, now: &Action) -> Self {
        let wants = match now {
            Action::Axis(_) => Wants::Axis,
            Action::Axis2(_) => Wants::Axis2,
            _ => Wants::Buttons,
        };
        Self::new(action, wants)
    }

    /// The question on the card, and the help below it.
    pub fn asks(&self) -> (String, &'static str) {
        let name = &self.action;
        let ends = "Esc ends it.";
        match (&self.wants, self.got.len()) {
            (Wants::Buttons, _) if self.made == 0 => (
                format!("Press what shall do “{name}”"),
                "A key, a button of a controller, or a mouse button or the wheel in this box.",
            ),
            (Wants::Buttons, _) => ("Press another one".into(), "Any of them will do it. Esc ends it."),
            (Wants::Instead(_), _) => ("Press the other key or button".into(), ends),
            (Wants::With(_), _) => (
                "Press what must be held with it".into(),
                "Such as Shift or Ctrl. Esc ends it.",
            ),
            (Wants::Axis, 0) => ("Left?".into(), "Press the key for left, or push a stick or a trigger."),
            (Wants::Axis, _) => ("And right?".into(), ends),
            (Wants::Axis2, 0) => ("Left?".into(), "Press the key for left, or push a stick."),
            (Wants::Axis2, 1) => ("And right?".into(), ends),
            (Wants::Axis2, 2) => ("Up?".into(), ends),
            (Wants::Axis2, _) => ("And down?".into(), ends),
        }
    }

    /// Makes one press of a Ctrl that is held and an S that follows; `down`
    /// says whether a key is still held.
    pub fn join(&mut self, pressed: Vec<PressedInput>, down: impl Fn(Key) -> bool) -> Vec<PressedInput> {
        if !matches!(self.wants, Wants::Buttons | Wants::Instead(_)) {
            return pressed;
        }
        let mut out = Vec::new();
        for one in pressed {
            let PressedInput::Button(press) = one else {
                out.push(one);
                continue;
            };
            match (&press, self.held) {
                (ButtonBinding::Key(key), None) if joins(*key) => self.held = Some(*key),
                (ButtonBinding::Key(_) | ButtonBinding::Mouse(_) | ButtonBinding::Wheel(_), Some(hold)) => {
                    self.held = None;
                    let (hold, press) = (Box::new(hold.into()), Box::new(press));
                    out.push(PressedInput::Button(ButtonBinding::Together { hold, press }));
                }
                _ => out.push(PressedInput::Button(press)),
            }
        }
        if let Some(key) = self.held.filter(|key| !down(*key)) {
            self.held = None;
            out.push(PressedInput::Button(key.into()));
        }
        out
    }

    /// Something was pressed while the action was `now`.
    pub fn hear(&mut self, pressed: &PressedInput, now: &Action) -> Heard {
        self.refused = None;
        match pressed {
            PressedInput::Button(binding) => self.button(&anyones(binding), now),
            PressedInput::Axis(AxisBinding::Gamepad { axis, .. }) => self.pushed(*axis, now),
            _ => Heard::More,
        }
    }

    fn button(&mut self, pressed: &ButtonBinding, now: &Action) -> Heard {
        let list = now.buttons();
        match self.wants {
            Wants::Buttons => {
                if list.contains(pressed) {
                    // The wheel turns by many steps.
                    if !matches!(pressed, ButtonBinding::Wheel(_)) {
                        self.refused = Some("It does that already.".into());
                    }
                    return Heard::More;
                }
                let mut list = list.to_vec();
                list.push(pressed.clone());
                self.made += 1;
                Heard::Set(Action::Button(list))
            }
            Wants::Instead(at) => {
                let mut list = list.to_vec();
                if let Some(old) = list.get_mut(at) {
                    replace_pressed(old, pressed);
                }
                Heard::Done(Action::Button(list))
            }
            Wants::With(at) => {
                let mut list = list.to_vec();
                match list.get_mut(at) {
                    Some(old) if old.pressed() == pressed => {
                        self.refused = Some("That is the same one: press another.".into());
                        return Heard::More;
                    }
                    Some(old) => {
                        let press = Box::new(old.pressed().clone());
                        let hold = Box::new(pressed.clone());
                        *old = ButtonBinding::Together { hold, press };
                    }
                    None => {}
                }
                Heard::Done(Action::Button(list))
            }
            Wants::Axis | Wants::Axis2 => self.one_of_axis(pressed, now),
        }
    }

    /// The next direction of an axis.
    fn one_of_axis(&mut self, pressed: &ButtonBinding, now: &Action) -> Heard {
        let is_key = |b: &ButtonBinding| matches!(b, ButtonBinding::Key(_));
        if !matches!(pressed, ButtonBinding::Key(_) | ButtonBinding::Gamepad { .. }) {
            self.refused = Some("Keys and buttons of a controller only: the mouse is in the lists below.".into());
            return Heard::More;
        }
        if self.got.contains(pressed) {
            self.refused = Some("That one is for the other way already.".into());
            return Heard::More;
        }
        if self.got.first().is_some_and(|first| is_key(first) != is_key(pressed)) {
            self.refused = Some("All of them on the keyboard, or all on the controller.".into());
            return Heard::More;
        }
        self.got.push(pressed.clone());
        let whole = if self.wants == Wants::Axis { 2 } else { 4 };
        if self.got.len() < whole {
            return Heard::More;
        }
        let got = std::mem::take(&mut self.got);
        axis_of(&got, now).map_or(Heard::More, Heard::Done)
    }

    /// A stick or a trigger was pushed.
    fn pushed(&mut self, axis: GamepadAxis, now: &Action) -> Heard {
        let trigger = matches!(axis, GamepadAxis::LeftTrigger | GamepadAxis::RightTrigger);
        match self.wants {
            _ if !self.got.is_empty() => {
                self.refused = Some("A button for each way now: Esc, to begin again.".into());
                Heard::More
            }
            Wants::Axis => {
                let mut list = now.axes().to_vec();
                let new = AxisBinding::from(axis);
                if !list.contains(&new) {
                    list.push(new);
                }
                Heard::Done(Action::Axis(list))
            }
            Wants::Axis2 if !trigger => {
                let left = matches!(axis, GamepadAxis::LeftStickX | GamepadAxis::LeftStickY);
                let stick = if left { GamepadStick::Left } else { GamepadStick::Right };
                let mut list = now.axes2().to_vec();
                let new = Axis2Binding::from(stick);
                if !list.contains(&new) {
                    list.push(new);
                }
                Heard::Done(Action::Axis2(list))
            }
            Wants::Axis2 => {
                self.refused = Some("A trigger goes one way only.".into());
                Heard::More
            }
            // A trigger is also a button, which comes by itself.
            _ if trigger => Heard::More,
            _ => {
                self.refused = Some("A stick is for walking or looking: choose that as the kind above.".into());
                Heard::More
            }
        }
    }
}

/// Whether a key is usually held while another is pressed.
fn joins(key: Key) -> bool {
    use Key::{LeftAlt, LeftCtrl, LeftShift, LeftSuper, RightAlt, RightCtrl, RightShift, RightSuper};
    matches!(
        key,
        LeftAlt | LeftCtrl | LeftShift | LeftSuper | RightAlt | RightCtrl | RightShift | RightSuper
    )
}

/// Puts `new` where the button of a binding is, and keeps how it is pressed.
fn replace_pressed(binding: &mut ButtonBinding, new: &ButtonBinding) {
    match binding {
        _ if matches!(new, ButtonBinding::Together { .. }) => *binding = new.clone(),
        ButtonBinding::Together { press: inner, .. }
        | ButtonBinding::Hold { button: inner, .. }
        | ButtonBinding::DoubleTap(inner) => replace_pressed(inner, new),
        _ => *binding = new.clone(),
    }
}

/// `now` with an axis of these buttons, left first.
pub fn axis_of(got: &[ButtonBinding], now: &Action) -> Option<Action> {
    let keys: Vec<Key> = got
        .iter()
        .filter_map(|b| {
            if let ButtonBinding::Key(key) = b {
                Some(*key)
            } else {
                None
            }
        })
        .collect();
    let pads: Vec<_> = got
        .iter()
        .filter_map(|b| match b {
            ButtonBinding::Gamepad { button, .. } => Some(*button),
            _ => None,
        })
        .collect();
    match now {
        Action::Axis(list) => {
            let mut list = list.clone();
            list.push(match (keys.as_slice(), pads.as_slice()) {
                ([a, b], _) => [*a, *b].into(),
                (_, [a, b]) => [*a, *b].into(),
                _ => return None,
            });
            Some(Action::Axis(list))
        }
        Action::Axis2(list) => {
            let mut list = list.clone();
            list.push(match (keys.as_slice(), pads.as_slice()) {
                ([a, b, c, d], _) => [*a, *b, *c, *d].into(),
                (_, [a, b, c, d]) => [*a, *b, *c, *d].into(),
                _ => return None,
            });
            Some(Action::Axis2(list))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ponko::input::GamepadButton;

    fn key(key: Key) -> PressedInput {
        PressedInput::Button(key.into())
    }

    #[test]
    fn buttons_are_added_one_after_another_and_none_twice() {
        let mut listen = Listen::first("jump", &Action::Button(vec![]));
        let Heard::Set(now) = listen.hear(&key(Key::Space), &Action::Button(vec![])) else {
            panic!("a button is one")
        };
        assert_eq!(listen.hear(&key(Key::Space), &now), Heard::More);
        assert!(listen.refused.is_some());
        let pad = PressedInput::Button(ButtonBinding::Gamepad {
            pad: ponko::input::Gamepad::from_slot(2).unwrap().into(),
            button: GamepadButton::South,
        });
        let both = Action::button((Key::Space, GamepadButton::South));
        assert_eq!(listen.hear(&pad, &now), Heard::Set(both), "on any controller");
    }

    #[test]
    fn shift_alone_counts_when_it_is_let_go() {
        let mut listen = Listen::first("run", &Action::Button(vec![]));
        assert_eq!(listen.join(vec![key(Key::LeftShift)], |_| true), []);
        assert_eq!(listen.join(vec![], |_| false), [key(Key::LeftShift)]);
        assert_eq!(listen.join(vec![key(Key::LeftCtrl)], |_| true), []);
        let both = ButtonBinding::Together {
            hold: Box::new(Key::LeftCtrl.into()),
            press: Box::new(Key::S.into()),
        };
        assert_eq!(listen.join(vec![key(Key::S)], |_| true), [PressedInput::Button(both)]);
        assert_eq!(listen.join(vec![], |_| false), [], "it is part of that now");
    }

    #[test]
    fn an_axis_asks_for_each_way_or_takes_a_stick() {
        let nothing = Action::Axis2(vec![]);
        let mut listen = Listen::first("move", &nothing);
        for k in [Key::A, Key::D, Key::W] {
            assert_eq!(listen.hear(&key(k), &nothing), Heard::More);
        }
        let pad = PressedInput::Button(GamepadButton::South.into());
        assert_eq!(listen.hear(&pad, &nothing), Heard::More);
        assert!(listen.refused.is_some(), "not a mix of both");
        let whole = Action::axis2([Key::A, Key::D, Key::W, Key::S]);
        assert_eq!(listen.hear(&key(Key::S), &nothing), Heard::Done(whole));
        let stick = PressedInput::Axis(GamepadAxis::RightStickY.into());
        let done = Heard::Done(Action::axis2(GamepadStick::Right));
        assert_eq!(Listen::first("look", &nothing).hear(&stick, &nothing), done);
    }

    #[test]
    fn another_key_keeps_how_it_is_pressed() {
        let hold = ButtonBinding::Hold {
            button: Box::new(Key::E.into()),
            seconds: 0.5,
        };
        let now = Action::Button(vec![hold]);
        let mut listen = Listen::new("use", Wants::Instead(0));
        let Heard::Done(new) = listen.hear(&key(Key::F), &now) else {
            panic!("one is all")
        };
        let hold = ButtonBinding::Hold {
            button: Box::new(Key::F.into()),
            seconds: 0.5,
        };
        assert_eq!(new, Action::Button(vec![hold]));
        let mut listen = Listen::new("use", Wants::With(0));
        let Heard::Done(new) = listen.hear(&key(Key::LeftCtrl), &Action::button(Key::S)) else {
            panic!("one is all")
        };
        assert_eq!(new.buttons()[0].pressed(), &ButtonBinding::Key(Key::S));
    }
}
