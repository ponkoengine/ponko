//! The hierarchy panel while a theme is in front: its styles, each below the
//! one it is a change of.

use eframe::egui::{self, Align2, CornerRadius, Key, Modifiers, Rect, ScrollArea, Sense, Stroke, Ui, Vec2, pos2, vec2};

use super::look::{self, title};
use super::{Asking, state, uses};
use crate::editor::{Editor, Request};
use crate::menus::kinds;
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

const STEP: f32 = 14.0;

/// Shows the styles of the theme in front; whether there is one.
pub fn outline(ui: &mut Ui, editor: &mut Editor) -> bool {
    let Some(name) = super::front(editor) else { return false };
    let json = super::json(editor, &name);
    let rows = look::tree(&json);
    let uses = uses(editor);
    let mut lines: Vec<Option<(String, usize)>> = vec![None];
    lines.extend(rows.into_iter().map(Some));
    ui.spacing_mut().item_spacing.y = 0.0;
    let body = ui.available_rect_before_wrap();
    ScrollArea::vertical()
        .id_salt("styles")
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.add_space(4.0);
            for line in &lines {
                let count = line.as_ref().map_or(0, |(style, _)| {
                    let places = uses.of(&name, style);
                    places.iter().map(|(_, paths)| paths.len()).sum()
                });
                row(ui, editor, &name, line.as_ref(), count, &json);
            }
            let rest = ui.available_size_before_wrap().max(vec2(0.0, 12.0));
            let (_, rest) = ui.allocate_exact_size(rest, Sense::click());
            if rest.clicked() {
                state(editor, &name).pick(None);
            }
            rest.context_menu(|ui| add_menu(ui, editor, &name, None));
        });
    let quiet = !ui.ctx().text_edit_focused() && !egui::Popup::is_any_open(ui.ctx()) && !editor.is_covered();
    if ui.rect_contains_pointer(body) && quiet {
        let now = state(editor, &name).picked.clone();
        let at = lines
            .iter()
            .position(|line| line.as_ref().map(|(style, _)| style) == now.as_ref())
            .unwrap_or(0);
        let pressed = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        let to = if pressed(Key::ArrowDown) {
            (at + 1).min(lines.len() - 1)
        } else if pressed(Key::ArrowUp) {
            at.saturating_sub(1)
        } else {
            at
        };
        if to != at {
            state(editor, &name).pick(lines[to].as_ref().map(|(style, _)| style.clone()));
        }
        let own = now.filter(|style| json["styles"].get(style).is_some());
        if let Some(style) = own {
            if pressed(Key::F2) && !look::is_widget(&style) && !look::ALWAYS.contains(&style.as_str()) {
                editor.menus.styles.asking = Some(Asking::rename(editor, &name, &style, false));
            } else if pressed(Key::Delete) || pressed(Key::Backspace) {
                editor.menus.styles.asking = Some(Asking::delete(editor, &name, &style, false));
            }
        }
    }
    true
}

fn row(
    ui: &mut Ui,
    editor: &mut Editor,
    name: &str,
    line: Option<&(String, usize)>,
    count: usize,
    json: &serde_json::Value,
) {
    let t = theme(ui);
    let style = line.map(|(style, _)| style.as_str());
    let deep = line.map_or(0, |(_, deep)| deep + 1);
    let label = style.map_or_else(|| "The Theme".to_string(), title);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), space::ROW), Sense::hover());
    let response = ui.interact(rect, ui.scope_id().with(("style", style)), Sense::click());
    let on = state(editor, name).picked.as_deref() == style;
    let info = egui::WidgetInfo::selected(egui::Role::ListItem, true, on, &label);
    response.widget_info(|| info.clone());
    let round = CornerRadius::same(space::ROUND);
    let inner = rect.shrink2(vec2(4.0, 0.5));
    if on {
        ui.painter().rect_filled(inner, round, t.selected);
    } else if response.hovered() {
        ui.painter().rect_filled(inner, round, t.raised);
    }
    let y = rect.center().y;
    for step in 0..deep {
        let x = rect.left() + 16.0 + step as f32 * STEP;
        ui.painter().vline(x, rect.y_range(), Stroke::new(1.0, t.line));
    }
    let left = rect.left() + 10.0 + deep as f32 * STEP;
    let widget = style.is_some_and(look::is_widget);
    let (icon, color) = match style {
        None => (icons::PAINT_BRUSH, t.kind_group),
        Some(style) if widget => (kinds::find(style).map_or(icons::SQUARE, |k| k.icon), t.kind_group),
        Some(_) => (icons::PALETTE, t.kind_2d),
    };
    let sign = |x: f32, icon: &str, color| {
        ui.painter().text(
            pos2(x, y),
            Align2::CENTER_CENTER,
            icon,
            theme::regular(size::ICON),
            color,
        )
    };
    sign(left + 8.0, icon, color);
    let said = style.is_none_or(|style| json["styles"].get(style).is_some());
    let small = theme::regular(size::SMALL);
    let mut right = rect.right() - 12.0;
    if count > 0 {
        let color = t.text_faint;
        let shown = ui.painter().text(
            pos2(right, y),
            Align2::RIGHT_CENTER,
            count.to_string(),
            small.clone(),
            color,
        );
        right = shown.left() - 8.0;
    }
    let words = Rect::from_x_y_ranges(left + 21.0..=right.max(left + 21.0), rect.y_range());
    let painter = ui.painter().with_clip_rect(words.intersect(ui.clip_rect()));
    let font = theme::regular(size::BODY);
    let color = if said { t.text } else { t.text_dim };
    let shown = painter.text(pos2(words.left(), y), Align2::LEFT_CENTER, &label, font, color);
    let about = match style {
        Some(_) if widget => "all of them",
        Some(_) if !said => "of the engine",
        _ => "",
    };
    if !about.is_empty() {
        let at = pos2(shown.right() + 7.0, y);
        painter.text(at, Align2::LEFT_CENTER, about, small, t.text_faint);
    }
    if response.clicked() || response.secondary_clicked() {
        state(editor, name).pick(style.map(str::to_string));
    }
    let owned = style.map(str::to_string);
    response.context_menu(|ui| add_menu(ui, editor, name, owned.as_deref()));
}

