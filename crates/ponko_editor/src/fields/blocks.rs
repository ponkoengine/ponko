//! The cells of a block map: they are built in the view, never typed.

use eframe::egui::{Align, Layout, Ui, Vec2};
use serde_json::Value;

use super::{Ask, Field, FieldDef};
use crate::theme::space;
use crate::{blocks, widgets};

inventory::submit! {
    FieldDef {
        priority: 60,
        fits: |field, _| field.component == blocks::NAME && field.path == "cells",
        own: false,
        show: |ui, field, value| cells(ui, field, value, "Build On"),
    }
}

inventory::submit! {
    FieldDef {
        priority: 60,
        fits: |field, _| field.component == blocks::NAME && field.path == "floors",
        own: false,
        show: |ui, field, value| cells(ui, field, value, ""),
    }
}

/// How many cells are in the runs of `value`.
fn count(value: &Value) -> i64 {
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let runs = list(value).into_iter().flat_map(|same| list(&same["at"]));
    runs.filter_map(|run| run[3].as_i64()).sum()
}

fn cells(ui: &mut Ui, field: &mut Field, value: &mut Value, button: &str) -> bool {
    let row = Vec2::new(ui.available_width(), space::ROW);
    let middle = Layout::left_to_right(Align::Center);
    ui.allocate_ui_with_layout(row, middle, |ui| {
        ui.label(count(value).to_string());
        if button.is_empty() || field.env.running || field.fixed {
            return;
        }
        ui.add_space(space::S);
        if widgets::small_button(ui, button)
            .on_hover_text("Rooms, walls and ramps in the view   Tab")
            .clicked()
        {
            field.env.asks.push(Ask::Draw);
        }
    });
    false
}
