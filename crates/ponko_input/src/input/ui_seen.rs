//! What the retained UI saw of this frame's input, so input a system feeds
//! later in the frame (a replay, a test, a bot) reaches the UI in the same
//! frame: the engine runs the UI over what is new since, between systems
//! (`Ctx::feed_ui_same_frame`), and the edges it saw already are hidden from
//! that pass so a press is not taken twice.

use glam::Vec2;

use super::since::Reader;
use super::{Edges, GamepadButton, Input, Key, MAX_GAMEPADS, MouseButton};
use crate::actions::ButtonBinding;
use crate::ui::UiUsed;

/// The frame's edges: pressed and released this frame, for every button
/// the UI reads, plus the wheel and how much text was typed.
#[derive(Debug, Clone)]
pub(crate) struct Taken {
    keys: Edges<{ Key::COUNT }>,
    mouse: Edges<{ MouseButton::COUNT }>,
    pads: [Edges<{ GamepadButton::COUNT }>; MAX_GAMEPADS],
    wheel: Vec2,
    stepped: [bool; 4],
    text_len: usize,
    pointer_pressed: bool,
    pointer_released: bool,
}

impl Default for Taken {
    fn default() -> Self {
        Self {
            keys: Edges::NONE,
            mouse: Edges::NONE,
            pads: [Edges::NONE; MAX_GAMEPADS],
            wheel: Vec2::ZERO,
            stepped: [false; 4],
            text_len: 0,
            pointer_pressed: false,
            pointer_released: false,
        }
    }
}

/// The UI's view of this frame's input.
#[derive(Debug, Clone, Default)]
pub(crate) struct UiSeen {
    /// The UI took this frame's input (set after its pass at the start of
    /// the frame, cleared when the frame's input is).
    marked: bool,
    /// Input was fed since the UI last took it.
    pub(crate) fed: bool,
    /// The edges the UI took.
    seen: Taken,
    /// The frame's edges while a same-frame pass sees only the new ones.
    held_back: Taken,
    /// The typed text the UI took, held back during a same-frame pass.
    text: String,
    /// Who read the input before the same-frame pass.
    reader: Reader,
}

/// Keeps in `now` the edges `seen` doesn't have, and returns them as
/// they were.
fn hide<const N: usize>(now: &mut Edges<N>, seen: &Edges<N>, back: &mut Edges<N>) {
    *back = *now;
    for i in 0..N {
        now.pressed[i] &= !seen.pressed[i];
        now.released[i] &= !seen.released[i];
    }
}

impl Input {
    /// The retained UI took this frame's input: what a system feeds from
    /// now on is new to it.
    #[doc(hidden)]
    pub fn mark_ui_seen(&mut self) {
        let (pressed, released) = self.touch.pointer_edges();
        let s = &mut self.ui_seen.seen;
        s.keys = self.keys.edges.frame;
        s.mouse = self.mouse.edges.frame;
        for (seen, pad) in s.pads.iter_mut().zip(&self.pads) {
            *seen = pad.buttons.edges.frame;
        }
        s.wheel = self.moved.frame.wheel;
        s.stepped = self.moved.frame.stepped;
        s.text_len = self.typed_text.frame.len();
        s.pointer_pressed = pressed;
        s.pointer_released = released;
        self.ui_seen.marked = true;
        self.ui_seen.fed = false;
    }

    /// A system fed input: when the UI already took this frame's, it takes
    /// the new input after this system.
    pub(crate) fn fed_after_ui(&mut self) {
        self.ui_seen.fed |= self.ui_seen.marked;
    }

    /// Whether input was fed since the UI took it this frame.
    #[inline]
    #[doc(hidden)]
    pub fn fed_since_ui(&self) -> bool {
        self.ui_seen.fed
    }

