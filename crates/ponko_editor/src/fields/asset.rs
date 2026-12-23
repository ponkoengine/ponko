//! Names of files in the assets folder: a small picture and a button that
//! opens a list to search; files dragged from the Files panel can be
//! dropped on it.

use eframe::egui::{self, Align2, CornerRadius, Popup, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2};
use serde_json::{Value, json};

use super::{Field, FieldDef, optional};
use crate::panels::files::DraggedFile;
use crate::project::{AssetKind, kind_of};
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

inventory::submit! {
    FieldDef {
        priority: 10,
        fits: |field, _| kind(field).is_some(),
        tall: false,
        show,
    }
}

/// The kind of file a field names, from what it is called.
fn kind(field: &Field) -> Option<AssetKind> {
    let schema = optional(field.schema).unwrap_or(field.schema);
    let text = |s: &Value| s["type"] == "string" && s["enum"].is_null();
    let names = text(schema) || schema["anyOf"].as_array().is_some_and(|list| list.iter().any(text));
    if !names {
        return None;
    }
    let name = field.name();
    if name.ends_with("texture") || name.ends_with("image") {
        Some(AssetKind::Image)
    } else if name == "mesh" || name.ends_with("model") {
        Some(AssetKind::Model)
    } else if name.ends_with("sound") || name.ends_with("music") {
        Some(AssetKind::Sound)
    } else {
        None
    }
}

fn show(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let Some(kind) = kind(field) else { return false };
    let t = theme(ui);
    let mut changed = false;
    let now = value.as_str().unwrap_or("").to_string();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), space::ROW + 6.0), Sense::click());
    let info = egui::WidgetInfo::labeled(egui::Role::ComboBox, true, &now);
    response.widget_info(|| info.clone());
    let round = CornerRadius::same(space::ROUND);
    let drop = response
        .dnd_hover_payload::<DraggedFile>()
        .is_some_and(|f| kind_of(&f.0) == kind);
    let line = if drop || response.has_focus() {
        Stroke::new(1.5, t.accent)
    } else {
        Stroke::new(1.0, if response.hovered() { t.active } else { t.line })
    };
    ui.painter().rect(rect, round, t.field, line, StrokeKind::Inside);
    let tile = Rect::from_min_size(rect.min + Vec2::splat(3.0), Vec2::splat(rect.height() - 6.0));
    picture(ui, field, &now, kind, tile);
    let missing = !now.is_empty()
        && !now.starts_with("shape:")
        && field.project.is_some_and(|p| p.assets.iter().all(|a| a.name != now));
    let (text, color) = match (now.as_str(), missing) {
        ("", _) => ("None".to_string(), t.text_faint),
        (name, true) => (format!("{} {name}", icons::WARNING), t.warn),
        (name, false) => (title(name), t.text),
    };
    let inside = Rect::from_min_max(
        egui::pos2(tile.right() + 6.0, rect.top()),
        rect.max - Vec2::new(20.0, 0.0),
    );
    ui.painter().with_clip_rect(inside.intersect(ui.clip_rect())).text(
        inside.left_center(),
        Align2::LEFT_CENTER,
        text,
        theme::regular(size::BODY),
        color,
    );
    let caret = rect.right_center() - Vec2::new(11.0, 0.0);
    ui.painter().text(
        caret,
        Align2::CENTER_CENTER,
        icons::CARET_DOWN,
        theme::regular(size::SMALL),
        t.text_faint,
    );
    if let Some(file) = response.dnd_release_payload::<DraggedFile>()
        && kind_of(&file.0) == kind
    {
        *value = json!(file.0);
        changed = true;
    }
    let response = if missing {
        response.on_hover_text("There is no such file in the assets folder")
    } else if now.is_empty() {
        response
    } else {
        response.on_hover_text(&now)
    };
    let search = ui.scope_id().with("search");
    Popup::menu(&response)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .width(rect.width().max(240.0))
        .show(|ui| {
            let mut typed = ui.data(|d| d.get_temp::<String>(search)).unwrap_or_default();
            let width = ui.available_width();
            widgets::search(ui, &mut typed, "Search", width).request_focus();
            let list = field.project.map_or_else(Vec::new, |p| p.of_kind(kind));
            let low = typed.to_lowercase();
            ui.spacing_mut().item_spacing.y = 0.0;
            ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                if optional(field.schema).is_some() && typed.is_empty() && item(ui, field, "", kind, now.is_empty()) {
                    *value = Value::Null;
                    changed = true;
                    ui.close();
                }
                for name in list.iter().filter(|n| n.to_lowercase().contains(&low)).take(300) {
                    if item(ui, field, name, kind, *name == now) {
                        *value = json!(name);
                        changed = true;
                        ui.close();
                    }
                }
            });
            ui.data_mut(|d| d.insert_temp(search, typed));
        });
    changed
}

/// A file's name without its ending; built-in ones say what they are.
fn title(name: &str) -> String {
    if let Some(shape) = name.strip_prefix("shape:") {
        return format!("{} (built in)", crate::document::words(shape));
    }
    name.rsplit('/').next().unwrap_or(name).to_string()
}

fn item(ui: &mut Ui, field: &mut Field, name: &str, kind: AssetKind, on: bool) -> bool {
    let t = theme(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::click());
    if !ui.is_rect_visible(rect) {
        return false;
    }
    if on || response.hovered() {
        let fill = if on { t.selected } else { t.active };
        ui.painter().rect_filled(rect, CornerRadius::same(space::ROUND), fill);
    }
    let tile = Rect::from_min_size(rect.min + Vec2::splat(3.0), Vec2::splat(24.0));
    let text = if name.is_empty() {
        "None".to_string()
    } else {
        title(name)
    };
    if !name.is_empty() {
        picture(ui, field, name, kind, tile);
    }
    let at = egui::pos2(tile.right() + 8.0, rect.center().y);
    let shown = ui
        .painter()
        .text(at, Align2::LEFT_CENTER, text, theme::regular(size::BODY), t.text);
    if let Some((folder, _)) = name.rsplit_once('/') {
        let at = egui::pos2(shown.right() + 8.0, rect.center().y);
        ui.painter().with_clip_rect(rect).text(
            at,
            Align2::LEFT_CENTER,
            folder,
            theme::regular(size::SMALL),
            t.text_faint,
        );
    }
    response.clicked()
}

fn picture(ui: &Ui, field: &mut Field, name: &str, kind: AssetKind, at: Rect) {
    let t = theme(ui);
    let file = field
        .project
        .map(|p| p.file(name))
        .filter(|_| kind == AssetKind::Image && !name.is_empty());
    if let Some(picture) = file.and_then(|file| field.thumbnails.get(ui.ctx(), name, file)) {
        let fit = Rect::from_center_size(at.center(), picture.fit(at.size(), 100.0));
        let whole = Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
        ui.painter()
            .image(picture.texture.id(), fit, whole, egui::Color32::WHITE);
    } else {
        ui.painter().text(
            at.center(),
            Align2::CENTER_CENTER,
            kind.icon(),
            theme::regular(size::ICON),
            t.text_dim,
        );
    }
}
