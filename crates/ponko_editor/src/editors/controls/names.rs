//! What keys, buttons and the rest are called, how they are drawn, and
//! which of the engine's keys one of the window's is.

use std::collections::HashMap;

use eframe::egui::{
    self, Align2, Color32, ColorImage, CornerRadius, Painter, Pos2, Rect, Stroke, StrokeKind, TextureHandle,
    TextureOptions, Vec2, pos2,
};
use ponko::actions::{Action, Axis2Binding, AxisBinding, ButtonBinding, PressedInput};
use ponko::input::{
    ControllerFamily, GamepadAxis, GamepadButton, GamepadStick, Gesture, GestureAxis, Glyph, GlyphAtlas, Key,
    KeyLabels, MouseButton, WheelAxis, WheelStep,
};

use crate::theme::{self, Theme, size, space};

/// The pictures and names of keys and buttons.
pub struct Art {
    atlas: GlyphAtlas,
    drawn: HashMap<Glyph, TextureHandle>,
    /// What is printed on this keyboard.
    labels: KeyLabels,
    /// Whose buttons are shown: of the controller that is plugged in.
    pub family: ControllerFamily,
}

/// One part of a binding as it is drawn.
#[derive(Debug, Clone, PartialEq)]
pub enum Bit {
    /// A cap with this on it.
    Cap(String),
    Picture(Glyph),
    /// Words between and behind them.
    Word(String),
}

impl Default for Art {
    fn default() -> Self {
        Self {
            atlas: GlyphAtlas::new(64),
            drawn: HashMap::new(),
            labels: KeyLabels::system().unwrap_or_else(KeyLabels::us),
            family: ControllerFamily::Xbox,
        }
    }
}

pub fn gesture(gesture: Gesture) -> &'static str {
    match gesture {
        Gesture::Tap => "Tap",
        Gesture::DoubleTap => "Double tap",
        Gesture::LongPress => "Long press",
        Gesture::Drag => "Drag",
        Gesture::Pinch => "Pinch",
        Gesture::Rotate => "Turn two fingers",
        Gesture::SwipeLeft => "Swipe left",
        Gesture::SwipeRight => "Swipe right",
        Gesture::SwipeUp => "Swipe up",
        Gesture::SwipeDown => "Swipe down",
        _ => "Touch",
    }
}

fn gesture_axis(axis: GestureAxis) -> &'static str {
    match axis {
        GestureAxis::Pinch => "Pinch",
        GestureAxis::Rotate => "Turn two fingers",
        GestureAxis::DragX => "Drag across",
        GestureAxis::DragY => "Drag up and down",
        _ => "Touch",
    }
}

fn word(text: impl Into<String>) -> Bit {
    Bit::Word(text.into())
}

impl Art {
    /// What key `key` is called, as printed on this keyboard.
    pub fn key(&self, key: Key) -> String {
        match key {
            Key::Up => "↑".into(),
            Key::Down => "↓".into(),
            Key::Left => "←".into(),
            Key::Right => "→".into(),
            Key::LeftSuper | Key::RightSuper if cfg!(target_os = "macos") => "⌘".into(),
            Key::LeftAlt | Key::RightAlt if cfg!(target_os = "macos") => "⌥".into(),
            _ => self.labels.label(key).to_string(),
        }
    }

    /// The longer name of a key, for lists: `Left Shift`, `Up arrow`.
    pub fn key_in_words(&self, key: Key) -> String {
        match key {
            Key::Up => "Up arrow".into(),
            Key::Down => "Down arrow".into(),
            Key::Left => "Left arrow".into(),
            Key::Right => "Right arrow".into(),
            _ => {
                let label = self.labels.label(key).to_string();
                let name = crate::document::words(&format!("{key:?}"));
                // `Num 1` is just 1, but two keys say `Shift`.
                if name.starts_with("Num ") || label.eq_ignore_ascii_case(&name) || label.chars().count() == 1 {
                    if name.starts_with("Numpad") { name } else { label }
                } else {
                    name
                }
            }
        }
    }