/// What can be done with style `on`, or with the theme.
pub fn add_menu(ui: &mut Ui, editor: &mut Editor, name: &str, on: Option<&str>) {
    ui.spacing_mut().item_spacing = Vec2::new(ui.spacing().item_spacing.x, 0.0);
    let json = super::json(editor, name);
    let mut asks = None;
    if widgets::menu_item(ui, icons::PLUS, "New Style\u{2026}", None, true).clicked() {
        asks = Some(Asking::new(Some(name.into()), None, "", None));
    }
    if let Some(style) = on {
        let text = format!("New One Based on {}\u{2026}", title(style));
        if widgets::menu_item(ui, icons::STACK, &text, None, true).clicked() {
            asks = Some(Asking::new(Some(name.into()), None, "", Some(style.into())));
        }
    }
    let missing: Vec<&str> = look::widgets()
        .into_iter()
        .filter(|widget| json["styles"].get(widget).is_none())
        .collect();
    let line = widgets::sub_menu(ui, icons::SQUARES_FOUR, "The Look of Every");
    egui::containers::menu::SubMenu::new().show(ui, &line, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
            for widget in missing {
                let icon = kinds::find(widget).map_or(icons::SQUARE, |k| k.icon);
                if widgets::menu_item(ui, icon, &title(widget), None, true).clicked() {
                    let label = format!("Add the Look of Every {}", title(widget));
                    super::change(editor, name, &label, None, |json| {
                        look::set(json, widget, "", "based_on", None);
                    });
                    state(editor, name).pick(Some(widget.to_string()));
                    ui.close();
                }
            }
        });
    });
    if let Some(style) = on {
        let own = json["styles"].get(style).is_some();
        let free = own && !look::is_widget(style) && !look::ALWAYS.contains(&style);
        ui.separator();
        if widgets::menu_item(ui, icons::PENCIL_SIMPLE, "Rename\u{2026}", None, free).clicked() {
            asks = Some(Asking::rename(editor, name, style, false));
        }
        if widgets::menu_item(ui, icons::TRASH, "Delete\u{2026}", None, own).clicked() {
            asks = Some(Asking::delete(editor, name, style, false));
        }
        let places = uses(editor).of(name, style).to_vec();
        if !places.is_empty() {
            ui.separator();
            for (menu, paths) in places.iter().take(8) {
                if widgets::menu_item(ui, icons::LAYOUT, &format!("Show in {menu}"), None, true).clicked() {
                    show(editor, menu, paths);
                    ui.close();
                }
            }
        }
    }
    if asks.is_some() {
        editor.menus.styles.asking = asks;
        ui.close();
    }
}

/// Opens `menu` with the nodes at `paths` picked.
pub fn show(editor: &mut Editor, menu: &str, paths: &[crate::menus::tree::Path]) {
    let of = crate::menus::state(editor, menu);
    of.picked = paths.to_vec();
    of.framing = Some(true);
    editor.request(Request::Open(menu.to_string()));
}
