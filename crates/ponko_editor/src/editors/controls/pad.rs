//! A picture of a controller, to choose a button from when none is at hand.

use eframe::egui::{Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2};
use ponko::input::{GamepadButton, GamepadStick, Glyph, Input};

use super::names::Art;
use crate::icons;
use crate::theme::{self, size, theme};

const WIDE: f32 = 300.0;
const HIGH: f32 = 190.0;

/// Where each button is, in a picture of [`WIDE`] by [`HIGH`], and how large.
const BUTTONS: [(GamepadButton, [f32; 4]); 16] = [
    (GamepadButton::LeftTrigger, [72.0, 14.0, 46.0, 20.0]),
    (GamepadButton::RightTrigger, [228.0, 14.0, 46.0, 20.0]),
    (GamepadButton::LeftBumper, [72.0, 38.0, 56.0, 18.0]),
    (GamepadButton::RightBumper, [228.0, 38.0, 56.0, 18.0]),
    (GamepadButton::LeftStick, [80.0, 82.0, 38.0, 38.0]),
    (GamepadButton::RightStick, [187.0, 126.0, 38.0, 38.0]),
    (GamepadButton::DPadUp, [113.0, 111.0, 18.0, 18.0]),
    (GamepadButton::DPadDown, [113.0, 141.0, 18.0, 18.0]),
    (GamepadButton::DPadLeft, [98.0, 126.0, 18.0, 18.0]),
    (GamepadButton::DPadRight, [128.0, 126.0, 18.0, 18.0]),
    (GamepadButton::North, [220.0, 63.0, 22.0, 22.0]),
    (GamepadButton::South, [220.0, 101.0, 22.0, 22.0]),
    (GamepadButton::West, [201.0, 82.0, 22.0, 22.0]),
    (GamepadButton::East, [239.0, 82.0, 22.0, 22.0]),
    (GamepadButton::Select, [131.0, 78.0, 24.0, 18.0]),
    (GamepadButton::Start, [169.0, 78.0, 24.0, 18.0]),
];

/// Draws it; the button that was clicked. Those that `input` holds are lit.
pub fn picture(ui: &mut Ui, art: &mut Art, input: &Input) -> Option<GamepadButton> {
    let t = theme(ui);
    let (whole, _) = ui.allocate_exact_size(Vec2::new(WIDE, HIGH), Sense::hover());
    let at = |x: f32, y: f32| whole.min + Vec2::new(x, y);
    let painter = ui.painter().clone();
    // Its body: a bar with a grip at each side.
    let line = Stroke::new(1.0, t.line);
    for x in [62.0, 238.0] {
        painter.circle(at(x, 142.0), 38.0, t.raised, line);
    }
    let body = Rect::from_min_max(at(26.0, 48.0), at(274.0, 158.0));
    painter.rect(body, CornerRadius::same(48), t.raised, line, StrokeKind::Inside);
    for x in [62.0, 238.0] {
        painter.circle_filled(at(x, 142.0), 37.0, t.raised);
    }
    let mut picked = None;
    for (button, [x, y, w, h]) in BUTTONS {
        let rect = Rect::from_center_size(at(x, y), Vec2::new(w, h));
        let response = ui.interact(rect, ui.scope_id().with(("pad", button as usize)), Sense::click());
        let name = art.pad_button(button);
        let info = eframe::egui::WidgetInfo::labeled(eframe::egui::Role::Button, true, name);
        response.widget_info(|| info.clone());
        let held = input.gamepads().iter().any(|&pad| input.gamepad_down(pad, button));
        let hot = held || response.hovered() || response.has_focus();
        let stick = matches!(button, GamepadButton::LeftStick | GamepadButton::RightStick);
        if stick {
            painter.circle(rect.center(), w / 2.0, t.field, Stroke::new(1.0, t.active));
            let which = if button == GamepadButton::LeftStick {
                GamepadStick::Left
            } else {
                GamepadStick::Right
            };
            let glyph = Glyph::Stick(art.family, which);
            art.picture(&painter, glyph, rect.shrink(5.0));
        } else if let Some(icon) = arrow(button) {
            painter.rect(rect, 3.0, t.field, Stroke::new(1.0, t.active), StrokeKind::Inside);
            let font = theme::regular(size::SMALL);
            painter.text(rect.center(), Align2::CENTER_CENTER, icon, font, t.text);
        } else {
            art.picture(&painter, Glyph::Button(art.family, button), square(rect));
        }
        if hot {
            let round = if stick { w / 2.0 } else { 6.0 };
            let fill = if held {
                t.accent.gamma_multiply(0.35)
            } else {
                Color32::TRANSPARENT
            };
            let line = Stroke::new(1.5, t.accent);
            painter.rect(rect.expand(2.0), round, fill, line, StrokeKind::Outside);
        }
        let hint = if stick {
            format!(
                "Press the {}",
                if x < WIDE / 2.0 { "left stick" } else { "right stick" }
            )
        } else {
            name.to_string()
        };
        if response.on_hover_text(hint).clicked() {
            picked = Some(button);
        }
    }
    picked
}

const fn arrow(button: GamepadButton) -> Option<&'static str> {
    Some(match button {
        GamepadButton::DPadUp => icons::CARET_UP,
        GamepadButton::DPadDown => icons::CARET_DOWN,
        GamepadButton::DPadLeft => icons::CARET_LEFT,
        GamepadButton::DPadRight => icons::CARET_RIGHT,
        _ => return None,
    })
}

fn square(rect: Rect) -> Rect {
    let center: Pos2 = pos2(rect.center().x, rect.center().y);
    Rect::from_center_size(center, Vec2::splat(rect.height().max(22.0) + 4.0))
}
