//! One of a few names, values that may be missing, and values that are one
//! of several shapes.

use eframe::egui::{ComboBox, RichText, Ui};
use serde_json::Value;

use super::{Field, FieldDef, optional, show_value, text::switch};
use crate::document::words;
use crate::schema::blank;
use crate::theme::{space, theme};

inventory::submit! {
    FieldDef {
        priority: 5,
        fits: |field, _| field.schema["enum"].is_array(),
        tall: false,
        show: names,
    }
}

inventory::submit! {
    FieldDef {
        priority: 5,
        fits: |field, _| optional(field.schema).is_some(),
        tall: false,
        show: maybe,
    }
}

inventory::submit! {
    FieldDef {
        priority: 5,
        fits: |field, value| value.is_string() && collision_layer(field.schema).is_some(),
        tall: false,
        show: layers,
    }
}

inventory::submit! {
    FieldDef {
        priority: 4,
        fits: |field, _| field.schema["anyOf"].is_array(),
        tall: false,
        show: shapes,
    }
}

fn names(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let mut changed = false;
    let text = |v: &Value| v.as_str().map_or_else(|| v.to_string(), words);
    let shown = text(value);
    ComboBox::from_id_salt("choice")
        .selected_text(shown)
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            for option in field.schema["enum"].as_array().into_iter().flatten() {
                changed |= ui.selectable_value(value, option.clone(), text(option)).changed();
            }
        });
    changed
}

/// The name in the schema of a collision layer, which can also be groups by
/// hand. `None` if `schema` isn't one.
fn collision_layer(schema: &Value) -> Option<&Value> {
    let name = schema["anyOf"].get(0)?;
    (name["format"] == "collision-layer").then_some(name)
}

/// The game's collision layers; a name to type until the game told them.
fn layers(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let Some(schema) = collision_layer(field.schema) else {
        return false;
    };
    let mut inner = Field {
        component: field.component,
        path: field.path.clone(),
        schema,
        doc: field.doc,
        project: field.project,
        thumbnails: field.thumbnails,
    };
    show_value(ui, &mut inner, value)
}

/// A tick for whether there is a value, and the value beside it.
fn maybe(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let Some(schema) = optional(field.schema) else {
        return false;
    };
    let mut changed = false;
    if schema["type"] == "boolean" {
        // Three states for a yes or no would only puzzle.
        let mut on = value.as_bool().unwrap_or(false);
        if switch(ui, &mut on) {
            *value = Value::Bool(on);
            return true;
        }
        return false;
    }
    let mut there = !value.is_null();
    ui.spacing_mut().item_spacing.x = space::XS;
    if switch(ui, &mut there) {
        *value = if there { blank(schema) } else { Value::Null };
        changed = true;
    }
    if value.is_null() {
        let t = theme(ui);
        ui.label(RichText::new("Not set").color(t.text_faint));
        return changed;
    }
    let mut inner = Field {
        component: field.component,
        path: field.path.clone(),
        schema,
        doc: field.doc,
        project: field.project,
        thumbnails: field.thumbnails,
    };
    changed | show_value(ui, &mut inner, value)
}

/// Whether `value` could be of `schema`, looking at its outside only.
fn looks_like(schema: &Value, value: &Value) -> bool {
    match schema["type"].as_str() {
        Some("object") => value.as_object().is_some_and(|map| {
            let needed = schema["required"].as_array().into_iter().flatten();
            needed.filter_map(Value::as_str).all(|key| map.contains_key(key))
        }),
        Some("array") => value.is_array(),
        Some("string") => match schema["enum"].as_array() {
            Some(names) => names.contains(value),
            None => value.is_string(),
        },
        Some("number") => value.is_number(),
        Some("integer") => value.is_i64() || value.is_u64(),
        Some("boolean") => value.is_boolean(),
        Some("null") => value.is_null(),
        _ => false,
    }
}

fn shape_name(schema: &Value, i: usize) -> String {
    if let Some(title) = schema["title"].as_str() {
        return title.to_string();
    }
    if let Some(name) = schema["enum"]
        .as_array()
        .and_then(|e| e.first())
        .and_then(Value::as_str)
    {
        return words(name);
    }
    // `{ "Circle": { .. } }`: how Rust's enums are saved.
    match (schema["type"].as_str(), schema["properties"].as_object()) {
        (Some("object"), Some(fields)) if fields.len() == 1 => {
            fields.keys().next().map_or_else(String::new, |k| words(k))
        }
        (Some(kind), None) => words(kind),
        _ => format!("Form {}", i + 1),
    }
}

fn shapes(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let options = field.schema["anyOf"].as_array().cloned().unwrap_or_default();
    let now = options.iter().position(|schema| looks_like(schema, value));
    let mut changed = false;
    let text = now.map_or_else(|| "Other".to_string(), |i| shape_name(&options[i], i));
    ComboBox::from_id_salt("shape")
        .selected_text(text)
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            for (i, schema) in options.iter().enumerate() {
                if ui.selectable_label(now == Some(i), shape_name(schema, i)).clicked() && now != Some(i) {
                    *value = blank(schema);
                    changed = true;
                }
            }
        });
    changed
}
