//! What a key, a button or a stick is called on the devices the player has,
//! for key-binding fields and options pages.

use super::Glyph;
use super::key_labels::{KeyLabels, is_layout_key};
use super::{ControllerFamily, GamepadAxis, GamepadStick, Input, InputDevice, MAX_GAMEPADS, MAX_PLAYERS};
use crate::actions::{AxisBinding, ButtonBinding, GamepadSelector, PressedInput};
use crate::locale::{Strings, engine_words};
use std::borrow::Cow;
use std::collections::BTreeMap;

/// What a listening key-binding field shows: its string table key, and in
/// English.
const LISTENING: (&str, &str) = ("ui.key_binding.listening", "Press a key");

/// A button that is held, and one that is pressed twice.
const HOLD: (&str, &str) = ("hold", "Hold {button}");
const TWICE: (&str, &str) = ("twice", "{button} twice");

/// The names of everything that can be bound: the keys of the player's
/// layout, the buttons of their controllers, and the words of their language.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BindingNames {
    keys: KeyLabels,
    pads: Families,
    /// Names the string tables have, by the part after `input.`.
    words: BTreeMap<String, String>,
    pub(crate) listening: String,
    /// The tables' revision the words are from.
    revision: u64,
}

/// Whose buttons a gamepad binding names.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Families {
    /// The controller used last, or the one there is.
    any: ControllerFamily,
    slots: [ControllerFamily; MAX_GAMEPADS],
    players: [ControllerFamily; MAX_PLAYERS],
}

impl Default for BindingNames {
    fn default() -> Self {
        let family = ControllerFamily::Generic;
        Self {
            keys: KeyLabels::us(),
            pads: Families {
                any: family,
                slots: [family; MAX_GAMEPADS],
                players: [family; MAX_PLAYERS],
            },
            words: BTreeMap::new(),
            listening: LISTENING.1.to_string(),
            revision: 0,
        }
    }
}

impl Families {
    /// Those of the controllers there are now. One that was unplugged keeps
    /// the names it had.
    fn now(self, input: &Input) -> Self {
        let connected = input.gamepads();
        let used = input.last_device().gamepad().filter(|pad| connected.contains(pad));
        let any = used.or_else(|| connected.first().copied());
        let any = any.map_or(self.any, |pad| input.gamepad_family(pad));
        let mut slots = self.slots;
        for &pad in connected {
            slots[pad.slot()] = input.gamepad_family(pad);
        }
        let players = std::array::from_fn(|player| match input.player_device(player) {
            Some(InputDevice::Gamepad(pad)) => slots[pad.slot()],
            _ => any,
        });
        Self { any, slots, players }
    }
}

impl BindingNames {
    /// The names now, if they are others than these.
    pub(crate) fn follow(&self, input: &Input, strings: Option<&Strings>) -> Option<Self> {
        let pads = self.pads.now(input);
        let revision = strings.map_or(0, Strings::revision);
        if pads == self.pads && revision == self.revision && *input.key_labels() == self.keys {
            return None;
        }
        let mut names = Self {
            keys: input.key_labels().clone(),
            pads,
            ..self.clone()
        };
        if revision != self.revision {
            names.revision = revision;
            names.read_words(strings);
        }
        Some(names)
    }

    fn read_words(&mut self, strings: Option<&Strings>) {
        self.words.clear();
        let text = |key: &str| engine_words::find(strings, key).map(Cow::into_owned);
        self.listening = text(LISTENING.0).unwrap_or_else(|| LISTENING.1.to_string());
        let gestures = super::Gesture::ALL.map(|g| gesture_name(g).0);
        let sticks = ["button", "hat", "up", "right", "down", "left"].map(|name| format!("joystick.{name}"));
        let others = sticks.into_iter().chain([HOLD.0, TWICE.0].map(String::from));
        for name in Glyph::all().map(Glyph::name).chain(gestures).chain(others) {
            if let Some(word) = text(&format!("input.{name}")) {
                self.words.insert(name, word);
            }
        }
    }

    fn word(&self, name: &str, english: &str) -> String {
        self.words.get(name).map_or(english, String::as_str).to_string()
    }

    pub(crate) fn keys(&self) -> &KeyLabels {
        &self.keys
    }

    pub(crate) fn glyph(&self, glyph: Glyph) -> String {
        match glyph {
            // The letter printed on it, in every language.
            Glyph::Key(key) if is_layout_key(key) => self.keys.label(key).to_string(),
            glyph => self.word(&glyph.name(), glyph.label()),
        }
    }

    fn family(&self, pad: GamepadSelector) -> ControllerFamily {
        match pad {
            GamepadSelector::Any => self.pads.any,
            GamepadSelector::Slot(pad) => self.pads.slots[pad.slot()],
            GamepadSelector::Player(player) => self.pads.players.get(player).copied().unwrap_or(self.pads.any),
            _ => self.pads.any,
        }
    }

