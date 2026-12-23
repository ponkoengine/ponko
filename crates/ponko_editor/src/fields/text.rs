//! Words, and yes or no.

use eframe::egui::{
    self, Align2, CornerRadius, EventFilter, Key, Margin, Modifiers, Response, Sense, Stroke, TextEdit, Ui, Vec2, pos2,
};
use serde_json::json;

use super::{DIFFER, FieldDef};
use crate::theme::{size, space, theme};

inventory::submit! {
    FieldDef {
        priority: 0,
        fits: |field, value| field.kind() == "string" || (field.kind().is_empty() && value.is_string()),
        own: false,
        show: |ui, field, value| {
            let mixed = field.mixed();
            let own = value.as_str().unwrap_or("").to_string();
            let mut text = if mixed { String::new() } else { own };
            // Return ends it, Shift and Return begin a new line; it grows
            // with what is in it.
            let edit = TextEdit::multiline(&mut text)
                .desired_rows(1)
                .hint_text(if mixed { DIFFER } else { "" })
                .desired_width(ui.available_width())
                .margin(Margin::symmetric(8, 4))
                .min_size(Vec2::new(0.0, space::ROW))
                .return_key(egui::KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
                .event_filter(KEYS);
            let edit = ui.add(edit);
            if edit.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                edit.surrender_focus();
            }
            if escaped(ui, &edit) {
                field.env.cancel = true;
                return false;
            }
            if edit.changed() {
                *value = json!(text);
            }
            edit.changed()
        },
    }
}

inventory::submit! {
    FieldDef {
        priority: 0,
        fits: |field, value| field.kind() == "boolean" || (field.kind().is_empty() && value.is_boolean()),
        own: false,
        show: |ui, field, value| {
            let mut on = value.as_bool().unwrap_or(false);
            let changed = tick(ui, &mut on, field.mixed());
            if changed {
                *value = json!(on);
            }
            changed
        },
    }
}

/// The keys a text box keeps for itself: Escape takes back what was typed.
pub const KEYS: EventFilter = EventFilter {
    horizontal_arrows: true,
    vertical_arrows: true,
    escape: true,
    tab: false,
};

/// Whether Escape was pressed in `edit`, which leaves it then.
pub fn escaped(ui: &Ui, edit: &Response) -> bool {
    let escape = edit.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    if escape {
        edit.surrender_focus();
    }
    escape
}

/// A square to tick. If several are `mixed` it shows a dash, and a click makes
/// it on for all.
pub fn tick(ui: &mut Ui, on: &mut bool, mixed: bool) -> bool {
    let t = theme(ui);
    let (rect, mut response) = ui.allocate_exact_size(Vec2::new(18.0, space::ROW), Sense::click());
    if response.clicked() {
        *on = mixed || !*on;
        response.mark_changed();
    }
    let mixed = mixed && !response.changed();
    let checked = *on && !mixed;
    let mut info = egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), checked, "");
    if mixed {
        info.selected = None;
    }
    response.widget_info(|| info.clone());
    let tick = egui::Rect::from_center_size(pos2(rect.left() + 8.0, rect.center().y), Vec2::splat(16.0));
    let round = CornerRadius::same(4);
    let line = if response.hovered() || response.has_focus() {
        t.accent
    } else {
        t.active
    };
    let (fill, line) = if checked && !response.has_focus() {
        (t.accent, t.accent)
    } else if checked {
        (t.accent, t.text)
    } else {
        (t.field, line)
    };
    ui.painter()
        .rect(tick, round, fill, Stroke::new(1.0, line), egui::StrokeKind::Inside);
    if mixed {
        let dash = egui::Rect::from_center_size(tick.center(), Vec2::new(8.0, 2.0));
        ui.painter().rect_filled(dash, CornerRadius::ZERO, t.text);
    }
    if checked {
        let font = crate::theme::regular(size::SMALL - 0.5);
        let icon = crate::icons::CHECK;
        ui.painter()
            .text(tick.center(), Align2::CENTER_CENTER, icon, font, t.on_accent);
    }
    response.changed()
}
