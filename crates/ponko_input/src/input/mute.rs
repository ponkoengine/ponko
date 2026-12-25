//! Input that doesn't reach the game for a while
//! (`Ctx::wipe`): meanwhile only what the player
//! holds is remembered, to be held again afterwards.

use super::Input;
use crate::actions::InputEvent;

impl Input {
    /// Lets go of everything; from now on nothing is pressed.
    #[doc(hidden)]
    pub fn mute(&mut self) {
        if self.muted.is_some() {
            return;
        }
        let mut held = self.held_as_events();
        held.retain(|e| !matches!(e, InputEvent::MouseMove(_)));
        for &joystick in &self.joysticks.connected {
            let state = &self.joysticks.states[joystick.slot()];
            let buttons = state.buttons.iter().enumerate().filter(|(_, b)| b.down());
            held.extend(buttons.map(|(i, _)| InputEvent::JoystickButton(joystick, i, true)));
            let axes = state.axes.iter().enumerate().filter(|(_, v)| **v != 0.0);
            held.extend(axes.map(|(i, v)| InputEvent::JoystickAxis(joystick, i, *v)));
            let hats = state.hats.iter().enumerate().filter(|(_, v)| **v != glam::IVec2::ZERO);
            held.extend(hats.map(|(i, v)| InputEvent::JoystickHat(joystick, i, *v)));
        }
        self.keys.release_all();
        self.mouse.release_all();
        self.touch.cancel_all();
        for pad in &mut self.pads {
            pad.buttons.release_all();
            pad.axes.fill(0.0);
        }
        for state in &mut self.joysticks.states {
            state.buttons.iter_mut().for_each(|b| b.set(false));
            state.axes.fill(0.0);
            state.hats.fill(glam::IVec2::ZERO);
        }
        self.muted = Some(held);
        self.refresh_actions();
    }

    /// Input reaches the game again. What is held is held, not pressed: the
    /// key that started a level doesn't jump in it.
    #[doc(hidden)]
    pub fn unmute(&mut self) {
        let Some(held) = self.muted.take() else { return };
        for event in held {
            match event {
                InputEvent::Key(key, _) => self.keys.hold(key as usize),
                InputEvent::Mouse(button, _) => self.mouse.hold(button as usize),
                InputEvent::GamepadButton(pad, button, _) => self.pads[pad.slot()].buttons.hold(button as usize),
                InputEvent::GamepadAxis(pad, axis, value) => self.pads[pad.slot()].axes[axis as usize] = value,
                InputEvent::JoystickAxis(joystick, i, value) => {
                    if let Some(axis) = self.joysticks.states[joystick.slot()].axes.get_mut(i) {
                        *axis = value;
                    }
                }
                InputEvent::JoystickButton(joystick, i, _) => {
                    if let Some(button) = self.joysticks.states[joystick.slot()].buttons.get_mut(i) {
                        button.hold();
                    }
                }
                InputEvent::JoystickHat(joystick, i, value) => {
                    if let Some(hat) = self.joysticks.states[joystick.slot()].hats.get_mut(i) {
                        *hat = value;
                    }
                }
                _ => {}
            }
        }
        // Held actions aren't pressed either.
        self.refresh_actions_for(true);
    }

    /// Nothing reaches the game now.
    #[doc(hidden)]
    pub const fn is_muted(&self) -> bool {
        self.muted.is_some()
    }

    /// While muted: true, and `event` changes only what is held afterwards.
    pub(crate) fn mutes(&mut self, event: &InputEvent) -> bool {
        use InputEvent as E;
        let Some(held) = &mut self.muted else { return false };
        // The same control, and whether it is held now.
        let on = match *event {
            E::Key(key, down) => {
                held.retain(|e| !matches!(e, E::Key(k, _) if *k == key));
                down
            }
            E::Mouse(button, down) => {
                held.retain(|e| !matches!(e, E::Mouse(b, _) if *b == button));
                down
            }
            E::GamepadButton(pad, button, down) => {
                held.retain(|e| !matches!(e, E::GamepadButton(p, b, _) if (*p, *b) == (pad, button)));
                down
            }
            E::GamepadAxis(pad, axis, value) => {
                held.retain(|e| !matches!(e, E::GamepadAxis(p, a, _) if (*p, *a) == (pad, axis)));
                value != 0.0
            }
            E::JoystickAxis(joystick, axis, value) => {
                held.retain(|e| !matches!(e, E::JoystickAxis(j, a, _) if (*j, *a) == (joystick, axis)));
                value != 0.0
            }
            E::JoystickButton(joystick, button, down) => {
                held.retain(|e| !matches!(e, E::JoystickButton(j, b, _) if (*j, *b) == (joystick, button)));
                down
            }
            E::JoystickHat(joystick, hat, value) => {
                held.retain(|e| !matches!(e, E::JoystickHat(j, h, _) if (*j, *h) == (joystick, hat)));
                value != glam::IVec2::ZERO
            }
            E::GamepadDisconnected(pad) => {
                held.retain(|e| !matches!(e, E::GamepadButton(p, ..) | E::GamepadAxis(p, ..) if *p == pad));
                false
            }
            E::JoystickDisconnected(joystick) => {
                held.retain(|e| {
                    !matches!(e, E::JoystickAxis(j, ..) | E::JoystickButton(j, ..) | E::JoystickHat(j, ..) if *j == joystick)
                });
                false
            }
            E::FocusLost => {
                held.clear();
                false
            }
            _ => false,
        };
        if on {
            held.push(*event);
        }
        true
    }
}
