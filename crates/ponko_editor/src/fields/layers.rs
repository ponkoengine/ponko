//! Sets of the 32 layers or groups, saved as the bits of a number: a row of
//! small squares, and a list with a tick for each.

use eframe::egui::{
    self, Align2, CornerRadius, Popup, PopupCloseBehavior, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2,
};
use serde_json::{Value, json};

use super::{Field, FieldDef, field_text, pick};
use crate::theme::{self, size, space, theme};
use crate::widgets;

inventory::submit! {
    FieldDef {
        priority: 15,
        fits: |field, _| field.kind() == "integer" && is_layers(field),
        own: false,
        show,
    }
}

fn is_layers(field: &Field) -> bool {
    let name = field.name();
    field.schema["x-ponko-layers"] == true
        || matches!(name, "memberships" | "filter" | "layers")
        || (matches!(field.component, "RenderLayers" | "ReceivesDecals") && !field.path.contains('.'))
}

const ALL: u64 = u32::MAX as u64;

/// "All", "None", "1, 3, 4" or "All but 2".
fn text(bits: u64) -> String {
    // Three or more in a row are written as "2–5".
    let names = |bits: u64| {
        let mut names: Vec<String> = Vec::new();
        let mut i = 0;
        while i < 32 {
            let from = i;
            while i < 32 && bits >> i & 1 == 1 {
                i += 1;
            }
            match i - from {
                0 => i += 1,
                1 => names.push(i.to_string()),
                2 => names.extend([(i - 1).to_string(), i.to_string()]),
                _ => names.push(format!("{}–{i}", from + 1)),
            }
        }
        names.join(", ")
    };
    match bits & ALL {
        0 => "None".into(),
        ALL => "All".into(),
        bits if bits.count_ones() > 24 => format!("All but {}", names(!bits & ALL)),
        bits => names(bits),
    }
}

fn show(ui: &mut Ui, _: &mut Field, value: &mut Value) -> bool {
    let t = theme(ui);
    let before = value.as_u64().unwrap_or(0);
    let mut bits = before;
    let width = ui.available_width();
    let (rect, response) = super::field_button(ui, width, false);
    let info = egui::WidgetInfo::labeled(egui::Role::ComboBox, ui.is_enabled(), text(bits));
    response.widget_info(|| info.clone());
    let inside = Rect::from_min_max(
        pos2(rect.left() + 8.0, rect.top()),
        pos2(rect.right() - 20.0, rect.bottom()),
    );
    field_text(ui, inside, &text(bits), t.text);
    pick::caret(ui, rect);
    Popup::menu(&response)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .width(244.0)
        .show(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(space::S);
            ui.horizontal(|ui| {
                for (name, to) in [("All", ALL), ("None", 0), ("The Others", !bits & ALL)] {
                    if widgets::small_button(ui, name).clicked() {
                        bits = to;
                    }
                }
            });
            egui::Grid::new("layers").spacing(Vec2::splat(space::S)).show(ui, |ui| {
                for i in 0..32 {
                    let on = bits >> i & 1 == 1;
                    let (rect, response) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
                    let name = (i + 1).to_string();
                    let info = egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, &name);
                    response.widget_info(|| info.clone());
                    let hot = response.hovered() || response.has_focus();
                    let fill = if on { t.selected } else { t.field };
                    let line = if on || hot { t.accent } else { t.line };
                    let round = CornerRadius::same(space::ROUND);
                    ui.painter()
                        .rect(rect, round, fill, Stroke::new(1.0, line), StrokeKind::Inside);
                    let color = if on { t.text } else { t.text_dim };
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        name,
                        theme::regular(size::SMALL),
                        color,
                    );
                    if response.clicked() {
                        bits ^= 1 << i;
                    }
                    if i % 8 == 7 {
                        ui.end_row();
                    }
                }
            });
        });
    if bits != before {
        *value = json!(bits);
    }
    bits != before
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_set_of_layers_reads_like_one() {
        assert_eq!(text(0b1101), "1, 3, 4");
        assert_eq!(text(ALL), "All");
        assert_eq!(text(ALL & !2), "All but 2");
        assert_eq!(text(0), "None");
        assert_eq!(text(0xffff_0000 | 0b11), "1, 2, 17–32");
    }
}
