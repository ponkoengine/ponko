//! What the panel asks before it does it: which language to add, which file
//! a table goes to, what a table from a translator changes, and whether a
//! key that code names gets another name.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use eframe::egui::{self, Align2, Color32, CornerRadius, Label, RichText, ScrollArea, Sense, Ui, Vec2, pos2};

use super::grid::plain;
use crate::editor::Editor;
use crate::log::Level as Weight;
use crate::moving::Line;
use crate::rearrange;
use crate::texts::{self, Book, csv, csv::Incoming, names};
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

#[derive(Default)]
pub struct Asking {
    language: Option<String>,
    /// A file was asked for: to write this text to, or to read.
    file: Option<(Option<String>, Receiver<PathBuf>)>,
    incoming: Option<(String, Incoming)>,
    rename: Option<(String, String, Vec<Line>)>,
}

/// How the system's window for a file is asked for.
enum Wish {
    Write(String),
    Read,
}

impl Asking {
    pub fn language(&mut self) {
        self.language = Some(String::new());
    }

    pub fn rename(&mut self, old: String, new: String, code: Vec<Line>) {
        self.rename = Some((old, new, code));
    }

    /// The menu for tables that go out and come back.
    pub fn table_button(&mut self, ui: &mut Ui, book: &Book) {
        let button = widgets::button(ui, icons::TABLE, "CSV");
        let button = button.on_hover_text("A table for translators, as every spreadsheet opens it");
        let mut wish = None;
        egui::Popup::menu(&button).show(|ui| {
            ui.set_min_width(250.0);
            if widgets::menu_item(ui, icons::DOWNLOAD_SIMPLE, "Write All Languages…", None, true).clicked() {
                wish = Some(Wish::Write(csv::write(
                    book,
                    &(0..book.tables.len()).collect::<Vec<_>>(),
                )));
            }
            if book.tables.len() > 2 {
                let line = widgets::sub_menu(ui, "", "Write Only One…");
                egui::containers::menu::SubMenu::new().show(ui, &line, |ui| {
                    for (at, table) in book.tables.iter().enumerate().skip(1) {
                        let title = plain(&table.title, &table.code);
                        if widgets::menu_item(ui, "", &title, None, true).clicked() {
                            wish = Some(Wish::Write(csv::write(book, &[0, at])));
                        }
                    }
                });
            }
            if widgets::menu_item(ui, icons::FOLDER_OPEN, "Read a Table…", None, true).clicked() {
                wish = Some(Wish::Read);
            }
        });
        if let Some(wish) = wish {
            self.ask(ui.ctx(), wish);
        }
    }

    fn ask(&mut self, ctx: &egui::Context, wish: Wish) {
        let (send, file) = channel();
        let dialog = rfd::AsyncFileDialog::new().add_filter("Table", &["csv", "tsv", "txt"]);
        // Asked for here, on the main thread, as macOS wants it.
        let (text, answer): (
            _,
            std::pin::Pin<Box<dyn Future<Output = Option<rfd::FileHandle>> + Send>>,
        ) = match wish {
            Wish::Write(text) => {
                let dialog = dialog.set_title("Write the texts to").set_file_name("texts.csv");
                (Some(text), Box::pin(dialog.save_file()))
            }
            Wish::Read => (None, Box::pin(dialog.set_title("Read texts from").pick_file())),
        };
        let ctx = ctx.clone();
        let wait = move || {
            if let Some(file) = pollster::block_on(answer) {
                let _ = send.send(file.path().to_path_buf());
                ctx.request_repaint();
            }
        };
        if std::thread::Builder::new().name("dialog".into()).spawn(wait).is_ok() {
            self.file = Some((text, file));
        }
    }

    /// Looks at what the table `text` would change, and shows that.
    pub fn read(&mut self, editor: &mut Editor, book: &Book, name: &str, text: &str) {
        match csv::compare(book, text) {
            Ok(incoming) if incoming.sets.is_empty() && incoming.wrong.is_empty() && incoming.strange.is_empty() => {
                editor.toast(Weight::Info, "Nothing in it is other than here");
            }
            Ok(incoming) => self.incoming = Some((name.to_string(), incoming)),
            Err(why) => editor.toast(Weight::Error, format!("Can't read {name}: {why}")),
        }
    }

    pub fn ui(&mut self, ctx: &egui::Context, editor: &mut Editor, book: &Book) {
        if let Some(path) = self.file.as_ref().and_then(|(_, file)| file.try_recv().ok()) {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            match self.file.take() {
                Some((Some(text), _)) => match crate::settings::write_bytes(&path, text.as_bytes()) {
                    Ok(()) => editor.toast(Weight::Info, format!("{name} has all texts for the translators")),
                    Err(why) => editor.toast(Weight::Error, format!("Can't write {name}: {why}")),
                },
                Some((None, _)) => match std::fs::read(&path) {
                    Ok(bytes) => self.read(editor, book, &name, &decoded(&bytes)),
                    Err(why) => editor.toast(Weight::Error, format!("Can't read {name}: {why}")),
                },
                None => {}
            }
        }
        self.languages(ctx, editor, book);
        self.changes(ctx, editor, book);
        self.renames(ctx, editor, book);
    }

