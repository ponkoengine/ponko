//! The form for a new component of the game, and what Create does: write the
//! code (`new_code.rs`), give the component to the selected entities, and
//! open the code where it wants to be written on.

use std::path::Path;

use eframe::egui::{self, DragValue, Key, Modifiers, RichText, TextEdit, Ui, Vec2};
use serde_json::{Value, json};

use crate::document::Id;
use crate::editor::Editor;
use crate::log::Level as Weight;
use crate::new_code::{self, Draft, Field, Kind};
use crate::problems::Place;
use crate::theme::{self, size, space, theme};
use crate::{code, components, icons, manifest, settings, widgets};

/// The form while it is open.
pub struct Form {
    draft: Draft,
    /// Who gets it.
    to: Vec<Id>,
    /// For which name and system `plan` is.
    planned: Option<(String, bool)>,
    plan: Plan,
    /// The name has yet to get the keys.
    fresh: bool,
}

/// Where the lines go, and what is in the way.
#[derive(Default)]
struct Plan {
    /// The file that gets the lines and all that is in it then; `None` if
    /// the project isn't laid out like the templates.
    root: Option<(&'static str, String)>,
    wrong: Option<String>,
}

impl Form {
    pub fn new(editor: &Editor, name: &str, to: Option<Vec<Id>>) -> Self {
        let selected = || editor.level().map(|l| l.selection.ids().to_vec());
        let to = to.or_else(selected).unwrap_or_default();
        let level = editor.level();
        let has = |name: &str| level.is_some_and(|l| to.iter().any(|&id| components::has(&l.doc, id, name)));
        let solid = has("Transform3D") || (!has("Transform2D") && editor.project.as_ref().is_some_and(|p| p.solid));
        Self {
            draft: Draft {
                name: name.trim().to_string(),
                fields: Vec::new(),
                system: true,
                solid,
            },
            to,
            planned: None,
            plan: Plan::default(),
            fresh: true,
        }
    }

