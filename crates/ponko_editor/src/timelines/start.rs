//! What the panel shows while no timeline is open: those of the selected
//! entity, and a new one.

use eframe::egui::{self, Align, Key, Layout, RichText, TextEdit, Ui, Vec2};
use serde_json::json;

use super::parts::Who;
use super::{entries, entry, file, give, open};
use crate::document::{Entity, Id};
use crate::editor::Editor;
use crate::log::Level as Weight;
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

/// When a timeline plays by itself: as files say it, and as people do.
pub const WHEN: [(&str, &str); 6] = [
    ("asked", "When the game says so"),
    ("start", "As soon as it is there"),
    ("touched", "Each time it is touched"),
    ("while_touched", "While it is touched, and back"),
    ("used", "Each time it is used"),
    ("used_in_turn", "When it is used, and back the next time"),
];

pub fn say_when(when: &str) -> &'static str {
    WHEN.iter()
        .find(|(word, _)| *word == when)
        .map_or(WHEN[0].1, |(_, says)| says)
}

/// The name that is typed for a new one.
#[derive(Default)]
pub struct Start {
    /// Whose it is, and the name.
    name: Option<(Option<Id>, String)>,
    when: Option<&'static str>,
}

impl Start {
    pub fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let t = theme(ui);
        let Some(level) = editor.level() else {
            widgets::empty(
                ui,
                icons::FILM_STRIP,
                "No level open",
                "Animations move what is in a level.",
                |_| {},
            );
            return;
        };
        let id = level.selection.primary();
        let has = id.map(|id| entries(&level.doc, &Who::Own(id))).unwrap_or_default();
        let label = id.map(|id| level.doc.label(id));
        if self.name.as_ref().is_none_or(|(of, _)| *of != id) {
            let usual = if id.is_some() { "open" } else { "intro" };
            let taken = |name: &str| has.iter().any(|one| one["name"] == name);
            let free = ["move", "idle", "close"].into_iter().find(|name| !taken(name));
            let usual = if taken(usual) { free.unwrap_or("move") } else { usual };
            self.name = Some((id, usual.to_string()));
            self.when = None;
        }
        let title = match &label {
            Some(label) => format!("Animate {label}"),
            None => "Make a cutscene".to_string(),
        };
        let text = if id.is_some() {
            "Move it, turn it or change any value of it at a time you choose. Everything below it can move too, \
             with sounds, captions and events."
        } else {
            "Something of its own in the level that moves the others, the camera and the captions. Select something \
             first to animate that."
        };
        widgets::empty(ui, icons::FILM_STRIP, &title, text, |ui| {
            for one in &has {
                let (name, file) = (one["name"].as_str().unwrap_or(""), one["file"].as_str().unwrap_or(""));
                if !file.is_empty()
                    && widgets::button(ui, icons::FILM_STRIP, if name.is_empty() { file } else { name })
                        .on_hover_text(file)
                        .clicked()
                {
                    open(editor, file);
                }
            }
            let Some((_, name)) = &mut self.name else { return };
            let mut go = false;
            let row = Vec2::new(400.0_f32.min(ui.available_width()), space::ROW + 4.0);
            ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
                let edit = ui.add(TextEdit::singleline(name).desired_width(110.0).hint_text("Name"));
                go |= edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let mut when = self.when.unwrap_or(if id.is_some() { "asked" } else { "start" });
                egui::ComboBox::from_id_salt("when it plays")
                    .width(150.0)
                    .selected_text(say_when(when))
                    .show_ui(ui, |ui| {
                        for (word, says) in WHEN {
                            if ui.selectable_label(when == word, says).clicked() {
                                when = word;
                            }
                        }
                    });
                self.when = Some(when);
                let words = if id.is_some() { "New Animation" } else { "New Cutscene" };
                go |= widgets::main_button(ui, icons::PLUS, words).clicked();
            });
            if go && !name.trim().is_empty() {
                let (name, when) = (name.trim().to_string(), self.when.unwrap_or("asked"));
                self.name = None;
                if let Err(why) = make(editor, id, &name, when) {
                    editor.toast(Weight::Error, why);
                }
            }
            if id.is_none() {
                ui.label(
                    RichText::new("or select something to animate")
                        .size(size::SMALL)
                        .color(t.text_faint),
                );
            }
        });
    }
}

/// Letters, numbers and lines: what a file can be called.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// Makes a timeline called `name` for `id`, or for an entity of its own, and
/// opens it to be recorded.
///
/// # Errors
/// Says why its file can't be written.
pub fn make(editor: &mut Editor, id: Option<Id>, name: &str, when: &str) -> Result<(), String> {
    let level = editor.level().ok_or("No level is open")?;
    let of = id.map(|id| slug(&level.doc.label(id))).filter(|of| !of.is_empty());
    let stem = of.map_or_else(|| slug(name), |of| format!("{of}-{}", slug(name)));
    let stem = if stem.is_empty() { "animation".to_string() } else { stem };
    let project = editor.project.as_mut().ok_or("No project is open")?;
    let path = project.free_name("animations", &stem, ".json");
    let seconds = if id.is_some() { 1.0 } else { 5.0 };
    let text = crate::json::write(&file::new(seconds));
    crate::settings::write_file(&project.file(&path), &text)
        .map_err(|why| format!("{path} can't be written: {why}"))?;
    project.rescan();
    let id = if let Some(id) = id {
        give(editor, id, name, &path, when);
        id
    } else {
        super::lift(editor);
        let level = editor.level_mut().ok_or("No level is open")?;
        let title = crate::document::words(name);
        let entity = json!({ "EntityName": title, "Timelines": [entry(name, &path, when)] });
        let id = level
            .doc
            .edit(format!("Add {title}"), |tx| tx.spawn(Entity::new(entity)));
        level.selection.set([id]);
        id
    };
    open(editor, &path);
    let level = editor.level().map(|level| level.name.clone()).unwrap_or_default();
    if let Some(open) = &mut editor.timelines.open {
        open.level = level;
        open.selected = Some(id);
        open.root = Some(Who::Own(id));
        open.recording = true;
    }
    Ok(())
}

/// A name in the middle of a line, as headers have it.
pub fn heading(text: &str, ui: &Ui) -> RichText {
    RichText::new(text)
        .font(theme::medium(size::BODY))
        .color(theme(ui).text)
}