    pub fn pad_button(&self, button: GamepadButton) -> &'static str {
        Glyph::Button(self.family, button).label()
    }

    fn pad(&self, button: GamepadButton) -> Bit {
        Bit::Picture(Glyph::Button(self.family, button))
    }

    pub fn of_button(&self, binding: &ButtonBinding) -> Vec<Bit> {
        match binding {
            ButtonBinding::Key(key) => vec![Bit::Cap(self.key(*key))],
            ButtonBinding::Mouse(button) => vec![Bit::Picture(Glyph::Mouse(*button))],
            ButtonBinding::Gamepad { button, .. } => vec![self.pad(*button)],
            ButtonBinding::Gesture(which) => vec![Bit::Cap(gesture(*which).into())],
            ButtonBinding::Wheel(way) => vec![Bit::Picture(Glyph::Wheel(*way))],
            ButtonBinding::Joystick { button, .. } => vec![Bit::Cap(format!("Joystick {}", button + 1))],
            ButtonBinding::JoystickHat { direction, .. } => {
                vec![Bit::Cap(format!("Hat {}", format!("{direction:?}").to_lowercase()))]
            }
            ButtonBinding::Together { hold, press } => {
                let mut bits = self.of_button(hold);
                bits.push(word("+"));
                bits.extend(self.of_button(press));
                bits
            }
            ButtonBinding::Hold { button, .. } => {
                let mut bits = self.of_button(button);
                bits.push(word("held"));
                bits
            }
            ButtonBinding::DoubleTap(button) => {
                let mut bits = self.of_button(button);
                bits.push(word("twice"));
                bits
            }
            _ => vec![Bit::Cap("?".into())],
        }
    }

    pub fn of_axis(&self, binding: &AxisBinding) -> Vec<Bit> {
        match *binding {
            AxisBinding::Keys { negative, positive } => [negative, positive].map(|k| Bit::Cap(self.key(k))).into(),
            AxisBinding::Buttons { negative, positive, .. } => [negative, positive].map(|b| self.pad(b)).into(),
            AxisBinding::Gamepad { axis, .. } => vec![Bit::Picture(Glyph::Axis(self.family, axis))],
            AxisBinding::Gesture { axis, .. } => vec![Bit::Cap(gesture_axis(axis).into())],
            AxisBinding::Joystick { axis, .. } => vec![Bit::Cap(format!("Joystick axis {}", axis + 1))],
            AxisBinding::Wheel { axis, .. } => {
                let steps = match axis {
                    WheelAxis::Vertical => [WheelStep::Down, WheelStep::Up],
                    WheelAxis::Horizontal => [WheelStep::Left, WheelStep::Right],
                };
                steps.map(|step| Bit::Picture(Glyph::Wheel(step))).into()
            }
            _ => vec![Bit::Cap("?".into())],
        }
    }

    /// Of keys the upper one first, as they lie: W A S D.
    pub fn of_axis2(&self, binding: &Axis2Binding) -> Vec<Bit> {
        match *binding {
            Axis2Binding::Keys { left, right, up, down } => {
                [up, left, down, right].map(|k| Bit::Cap(self.key(k))).into()
            }
            Axis2Binding::Buttons {
                left, right, up, down, ..
            } => [up, left, down, right].map(|b| self.pad(b)).into(),
            Axis2Binding::Gamepad { stick, .. } => vec![Bit::Picture(Glyph::Stick(self.family, stick))],
            Axis2Binding::Drag { .. } => vec![Bit::Cap("Drag".into())],
            Axis2Binding::Mouse { .. } => vec![Bit::Picture(Glyph::MouseMotion)],
            _ => vec![Bit::Cap("?".into())],
        }
    }

    /// The bits of every binding of an action.
    pub fn of(&self, action: &Action) -> Vec<Vec<Bit>> {
        match action {
            Action::Button(list) => list.iter().map(|b| self.of_button(b)).collect(),
            Action::Axis(list) => list.iter().map(|b| self.of_axis(b)).collect(),
            Action::Axis2(list) => list.iter().map(|b| self.of_axis2(b)).collect(),
            _ => Vec::new(),
        }
    }

    /// The bits as text, for screen readers and messages: `W, A, S, D`.
    pub fn text(bits: &[Bit]) -> String {
        let mut out = String::new();
        for (i, bit) in bits.iter().enumerate() {
            let is_word = matches!(bit, Bit::Word(_)) || i > 0 && matches!(bits[i - 1], Bit::Word(_));
            if i > 0 {
                out.push_str(if is_word { " " } else { ", " });
            }
            match bit {
                Bit::Cap(text) | Bit::Word(text) => out.push_str(text),
                Bit::Picture(glyph) => out.push_str(glyph.label()),
            }
        }
        out
    }

    /// One thing that is pressed, in a word or two.
    pub fn pressed(&self, pressed: &PressedInput) -> String {
        match pressed {
            PressedInput::Button(ButtonBinding::Key(key)) => self.key_in_words(*key),
            PressedInput::Button(binding) => Self::text(&self.of_button(binding)),
            PressedInput::Axis(AxisBinding::Gamepad { axis, .. }) => match axis {
                GamepadAxis::LeftStickX | GamepadAxis::LeftStickY => "Left Stick".into(),
                GamepadAxis::RightStickX | GamepadAxis::RightStickY => "Right Stick".into(),
                axis => Glyph::Axis(self.family, *axis).label().into(),
            },
            _ => "It".into(),
        }
    }

    fn texture(&mut self, painter: &Painter, glyph: Glyph) -> TextureHandle {
        let Self { atlas, drawn, .. } = self;
        let handle = drawn.entry(glyph).or_insert_with(|| {
            let side = atlas.cell_size() as usize;
            let image = ColorImage::from_rgba_unmultiplied([side, side], &atlas.glyph_rgba(glyph));
            painter.ctx().load_texture(glyph.name(), image, TextureOptions::LINEAR)
        });
        handle.clone()
    }

    /// Draws `glyph` into `rect`.
    pub fn picture(&mut self, painter: &Painter, glyph: Glyph, rect: Rect) {
        let texture = self.texture(painter, glyph);
        let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        painter.image(texture.id(), rect, whole, Color32::WHITE);
    }

    /// Draws `bits` in a line from `at` on, their middle there; those that
    /// don't fit before `right` are left out. Returns where they end, and
    /// whether all were drawn.
    pub fn draw(&mut self, painter: &Painter, t: &Theme, at: Pos2, right: f32, bits: &[Bit], high: f32) -> (f32, bool) {
        let mut x = at.x;
        for bit in bits {
            let wide = match bit {
                Bit::Picture(_) => high + 4.0,
                Bit::Cap(text) | Bit::Word(text) => {
                    let font = theme::regular(size::SMALL);
                    let text = painter.layout_no_wrap(text.clone(), font, t.text);
                    let pad = if matches!(bit, Bit::Cap(_)) { 12.0 } else { 2.0 };
                    let least = if matches!(bit, Bit::Cap(_)) { high } else { 0.0 };
                    (text.size().x + pad).max(least)
                }
            };
            if x + wide > right {
                return (x, false);
            }
            let rect = Rect::from_min_size(pos2(x, at.y - high / 2.0), Vec2::new(wide, high));
            match bit {
                Bit::Picture(glyph) => {
                    self.picture(
                        painter,
                        *glyph,
                        Rect::from_center_size(rect.center(), Vec2::splat(high + 5.0)),
                    );
                }
                Bit::Cap(text) => cap(painter, t, rect, text, t.text),
                Bit::Word(text) => {
                    let font = theme::regular(size::SMALL);
                    painter.text(rect.center(), Align2::CENTER_CENTER, text, font, t.text_dim);
                }
            }
            x += wide + 3.0;
        }
        (x - 3.0, true)
    }

    /// How wide [`draw`](Self::draw) makes `bits`.
    pub fn width(painter: &Painter, bits: &[Bit], high: f32) -> f32 {
        let one = |bit: &Bit| match bit {
            Bit::Picture(_) => high + 4.0,
            Bit::Cap(text) | Bit::Word(text) => {
                let font = theme::regular(size::SMALL);
                let wide = painter.layout_no_wrap(text.clone(), font, Color32::WHITE).size().x;
                if matches!(bit, Bit::Cap(_)) {
                    (wide + 12.0).max(high)
                } else {
                    wide + 2.0
                }
            }
        };
        bits.iter().map(|bit| one(bit) + 3.0).sum::<f32>() - 3.0
    }
}