    fn plan(&mut self, editor: &Editor) {
        let now = (new_code::type_name(&self.draft.name), self.draft.system);
        if self.planned.as_ref() == Some(&now) {
            return;
        }
        let Some(root) = editor.project.as_ref().map(|p| p.root.as_path()) else {
            return;
        };
        let known = editor.catalog.get(&now.0);
        let file = self.draft.file();
        let wrong = match known {
            _ if now.0.is_empty() => None,
            Some(c) if c.from_game => Some(format!("The game has a `{}` already", now.0)),
            Some(_) => Some(format!("The engine has a `{}` already", now.0)),
            None if root.join(&file).exists() || root.join(file.replace(".rs", "/mod.rs")).exists() => {
                Some(format!("There is a {file} already"))
            }
            None => code::find(&root.join("src"), &now.0).map(|_| format!("The game has a `{}` already", now.0)),
        };
        self.plan = Plan {
            root: place_for(root, &self.draft),
            wrong: self.draft.wrong_name().or(wrong),
        };
        self.planned = Some(now);
    }
}

/// The crate root that builds the game, with the lines of `draft` in it.
fn place_for(root: &Path, draft: &Draft) -> Option<(&'static str, String)> {
    ["src/lib.rs", "src/main.rs"].into_iter().find_map(|name| {
        let text = std::fs::read_to_string(root.join(name)).ok()?;
        // Also without a system the module belongs to where the game is.
        manifest::with_game_call(&text, "", &[])?;
        Some((name, draft.added_to(&text)?))
    })
}

impl Editor {
    /// Writes the code of a new component and gives it to `form.to`.
    fn create_component(&mut self, form: &Form) -> Result<(), String> {
        let root = self.project.as_ref().ok_or("No project is open")?.root.clone();
        let draft = &form.draft;
        let (text, line) = draft.code();
        let file = root.join(draft.file());
        settings::write_file(&file, &text).map_err(|e| format!("{}: {e}", draft.file()))?;
        if let Some((name, new)) = &form.plan.root
            && let Err(why) = settings::write_file(&root.join(name), new)
        {
            let _ = std::fs::remove_file(&file);
            return Err(format!("{name}: {why}"));
        }
        let name = new_code::type_name(&draft.name);
        if let Some(level) = self.level_mut()
            && !form.to.is_empty()
        {
            level.doc.edit(format!("Add {name}"), |tx| {
                for &id in &form.to {
                    tx.set(id, &name, draft.value());
                }
            });
        }
        if let Some(project) = &mut self.project {
            project.rescan();
        }
        self.log
            .say(Weight::Info, format!("Wrote {} for `{name}`", draft.file()));
        self.open_code(&Place { file, line, column: 13 });
        self.runner.build();
        Ok(())
    }
}

/// The form over the window, if it is open.
pub fn ui(ctx: &egui::Context, editor: &mut Editor) {
    let Some(mut form) = editor.new_component.take() else {
        return;
    };
    form.plan(editor);
    let ready = form.draft.is_ready() && form.plan.wrong.is_none();
    let enter = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter) || i.key_pressed(Key::Enter));
    let mut create = ready && enter;
    let mut cancel = false;
    let closed = widgets::modal(ctx, "new component", 460.0, |ui| {
        ui.label(RichText::new("New component").font(theme::medium(size::TITLE)));
        ui.add_space(space::S);
        name(ui, &mut form);
        ui.add_space(space::S);
        fields(ui, &mut form.draft);
        ui.add_space(space::S);
        ui.checkbox(
            &mut form.draft.system,
            "With a system that runs every tick for each one",
        );
        ui.add_space(space::S);
        what_happens(ui, &form);
        ui.add_space(space::M);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                create |= ui
                    .add_enabled_ui(ready, |ui| widgets::main_button(ui, "", "Create"))
                    .inner
                    .clicked();
                cancel = widgets::button(ui, icons::X, "Cancel").clicked();
            });
        });
    });
    if create {
        match editor.create_component(&form) {
            Ok(()) => return,
            Err(why) => editor.toast(Weight::Error, why),
        }
    } else if closed || cancel {
        return;
    }
    editor.new_component = Some(form);
}

const LABEL: f32 = 56.0;

fn label(ui: &mut Ui, text: &str) {
    let t = theme(ui);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(LABEL, space::ROW), egui::Sense::hover());
    let at = rect.left_center();
    let font = theme::regular(size::BODY);
    ui.painter().text(at, egui::Align2::LEFT_CENTER, text, font, t.text_dim);
}

fn wrong(ui: &mut Ui, text: &str) {
    let t = theme(ui);
    ui.horizontal(|ui| {
        ui.add_space(LABEL + space::S);
        ui.label(RichText::new(text).size(size::SMALL).color(t.error));
    });
}

fn name(ui: &mut Ui, form: &mut Form) {
    ui.horizontal(|ui| {
        label(ui, "Name");
        let edit = TextEdit::singleline(&mut form.draft.name)
            .hint_text("Patrol")
            .margin(egui::Margin::symmetric(8, 5))
            .desired_width(f32::INFINITY);
        let edit = ui.add(edit);
        if std::mem::take(&mut form.fresh) {
            edit.request_focus();
        }
    });
    if let Some(text) = &form.plan.wrong {
        wrong(ui, text);
    }
}

