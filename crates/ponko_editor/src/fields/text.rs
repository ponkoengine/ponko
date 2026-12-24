//! Words, and yes or no.

use eframe::egui::{
    self, Align2, CornerRadius, EventFilter, Key, Margin, Modifiers, Response, Sense, Stroke, TextEdit, Ui, Vec2, pos2,
};
use serde_json::json;

use super::{Ask, DIFFER, FieldDef};
use crate::theme::{size, space, theme};

inventory::submit! {
    FieldDef {
        priority: 0,
        fits: |field, value| field.kind() == "string" || (field.kind().is_empty() && value.is_string()),
        own: false,
        show: |ui, field, value| {
            let mixed = field.mixed();
            if let Some(key) = field.env.texts.and_then(|t| t.new_key(field.component, &field.path)) {
                *value = json!(key);
                return true;
            }
            let own = value.as_str().unwrap_or("").to_string();
            let mut text = if mixed { String::new() } else { own };
            // Return ends it, Shift and Return begin a new line; it grows
            // with what is in it.
            let key = field.env.texts.and_then(|texts| texts.said(&text)).map(|said| crate::texts::in_order(&said).into_owned());
            let globe = field.env.texts.is_some() && !mixed && !field.fixed && (key.is_some() || has_words(&text));
            let edit = TextEdit::multiline(&mut text)
                .desired_rows(1)
                .hint_text(if mixed { DIFFER } else { "" })
                .desired_width(ui.available_width())
                .margin(Margin {
                    left: 8,
                    right: if globe { 26 } else { 8 },
                    top: 4,
                    bottom: 4,
                })
                .min_size(Vec2::new(0.0, space::ROW))
                .return_key(egui::KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
                .event_filter(KEYS);
            let edit = match &key {
                // The words themselves under their key.
                Some(said) => ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let edit = ui.add(edit);
                    let t = theme(ui);
                    let said = egui::RichText::new(said).size(size::SMALL).color(t.text_dim);
                    ui.horizontal(|ui| {
                        ui.add_space(9.0);
                        ui.add(egui::Label::new(said).truncate());
                    });
                    edit
                })
                .inner,
                None => ui.add(edit),
            };
            if globe && translate_mark(ui, &edit, key.is_some()) {
                field.env.asks.push(match key {
                    Some(_) => Ask::Text(text),
                    None => Ask::Translate(field.component.to_string(), field.path.clone(), text),
                });
                return false;
            }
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

/// Whether `text` could be for people to read: `{caught}/{all}` is what the
/// game says while it runs.
pub fn has_words(text: &str) -> bool {
    let mut inside = false;
    text.chars().any(|c| {
        inside = (inside || c == '{') && c != '}';
        !inside && c.is_alphabetic()
    })
}

/// The globe at the end of a text: this can be said in other languages.
fn translate_mark(ui: &Ui, edit: &Response, is_key: bool) -> bool {
    let t = theme(ui);
    let near = ui.rect_contains_pointer(edit.rect) || edit.has_focus();
    if !near && !is_key {
        return false;
    }
    let at = egui::Rect::from_center_size(
        pos2(edit.rect.right() - 13.0, edit.rect.top() + space::ROW / 2.0),
        Vec2::splat(20.0),
    );
    let hint = if is_key {
        "Show it in all languages"
    } else {
        "Translate this: the text gets a key"
    };
    let mark = ui.interact(at, edit.id.with("globe"), Sense::click());
    let color = match (mark.hovered(), is_key) {
        (true, _) => t.text,
        (false, true) => t.accent,
        _ => t.text_faint,
    };
    let font = crate::theme::regular(size::BODY);
    ui.painter()
        .text(at.center(), Align2::CENTER_CENTER, crate::icons::GLOBE, font, color);
    mark.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(hint)
        .clicked()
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