    fn languages(&mut self, ctx: &egui::Context, editor: &mut Editor, book: &Book) {
        let Some(search) = &mut self.language else { return };
        let t = theme::of(ctx);
        let mut chosen = None;
        let closed = widgets::modal(ctx, "add a language", 400.0, |ui| {
            ui.label(RichText::new("Add a language").font(theme::medium(size::TITLE)));
            ui.add_space(space::M);
            let edit = widgets::search(ui, search, "A name, or a code such as pt-BR", ui.available_width());
            edit.request_focus();
            ui.add_space(space::M);
            let low = search.trim().to_lowercase();
            let is_there = |code: &str| book.tables.iter().any(|t| t.code.eq_ignore_ascii_case(code));
            let mut rows: Vec<(&str, String)> = Vec::new();
            for (code, own, english) in names::ALL {
                let found = [code, own, english]
                    .iter()
                    .any(|name| name.to_lowercase().contains(&low));
                if found && !is_there(code) {
                    let own = plain(own, code);
                    rows.push((
                        code,
                        if own == english {
                            own
                        } else {
                            format!("{english}   {own}")
                        },
                    ));
                }
            }
            let typed = search.trim().to_string();
            // "pol" is Polish, not a code of its own.
            if is_code(&typed) && !is_there(&typed) && rows.is_empty() {
                rows.push((&typed, "By its code".into()));
            }
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            ScrollArea::vertical()
                .max_height(300.0)
                .min_scrolled_height(300.0)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (n, (code, name)) in rows.iter().enumerate() {
                        let (rect, response) =
                            ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());
                        // Enter takes the first, once something was typed.
                        let first = n == 0 && !low.is_empty();
                        if response.hovered() || first {
                            let fill = if first { t.selected } else { t.hover };
                            ui.painter().rect_filled(rect, CornerRadius::same(space::ROUND), fill);
                        }
                        let font = theme::regular(size::BODY);
                        let at = pos2(rect.left() + 10.0, rect.center().y);
                        ui.painter().text(at, Align2::LEFT_CENTER, name, font.clone(), t.text);
                        let at = pos2(rect.right() - 10.0, rect.center().y);
                        ui.painter().text(at, Align2::RIGHT_CENTER, code, font, t.text_faint);
                        if response.clicked() || (first && enter) {
                            chosen = Some((*code).to_string());
                        }
                    }
                    if rows.is_empty() {
                        ui.add_space(space::M);
                        let text = "No other language has this name. A code such as pt-BR works for any.";
                        ui.label(RichText::new(text).color(t.text_faint));
                    }
                });
        });
        if let Some(code) = chosen {
            let folder = if book.folder.is_empty() && book.tables.is_empty() {
                "lang"
            } else {
                &book.folder
            };
            texts::add_language(editor, folder, &code);
            self.language = None;
        } else if closed {
            self.language = None;
        }
    }

    /// What a table changes, before it does.
    fn changes(&mut self, ctx: &egui::Context, editor: &mut Editor, book: &Book) {
        let Some((name, incoming)) = &self.incoming else { return };
        let t = theme::of(ctx);
        let mut answer = None;
        let closed = widgets::modal(ctx, "texts from a table", 720.0, |ui| {
            let count = incoming.sets.len();
            let title = match count {
                0 => format!("Nothing changes with {name}"),
                1 => format!("One text changes with {name}"),
                _ => format!("{count} texts change with {name}"),
            };
            ui.label(RichText::new(title).font(theme::medium(size::TITLE)));
            let new = incoming
                .sets
                .iter()
                .filter(|(at, key, _)| book.tables[*at].text(key).is_none())
                .count();
            let keys = incoming
                .sets
                .iter()
                .filter(|(at, key, _)| *at == 0 && book.row(key).is_none())
                .count();
            let mut facts = Vec::new();
            if new > 0 {
                facts.push(format!("{new} new"));
            }
            if count > new {
                facts.push(format!("{} say something else now", count - new));
            }
            if keys > 0 {
                facts.push(format!("{keys} with a key that isn't here yet"));
            }
            ui.label(RichText::new(facts.join("  ·  ")).color(t.text_dim));
            for column in &incoming.strange {
                warning(
                    ui,
                    &format!("The column \"{column}\" is no language of the project and is left out"),
                );
            }
            for wrong in incoming.wrong.iter().take(4) {
                warning(ui, wrong);
            }
            if incoming.wrong.len() > 4 {
                warning(ui, &format!("{} more lines like that", incoming.wrong.len() - 4));
            }
            ui.add_space(space::M);
            let area = ScrollArea::vertical()
                .max_height(340.0)
                .min_scrolled_height((count as f32 * 24.0).min(340.0));
            egui::Frame::new()
                .fill(t.field)
                .corner_radius(CornerRadius::same(space::ROUND))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    area.show_rows(ui, 24.0, count, |ui, rows| {
                        ui.set_width(ui.available_width());
                        for (at, key, text) in &incoming.sets[rows] {
                            change(ui, book, *at, key, text.as_ref());
                        }
                    });
                });
            ui.add_space(space::L);
            ui.horizontal(|ui| {
                if count > 0
                    && widgets::main_button(ui, "", &format!("Change {count} Texts").replace("1 Texts", "1 Text"))
                        .clicked()
                {
                    answer = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    answer = Some(false);
                }
            });
        });
        if answer == Some(true)
            && let Some((name, incoming)) = self.incoming.take()
        {
            let label = format!("{} texts from {name}", incoming.sets.len());
            texts::set(editor, book, &incoming.sets, label.clone());
            editor.toast_with(Weight::Info, label, Some(("Undo", "files.undo")));
        } else if closed || answer.is_some() {
            self.incoming = None;
        }
    }

    /// Lines of code aren't changed by themselves: they are shown before.
    fn renames(&mut self, ctx: &egui::Context, editor: &mut Editor, book: &Book) {
        let Some((old, new, code)) = &self.rename else { return };
        let mut answer = None;
        let closed = widgets::modal(ctx, "another key", 600.0, |ui| {
            ui.label(RichText::new(format!("Rename {old} to {new}?")).font(theme::medium(size::TITLE)));
            ui.add_space(space::S);
            let text = "The languages, levels, prefabs and menus follow. The code doesn't: these lines have to be changed by hand.";
            ui.label(text);
            ui.add_space(space::M);
            rearrange::list_code(ui, editor, code);
            ui.add_space(space::L);
            ui.horizontal(|ui| {
                if widgets::main_button(ui, "", "Rename").clicked() {
                    answer = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    answer = Some(false);
                }
            });
        });
        if answer == Some(true) {
            texts::rename(editor, book, old, new);
        }
        if closed || answer.is_some() {
            self.rename = None;
        }
    }
}