fn fields(ui: &mut Ui, draft: &mut Draft) {
    let mut gone = None;
    for i in 0..draft.fields.len() {
        let solid = draft.solid;
        ui.horizontal(|ui| {
            label(ui, if i == 0 { "Fields" } else { "" });
            let field = &mut draft.fields[i];
            let edit = TextEdit::singleline(&mut field.name)
                .hint_text("speed")
                .margin(egui::Margin::symmetric(8, 5))
                .desired_width(110.0);
            let id = ui.scope_id().with(("field", i));
            let edit = ui.add(edit.id(id));
            // One that was just added is to be named.
            if ui.data_mut(|d| d.remove_temp::<bool>(id)).is_some() {
                edit.request_focus();
            }
            let before = field.kind;
            egui::ComboBox::from_id_salt(("kind", i))
                .selected_text(field.kind.name())
                .width(110.0)
                .show_ui(ui, |ui| {
                    for kind in Kind::ALL {
                        ui.selectable_value(&mut field.kind, kind, kind.name());
                    }
                });
            if field.kind != before {
                field.value = field.kind.start(solid);
            }
            let bin = 26.0;
            ui.allocate_ui(
                Vec2::new(ui.available_width() - bin - space::S, space::ROW + 4.0),
                |ui| {
                    ui.horizontal_centered(|ui| value(ui, field.kind, &mut field.value));
                    ui.set_min_width(ui.available_width());
                },
            );
            if widgets::icon_button(ui, icons::TRASH, false, "Remove the field").clicked() {
                gone = Some(i);
            }
        });
        // An empty name is said by the button that can't be pressed.
        if !draft.fields[i].name.is_empty()
            && let Some(text) = draft.wrong_field(i)
        {
            wrong(ui, &text);
        }
    }
    if let Some(i) = gone {
        draft.fields.remove(i);
    }
    ui.horizontal(|ui| {
        label(ui, if draft.fields.is_empty() { "Fields" } else { "" });
        if widgets::button(ui, icons::PLUS, "Field").clicked() {
            let id = ui.scope_id().with(("field", draft.fields.len()));
            ui.data_mut(|d| d.insert_temp(id, true));
            draft.fields.push(Field {
                name: String::new(),
                kind: Kind::Number,
                value: Kind::Number.start(draft.solid),
            });
        }
    });
}

fn value(ui: &mut Ui, kind: Kind, value: &mut Value) {
    let number = |ui: &mut Ui, value: &mut Value, width: f32| {
        let mut now = value.as_f64().unwrap_or(0.0);
        let drag = DragValue::new(&mut now).speed(0.1).max_decimals(3);
        if ui.add_sized(Vec2::new(width, space::ROW), drag).changed() {
            *value = json!(now);
        }
    };
    let width = ui.available_width();
    match kind {
        Kind::Number => number(ui, value, width),
        Kind::Whole => {
            let mut now = value.as_i64().unwrap_or(0) as i32;
            if ui
                .add_sized(Vec2::new(width, space::ROW), DragValue::new(&mut now).speed(0.1))
                .changed()
            {
                *value = json!(now);
            }
        }
        Kind::Switch => {
            let mut now = value == &json!(true);
            if ui.checkbox(&mut now, "").changed() {
                *value = json!(now);
            }
        }
        Kind::Text => {
            let mut now = value.as_str().unwrap_or_default().to_string();
            let edit = TextEdit::singleline(&mut now).margin(egui::Margin::symmetric(8, 5));
            if ui.add(edit.desired_width(width)).changed() {
                *value = json!(now);
            }
        }
        Kind::Vector => {
            let all = value.as_array_mut().map_or(&mut [][..], Vec::as_mut_slice);
            ui.spacing_mut().item_spacing.x = space::XS;
            let each = (width - space::XS * all.len() as f32) / all.len().max(1) as f32;
            for part in all {
                number(ui, part, each);
            }
        }
        Kind::Color => {
            let part = |name: &str| value[name].as_f64().unwrap_or(1.0) as f32;
            let mut now = [part("r"), part("g"), part("b"), part("a")];
            if ui.color_edit_button_rgba_unmultiplied(&mut now).changed() {
                let [r, g, b, a] = now.map(|c| (f64::from(c) * 1000.0).round() / 1000.0);
                *value = json!({ "r": r, "g": g, "b": b, "a": a });
            }
        }
    }
}

