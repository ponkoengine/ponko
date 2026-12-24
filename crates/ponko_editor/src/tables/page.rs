//! The page of a table.

use eframe::egui::{self, RichText, Ui};
use serde_json::Value;

use super::Table;
use super::grid::{Act, Grid};
use crate::editor::Editor;
use crate::editors::{AssetEditor, EditorDef};
use crate::log::Level as Weight;
use crate::project::AssetKind;
use crate::theme::{size, theme};
use crate::{files, icons, widgets};

inventory::submit! {
    EditorDef {
        opens: |kind| kind == AssetKind::Table,
        make: |name| Box::new(Page { name, table: Table::default(), grid: Grid::default() }),
    }
}

struct Page {
    name: String,
    table: Table,
    grid: Grid,
}

impl Page {
    fn does(&mut self, editor: &mut Editor, act: Act) {
        let (label, text) = match act {
            Act::Set(sets) => {
                let label = match sets.as_slice() {
                    [(0, _, new)] => format!("Name Column {new}"),
                    [(row, column, _)] => {
                        format!(
                            "Change {} of {}",
                            self.table.title(*column),
                            self.table.cell(*row, self.table.key)
                        )
                    }
                    all => format!("Change {} Cells", all.len()),
                };
                (label, self.table.with(&sets))
            }
            Act::Row(after) => {
                let id = self.table.new_id(if after == 0 {
                    ""
                } else {
                    self.table.cell(after, self.table.key)
                });
                self.grid.go(after + 1, self.table.key);
                ("Add a Row".to_string(), self.table.with_row(after, &id))
            }
            Act::Column => {
                let taken = |title: &str| (0..self.table.columns).any(|c| self.table.title(c) == title);
                let title = (1..).map(|n| format!("column-{n}")).find(|title| !taken(title));
                self.grid
                    .go(0, self.table.rows.first().map_or(0, |head| head.cells.len()));
                (
                    "Add a Column".to_string(),
                    self.table.with_column(&title.unwrap_or_default()),
                )
            }
            Act::Remove(first, last) => {
                let label = if first == last {
                    "Delete a Row".into()
                } else {
                    format!("Delete {} Rows", last - first + 1)
                };
                (label, self.table.without(first, last))
            }
            Act::Say(what) => return editor.toast(Weight::Warn, what),
        };
        if let Ok(sheet) = editor.sheet(&self.name) {
            sheet.edit(label, None, Value::String(text));
        }
        editor.ctx.request_repaint();
    }

    /// A file that is no table (yet): why, and the way to where it is repaired.
    fn unreadable(&self, ui: &mut Ui, editor: &mut Editor, why: &str) {
        widgets::empty(ui, icons::WARNING, "This table can't be read", why, |ui| {
            let open = format!("{}  Open in the Spreadsheet Program", icons::ARROW_SQUARE_OUT);
            if ui.button(open).clicked() {
                files::open_outside(editor, &format!("assets/{}", self.name));
            }
        });
    }
}

impl AssetEditor for Page {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let text = match editor.sheet(&self.name) {
            Ok(sheet) => sheet.value().as_str().unwrap_or("").to_string(),
            Err(why) => {
                let why = if why.contains("UTF-8") {
                    "Save it as \"CSV UTF-8\" in the spreadsheet".into()
                } else {
                    why
                };
                return self.unreadable(ui, editor, &why);
            }
        };
        if self.table.text != text || self.table.rows.is_empty() {
            match Table::read(&text) {
                Ok(table) => self.table = table,
                Err(why) => return self.unreadable(ui, editor, &why),
            }
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let wrong = self.table.problems();
        let mut acts = Vec::new();
        widgets::toolbar(ui, |ui| {
            let t = theme(ui);
            widgets::command_button(ui, editor, "edit.undo", false);
            widgets::command_button(ui, editor, "edit.redo", false);
            ui.separator();
            if ui
                .button(format!("{}  Row", icons::PLUS))
                .on_hover_text("Below the cell that is chosen")
                .clicked()
            {
                let last = self.table.rows.len().saturating_sub(1);
                acts.push(Act::Row(self.grid.row().unwrap_or(last).min(last)));
            }
            if ui.button(format!("{}  Column", icons::PLUS)).clicked() {
                acts.push(Act::Column);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::icon_button(ui, icons::ARROW_SQUARE_OUT, false, "Open in the spreadsheet program").clicked()
                {
                    files::open_outside(editor, &format!("assets/{}", self.name));
                }
                let rows = (1..self.table.rows.len())
                    .filter(|row| !self.table.is_note_row(*row))
                    .count();
                let mut wrong: Vec<usize> = wrong.iter().copied().collect();
                wrong.sort_unstable();
                if let Some(first) = wrong.first() {
                    let text = format!("{}  {} without a name of its own", icons::WARNING_CIRCLE, wrong.len());
                    let text = RichText::new(text).size(size::SMALL).color(t.error);
                    let tip = "The game finds a row by its name. Shows the first";
                    if ui
                        .add(egui::Button::new(text).frame(false))
                        .on_hover_text(tip)
                        .clicked()
                    {
                        self.grid.go(*first, self.table.key);
                    }
                } else {
                    let text = format!("{rows} {}", if rows == 1 { "row" } else { "rows" });
                    ui.label(RichText::new(text).size(size::SMALL).color(t.text_dim));
                }
            });
        });
        self.grid.ui(ui, &self.name, &self.table, &wrong, &mut acts);
        for act in acts {
            self.does(editor, act);
        }
    }
}
