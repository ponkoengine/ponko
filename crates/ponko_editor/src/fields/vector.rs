//! Lists of two to four numbers: positions, sizes, directions.

use eframe::egui::{Align2, Color32, CornerRadius, DragValue, Rect, Ui, Vec2};
use serde_json::Value;

use super::number::speed;
use super::{Field, FieldDef};
use crate::json::num;
use crate::theme::{self, size, space, theme};

inventory::submit! {
    FieldDef {
        priority: 5,
        fits: |field, _| length(field.schema).is_some(),
        tall: false,
        show,
    }
}

/// How many numbers a schema's list has, if it is a short one of only
/// numbers.
pub fn length(schema: &Value) -> Option<usize> {
    let numbers = |s: &Value| matches!(s["type"].as_str(), Some("number" | "integer"));
    let n = schema["minItems"]
        .as_u64()
        .filter(|n| Some(*n) == schema["maxItems"].as_u64())? as usize;
    let all = match schema["prefixItems"].as_array() {
        Some(items) => items.iter().all(numbers),
        None => numbers(&schema["items"]),
    };
    (all && (2..=4).contains(&n)).then_some(n)
}

const NAMES: [&str; 4] = ["X", "Y", "Z", "W"];

/// Number fields side by side, each marked with its axis' colour; whether
/// one changed.
pub fn axes(ui: &mut Ui, values: &mut [f32], step: impl Fn(f32) -> f64, suffix: &str) -> bool {
    let t = theme(ui);
    let gap = space::S;
    let width = ((ui.available_width() - gap * (values.len() - 1) as f32) / values.len() as f32).max(30.0);
    let mut changed = false;
    ui.spacing_mut().item_spacing.x = gap;
    for (i, value) in values.iter_mut().enumerate() {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, space::ROW), eframe::egui::Sense::hover());
        let color = t.axes.get(i).copied().unwrap_or(t.text_dim);
        let tag = Rect::from_min_size(rect.min, Vec2::new(16.0, rect.height()));
        let left = CornerRadius {
            nw: space::ROUND,
            sw: space::ROUND,
            ne: 0,
            se: 0,
        };
        ui.painter().rect_filled(tag, left, color.gamma_multiply(0.22));
        ui.painter().text(
            tag.center(),
            Align2::CENTER_CENTER,
            NAMES[i.min(3)],
            theme::medium(size::SMALL - 1.0),
            color,
        );
        let field = Rect::from_min_max(tag.right_top(), rect.max);
        let mut inner = ui.new_child(eframe::egui::UiBuilder::new().max_rect(field).id_salt(i));
        let visuals = inner.visuals_mut();
        let right = CornerRadius {
            nw: 0,
            sw: 0,
            ne: space::ROUND,
            se: space::ROUND,
        };
        for widget in [
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
        ] {
            widget.corner_radius = right;
        }
        visuals.widgets.inactive.bg_stroke.color = Color32::TRANSPARENT;
        inner.spacing_mut().button_padding.x = 4.0;
        let speed = step(*value);
        let widget = DragValue::new(value)
            .speed(speed)
            .max_decimals(if suffix.is_empty() { 3 } else { 1 })
            .suffix(suffix);
        changed |= inner.add_sized(field.size(), widget).changed();
    }
    changed
}

/// The numbers of a saved list.
pub fn read(value: &Value, n: usize) -> Vec<f32> {
    let at = |i: usize| value.get(i).and_then(Value::as_f64).unwrap_or(0.0) as f32;
    (0..n).map(at).collect()
}

/// Puts `values` back, leaving the digits of those that didn't change.
pub fn write(value: &mut Value, before: &[f32], values: &[f32]) {
    if !value.is_array() {
        *value = Value::Array(before.iter().copied().map(num).collect());
    }
    if let Value::Array(list) = value {
        list.resize(values.len(), num(0.0));
        for (i, slot) in list.iter_mut().enumerate() {
            if before.get(i) != Some(&values[i]) {
                *slot = num(values[i]);
            }
        }
    }
}

fn show(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let before = read(value, length(field.schema).unwrap_or(2));
    let mut values = before.clone();
    let changed = axes(ui, &mut values, |v| speed(f64::from(v)), "");
    if changed {
        write(value, &before, &values);
    }
    changed
}