/// Which files are written, or what to do by hand.
fn what_happens(ui: &mut Ui, form: &Form) {
    let t = theme(ui);
    let small = |text: String| RichText::new(text).size(size::SMALL).color(t.text_dim);
    if new_code::type_name(&form.draft.name).is_empty() {
        return;
    }
    let lines = form.draft.lines();
    let file = form.draft.file();
    if let Some((root, _)) = &form.plan.root {
        ui.label(small(format!(
            "Writes {file} and adds {} to {root}.",
            if lines.len() == 1 { "a line" } else { "two lines" }
        )));
        return;
    }
    ui.label(small(format!(
        "Writes {file}. This project isn't laid out like one from `ponko new`, so please add {} yourself: {}",
        if lines.len() == 1 { "this line" } else { "these lines" },
        if lines.len() == 1 {
            "in the file with the game."
        } else {
            "the first in the file with the game, the second where the game is put together."
        }
    )));
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            for line in &lines {
                ui.label(RichText::new(line).font(theme::mono(size::SMALL + 0.5)).color(t.text));
            }
        });
        if widgets::icon_button(ui, icons::COPY, false, "Copy the lines").clicked() {
            ui.ctx().copy_text(lines.join("\n"));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    fn editor(name: &str, lib: &str) -> Editor {
        let root = settings::folder().unwrap().join(name);
        let _ = std::fs::remove_dir_all(&root);
        let write = |file: &str, text: &str| settings::write_file(&root.join(file), text).unwrap();
        write("Cargo.toml", "[package]\nname = \"reef\"\n");
        write("src/lib.rs", lib);
        let mut level = crate::document::Document::new();
        level.edit("", |tx| {
            tx.spawn(crate::document::Entity::new(
                json!({ "EntityName": "Crab", "Transform2D": {} }),
            ))
        });
        write("assets/levels/main.json", &level.text());
        let mut editor = Editor::new(&egui::Context::default(), None, Settings::default());
        editor.builds_ahead = false;
        editor.opens_programs = false;
        editor.open_project(&root);
        editor.load_level("levels/main.json").unwrap();
        editor
    }

    fn form(editor: &Editor, name: &str) -> Form {
        let ids = editor.level().unwrap().doc.ids().to_vec();
        let mut form = Form::new(editor, name, Some(ids));
        form.draft.fields.push(Field {
            name: "speed".into(),
            kind: Kind::Number,
            value: json!(80.0),
        });
        form.plan(editor);
        form
    }

    #[test]
    fn a_new_component_is_code_and_on_the_entity_at_once() {
        let lib = "use ponko::prelude::*;\n\npub fn game() -> Game {\n    Game::new(\"a\", 1, 2).setup(setup)\n}\n";
        let mut editor = editor("new-component", lib);
        let form = form(&editor, "patrol");
        assert!(form.plan.wrong.is_none());
        editor.create_component(&form).unwrap();
        let root = editor.project.as_ref().unwrap().root.clone();
        let read = |file: &str| std::fs::read_to_string(root.join(file)).unwrap();
        assert!(read("src/patrol.rs").contains("pub struct Patrol {"));
        assert!(read("src/lib.rs").contains("pub mod patrol;") && read("src/lib.rs").contains("(patrol::patrol)"));
        let level = editor.level().unwrap();
        let id = level.doc.ids()[0];
        assert_eq!(level.doc.component(id, "Patrol"), Some(&json!({ "speed": 80.0 })));
        // The name is taken now, and so are the engine's.
        assert!(self::form(&editor, "Patrol").plan.wrong.is_some());
        assert!(self::form(&editor, "sprite").plan.wrong.is_some());
    }

    #[test]
    fn a_project_laid_out_differently_keeps_its_files() {
        let lib = "pub mod game;\n// Game::new(\n";
        let mut editor = editor("new-component-elsewhere", lib);
        let form = form(&editor, "patrol");
        assert!(form.plan.root.is_none() && form.plan.wrong.is_none());
        editor.create_component(&form).unwrap();
        let root = editor.project.as_ref().unwrap().root.clone();
        assert_eq!(std::fs::read_to_string(root.join("src/lib.rs")).unwrap(), lib);
    }
}
