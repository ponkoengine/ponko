//! The Uses panel: everything that names one file, with a jump to each
//! place.

use std::collections::HashSet;

use eframe::egui::{Align2, CornerRadius, RichText, ScrollArea, Sense, Ui, Vec2};
use serde_json::Value;

use super::{Panel, PanelDef, Place};
use crate::document::{Entity, Id};
use crate::editor::{Editor, Request};
use crate::moving::{self, Line, place};
use crate::project::AssetKind;
use crate::rearrange::{self, title};
use crate::references::Step;
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

inventory::submit! {
    PanelDef {
        id: "uses",
        title: "Uses",
        icon: icons::LINK,
        place: Place::Bottom,
        order: 30,
        open_by_default: false,
        make: || Box::new(Uses::default()),
    }
}

/// A row of the list.
enum Row {
    /// A file with so many places in it.
    File(String, AssetKind, usize),
    /// A place in the file above.
    Place {
        file: String,
        /// The entity it is on, in a level.
        entity: Option<Id>,
        /// "Crab", and "Sprite: texture".
        name: String,
        field: String,
        times: usize,
    },
    Code(Line),
}

#[derive(Default)]
struct Uses {
    rows: Vec<Row>,
    places: usize,
    /// What the rows were made from.
    made_from: Option<(String, u64, Vec<u64>)>,
}

impl Uses {
    fn look(&mut self, editor: &Editor) {
        let (Some(of), Some(project)) = (editor.files.uses_of.clone(), &editor.project) else {
            self.rows.clear();
            self.made_from = None;
            return;
        };
        let levels = editor.levels().map(|l| l.doc.revision()).collect();
        let now = Some((of.clone(), project.revision, levels));
        // Not in the middle of a drag, which changes a level all the time.
        if self.made_from == now || self.made_from.is_some() && editor.ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        self.made_from = now;
        self.rows.clear();
        self.places = 0;
        let unsaved = rearrange::unsaved(editor);
        let mut names = HashSet::from([of.clone()]);
        if project.asset(&of).is_some_and(|a| a.folder) {
            names.extend(crate::files::with_contents(project, &[of]));
        }
        let (changes, code) = moving::uses(project, &editor.catalog, &unsaved, &names);
        for change in changes {
            let name = change.file.strip_prefix("assets/").unwrap_or(&change.file).to_string();
            let text = unsaved.get(&name).cloned();
            let text = text.or_else(|| std::fs::read_to_string(project.file(&name)).ok());
            let holds_entities = matches!(change.kind, AssetKind::Level | AssetKind::Prefab);
            let json = text
                .filter(|_| holds_entities)
                .and_then(|t| serde_json::from_str::<Value>(&t).ok());
            self.places += change.found.len();
            self.rows.push(Row::File(name.clone(), change.kind, change.found.len()));
            let mut last: Option<(Option<Id>, String)> = None;
            for found in &change.found {
                let (entity, label) = match (&json, found.way.as_slice()) {
                    (Some(json), [Step::Key(key), Step::At(at), ..]) if key == "entities" => {
                        entity(&json["entities"][*at])
                    }
                    _ => (None, String::new()),
                };
                let field = place(found);
                if let Some(Row::Place { times, .. }) = self.rows.last_mut()
                    && last == Some((entity, field.clone()))
                {
                    *times += 1;
                    continue;
                }
                last = Some((entity, field.clone()));
                self.rows.push(Row::Place {
                    file: name.clone(),
                    entity,
                    name: label,
                    field,
                    times: 1,
                });
            }
        }
        self.places += code.len();
        let mut file = String::new();
        for line in &code {
            if line.file != file {
                file.clone_from(&line.file);
                let times = code.iter().filter(|l| l.file == file).count();
                self.rows.push(Row::File(file.clone(), AssetKind::Code, times));
            }
            self.rows.push(Row::Code(line.clone()));
        }
    }
}

