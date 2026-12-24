//! Lists of two to four numbers: positions, sizes, directions, and pairs
//! that go from one number to another.

use eframe::egui::{Align2, Color32, Sense, Ui, Vec2};
use serde_json::Value;

use super::number::{self, Number};
use super::{Env, Field, FieldDef};
use crate::json::num;
use crate::many;
use crate::theme::{self, size, space, theme};

inventory::submit! {
    FieldDef {
        priority: 5,
        fits: |field, _| length(field.schema).is_some(),
        own: false,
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

/// Two numbers that aren't a point: a lower and an upper one.
pub fn is_pair(schema: &Value) -> bool {
    schema["prefixItems"].as_array().is_some_and(|items| items.len() == 2)
}

/// What the numbers of a place are called.
pub const LETTERS: [&str; 4] = ["X", "Y", "Z", "W"];

/// Number fields side by side, each with its letter; whether one changed.
/// `numbers` says what each of them is.
pub fn axes(ui: &mut Ui, env: &mut Env, numbers: &dyn Fn(usize) -> Number, values: &mut [f64], width: f32) -> bool {
    let t = theme(ui);
    let gap = space::S;
    let count = values.len();
    let each = ((width - gap * (count - 1) as f32) / count as f32).max(24.0);
    let mut changed = false;
    ui.spacing_mut().item_spacing.x = gap;
    for (i, value) in values.iter_mut().enumerate() {
        let mut number = numbers(i);
        let color = t.axes.get(i).copied().unwrap_or(t.text_dim);
        number.tag = Some((env.letters[i.min(3)], color));
        changed |= number::edit(ui, i, each, &number, env, value);
    }
    changed
}

/// The numbers of a saved list.
pub fn read(value: &Value, n: usize) -> Vec<f64> {
    let at = |i: usize| value.get(i).and_then(Value::as_f64).unwrap_or(0.0);
    (0..n).map(at).collect()
}

/// Puts `values` back, leaving the digits of those that didn't change.
pub fn write(value: &mut Value, whole: bool, before: &[f64], values: &[f64]) {
    if !value.is_array() {
        *value = Value::Array(Vec::new());
    }
    let kind = Number {
        whole,
        ..Number::default()
    };
    if let Value::Array(list) = value {
        let there = list.len();
        list.resize(values.len(), num(0.0));
        for (i, slot) in list.iter_mut().enumerate() {
            if i >= there || before.get(i) != Some(&values[i]) {
                *slot = number::saved(&kind, values[i]);
            }
        }
    }
}

/// What number `i` of a list like `schema` is.
pub fn number_at(schema: &Value, i: usize) -> Number {
    let of = match schema["prefixItems"].get(i) {
        Some(item) => item,
        None => &schema["items"],
    };
    let number = Number::of(of, schema);
    if number.angle { number.degrees() } else { number }
}

/// Number `i` of the list `field`, for all that are selected.
pub fn place(field: &mut Field, i: usize) -> Number {
    // Each number of it says itself what a change is for the others.
    field.env.fine = true;
    let path = many::join(&field.path, &(i + 1).to_string());
    number_at(field.schema, i).at(field.env, path)
}

fn show(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let schema = field.schema;
    let n = length(schema).unwrap_or(2);
    let before = read(value, n);
    let mut values = before.clone();
    let places: Vec<Number> = (0..n).map(|i| place(field, i)).collect();
    let numbers = |i: usize| places[i].clone();
    let width = ui.available_width();
    let changed = if is_pair(schema) {
        pair(ui, field, &numbers, &mut values, width)
    } else {
        axes(ui, field.env, &numbers, &mut values, width)
    };
    if changed {
        write(value, numbers(0).whole, &before, &values);
    }
    changed
}

/// `2 – 5`, or `4 × 2` for the columns and rows of a picture.
fn pair(ui: &mut Ui, field: &mut Field, numbers: &dyn Fn(usize) -> Number, values: &mut [f64], width: f32) -> bool {
    let t = theme(ui);
    let between = 12.0;
    let each = ((width - between) / 2.0).max(24.0);
    ui.spacing_mut().item_spacing.x = 0.0;
    let grid = matches!(field.name(), "sheet" | "grid" | "cells");
    let mut changed = number::edit(ui, 0, each, &numbers(0), field.env, &mut values[0]);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(between, space::ROW), Sense::hover());
    let (sign, hint) = if grid {
        ("×", "Columns × rows")
    } else {
        ("–", "From – to")
    };
    let color: Color32 = t.text_faint;
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        sign,
        theme::regular(size::BODY),
        color,
    );
    response.on_hover_text(hint);
    changed |= number::edit(ui, 1, each, &numbers(1), field.env, &mut values[1]);
    changed
}
