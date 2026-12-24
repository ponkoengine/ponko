//! The History panel: every step made in the level in front, the newest at
//! the bottom. A click goes there, back or forwards again.

use eframe::egui::{Align2, CornerRadius, Rect, Response, RichText, ScrollArea, Sense, Ui, Vec2, pos2};

use super::{Panel, PanelDef, Place};
use crate::editor::{Editor, Request};
use crate::level::Level;
use crate::log::Level as Weight;
use crate::settings::write_file;
use crate::theme::{self, size, space, theme};
use crate::{fields, icons, widgets};

inventory::submit! {
    PanelDef {
        id: "history",
        title: "History",
        icon: icons::CLOCK_COUNTER_CLOCKWISE,
        place: Place::Left,
        order: 2,
        open_by_default: false,
        make: || Box::new(History::default()),
    }
}

const ROW: f32 = 23.0;
/// So many steps are listed; older ones can still be undone.
const LISTED: usize = 200;

#[derive(Default)]
struct History {
    /// The level, how many steps it is in, and how many there are, as last
    /// scrolled to.
    shown: Option<(String, usize, usize)>,
}

enum Do {
    Go(usize),
    Keep(usize),
}

impl Panel for History {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let Some(level) = editor.level_mut() else {
            let text = "Open a level to see what was done in it.";
            widgets::empty(ui, icons::CLOCK_COUNTER_CLOCKWISE, "No level open", text, |_| {});
            return;
        };
        let (now, all) = (level.doc.steps(), level.doc.all_steps());
        if all == 0 {
            let text = "Every change is listed here. A click goes back to how it was then.";
            widgets::empty(ui, icons::CLOCK_COUNTER_CLOCKWISE, "Nothing changed yet", text, |_| {});
            return;
        }
        let first = (all + 1).saturating_sub(LISTED);
        let here = (level.name.clone(), now, all);
        let moved = self.shown.as_ref() != Some(&here);
        self.shown = Some(here);
        let (mut todo, mut over) = (None, None);
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_space(space::S);
        let height = ui.available_height();
        let mut list = ScrollArea::vertical().auto_shrink([false, false]);
        if moved {
            let row = (now.max(first) - first) as f32 * ROW;
            list = list.vertical_scroll_offset((row - height / 2.0).max(0.0));
        }
        list.show_rows(ui, ROW, all + 1 - first, |ui, rows| {
            for i in rows.map(|row| row + first) {
                let response = row(ui, level, i, i.cmp(&now), &mut todo);
                if response.hovered() {
                    over = Some(i);
                }
                if response.clicked() {
                    todo = Some(Do::Go(i));
                }
                response.context_menu(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if widgets::menu_item(ui, icons::ARROW_COUNTER_CLOCKWISE, "Go Here", None, i != now).clicked() {
                        todo = Some(Do::Go(i));
                        ui.close();
                    }
                    if widgets::menu_item(ui, icons::COPY, "Keep as a Copy", None, true).clicked() {
                        todo = Some(Do::Keep(i));
                        ui.close();
                    }
                });
            }
        });
        // What the step under the pointer touched lights up in the view.
        let lit = over.map_or_else(Vec::new, |i| level.doc.touched(i));
        if lit != level.lit.1 {
            ui.ctx().request_repaint();
        }
        level.lit = (ui.ctx().cumulative_frame_nr(), lit);
        match todo {
            Some(Do::Go(i)) => {
                let touched = level.doc.go_to(i);
                level.select_touched(Some(touched));
            }
            Some(Do::Keep(i)) => keep(editor, i),
            None => {}
        }
    }
}

fn row(ui: &mut Ui, level: &Level, i: usize, at: std::cmp::Ordering, todo: &mut Option<Do>) -> Response {
    let t = theme(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW), Sense::click());
    let inner = rect.shrink2(Vec2::new(6.0, 0.5));
    let undone = at.is_gt();
    let hot = ui.rect_contains_pointer(rect);
    let fill = match (at.is_eq(), hot || response.has_focus()) {
        (true, _) => Some(t.selected),
        (_, true) => Some(t.hover),
        _ => None,
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(inner, CornerRadius::same(space::ROUND), fill);
    }
    let saved = level.doc.is_saved_at(i);
    let label = level.doc.step_label(i).unwrap_or("As it was opened");
    let info = eframe::egui::WidgetInfo::selected(eframe::egui::Role::ListBoxOption, true, at.is_eq(), label);
    response.widget_info(|| info.clone());
    let color = if undone { t.text_faint } else { t.text };
    let mut right = inner.right() - 8.0;
    if undone && hot {
        let place = Rect::from_center_size(pos2(right - 8.0, rect.center().y), Vec2::splat(20.0));
        let mut ui = ui.new_child(eframe::egui::UiBuilder::new().max_rect(place).id_salt(("keep", i)));
        let hint = "Keep as a copy: a level of its own that is as it was then";
        if widgets::icon_button(&mut ui, icons::COPY, false, hint).clicked() {
            *todo = Some(Do::Keep(i));
        }
        right -= 24.0;
    }
    if saved {
        let place = Rect::from_center_size(pos2(right - 8.0, rect.center().y), Vec2::splat(18.0));
        let font = theme::regular(size::BODY + 1.0);
        ui.painter().text(
            place.center(),
            Align2::CENTER_CENTER,
            icons::FLOPPY_DISK,
            font,
            t.text_dim,
        );
        ui.interact(place, response.id.with("saved"), Sense::hover())
            .on_hover_text("This is in the file");
        right -= 22.0;
    }
    let words = Rect::from_min_max(pos2(inner.left() + 10.0, rect.top()), pos2(right, rect.bottom()));
    fields::field_text(ui, words, label, color);
    if !hot {
        return response;
    }
    let touched = level.doc.touched(i);
    let names: Vec<String> = touched.iter().take(6).map(|id| level.doc.name_at(i, *id)).collect();
    // One that the row names already is not named again.
    let full = ui
        .painter()
        .layout_no_wrap(label.to_string(), theme::regular(size::BODY), color);
    let said = touched.len() == 1 && label.ends_with(&names[0]) && full.size().x <= words.width();
    if names.is_empty() || said {
        return response;
    }
    let more = touched.len() - names.len();
    response.on_hover_ui(|ui| {
        ui.label(RichText::new(label).font(theme::medium(size::BODY)));
        let more = if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        };
        let text = RichText::new(format!("{}{more}", names.join(", ")));
        ui.label(text.size(size::SMALL).color(t.text_dim));
    })
}

/// Writes the level as it was after step `i` into a file beside its own.
fn keep(editor: &mut Editor, i: usize) {
    let Some((name, text)) = editor.level_mut().map(|l| (l.name.clone(), l.doc.text_at(i))) else {
        return;
    };
    let Some(project) = &mut editor.project else { return };
    let (folder, file) = name.rsplit_once('/').unwrap_or(("", &name));
    let (stem, ending) = file.split_once('.').unwrap_or((file, "json"));
    let copy = project.free_name(folder, &format!("{stem}-copy"), &format!(".{ending}"));
    match write_file(&project.file(&copy), &text) {
        Ok(()) => {
            project.rescan();
            editor.done(format!("Kept as {copy}"));
            editor.request(Request::Open(copy));
        }
        Err(error) => editor.toast(Weight::Error, format!("Can't make {copy}: {error}")),
    }
}
