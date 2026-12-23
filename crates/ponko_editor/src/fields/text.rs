//! Words, and yes or no.

use eframe::egui::{Align2, CornerRadius, Sense, Stroke, TextEdit, Ui, Vec2, pos2};
use serde_json::json;

use super::{FieldDef, fill};
use crate::theme::{space, theme};

inventory::submit! {
    FieldDef {
        priority: 0,
        fits: |field, value| field.kind() == "string" || (field.kind().is_empty() && value.is_string()),
        tall: false,
        show: |ui, _, value| {
            let mut text = value.as_str().unwrap_or("").to_string();
            let changed = fill(ui, TextEdit::singleline(&mut text).align(eframe::egui::Align2::LEFT_CENTER)).changed();
            if changed {
                *value = json!(text);
            }
            changed
        },
    }
}

inventory::submit! {
    FieldDef {
        priority: 0,
        fits: |field, value| field.kind() == "boolean" || value.is_boolean(),
        tall: false,
        show: |ui, _, value| {
            let mut on = value.as_bool().unwrap_or(false);
            let changed = switch(ui, &mut on);
            if changed {
                *value = json!(on);
            }
            changed
        },
    }
}

/// A square to tick.
pub fn switch(ui: &mut Ui, on: &mut bool) -> bool {
    let t = theme(ui);
    let (rect, mut response) = ui.allocate_exact_size(Vec2::splat(space::ROW), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let checked = *on;
    let info = eframe::egui::WidgetInfo::selected(eframe::egui::Role::CheckBox, ui.is_enabled(), checked, "");
    response.widget_info(|| info.clone());
    let tick = eframe::egui::Rect::from_center_size(pos2(rect.left() + 8.0, rect.center().y), Vec2::splat(16.0));
    let round = CornerRadius::same(4);
    let line = if response.hovered() || response.has_focus() {
        t.accent
    } else {
        t.active
    };
    let (fill, line) = if checked { (t.accent, t.accent) } else { (t.field, line) };
    ui.painter().rect(
        tick,
        round,
        fill,
        Stroke::new(1.0, line),
        eframe::egui::StrokeKind::Inside,
    );
    if checked {
        let font = crate::theme::regular(11.0);
        ui.painter().text(
            tick.center(),
            Align2::CENTER_CENTER,
            crate::icons::CHECK,
            font,
            t.on_accent,
        );
    }
    response.changed()
}