fn warning(ui: &mut Ui, text: &str) {
    let t = theme(ui);
    ui.horizontal(|ui| {
        ui.label(widgets::icon(icons::WARNING).color(t.warn));
        ui.add(Label::new(RichText::new(text).size(size::SMALL).color(t.text)).wrap());
    });
}

/// One line of the list: the key, the language, what was there and what
/// comes.
fn change(ui: &mut Ui, book: &Book, at: usize, key: &str, text: Option<&texts::Text>) {
    let t = theme(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::hover());
    let table = &book.tables[at];
    let old = table.text(key).map(|t| t.line().into_owned()).unwrap_or_default();
    let new = text.map(|t| t.line().into_owned()).unwrap_or_default();
    let (y, wide) = (rect.center().y, rect.width() - 20.0);
    let mut x = rect.left() + 10.0;
    let mut put = |text: &str, share: f32, color: Color32| {
        let mut job = egui::text::LayoutJob::simple_singleline(
            texts::in_order(text).into_owned(),
            theme::regular(size::SMALL),
            color,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(wide * share - 10.0);
        let galley = ui.ctx().fonts_mut(|fonts| fonts.layout_job(job));
        ui.painter().galley(pos2(x, y - galley.size().y / 2.0), galley, color);
        x += wide * share;
    };
    put(key, 0.26, t.text_dim);
    put(&table.code, 0.08, t.text_faint);
    put(if old.is_empty() { "—" } else { &old }, 0.31, t.text_faint);
    put(icons::ARROW_RIGHT, 0.04, t.text_faint);
    put(&new, 0.31, t.text);
    response.on_hover_text(if old.is_empty() {
        new.clone()
    } else {
        format!("{old}\n→\n{new}")
    });
}

/// `de`, `pt-BR`, `zh-Hans`.
fn is_code(text: &str) -> bool {
    let mut parts = text.split('-');
    let language = parts.next().unwrap_or("");
    (2..=3).contains(&language.len())
        && language.chars().all(|c| c.is_ascii_lowercase())
        && parts.all(|part| (2..=8).contains(&part.len()) && part.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// The text of a table: spreadsheets write UTF-8, and UTF-16 when it is
/// called "Unicode text".
fn decoded(bytes: &[u8]) -> String {
    let wide = |of: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..].chunks_exact(2).map(|b| of([b[0], b[1]])).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}
