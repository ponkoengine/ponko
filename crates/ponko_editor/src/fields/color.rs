//! Colours: a swatch that opens a picker, and the hex code.

use eframe::egui::{Color32, TextEdit, Ui, Vec2, color_picker};
use serde_json::{Value, json};

use super::{FieldDef, fill};
use crate::json::num;
use crate::schema::is_color;
use crate::theme::space;

inventory::submit! {
    FieldDef {
        priority: 10,
        fits: |field, _| is_color(field.schema),
        tall: false,
        show: |ui, _, value| show(ui, value),
    }
}

fn read(value: &Value) -> [f32; 4] {
    ["r", "g", "b", "a"].map(|c| value[c].as_f64().unwrap_or(1.0) as f32)
}

fn write(value: &mut Value, color: [f32; 4]) {
    let [r, g, b, a] = color.map(num);
    *value = json!({ "r": r, "g": g, "b": b, "a": a });
}

fn show(ui: &mut Ui, value: &mut Value) -> bool {
    let color = read(value);
    let bytes = color.map(|c| (c * 255.0).round().clamp(0.0, 255.0) as u8);
    let mut picked = Color32::from_rgba_unmultiplied(bytes[0], bytes[1], bytes[2], bytes[3]);
    let mut changed = false;
    ui.spacing_mut().interact_size = Vec2::new(44.0, space::ROW);
    let mut hsva = eframe::egui::ecolor::Hsva::from(picked);
    if color_picker::color_edit_button_hsva(ui, &mut hsva, color_picker::Alpha::OnlyBlend).changed() {
        picked = Color32::from(hsva);
        let [r, g, b, a] = picked.to_srgba_unmultiplied();
        write(
            value,
            [r, g, b, a].map(|c| (f32::from(c) / 255.0 * 1000.0).round() / 1000.0),
        );
        changed = true;
    }
    // The text being typed is kept until it is a colour.
    let id = ui.scope_id().with("hex");
    let shown = hex(bytes);
    let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| shown.clone());
    let edit = fill(
        ui,
        TextEdit::singleline(&mut text)
            .font(crate::theme::mono(12.0))
            .align(eframe::egui::Align2::LEFT_CENTER),
    );
    if edit.changed()
        && let Some(typed) = parse(&text)
    {
        write(value, typed.map(|c| (f32::from(c) / 255.0 * 1000.0).round() / 1000.0));
        changed = true;
    }
    if edit.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, text));
    } else {
        ui.data_mut(|d| d.remove::<String>(id));
    }
    changed
}

fn hex([r, g, b, a]: [u8; 4]) -> String {
    match a {
        255 => format!("#{r:02x}{g:02x}{b:02x}"),
        _ => format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
    }
}

fn parse(text: &str) -> Option<[u8; 4]> {
    let digits = text.trim().trim_start_matches('#');
    if !digits.is_ascii() {
        return None;
    }
    let pair = |i: usize| u8::from_str_radix(digits.get(i..i + 2)?, 16).ok();
    match digits.len() {
        6 => Some([pair(0)?, pair(2)?, pair(4)?, 255]),
        8 => Some([pair(0)?, pair(2)?, pair(4)?, pair(6)?]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_read_as_they_are_written() {
        assert_eq!(parse("#ff8800"), Some([255, 136, 0, 255]));
        assert_eq!(parse(&hex([1, 2, 3, 4])), Some([1, 2, 3, 4]));
        assert_eq!(parse("#ff88"), None);
    }
}
