//! The languages of the game: each a file with its texts.

use eframe::egui::{Key, RichText, TextEdit, Ui};
use serde_json::{Value, json};

use super::{Change, On, beside, put};
use crate::editor::{Editor, Request};
use crate::fields::pick::{self, List};
use crate::log::Level as Weight;
use crate::panels::sections::hint;
use crate::theme::{size, theme};
use crate::{icons, json, settings, widgets};

/// Common ones by code, with the name their speakers have for them.
const COMMON: [(&str, &str); 32] = [
    ("en", "English"),
    ("de", "Deutsch"),
    ("fr", "Français"),
    ("es", "Español"),
    ("it", "Italiano"),
    ("pt", "Português"),
    ("pt-BR", "Português (Brasil)"),
    ("nl", "Nederlands"),
    ("pl", "Polski"),
    ("cs", "Čeština"),
    ("sk", "Slovenčina"),
    ("hr", "Hrvatski"),
    ("sr", "Srpski"),
    ("sl", "Slovenščina"),
    ("hu", "Magyar"),
    ("ro", "Română"),
    ("sv", "Svenska"),
    ("da", "Dansk"),
    ("nb", "Norsk"),
    ("fi", "Suomi"),
    ("el", "Ελληνικά"),
    ("bg", "Български"),
    ("uk", "Українська"),
    ("ru", "Русский"),
    ("tr", "Türkçe"),
    ("ar", "العربية"),
    ("he", "עברית"),
    ("id", "Bahasa Indonesia"),
    ("vi", "Tiếng Việt"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("zh-CN", "简体中文"),
];

/// Names that the editor's own font can show.
fn shown(code: &str) -> &str {
    let english = [
        ("ar", "Arabic"),
        ("he", "Hebrew"),
        ("ja", "Japanese"),
        ("ko", "Korean"),
        ("zh-CN", "Chinese, simplified"),
    ];
    let own = || COMMON.iter().find(|(c, _)| *c == code).map(|(_, name)| *name);
    let there = english.iter().find(|(c, _)| *c == code).map(|(_, name)| *name);
    there.or_else(own).unwrap_or("")
}

fn file_of(code: &str) -> String {
    format!("lang/{code}.json")
}

/// Whether `code` can be the name of a language and of its file.
fn is_code(code: &str) -> bool {
    let part = |part: &str| (1..=8).contains(&part.len()) && part.chars().all(|c| c.is_ascii_alphanumeric());
    code.split('-').all(part) && code.starts_with(|c: char| c.is_ascii_alphabetic())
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
                        if there {
                            if widgets::icon_button(ui, icons::FOLDER_OPEN, false, "Show its texts in Files").clicked()
                            {
                                on.editor.show_in_files = Some(file.clone());
                                on.editor.request(Request::Panel("files"));
                            }
                        } else if widgets::small_button(ui, "Make its file")
                            .on_hover_text(format!("assets/{file} isn't there"))
                            .clicked()
                        {
                            make(on.editor, code, codes.first());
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
                .is_some_and(|p| p.asset(&file_of(&code)).is_none())
            {
                make(on.editor, &code, codes.first());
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
    let left: Vec<&(&str, &str)> = COMMON
        .iter()
        .filter(|(code, _)| !codes.iter().any(|c| c == code))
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
            return Some(code).filter(|code| entered && is_code(code) && !codes.contains(code));
        }
        return None;
    }
    let button = widgets::button(ui, icons::PLUS, "Add a Language");
    let list = List {
        count: left.len() + 1,
        now: None,
        name: &|i| match left.get(i) {
            Some((code, _)) => shown(code).to_string(),
            None => "Another…".into(),
        },
        about: &|i| left.get(i).map_or(String::new(), |(code, _)| (*code).to_string()),
        icon: None,
    };
    let picked = pick::list(ui, &button, list)?;
    if let Some((code, _)) = left.get(picked) {
        return Some((*code).to_string());
    }
    ui.data_mut(|d| d.insert_temp(typed, String::new()));
    None
}

/// The texts of a new language: those of the first one, to be translated.
fn texts(code: &str, first: Option<&Value>) -> Value {
    let name = COMMON.iter().find(|(c, _)| *c == code).map_or(code, |(_, name)| *name);
    let strings = first.map_or_else(|| json!({}), |first| first["strings"].clone());
    let strings = if strings.is_object() { strings } else { json!({}) };
    json!({ "language": code, "name": name, "strings": strings })
}

fn make(editor: &mut Editor, code: &str, first: Option<&String>) {
    let Some(project) = &mut editor.project else { return };
    let read = |code: &String| std::fs::read_to_string(project.file(&file_of(code))).ok();
    let first = first.filter(|first| *first != code).and_then(read);
    let first: Option<Value> = first.and_then(|text| serde_json::from_str(&text).ok());
    let file = file_of(code);
    let path = project.file(&file);
    let made = path.parent().map_or(Ok(()), std::fs::create_dir_all);
    match made.and_then(|()| settings::write_file(&path, &json::write(&texts(code, first.as_ref())))) {
        Ok(()) => {
            project.rescan();
            let how = if first.is_some() {
                ", with the texts of the first to translate"
            } else {
                ""
            };
            editor.toast(Weight::Info, format!("Made assets/{file}{how}"));
        }
        Err(error) => editor.toast(Weight::Error, format!("assets/{file} can't be written: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_language_has_the_texts_of_the_first() {
        let first = texts("en", None);
        assert_eq!(first, json!({ "language": "en", "name": "English", "strings": {} }));
        let with = json!({ "strings": { "play": "Play" } });
        let new = texts("de", Some(&with));
        assert_eq!(new["strings"]["play"], "Play");
        ponko::locale::StringTable::from_json(&new.to_string()).unwrap();
    }

    #[test]
    fn a_code_can_be_a_file() {
        assert!(is_code("de") && is_code("pt-BR") && is_code("zh-Hant-TW"));
        assert!(!is_code("") && !is_code("../de") && !is_code("de/x") && !is_code("8") && !is_code("d e"));
    }
}
