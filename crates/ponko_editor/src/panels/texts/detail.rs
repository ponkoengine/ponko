//! Under the table: the text that is chosen, what is wrong with it and what
//! to do about that, where it is used, and what translators should know.

use eframe::egui::{
    self, Align, Color32, CornerRadius, Label, Layout, Margin, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui,
    UiBuilder, Vec2, pos2,
};
use serde_json::{Value, json};

use super::grid::{Act, font_menu, plain, said};
use crate::editor::Editor;
use crate::fields::{self, Env, Field};
use crate::texts::{Book, Note, Problem, State, in_order, uses::Place};
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

#[derive(Default)]
pub struct Detail {
    /// The note that is being typed: of which text, and as it is in the file.
    note: Option<(String, Note, Note)>,
}

/// Below this the notes go under the rest.
const NARROW: f32 = 400.0;

pub fn height(width: f32) -> f32 {
    if width < NARROW { 176.0 } else { 128.0 }
}

impl Detail {
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        book: &Book,
        place: Option<(String, Option<usize>)>,
        fonts: &[String],
        acts: &mut Vec<Act>,
    ) {
        let t = theme(ui);
        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0.0, t.panel);
        ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0, t.line));
        let place = place.filter(|(key, _)| book.row(key).is_some());
        // What was typed about another one is kept.
        let of = place.as_ref().map(|(key, _)| key);
        if let Some((key, note, _)) = self.note.take_if(|(key, note, was)| Some(&*key) != of && note != was) {
            acts.push(Act::Note(key, note));
        }
        let Some((key, at)) = place else {
            let text = "Click a text to see where it is used. Type to change it, Enter goes down, Tab to the right.";
            let font = theme::regular(size::SMALL);
            ui.painter()
                .text(rect.center(), egui::Align2::CENTER_CENTER, text, font, t.text_faint);
            return;
        };
        let inner = rect.shrink2(Vec2::new(12.0, 9.0));
        let (left, right) = if rect.width() < NARROW {
            inner.split_top_bottom_at_y(inner.bottom() - 58.0)
        } else {
            let side = (inner.width() * 0.42).clamp(170.0, 380.0);
            let (left, right) = inner.split_left_right_at_x(inner.right() - side);
            let x = right.left() - 2.0;
            ui.painter().vline(x, rect.y_range(), Stroke::new(1.0, t.line));
            (
                left.with_max_x(left.right() - 12.0),
                right.with_min_x(right.left() + 10.0),
            )
        };
        let mut words = ui.new_child(UiBuilder::new().max_rect(left).id_salt(("words", &key)));
        words.set_clip_rect(left.expand(4.0).intersect(ui.clip_rect()));
        ScrollArea::vertical().auto_shrink(false).show(&mut words, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.spacing_mut().interact_size.y = 18.0;
            about(ui, editor, book, &key, at.unwrap_or(0), fonts, acts);
        });
        let mut notes = ui.new_child(UiBuilder::new().max_rect(right).id_salt("notes"));
        self.notes(&mut notes, editor, book, &key, acts);
    }

    /// What is said to whoever translates it, and a picture.
    fn notes(&mut self, ui: &mut Ui, editor: &mut Editor, book: &Book, key: &str, acts: &mut Vec<Act>) {
        let t = theme(ui);
        let there = book.note(key).cloned().unwrap_or_default();
        let known = self
            .note
            .take()
            .filter(|(of, now, was)| of == key && (*was == there || now != was));
        let (_, mut note, was) = known.unwrap_or_else(|| (key.to_string(), there.clone(), there));
        let room = ui.available_size();
        let side = if note.picture.is_some() { room.y.min(96.0) } else { 0.0 };
        let mut done = false;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = space::M;
            let wide = room.x - if side > 0.0 { side + space::M } else { 0.0 };
            ui.vertical(|ui| {
                ui.set_width(wide);
                ui.spacing_mut().item_spacing.y = 5.0;
                let low = room.y < 70.0;
                let rows = if low { 1 } else { 3 };
                let edit = TextEdit::multiline(&mut note.text)
                    .desired_rows(rows)
                    .desired_width(wide)
                    .margin(Margin::symmetric(8, 5))
                    .hint_text(
                        RichText::new("For the translator: who says it, how long it may be").color(t.text_faint),
                    );
                let area = ScrollArea::vertical()
                    .id_salt("note")
                    .max_height(if low { 26.0 } else { 64.0 });
                let edit = area.show(ui, |ui| ui.add(edit)).inner;
                done |= edit.lost_focus();
                done |= picture_field(ui, editor, &mut note.picture);
            });
            if side > 0.0 {
                picture(ui, editor, note.picture.as_deref().unwrap_or(""), Vec2::splat(side));
            }
        });
        if done && note != was {
            acts.push(Act::Note(key.to_string(), note.clone()));
            self.note = Some((key.to_string(), note.clone(), note));
        } else {
            self.note = Some((key.to_string(), note, was));
        }
    }
}

/// An image of the project, chosen from a list or dropped on it.
fn picture_field(ui: &mut Ui, editor: &mut Editor, picture: &mut Option<String>) -> bool {
    let schema = json!({ "anyOf": [{ "type": "string", "x-ponko-asset": "image" }, { "type": "null" }] });
    let mut value = picture.as_ref().map_or(Value::Null, |name| json!(name));
    let mut kept = std::mem::take(&mut editor.workspace.fields);
    let mut env = Env::new(None, editor.project.as_ref(), &mut editor.thumbnails, &mut kept);
    env.line_up(ui);
    let mut field = Field::new("note", &schema, None, &mut env);
    field.path = "picture".into();
    let t = theme(ui);
    let changed = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::M;
            ui.label(RichText::new("Picture").size(size::SMALL).color(t.text_dim));
            fields::show_value(ui, &mut field, &mut value)
        })
        .inner;
    editor.workspace.fields = kept;
    if changed {
        *picture = value.as_str().filter(|name| !name.is_empty()).map(str::to_string);
    }
    changed
}