    /// This frame's input from now until [`show_seen_edges`](Self::show_seen_edges)
    /// has only the edges the UI did not take yet: a press it saw is not
    /// pressed again, the text it saw is not typed again. The UI reads the
    /// frame's input, also between two simulation systems.
    #[doc(hidden)]
    pub fn hide_seen_edges(&mut self) {
        self.ui_seen.reader = self.reader;
        self.set_reader(Reader::Frame);
        let UiSeen {
            seen, held_back, text, ..
        } = &mut self.ui_seen;
        hide(&mut self.keys.edges.frame, &seen.keys, &mut held_back.keys);
        hide(&mut self.mouse.edges.frame, &seen.mouse, &mut held_back.mouse);
        for ((pad, seen), back) in self.pads.iter_mut().zip(&seen.pads).zip(&mut held_back.pads) {
            hide(&mut pad.buttons.edges.frame, seen, back);
        }
        let (wheel, typed_text) = (&mut self.moved.frame.wheel, &mut self.typed_text.frame);
        held_back.wheel = *wheel;
        *wheel -= seen.wheel;
        held_back.stepped = self.moved.frame.stepped;
        for (now, seen) in self.moved.frame.stepped.iter_mut().zip(seen.stepped) {
            *now &= !seen;
        }
        let typed = seen.text_len.min(typed_text.len());
        text.clear();
        text.push_str(&typed_text[..typed]);
        typed_text.drain(..typed);
        let (pressed, released) = self.touch.pointer_edges();
        held_back.pointer_pressed = pressed;
        held_back.pointer_released = released;
        self.touch
            .set_pointer_edges(pressed && !seen.pointer_pressed, released && !seen.pointer_released);
    }

    /// Puts back the edges [`hide_seen_edges`](Self::hide_seen_edges) hid:
    /// the frame's input is whole again, and the UI has taken all of it.
    #[doc(hidden)]
    pub fn show_seen_edges(&mut self) {
        let UiSeen { held_back, text, .. } = &mut self.ui_seen;
        self.keys.edges.frame = held_back.keys;
        self.mouse.edges.frame = held_back.mouse;
        for (pad, back) in self.pads.iter_mut().zip(&held_back.pads) {
            pad.buttons.edges.frame = *back;
        }
        self.moved.frame.wheel = held_back.wheel;
        self.moved.frame.stepped = held_back.stepped;
        self.typed_text.frame.insert_str(0, text);
        self.touch
            .set_pointer_edges(held_back.pointer_pressed, held_back.pointer_released);
        self.mark_ui_seen();
        self.set_reader(self.ui_seen.reader);
    }

    /// The UI used some of this frame's input to press a button or close
    /// something: that is no press in the world. Simulation systems see those
    /// buttons up until they are let go and pressed again; frame systems see
    /// them as they are and ask `Ui::wants_keyboard` and `Ui::wants_pointer`.
    /// `scrolled`: the UI had the wheel, whose steps are its own too.
    #[doc(hidden)]
    pub fn take_used(&mut self, used: &UiUsed, scrolled: bool) {
        let wheel = scrolled || matches!(used.captured, Some(ButtonBinding::Wheel(_)));
        if !used.any() && !wheel {
            return;
        }
        if wheel {
            self.moved.tick.stepped = [false; 4];
            self.moved.tick.steps = Vec2::ZERO;
        }
        let buttons = used.buttons;
        let fingers = used.pointer && self.touch.pointer_is_touch;
        let mouse = |b| match b {
            MouseButton::Left => used.pointer && !fingers,
            MouseButton::Right => used.secondary,
            _ => false,
        };
        let key = |k| match k {
            Key::Enter | Key::Space => used.confirm,
            Key::Escape => used.cancel,
            Key::F10 => used.menu,
            _ => false,
        };
        let pad = |b| {
            used.typing
                || (used.confirm && b == buttons.confirm)
                || (used.cancel && b == buttons.cancel)
                || (used.menu && b == buttons.menu)
        };
        // Only what changed now: a Space held in the game when Enter
        // pressed the button stays held.
        let (keys, mice) = (self.keys.edges.frame, self.mouse.edges.frame);
        for (i, &k) in Key::ALL.iter().enumerate() {
            debug_assert_eq!(k as usize, i);
            if keys.pressed[i] && (key(k) || used.captured == Some(ButtonBinding::Key(k))) {
                self.keys.take(i);
            }
        }
        for &b in &MouseButton::ALL {
            let i = b as usize;
            if (mice.pressed[i] || mice.released[i]) && (mouse(b) || used.captured == Some(ButtonBinding::Mouse(b))) {
                self.mouse.take(i);
            }
        }
        for state in &mut self.pads {
            for &b in &GamepadButton::ALL {
                let captured = matches!(used.captured, Some(ButtonBinding::Gamepad { button, .. }) if button == b);
                if state.buttons.edges.frame.pressed[b as usize] && (pad(b) || captured) {
                    state.buttons.take(b as usize);
                }
            }
        }
        if fingers {
            self.touch.take_gestures();
        }
        self.refresh_actions();
        // The actions bound to one of them: their press is gone as well.
        let (now_keys, now_mice, pads) = (&self.keys, &self.mouse, &self.pads);
        self.actions
            .taken(&self.controllers.players, |binding, device| match *binding {
                ButtonBinding::Key(k) => keys.pressed[k as usize] && !now_keys.edges.tick.pressed[k as usize],
                ButtonBinding::Mouse(b) => {
                    let i = b as usize;
                    (mice.pressed[i] && !now_mice.edges.tick.pressed[i])
                        || (mice.released[i] && !now_mice.edges.tick.released[i])
                }
                ButtonBinding::Gamepad { button, .. } => pads.iter().enumerate().any(|(slot, p)| {
                    if device.is_some_and(|d| d.gamepad().is_none_or(|own| own.slot() != slot)) {
                        return false;
                    }
                    let (i, edges) = (button as usize, &p.buttons.edges);
                    edges.frame.pressed[i] && !edges.tick.pressed[i]
                }),
                ButtonBinding::Gesture(_) => fingers,
                ButtonBinding::Wheel(_) => wheel,
                _ => false,
            });
    }