/// The id of an entity in a file, and what to call it.
fn entity(value: &Value) -> (Option<Id>, String) {
    let id = value["entity"].as_u64();
    let mut entity = Entity::new(value["components"].clone());
    if let Some(prefab) = value.get("prefab") {
        entity.extra.insert("prefab".into(), prefab.clone());
    }
    (id, entity.label())
}

impl Panel for Uses {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        self.look(editor);
        let t = theme(ui);
        let Some(of) = editor.files.uses_of.clone() else {
            let text = "Right click a file and choose Find Uses to see everything that names it.";
            widgets::empty(ui, icons::LINK, "What uses a file?", text, |_| {});
            return;
        };
        widgets::toolbar(ui, |ui| {
            let kind = editor.project.as_ref().map_or(AssetKind::Other, |p| p.kind(&of));
            ui.label(widgets::icon(kind.icon()).color(t.text_dim));
            ui.label(RichText::new(title(&of)).font(theme::medium(size::BODY)))
                .on_hover_text(&of);
            let files = self.rows.iter().filter(|r| matches!(r, Row::File(..))).count();
            let many = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
            let words = format!("{} in {}", many(self.places, "place"), many(files, "file"));
            ui.label(RichText::new(words).size(size::SMALL).color(t.text_dim));
        });
        if self.rows.is_empty() {
            let text = "No level, prefab, map, material or line of code names it.";
            widgets::empty(
                ui,
                icons::CHECK_CIRCLE,
                &format!("Nothing uses {}", title(&of)),
                text,
                |_| {},
            );
            return;
        }
        let mut go = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        let area = ScrollArea::vertical().auto_shrink(false);
        area.show_rows(ui, space::ROW, self.rows.len(), |ui, shown| {
            for (i, row) in self.rows.iter().enumerate().take(shown.end).skip(shown.start) {
                let (rect, response) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), space::ROW), Sense::click());
                if response.hovered() {
                    ui.painter().rect_filled(
                        rect.shrink2(Vec2::new(4.0, 0.0)),
                        CornerRadius::same(space::ROUND),
                        t.hover,
                    );
                }
                let y = rect.center().y;
                let text = |x: f32, text: &str, color, font| {
                    let at = eframe::egui::pos2(x, y);
                    ui.painter().text(at, Align2::LEFT_CENTER, text, font, color).right()
                };
                let (body, small) = (theme::regular(size::BODY), theme::regular(size::SMALL));
                match row {
                    Row::File(name, kind, count) => {
                        text(rect.left() + 12.0, kind.icon(), t.text_dim, theme::regular(size::ICON));
                        let end = text(rect.left() + 34.0, name, t.text, theme::medium(size::BODY));
                        text(end + 8.0, &count.to_string(), t.text_faint, small);
                    }
                    Row::Place { name, field, times, .. } => {
                        let mut x = rect.left() + 34.0;
                        if !name.is_empty() {
                            x = text(x, name, t.text, body.clone()) + 10.0;
                        }
                        x = text(x, field, t.text_dim, body);
                        if *times > 1 {
                            text(x + 8.0, &format!("{times} times"), t.text_faint, small);
                        }
                    }
                    Row::Code(line) => {
                        let mono = theme::mono(size::SMALL + 0.5);
                        text(rect.left() + 34.0, &line.line.to_string(), t.accent, mono.clone());
                        text(rect.left() + 74.0, &line.text, t.text_dim, mono);
                    }
                }
                if response.clicked() {
                    go = Some(i);
                }
            }
        });
        match go.and_then(|i| self.rows.get(i)) {
            Some(Row::File(name, AssetKind::Code, _)) => {
                rearrange::open_code(
                    editor,
                    &Line {
                        file: name.clone(),
                        line: 1,
                        text: String::new(),
                    },
                );
            }
            Some(Row::File(name, ..)) => editor.request(Request::Open(name.clone())),
            Some(Row::Place { file, entity, .. }) => editor.request(Request::Show(file.clone(), *entity)),
            Some(Row::Code(line)) => rearrange::open_code(editor, &line.clone()),
            None => {}
        }
    }
}
