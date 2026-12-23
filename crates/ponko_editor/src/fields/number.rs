//! Numbers: drag to change, click to type.

use eframe::egui::{DragValue, Ui};
use serde_json::{Value, json};

use super::{Field, FieldDef, fill};
use crate::json::num;

inventory::submit! {
    FieldDef {
        priority: 0,
        fits: |field, value| matches!(field.kind(), "number" | "integer") || value.is_number(),
        tall: false,
        show,
    }
}

// Angles are saved in radians; people think in degrees.
inventory::submit! {
    FieldDef {
        priority: 10,
        fits: |field, _| field.kind() == "number" && is_angle(field.name()),
        tall: false,
        show: |ui, _, value| {
            let mut degrees = value.as_f64().unwrap_or(0.0).to_degrees();
            let changed = fill(ui, DragValue::new(&mut degrees).speed(0.5).max_decimals(2).suffix("°")).changed();
            if changed {
                *value = num(degrees.to_radians() as f32);
            }
            changed
        },
    }
}

fn is_angle(name: &str) -> bool {
    name == "rotation" || name == "angle" || name.ends_with("_angle")
}

/// How much a point of dragging changes a number: more for larger ones.
pub fn speed(value: f64) -> f64 {
    (value.abs() * 0.01).clamp(0.01, 10.0)
}

fn show(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let least = field.schema["minimum"].as_f64();
    let most = field.schema["maximum"].as_f64();
    let whole = field.kind() == "integer" || (field.kind().is_empty() && !value.is_f64());
    if whole {
        let mut number = value.as_i64().unwrap_or(0);
        let range = least.map_or(i64::MIN, |v| v as i64)..=most.map_or(i64::MAX, |v| v as i64);
        let changed = fill(ui, DragValue::new(&mut number).speed(0.1).range(range)).changed();
        if changed {
            *value = json!(number);
        }
        return changed;
    }
    let mut number = value.as_f64().unwrap_or(0.0);
    let range = least.unwrap_or(f64::MIN)..=most.unwrap_or(f64::MAX);
    let speed = speed(number);
    let widget = DragValue::new(&mut number).speed(speed).range(range).max_decimals(4);
    let changed = fill(ui, widget).changed();
    if changed {
        *value = num(number as f32);
    }
    changed
}
