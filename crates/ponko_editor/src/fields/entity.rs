//! References to other entities of the level: pick one from a list, or
//! drop one from the hierarchy.

use eframe::egui::{ComboBox, Stroke, StrokeKind, Ui};
use serde_json::{Value, json};

use super::{Field, FieldDef};
use crate::panels::hierarchy::Dragged;
use crate::theme::{space, theme};

inventory::submit! {
    FieldDef {
        priority: 10,
        fits: |field, _| field.schema["format"] == "entity",
        tall: false,
        show,
    }
}

fn show(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let t = theme(ui);
    let now = value.as_u64();
    let text = now.map_or_else(|| "Nothing".to_string(), |id| field.doc.label(id));
    let mut changed = false;
    let combo = ComboBox::from_id_salt("entity")
        .selected_text(text)
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            // Past a few hundred, a list is no way to find one: drag it.
            for &id in field.doc.ids().iter().take(300) {
                if ui.selectable_label(now == Some(id), field.doc.label(id)).clicked() {
                    *value = json!(id);
                    changed = true;
                }
            }
        });
    if combo.response.dnd_hover_payload::<Dragged>().is_some() {
        let round = eframe::egui::CornerRadius::same(space::ROUND);
        ui.painter().rect_stroke(
            combo.response.rect,
            round,
            Stroke::new(1.5, t.accent),
            StrokeKind::Inside,
        );
    }
    if let Some(dragged) = combo.response.dnd_release_payload::<Dragged>()
        && let Some(id) = dragged.0.last()
    {
        *value = json!(id);
        changed = true;
    }
    changed
}
