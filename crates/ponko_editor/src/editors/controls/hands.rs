//! What is pressed while the page is in front goes into an [`Input`] of its
//! own: to try the actions without a game, and to hear what to bind.

use std::time::{Duration, Instant};

use eframe::egui::{self, Event, Modifiers, MouseWheelUnit, Rect, Ui, Vec2};
use ponko::actions::InputEvent;
use ponko::input::{ControllerFamily, Input, InputTester, Key};
use ponko::prelude::{ActionMap, vec2};

use super::names::{key_of, mouse_of};
use crate::editor::Editor;

/// Who gets the keys.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    /// Something else, such as a text box.
    Nobody,
    /// The actions, to try them; the page is at this place.
    Try(Rect),
    /// The one that is bound; the mouse counts only inside this box.
    Listen(Rect),
}

pub struct Hands {
    tester: InputTester,
    start: Instant,
    /// Controllers are read from the first frame on.
    reads: bool,
    keys: Vec<Key>,
}

impl Default for Hands {
    fn default() -> Self {
        Self {
            tester: InputTester::new(),
            start: Instant::now(),
            reads: false,
            keys: super::names::keys(),
        }
    }
}

/// The keys that the system makes something else of.
fn hidden(event: &Event) -> Option<Key> {
    Some(match event {
        Event::Copy => Key::C,
        Event::Cut => Key::X,
        Event::Paste(_) => Key::V,
        _ => return None,
    })
}

/// Whether a key alone is the page's: F5 still plays.
pub fn is_plain(key: egui::Key, modifiers: Modifiers) -> bool {
    use egui::Key as E;
    let special = matches!(
        key,
        E::F1 | E::F2 | E::F3 | E::F4 | E::F5 | E::F6 | E::F7 | E::F8 | E::F9 | E::F10 | E::F11 | E::F12
    );
    !modifiers.command && !modifiers.ctrl && !special
}

impl Hands {
    pub fn input(&mut self) -> &mut Input {
        self.tester.input()
    }

    /// Tries these bindings from now on.
    pub fn bind(&mut self, map: &ActionMap) {
        self.tester.input().set_actions(map.clone());
    }

    /// The controller in use: whose it is and what it is called.
    pub fn controller(&mut self) -> Option<(ControllerFamily, String)> {
        let input = self.tester.input();
        let pad = *input.gamepads().first()?;
        let info = input.gamepad_info(pad)?;
        Some((info.family, info.name.clone()))
    }

    /// One frame. Whether Escape or a click elsewhere ends the listening.
    pub fn frame(&mut self, ui: &Ui, editor: &mut Editor, mode: Mode) -> bool {
        if !std::mem::replace(&mut self.reads, true) {
            self.tester.read_gamepads();
        }
        let now = self.start.elapsed().as_secs_f64();
        self.tester.begin_frame(now);
        let input = self.tester.input();
        let mut ends = false;
        let (pointer, motion, focused) =
            ui.input(|i| (i.pointer.latest_pos(), i.pointer.delta(), i.viewport().focused));
        if mode == Mode::Nobody || focused == Some(false) {
            input.feed(InputEvent::FocusLost);
            return false;
        }
        let place = match mode {
            Mode::Listen(rect) | Mode::Try(rect) => rect,
            Mode::Nobody => Rect::NOTHING,
        };
        let listens = matches!(mode, Mode::Listen(_));
        let inside = pointer.is_some_and(|at| place.contains(at));
        let events = ui.input(|i| i.events.clone());
        for event in &events {
            match event {
                Event::Key {
                    key,
                    physical_key,
                    pressed,
                    repeat,
                    ..
                } if !repeat => {
                    let key = physical_key.unwrap_or(*key);
                    if listens && key == egui::Key::Escape {
                        ends |= pressed;
                    } else if let Some(key) = key_of(key) {
                        input.feed(InputEvent::Key(key, *pressed));
                    }
                }
                Event::PointerButton {
                    pos, button, pressed, ..
                } => {
                    let inside = place.contains(*pos);
                    ends |= listens && *pressed && !inside;
                    if inside || !pressed {
                        input.feed(InputEvent::Mouse(mouse_of(*button), *pressed));
                    }
                }
                Event::MouseWheel { unit, delta, .. } if inside => {
                    // A trackpad counts in points, and scrolls far.
                    let share = match unit {
                        MouseWheelUnit::Point => 0.01,
                        MouseWheelUnit::Line => 1.0,
                        MouseWheelUnit::Page => 3.0,
                    };
                    input.feed(InputEvent::MouseWheel(vec2(delta.x, delta.y) * share));
                }
                event if listens => {
                    if let Some(key) = hidden(event) {
                        input.feed(InputEvent::Key(key, true));
                        input.feed(InputEvent::Key(key, false));
                    }
                }
                _ => {}
            }
        }
        if inside && motion != Vec2::ZERO {
            input.feed(InputEvent::MouseMotion(vec2(motion.x, motion.y)));
        }
        if listens {
            editor.captures = Some(ui.ctx().cumulative_frame_nr());
            ui.input_mut(|i| {
                i.events
                    .retain(|event| !matches!(event, Event::Key { .. } | Event::Text(_)) && hidden(event).is_none());
                if inside {
                    i.smooth_scroll_delta = Vec2::ZERO;
                }
            });
        } else {
            editor.has_plain_keys(ui.ctx());
            // Tab still goes through the page.
            ui.input_mut(|i| {
                i.events.retain(|event| match event {
                    Event::Key { key, modifiers, .. } => !is_plain(*key, *modifiers) || *key == egui::Key::Tab,
                    _ => true,
                });
            });
        }
        ends
    }

    /// Asks for the next frame: at once while something is held or a
    /// controller could be, else now and then, for one that is plugged in.
    pub fn go_on(&mut self, ui: &Ui, moving: bool) {
        let input = self.tester.input();
        let held = !input.gamepads().is_empty() || moving || self.keys.iter().any(|key| input.key_down(*key));
        let wait = if held { 16 } else { 250 };
        ui.ctx().request_repaint_after(Duration::from_millis(wait));
    }
}
