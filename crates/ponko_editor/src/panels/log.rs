//! The Log panel: what the build and the game say.

use eframe::egui::{self, Align, Layout, RichText, ScrollArea, Sense, Ui, Vec2};

use super::{Panel, PanelDef, Place};
use crate::editor::{Editor, Request};
use crate::log::{Level, Source};
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

inventory::submit! {
    PanelDef {
        id: "log",
        title: "Log",
        icon: icons::TERMINAL_WINDOW,
        place: Place::Bottom,
        order: 20,
        open_by_default: true,
        make: || Box::new(LogPanel::default()),
    }
}

#[derive(Default)]
struct LogPanel {
    search: String,
    /// Only warnings and errors, or only errors.
    least: Option<Level>,
    /// The rows shown, for a revision of the log and these filters.
    rows: Vec<usize>,
    shown: (u64, String, Option<Level>),
}

impl LogPanel {
    fn filter(&mut self, editor: &Editor) {
        let now = (editor.log.revision() + 1, self.search.to_lowercase(), self.least);
        if self.shown == now {
            return;
        }
        let fits = |line: &crate::log::Line| {
            self.least.is_none_or(|least| line.level >= least)
                && (now.1.is_empty() || line.text.to_lowercase().contains(&now.1))
        };
        let lines = editor.log.lines().iter().enumerate();
        self.rows = lines.filter(|(_, l)| fits(l)).map(|(i, _)| i).collect();
        self.shown = now;
    }
}

impl Panel for LogPanel {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let t = theme(ui);
        widgets::toolbar(ui, |ui| {
            widgets::search(ui, &mut self.search, "Find in the log", 180.0);
            let (errors, warnings) = (editor.log.count(Level::Error), editor.log.count(Level::Warn));
            for (level, icon, count, color) in [
                (Level::Error, icons::X_CIRCLE, errors, t.error),
                (Level::Warn, icons::WARNING, warnings, t.warn),
            ] {
                let color = if count > 0 { color } else { t.text_faint };
                let on = self.least == Some(level);
                let text = RichText::new(format!("{icon} {count}")).color(color);
                let button = egui::Button::selectable(on, text).min_size(Vec2::new(0.0, space::ROW));
                let hint = if level == Level::Error {
                    "Only errors"
                } else {
                    "Warnings and errors"
                };
                if ui.add(button).on_hover_text(hint).clicked() {
                    self.least = (!on).then_some(level);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::icon_button(ui, icons::BROOM, false, "Clear").clicked() {
                    editor.log.clear();
                }
                if widgets::icon_button(ui, icons::COPY, false, "Copy everything shown").clicked() {
                    let lines = editor.log.lines();
                    let text: Vec<&str> = self
                        .rows
                        .iter()
                        .filter_map(|&i| Some(lines.get(i)?.text.as_str()))
                        .collect();
                    ui.ctx().copy_text(text.join("\n"));
                }
            });
        });
        self.filter(editor);
        if editor.log.lines().is_empty() {
            let text = "What the build and the game print is shown here.";
            widgets::empty(ui, icons::TERMINAL_WINDOW, "Nothing to read yet", text, |_| {});
            return;
        }
        let mut open = None;
        let row = 19.0;
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::both()
            .auto_shrink(false)
            .stick_to_bottom(true)
            .show_rows(ui, row, self.rows.len(), |ui, range| {
                for i in range {
                    let Some(line) = self.rows.get(i).and_then(|&i| editor.log.lines().get(i)) else {
                        continue;
                    };
                    let color = match (line.level, line.source) {
                        (Level::Error, _) => t.error,
                        (Level::Warn, _) => t.warn,
                        (Level::Info, Source::Build) => t.text_faint,
                        (Level::Info, _) => t.text,
                    };
                    let font = theme::mono(size::SMALL + 0.5);
                    let text = line.text.replace('\t', "    ");
                    let galley = ui.painter().layout_no_wrap(text, font, color);
                    let width = (galley.size().x + 40.0).max(ui.available_width());
                    let sense = if line.place.is_some() {
                        Sense::click()
                    } else {
                        Sense::hover()
                    };
                    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, row), sense);
                    if line.place.is_some() && response.hovered() {
                        ui.painter().rect_filled(rect, 0.0, t.hover);
                    }
                    if line.level > Level::Info && !line.text.starts_with([' ', '\t']) {
                        let icon = if line.level == Level::Error {
                            icons::X_CIRCLE
                        } else {
                            icons::WARNING
                        };
                        let at = rect.left_center() + Vec2::new(12.0, 0.0);
                        ui.painter().text(
                            at,
                            egui::Align2::CENTER_CENTER,
                            icon,
                            theme::regular(size::SMALL),
                            color,
                        );
                    }
                    let y = rect.center().y - galley.size().y / 2.0;
                    ui.painter().galley(egui::pos2(rect.left() + 24.0, y), galley, color);
                    if let Some((file, _)) = &line.place
                        && response.on_hover_text("Show this file in its folder").clicked()
                    {
                        open = Some(file.clone());
                    }
                }
            });
        if let Some(file) = open
            && let Some(project) = &editor.project
        {
            let path = project.root.join(file);
            editor.request(Request::Reveal(path));
        }
    }
}