    /// What `binding` is called.
    pub(crate) fn button(&self, binding: &ButtonBinding) -> String {
        match *binding {
            ButtonBinding::Together { ref hold, ref press } => {
                format!("{} + {}", self.button(hold), self.button(press))
            }
            ButtonBinding::Hold { ref button, .. } => {
                self.word(HOLD.0, HOLD.1).replace("{button}", &self.button(button))
            }
            ButtonBinding::DoubleTap(ref button) => {
                self.word(TWICE.0, TWICE.1).replace("{button}", &self.button(button))
            }
            ButtonBinding::Key(key) => self.glyph(Glyph::Key(key)),
            ButtonBinding::Mouse(button) => self.glyph(Glyph::Mouse(button)),
            ButtonBinding::Wheel(step) => self.glyph(Glyph::Wheel(step)),
            ButtonBinding::Gamepad { pad, button } => self.glyph(Glyph::Button(self.family(pad), button)),
            ButtonBinding::Gesture(gesture) => {
                let (name, english) = gesture_name(gesture);
                self.word(&name, &english)
            }
            ButtonBinding::Joystick { button, .. } => self
                .word("joystick.button", "Joystick {number}")
                .replace("{number}", &button.saturating_add(1).to_string()),
            ButtonBinding::JoystickHat { hat, direction, .. } => {
                let way = ["up", "right", "down", "left"][direction as usize];
                self.word("joystick.hat", "Joystick hat {number} {direction}")
                    .replace("{number}", &hat.saturating_add(1).to_string())
                    .replace("{direction}", &self.word(&format!("joystick.{way}"), way))
            }
            _ => String::new(),
        }
    }

    /// The stick that `input` is one axis of: what a player moves.
    fn stick(&self, input: &PressedInput) -> Option<String> {
        let PressedInput::Axis(AxisBinding::Gamepad { pad, axis, .. }) = input else {
            return None;
        };
        let stick = match axis {
            GamepadAxis::LeftStickX | GamepadAxis::LeftStickY => GamepadStick::Left,
            GamepadAxis::RightStickX | GamepadAxis::RightStickY => GamepadStick::Right,
            _ => return None,
        };
        Some(self.glyph(Glyph::Stick(self.family(*pad), stick)))
    }

    /// What `input` is called.
    pub(crate) fn input(&self, input: &PressedInput) -> String {
        let two = |a: ButtonBinding, b: ButtonBinding| format!("{}/{}", self.button(&a), self.button(&b));
        match input {
            PressedInput::Button(button) => self.button(button),
            PressedInput::Axis(axis) => match *axis {
                AxisBinding::Gamepad { pad, axis, .. } => self.glyph(Glyph::Axis(self.family(pad), axis)),
                AxisBinding::Keys { negative, positive } => two(negative.into(), positive.into()),
                AxisBinding::Buttons {
                    pad,
                    negative,
                    positive,
                } => {
                    let on = |button| ButtonBinding::Gamepad { pad, button };
                    two(on(negative), on(positive))
                }
                AxisBinding::Gesture { axis, .. } => spaced(&format!("{axis:?}")),
                AxisBinding::Wheel { axis, .. } => {
                    let [back, on] = axis.steps();
                    two(back.into(), on.into())
                }
                AxisBinding::Joystick { axis, .. } => format!("Joystick axis {}", axis.saturating_add(1)),
                _ => String::new(),
            },
            _ => String::new(),
        }
    }
}

/// `gesture.swipe_up` and "Swipe Up".
fn gesture_name(gesture: super::Gesture) -> (String, String) {
    let english = spaced(&format!("{gesture:?}"));
    (format!("gesture.{}", english.to_lowercase().replace(' ', "_")), english)
}

/// `SwipeUp` as "Swipe Up".
fn spaced(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_uppercase() && !out.is_empty() {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// # Names of keys and buttons
impl crate::ctx::Ctx {
    /// What a player calls a key, a button or a stick: the letter their
    /// keyboard has on it, the button's name on their controller, in their
    /// language. It is what a [key-binding field](crate::ui::Ui::key_binding)
    /// shows, for text of your own ("Press Z to jump").
    ///
    /// A [string table](crate::locale::Strings) translates the names with
    /// `input.` and the [name of its glyph](crate::input::Glyph::name):
    /// `input.key.space`, `input.mouse.left`,
    /// `input.pad.playstation.south`.
    /// ```
    /// use ponko::input::KeyLabels;
    /// use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     assert_eq!(ctx.binding_label(Key::W), "W");
    ///     // On a French keyboard.
    ///     ctx.input.set_key_labels(KeyLabels::from_layout(|k| (k == Key::W).then_some('z')));
    ///     assert_eq!(ctx.binding_label(Key::W), "Z");
    ///     assert_eq!(ctx.binding_label(MouseButton::Right), "Right Mouse");
    /// });
    /// ```
    #[must_use]
    pub fn binding_label(&self, input: impl Into<PressedInput>) -> String {
        let strings = self.world.get_resource::<Strings>();
        let input = input.into();
        match self.ui_state.names.follow(&self.input, strings) {
            Some(names) => names.input(&input),
            None => self.ui_state.names.input(&input),
        }
    }

    /// [`binding_label`](Self::binding_label), but a stick as a whole and not
    /// one axis of it.
    pub(crate) fn stick_label(&self, input: PressedInput) -> String {
        let strings = self.world.get_resource::<Strings>();
        let now = self.ui_state.names.follow(&self.input, strings);
        let stick = now.as_ref().unwrap_or(&self.ui_state.names).stick(&input);
        stick.unwrap_or_else(|| self.binding_label(input))
    }
}