fn picture(ui: &mut Ui, editor: &mut Editor, name: &str, size: Vec2) {
    let t = theme(ui);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(space::ROUND), t.field);
    let Some(project) = &editor.project else { return };
    if let Some(picture) = editor.thumbnails.get(ui.ctx(), project, name) {
        picture.paint(ui.painter(), rect.shrink(4.0), t.text_dim);
    }
    if response.on_hover_text("Show it large").clicked() {
        editor.request(crate::editor::Request::Preview(name.to_string()));
    }
}

fn about(ui: &mut Ui, editor: &Editor, book: &Book, key: &str, at: usize, fonts: &[String], acts: &mut Vec<Act>) {
    let t = theme(ui);
    let table = &book.tables[at];
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).font(theme::medium(size::BODY)).color(t.text));
        ui.label(
            RichText::new(plain(&table.title, &table.code))
                .size(size::SMALL)
                .color(t.text_faint),
        );
    });
    let state = book.state_of(key, at).cloned().unwrap_or_default();
    // The original, for who writes a translation of it.
    if let Some(original) = book.tables[0].text(key).filter(|_| at > 0) {
        let text = RichText::new(in_order(&original.line()).into_owned()).color(t.text_dim);
        ui.add(Label::new(text).wrap());
    }
    problems(ui, book, key, (at, &state), fonts, acts);
    used(ui, editor, key, acts);
}

/// What is wrong, each with what helps against it.
fn problems(ui: &mut Ui, book: &Book, key: &str, (at, state): (usize, &State), fonts: &[String], acts: &mut Vec<Act>) {
    let t = theme(ui);
    let line = |ui: &mut Ui, icon: &str, color: Color32, text: &str, add: &mut dyn FnMut(&mut Ui)| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::M;
            ui.label(widgets::icon(icon).color(color));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                add(ui);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(Label::new(RichText::new(text).size(size::SMALL).color(t.text)).truncate())
                        .on_hover_text(text);
                });
            });
        });
    };
    for problem in &state.problems {
        line(ui, icons::WARNING_CIRCLE, t.error, &problem.words(), &mut |ui| {
            if matches!(problem, Problem::Letters(_)) {
                let button = widgets::small_button(ui, "Choose a Font");
                egui::Popup::menu(&button).show(|ui| {
                    ui.set_min_width(200.0);
                    font_menu(ui, book.tables[at].font.as_deref(), fonts, |font| {
                        acts.push(Act::Font(at, font))
                    });
                });
            }
        });
    }
    if state.outdated.is_some() {
        let only = State {
            outdated: state.outdated.clone(),
            ..State::default()
        };
        line(
            ui,
            icons::CLOCK_COUNTER_CLOCKWISE,
            t.warn,
            &said(book, &only),
            &mut |ui| {
                let hint = "The translation says what the original says now";
                if widgets::small_button(ui, "Still Right").on_hover_text(hint).clicked() {
                    acts.push(Act::Right(vec![(at, key.to_string())]));
                }
            },
        );
    }
}

/// The places that name it; a click goes there.
fn used(ui: &mut Ui, editor: &Editor, key: &str, acts: &mut Vec<Act>) {
    let t = theme(ui);
    let uses = &editor.texts.uses;
    let places: Vec<&Place> = uses.found.places(key).collect();
    if places.is_empty() {
        let text = if uses.done {
            "Nothing names it: no level, no menu, no code"
        } else {
            "Looking for where it is used…"
        };
        ui.label(RichText::new(text).size(size::SMALL).color(t.text_faint));
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(space::M, 3.0);
        ui.label(RichText::new("Used in").size(size::SMALL).color(t.text_faint));
        const MOST: usize = 4;
        for place in places.iter().take(MOST) {
            if spot(ui, place) {
                acts.push(Act::Go((*place).clone()));
            }
        }
        if places.len() > MOST {
            let more = widgets::small_button(ui, &format!("{} more", places.len() - MOST));
            egui::Popup::menu(&more).show(|ui| {
                ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    for place in &places[MOST..] {
                        if spot(ui, place) {
                            acts.push(Act::Go((*place).clone()));
                            ui.close();
                        }
                    }
                });
            });
        }
    });
}

/// One place, as a word to click.
fn spot(ui: &mut Ui, place: &Place) -> bool {
    let t = theme(ui);
    let (icon, text, hint) = match place {
        Place::Code(line) => (icons::CODE, format!("{}:{}", line.file, line.line), line.text.clone()),
        Place::Asset {
            name,
            line,
            entity,
            field,
        } => {
            let title = crate::rearrange::title(name);
            match entity {
                Some((_, entity)) => (icons::CUBE, format!("{title}: {entity}"), format!("{field}, in {name}")),
                None => (
                    icons::FILE_TEXT,
                    title.to_string(),
                    format!("{field}, in line {line} of {name}"),
                ),
            }
        }
    };
    let text = RichText::new(format!("{icon} {text}"))
        .size(size::SMALL)
        .color(t.accent);
    let response = ui.add(Label::new(text).sense(Sense::click()));
    if response.hovered() {
        let rect: Rect = response.rect;
        ui.painter().line_segment(
            [pos2(rect.left(), rect.bottom()), rect.right_bottom()],
            Stroke::new(1.0, t.accent),
        );
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(hint)
        .clicked()
}