    /// The frame's input is cleared: the next frame's UI pass takes it anew.
    pub(crate) fn end_ui_frame(&mut self) {
        self.ui_seen.marked = false;
        self.ui_seen.fed = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::InputEvent;

    #[test]
    fn hidden_edges_are_only_those_fed_after_the_ui_took_its_input() {
        let mut input = Input::new();
        input.feed(InputEvent::Key(Key::Tab, true));
        input.add_text("ab");
        input.feed(InputEvent::MouseWheel(Vec2::new(0.0, 1.0)));
        input.mark_ui_seen();
        assert!(!input.fed_since_ui());
        input.feed(InputEvent::Key(Key::Enter, true));
        input.add_text("c");
        input.feed(InputEvent::MouseWheel(Vec2::new(0.0, 2.0)));
        assert!(input.fed_since_ui());
        input.hide_seen_edges();
        assert!(!input.key_pressed(Key::Tab), "the UI saw Tab already");
        assert!(input.key_down(Key::Tab), "it is still held");
        assert!(input.key_pressed(Key::Enter));
        assert_eq!(input.typed_text(), "c");
        assert_eq!(input.mouse_wheel(), Vec2::new(0.0, 2.0));
        input.show_seen_edges();
        assert!(input.key_pressed(Key::Tab) && input.key_pressed(Key::Enter));
        assert_eq!(input.typed_text(), "abc");
        assert_eq!(input.mouse_wheel(), Vec2::new(0.0, 3.0));
        assert!(!input.fed_since_ui(), "the UI has taken everything");
    }

    #[test]
    fn input_fed_before_the_ui_took_it_is_not_fed_after() {
        let mut input = Input::new();
        input.feed(InputEvent::Key(Key::Tab, true));
        assert!(!input.fed_since_ui(), "the frame's UI pass has not run yet");
        input.mark_ui_seen();
        input.end_frame();
        input.feed(InputEvent::Key(Key::Tab, false));
        assert!(!input.fed_since_ui(), "a new frame: its UI pass takes it");
    }

    #[test]
    fn a_tap_fed_after_the_ui_is_a_new_press_and_release_of_the_touch_pointer() {
        let mut input = Input::new();
        input.mark_ui_seen();
        input.feed(InputEvent::touch_start(1, Vec2::new(10.0, 10.0)));
        input.feed(InputEvent::touch_end(1, Vec2::new(10.0, 10.0)));
        input.hide_seen_edges();
        assert_eq!(input.ui_pointer(), (Vec2::new(10.0, 10.0), true, false, true));
        input.show_seen_edges();
        // Taken: a second pass sees no new press.
        input.hide_seen_edges();
        assert_eq!(input.ui_pointer(), (Vec2::new(10.0, 10.0), false, false, false));
        input.show_seen_edges();
    }
}
