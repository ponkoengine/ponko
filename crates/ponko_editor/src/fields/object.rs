//! Values with fields of their own.

use std::borrow::Cow;

use eframe::egui::Ui;
use serde_json::{Map, Value};

use super::{Field, FieldDef, groups, inset, line, list, optional, show};
use crate::schema::guess;

inventory::submit! {
    FieldDef {
        priority: 1,
        fits: |field, value| field.schema["properties"].is_object() || (field.kind().is_empty() && value.is_object()),
        own: true,
        show: object,
    }
}

/// The names of an object's fields in the order they are shown: those of
/// its schema and any others it has.
fn names(schema: &Value, value: &Value) -> Vec<String> {
    let known = schema["properties"].as_object();
    let mut names: Vec<String> = known.into_iter().flatten().map(|(name, _)| name.clone()).collect();
    for name in value.as_object().into_iter().flatten().map(|(name, _)| name) {
        if known.is_none_or(|known| !known.contains_key(name)) {
            names.push(name.clone());
        }
    }
    match schema["x-ponko-order"].as_array() {
        // As in the code: whoever wrote it had a reason.
        Some(order) => {
            let at = |name: &String| order.iter().position(|o| o == name.as_str()).unwrap_or(order.len());
            names.sort_by_key(at);
            // The engine keeps a turn before a place, for the processor's
            // sake; people ask where something is first.
            let find = |of: &str| names.iter().position(|name| name == of);
            if let (Some(turn), Some(place)) = (find("rotation"), find("position"))
                && turn < place
            {
                let place = names.remove(place);
                names.insert(turn, place);
            }
        }
        None => names.sort_by_key(|name| order(name)),
    }
    names
}

/// What people look for first comes first; the rest by name.
fn order(name: &str) -> usize {
    const FIRST: [&str; 16] = [
        "texture",
        "mesh",
        "path",
        "file",
        "kind",
        "shape",
        "color",
        "position",
        "rotation",
        "scale",
        "min",
        "size",
        "intensity",
        "range",
        "speed",
        "radius",
    ];
    FIRST.iter().position(|first| *first == name).unwrap_or(FIRST.len())
}

/// Shows the fields inside `value`; whether one changed.
pub fn rows(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let mut empty = Value::Object(Map::new());
    let object = value.is_object();
    let shown = if object { &mut *value } else { &mut empty };
    let names = names(field.schema, shown);
    let changed = groups::rows(ui, field, shown, &names).unwrap_or_else(|| {
        let mut changed = false;
        for name in &names {
            changed |= row(ui, field, shown, name);
        }
        changed
    });
    if changed && !object {
        *value = empty;
    }
    changed
}

/// Shows the field `name` of the object `shown`; whether it changed.
pub fn row(ui: &mut Ui, field: &mut Field, shown: &mut Value, name: &str) -> bool {
    let schema = field.schema;
    let base = field.base;
    if list::counts(schema, name) {
        return false; // Shown with the list it counts.
    }
    let missing = shown.get(name).is_none();
    let part = match schema["properties"].get(name) {
        Some(schema) => Cow::Borrowed(schema),
        None => Cow::Owned(guess(&shown[name])),
    };
    if let Some(count) = list::count_of(schema, name) {
        return list::counted(ui, &mut field.part(name, &part), shown, name, &count);
    }
    let Some(map) = shown.as_object_mut() else { return false };
    let slot = map.entry(name.to_string()).or_insert_with(|| {
        let usual = base.and_then(|base| base.get(name)).cloned();
        usual.unwrap_or(Value::Null)
    });
    let changed = show(ui, &mut field.part(name, &part), slot);
    // What may be left out is, once it is empty again.
    if missing && (!changed || (slot.is_null() && optional(&part).is_some())) {
        map.remove(name);
    }
    changed
}

fn object(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let open = field.is_open(true);
    let head = line(ui, field, value, Some(open), |_, _, _| false);
    let mut changed = head.changed;
    if open {
        changed |= inset(ui, field, |ui, field| rows(ui, field, value));
    }
    changed
}
