//! The points of a path: they are drawn in the view, and only sometimes
//! typed.

use eframe::egui::Ui;
use serde_json::Value;

use super::{Ask, Field, FieldDef, list};
use crate::widgets;

inventory::submit! {
    FieldDef {
        priority: 60,
        fits: |field, _| field.component == "Path" && field.path == "points",
        own: true,
        show: points,
    }
}

// The handles go with the points, and are dragged in the view.
inventory::submit! {
    FieldDef {
        priority: 60,
        fits: |field, _| field.component == "Path" && field.path == "handles",
        own: true,
        show: |_, _, _| false,
    }
}

fn points(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let changed = list::list(ui, field, value);
    if field.env.running || field.fixed {
        return changed;
    }
    ui.horizontal(|ui| {
        ui.add_space((field.env.column - ui.cursor().left()).max(0.0));
        let button = widgets::small_button(ui, "Draw On");
        if button
            .on_hover_text("More points, with a click for each   Tab")
            .clicked()
        {
            field.env.asks.push(Ask::Draw);
        }
    });
    changed
}
