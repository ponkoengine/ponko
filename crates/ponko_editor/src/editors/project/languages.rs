//! The languages of the game: each a file with its texts.

use eframe::egui::{Key, RichText, TextEdit, Ui};
use serde_json::json;

use super::{Change, On, beside, put};
use crate::editor::{Editor, Request};
use crate::fields::pick::{self, List};
use crate::panels::sections::hint;
use crate::texts::{names, new_file};
use crate::theme::{size, theme};
use crate::{icons, rearrange, widgets};

fn shown(code: &str) -> &str {
    names::english(code).unwrap_or("")
}

/// The one that has all languages, where the project has it.
const TABLE: &str = "lang/texts.csv";

fn file_of(code: &str) -> String {
    format!("lang/{code}.json")
}

pub fn ui(ui: &mut Ui, on: &mut On) -> Option<Change> {
    let t = theme(ui);
    let codes: Vec<String> = serde_json::from_value(on.values.said["languages"].clone()).unwrap_or_default();
    let mut new = codes.clone();
    let mut label = String::new();
    let help = "Each is a file in the folder lang, with the game's texts by their keys";
    beside(ui, "Languages", !codes.is_empty(), help, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        for (i, code) in codes.iter().enumerate() {
            ui.push_id(code, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(24.0);
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.add_sized([44.0, 20.0], |ui: &mut Ui| {
                        ui.label(RichText::new(code).color(t.text_dim))
                    });
                    ui.label(shown(code));
                    if i == 0 {
                        ui.label(RichText::new("starts in this").size(size::SMALL).color(t.text_faint));
                    }
                    let file = file_of(code);
                    let there = on.editor.project.as_ref().is_some_and(|p| p.asset(&file).is_some());
                    let table = on.editor.project.as_ref().is_some_and(|p| p.asset(TABLE).is_some());
                    ui.with_layout(eframe::egui::Layout::right_to_left(eframe::egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        if widgets::icon_button(ui, icons::X, false, "Take it out of the list; its file stays")
                            .clicked()
                        {
                            new.remove(i);
                            label = format!("Remove Language {code}");
                        }
                        let up = "Move it up: the game starts in the first";
                        if i > 0 && widgets::icon_button(ui, icons::ARROW_UP, false, up).clicked() {
                            new.swap(i, i - 1);
                            label = format!("Move Language {code}");
                        }
                        if table {
                            let tip = "All languages are in one table: a column for each";
                            if widgets::icon_button(ui, icons::TABLE, false, tip).clicked() {
                                on.editor.request(Request::Open(TABLE.into()));
                            }
                        } else if there {
                            let tip = "Translate: all texts and languages side by side";
                            if widgets::icon_button(ui, icons::TRANSLATE, false, tip).clicked() {
                                on.editor.texts.choose("lang".into());
                                on.editor.request(Request::Panel("texts"));
                            }
                        } else if widgets::small_button(ui, "Make its file")
                            .on_hover_text(format!("assets/{file} isn't there"))
                            .clicked()
                        {
                            make(on.editor, code);
                        }
                    });
                });
            });
        }
        if let Some(code) = add(ui, &codes) {
            if on
                .editor
                .project
                .as_ref()
                .is_some_and(|p| p.asset(&file_of(&code)).is_none() && p.asset(TABLE).is_none())
            {
                make(on.editor, &code);
            }
            label = format!("Add Language {code}");
            new.push(code);
        }
    });
    if codes.is_empty() {
        hint(
            ui,
            "A game with languages has its texts in files, one for each, and the code asks for them by a key.",
        );
    }
    let mut said = on.values.said.clone();
    put(&mut said, "languages", (!new.is_empty()).then(|| json!(new)));
    (new != codes).then(|| Change::new(label, said))
}

/// The list of languages to add one, or a code that isn't in it.
fn add(ui: &mut Ui, codes: &[String]) -> Option<String> {
    let left: Vec<&(&str, &str, &str)> = names::ALL
        .iter()
        .filter(|(code, ..)| !codes.iter().any(|c| c == code))
        .collect();
    let typed = ui.scope_id().with("language");
    if let Some(mut text) = ui.data(|d| d.get_temp::<String>(typed)) {
        let edit = TextEdit::singleline(&mut text)
            .hint_text("Its code, such as eo or es-MX")
            .desired_width(ui.available_width());
        let edit = ui.add(edit);
        if !edit.has_focus() && !edit.lost_focus() {
            edit.request_focus();
        }
        let code = text.trim().to_string();
        ui.data_mut(|d| d.insert_temp(typed, text));
        if edit.lost_focus() {
            ui.data_mut(|d| d.remove::<String>(typed));
            let entered = ui.input(|i| i.key_pressed(Key::Enter));
            return Some(code).filter(|code| entered && names::is_code(code) && !codes.contains(code));
        }
        return None;
    }
    let button = widgets::button(ui, icons::PLUS, "Add a Language");
    let list = List {
        count: left.len() + 1,
        now: None,
        name: &|i| match left.get(i) {
            Some((.., english)) => (*english).to_string(),
            None => "Another…".into(),
        },
        about: &|i| left.get(i).map_or(String::new(), |(code, ..)| (*code).to_string()),
        icon: None,
    };
    let picked = pick::list(ui, &button, list)?;
    if let Some((code, ..)) = left.get(picked) {
        return Some((*code).to_string());
    }
    ui.data_mut(|d| d.insert_temp(typed, String::new()));
    None
}

fn make(editor: &mut Editor, code: &str) {
    let file = file_of(code);
    let label = format!("Made assets/{file}");
    rearrange::write_files(editor, vec![(file, Some(new_file(code).into_bytes()))], label);
}
