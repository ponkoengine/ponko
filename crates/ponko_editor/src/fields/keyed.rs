//! The marks at the right end of the rows while an animation is open: whether
//! a field has a key at the cursor. A click puts one there or takes it away.

use eframe::egui::{CornerRadius, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};
use serde_json::Value;

use super::{Ask, Field, Keyed};
use crate::theme::{space, theme};

pub const ROOM: f32 = 18.0;

/// Whether an animation can move `field`.
pub fn can(field: &Field, value: &Value) -> bool {
    let plain = match value {
        Value::Null => false,
        Value::Array(list) => !list.is_empty() && list.len() <= 4 && list.iter().all(Value::is_number),
        Value::Object(_) => crate::schema::is_color(field.schema),
        _ => true,
    };
    let in_list = || field.path.split('.').any(|part| part.parse::<usize>().is_ok());
    plain && !field.fixed && !in_list() && crate::timelines::parts::property(field.component, &field.path).is_some()
}

pub fn diamond(ui: &Ui, at: Pos2, half: f32, fill: eframe::egui::Color32, line: Stroke) {
    let corners = [vec2(0.0, -half), vec2(half, 0.0), vec2(0.0, half), vec2(-half, 0.0)];
    let corners = corners.map(|to| at + to).to_vec();
    ui.painter().add(Shape::convex_polygon(corners, fill, line));
}

pub fn mark(ui: &mut Ui, field: &mut Field, row: Rect) {
    let t = theme(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ROOM, space::ROW), Sense::click());
    let at = pos2(rect.right() - 6.0, rect.center().y);
    let key = (field.component.to_string(), field.path.clone());
    let now = field.env.keys.as_ref().and_then(|keys| keys.get(&key)).copied();
    let (fill, line, hint) = match now {
        Some(Keyed::Here) => (t.accent, t.accent, "It has a key at the cursor. Click to take it away"),
        Some(Keyed::Loose) => (
            t.warn,
            t.warn,
            "Changed, and not in the animation yet. Click to put a key here",
        ),
        Some(Keyed::Elsewhere) => (t.panel, t.accent, "It has keys at other times. Click to put one here"),
        None if ui.rect_contains_pointer(row) => (t.panel, t.text_dim, "Click to put a key on it"),
        None => (t.panel, t.line, "Click to put a key on it"),
    };
    let hot = response.hovered();
    if hot {
        ui.painter()
            .rect_filled(rect.with_min_x(at.x - 9.0), CornerRadius::same(space::ROUND), t.hover);
    }
    diamond(ui, at, 4.5, fill, Stroke::new(1.2, if hot { t.text } else { line }));
    if response.on_hover_text(hint).clicked() {
        field.env.asks.push(Ask::Key(key.0, key.1));
    }
}