/// A key of a keyboard.
pub fn cap(painter: &Painter, t: &Theme, rect: Rect, text: &str, color: Color32) {
    let round = CornerRadius::same(space::ROUND);
    // Its lower edge is thicker, as of a key.
    painter.rect_filled(rect, round, t.active);
    let top = Rect::from_min_max(rect.min, rect.max - Vec2::new(0.0, 2.0));
    painter.rect(top, round, t.raised, Stroke::new(1.0, t.active), StrokeKind::Inside);
    painter.text(
        top.center(),
        Align2::CENTER_CENTER,
        text,
        theme::regular(size::SMALL),
        color,
    );
}

/// The engine's key at the place of one of the window's.
pub fn key_of(key: egui::Key) -> Option<Key> {
    use egui::Key as E;
    Some(match key {
        E::A => Key::A,
        E::B => Key::B,
        E::C => Key::C,
        E::D => Key::D,
        E::E => Key::E,
        E::F => Key::F,
        E::G => Key::G,
        E::H => Key::H,
        E::I => Key::I,
        E::J => Key::J,
        E::K => Key::K,
        E::L => Key::L,
        E::M => Key::M,
        E::N => Key::N,
        E::O => Key::O,
        E::P => Key::P,
        E::Q => Key::Q,
        E::R => Key::R,
        E::S => Key::S,
        E::T => Key::T,
        E::U => Key::U,
        E::V => Key::V,
        E::W => Key::W,
        E::X => Key::X,
        E::Y => Key::Y,
        E::Z => Key::Z,
        E::Num0 => Key::Num0,
        E::Num1 => Key::Num1,
        E::Num2 => Key::Num2,
        E::Num3 => Key::Num3,
        E::Num4 => Key::Num4,
        E::Num5 => Key::Num5,
        E::Num6 => Key::Num6,
        E::Num7 => Key::Num7,
        E::Num8 => Key::Num8,
        E::Num9 => Key::Num9,
        E::F1 => Key::F1,
        E::F2 => Key::F2,
        E::F3 => Key::F3,
        E::F4 => Key::F4,
        E::F5 => Key::F5,
        E::F6 => Key::F6,
        E::F7 => Key::F7,
        E::F8 => Key::F8,
        E::F9 => Key::F9,
        E::F10 => Key::F10,
        E::F11 => Key::F11,
        E::F12 => Key::F12,
        E::ArrowUp => Key::Up,
        E::ArrowDown => Key::Down,
        E::ArrowLeft => Key::Left,
        E::ArrowRight => Key::Right,
        E::Space => Key::Space,
        E::Enter => Key::Enter,
        E::Escape => Key::Escape,
        E::Tab => Key::Tab,
        E::Backspace => Key::Backspace,
        E::CapsLock => Key::CapsLock,
        E::Insert => Key::Insert,
        E::Delete => Key::Delete,
        E::Home => Key::Home,
        E::End => Key::End,
        E::PageUp => Key::PageUp,
        E::PageDown => Key::PageDown,
        E::ShiftLeft => Key::LeftShift,
        E::ShiftRight => Key::RightShift,
        E::ControlLeft => Key::LeftCtrl,
        E::ControlRight => Key::RightCtrl,
        E::AltLeft => Key::LeftAlt,
        E::AltRight => Key::RightAlt,
        E::SuperLeft => Key::LeftSuper,
        E::SuperRight => Key::RightSuper,
        E::Minus => Key::Minus,
        E::Equals | E::Plus => Key::Equal,
        E::OpenBracket => Key::LeftBracket,
        E::CloseBracket => Key::RightBracket,
        E::Backslash | E::Pipe => Key::Backslash,
        E::Semicolon | E::Colon => Key::Semicolon,
        E::Quote => Key::Apostrophe,
        E::Backtick => Key::Backquote,
        E::Comma => Key::Comma,
        E::Period => Key::Period,
        E::Slash | E::Questionmark => Key::Slash,
        _ => return None,
    })
}

pub const fn mouse_of(button: egui::PointerButton) -> MouseButton {
    match button {
        egui::PointerButton::Primary => MouseButton::Left,
        egui::PointerButton::Secondary => MouseButton::Right,
        egui::PointerButton::Middle => MouseButton::Middle,
        egui::PointerButton::Extra1 => MouseButton::Back,
        egui::PointerButton::Extra2 => MouseButton::Forward,
    }
}

/// Every key of the engine.
pub fn keys() -> Vec<Key> {
    Glyph::all()
        .filter_map(|glyph| match glyph {
            Glyph::Key(key) => Some(key),
            _ => None,
        })
        .collect()
}

pub const fn stick_name(stick: GamepadStick) -> &'static str {
    match stick {
        GamepadStick::Left => "Left Stick",
        GamepadStick::Right => "Right Stick",
    }
}
