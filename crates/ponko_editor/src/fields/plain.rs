//! What no other widget is for: data whose shape nobody described, as text
//! that has to stay data.

use eframe::egui::{Id, RichText, TextEdit, Tooltip, Ui, Vec2};
use serde_json::Value;

use super::{DIFFER, Field, FieldDef};
use crate::theme::{self, size, space, theme};

inventory::submit! {
    FieldDef {
        priority: -10,
        fits: |_, _| true,
        own: false,
        show,
    }
}

// Made by code while the game runs: nothing to set here.
inventory::submit! {
    FieldDef {
        priority: 30,
        fits: |field, value| field.schema["x-ponko-opaque"] == true && value.is_null() || field.kind() == "null",
        own: false,
        show: |ui, _, _| {
            let t = theme(ui);
            let text = RichText::new("Set by code").size(size::SMALL).color(t.text_faint);
            ui.add_sized(
                Vec2::new(ui.available_width(), space::ROW),
                eframe::egui::Label::new(text).halign(eframe::egui::Align::Min),
            );
            false
        },
    }
}

fn show(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let t = theme(ui);
    let id: Id = ui.scope_id().with("data");
    let whole = || value.to_string();
    let typed = ui.data(|d| d.get_temp::<(String, Value)>(id));
    let mixed = field.mixed();
    let mut text = match typed {
        Some((text, of)) if of == *value => text,
        _ if mixed => String::new(),
        _ => whole(),
    };
    let wrong = serde_json::from_str::<Value>(&text)
        .err()
        .filter(|_| !mixed || !text.is_empty());
    let edit = TextEdit::singleline(&mut text)
        .font(theme::mono(12.0))
        .text_color(if wrong.is_some() { t.error } else { t.text })
        .hint_text(if mixed {
            DIFFER
        } else {
            "Data, such as 3, \"text\" or [1, 2]"
        })
        .min_size(Vec2::new(0.0, space::ROW))
        .align(eframe::egui::Align2::LEFT_CENTER)
        .desired_width(ui.available_width());
    let edit = ui.add(edit);
    if let Some(why) = wrong.filter(|_| edit.has_focus() || edit.hovered()) {
        Tooltip::for_widget(&edit).show(|ui| ui.colored_label(t.error, format!("Not data yet: {why}")));
    }
    let mut changed = false;
    if edit.changed() {
        if let Ok(new) = serde_json::from_str::<Value>(&text) {
            changed = new != *value || mixed;
            *value = new;
        }
        ui.data_mut(|d| d.insert_temp(id, (text, value.clone())));
    } else if super::text::escaped(ui, &edit) {
        ui.data_mut(|d| d.remove::<(String, Value)>(id));
        field.env.cancel = true;
    }
    changed
}
