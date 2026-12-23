//! Values with parts: objects with fields of their own, and lists.

use eframe::egui::{CollapsingHeader, RichText, Ui};
use serde_json::Value;

use super::{Field, FieldDef, show as show_field};
use crate::document::words;
use crate::schema::{blank, guess};
use crate::theme::{size, theme};
use crate::{icons, widgets};

inventory::submit! {
    FieldDef {
        priority: 1,
        fits: |field, value| field.schema["properties"].is_object() || (field.kind().is_empty() && value.is_object()),
        tall: true,
        show: object,
    }
}

inventory::submit! {
    FieldDef {
        priority: 1,
        fits: |field, value| field.kind() == "array" || (field.kind().is_empty() && value.is_array()),
        tall: true,
        show: list,
    }
}

/// The fields of an object: those of its schema, and any others it has.
pub fn parts(schema: &Value, value: &Value) -> Vec<(String, Value)> {
    let mut parts: Vec<(String, Value)> = Vec::new();
    if let Some(fields) = schema["properties"].as_object() {
        parts.extend(fields.iter().map(|(name, schema)| (name.clone(), schema.clone())));
    }
    for (name, value) in value.as_object().into_iter().flatten() {
        if parts.iter().all(|(known, _)| known != name) {
            parts.push((name.clone(), guess(value)));
        }
    }
    parts.sort_by_key(|(name, _)| order(name));
    parts
}

/// What people look for first comes first; the rest by name.
fn order(name: &str) -> usize {
    const FIRST: [&str; 14] = [
        "texture",
        "mesh",
        "path",
        "kind",
        "shape",
        "color",
        "position",
        "rotation",
        "scale",
        "size",
        "intensity",
        "range",
        "speed",
        "radius",
    ];
    FIRST.iter().position(|first| *first == name).unwrap_or(FIRST.len())
}

/// Shows the fields inside `value`; whether one changed.
pub fn show_parts(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let mut changed = false;
    for (name, schema) in parts(field.schema, value) {
        let mut part = value.get(&name).cloned().unwrap_or(Value::Null);
        if show_field(ui, &mut field.part(&name, &schema), &mut part, false) {
            if !value.is_object() {
                *value = Value::Object(serde_json::Map::new());
            }
            value[name.as_str()] = part;
            changed = true;
        }
    }
    changed
}

fn object(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let t = theme(ui);
    let title = RichText::new(words(field.name())).color(t.text_dim).size(size::BODY);
    let shown = CollapsingHeader::new(title)
        .default_open(true)
        .show(ui, |ui| show_parts(ui, field, value));
    shown.body_returned.unwrap_or(false)
}

fn list(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let t = theme(ui);
    let count = value.as_array().map_or(0, Vec::len);
    let title = format!("{}  ({count})", words(field.name()));
    let title = RichText::new(title).color(t.text_dim).size(size::BODY);
    let shown = CollapsingHeader::new(title)
        .id_salt("list")
        .default_open(count <= 8)
        .show(ui, |ui| {
            let mut changed = false;
            let mut gone = None;
            if let Value::Array(items) = value {
                for (i, item) in items.iter_mut().enumerate().take(200) {
                    let schema = match field.schema["prefixItems"].get(i) {
                        Some(schema) => schema.clone(),
                        None if field.schema["items"].is_object() => field.schema["items"].clone(),
                        None => guess(item),
                    };
                    ui.horizontal_top(|ui| {
                        if widgets::icon_button(ui, icons::MINUS, false, "Take out").clicked() {
                            gone = Some(i);
                        }
                        ui.vertical(|ui| {
                            changed |= show_field(ui, &mut field.part(&(i + 1).to_string(), &schema), item, false);
                        });
                    });
                }
                if let Some(i) = gone {
                    items.remove(i);
                    changed = true;
                }
            }
            if widgets::button(ui, icons::PLUS, "Add").clicked() {
                let last = value.as_array().and_then(|a| a.last()).cloned();
                let new = last.unwrap_or_else(|| blank(&field.schema["items"]));
                match value {
                    Value::Array(items) => items.push(new),
                    _ => *value = Value::Array(vec![new]),
                }
                changed = true;
            }
            changed
        });
    shown.body_returned.unwrap_or(false)
}
