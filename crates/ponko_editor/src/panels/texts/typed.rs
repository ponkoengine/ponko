//! The box over a cell of the table: one text, or one for each number the
//! language has a form for.

use eframe::egui::{
    self, CornerRadius, EventFilter, Frame, Id, Key, KeyboardShortcut, Margin, Modifiers, Rect, RichText, Stroke,
    TextEdit, Ui, Vec2, vec2,
};
use ponko::locale::PluralCategory;

use super::written::Written;
use crate::editor::Editor;
use crate::icons;
use crate::texts::{Book, Text, check, examples, has_from_right};
use crate::theme::{self, size, theme};

/// How the box was left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Went {
    /// With nothing changed.
    Back,
    /// By a click somewhere else.
    Stay,
    Down,
    Right,
    Left,
}

pub struct Edit {
    pub key: String,
    /// The first one is the key.
    pub column: usize,
    pub fields: Vec<(Option<PluralCategory>, String)>,
    was: Option<Text>,
    /// Which field gets the keys next, and whether all of it is marked then.
    focus: Option<(usize, bool)>,
}

impl Edit {
    /// For the cell of `key` in `column`, with what is there or, once
    /// somebody just began to type, with `typed`.
    pub fn of(book: &Book, key: &str, column: usize, typed: Option<String>) -> Option<Self> {
        let begun = typed.is_some();
        let mut edit = Self {
            key: key.to_string(),
            column,
            fields: vec![(None, key.to_string())],
            was: None,
            focus: Some((0, !begun)),
        };
        if let Some(language) = column.checked_sub(1) {
            let table = book.tables.get(language)?;
            let own = table.texts.get(key);
            let original = book.tables[0].texts.get(key);
            let forms = |text: Option<&Text>| matches!(text, Some(Text::Forms(_)));
            edit.was = own.cloned();
            edit.fields = if forms(own) || (forms(original) && table.forms().len() > 1) {
                let of = |form: PluralCategory| match own {
                    Some(Text::One(text)) if form == PluralCategory::Other => text.clone(),
                    Some(Text::Forms(all)) => all.get(&form).cloned().unwrap_or_default(),
                    _ => String::new(),
                };
                let mut all: Vec<PluralCategory> = table.forms().to_vec();
                if let Some(Text::Forms(own)) = own {
                    all.extend(own.keys().filter(|f| !table.forms().contains(f)));
                }
                all.into_iter().map(|form| (Some(form), of(form))).collect()
            } else {
                let text = match own {
                    Some(Text::One(text)) => text.clone(),
                    _ => String::new(),
                };
                vec![(None, text)]
            };
        }
        if let Some(typed) = typed {
            edit.fields[0].1 = typed;
        }
        Some(edit)
    }

    /// For the key of a text that isn't there yet.
    pub fn new_key() -> Self {
        Self {
            key: String::new(),
            column: 0,
            fields: vec![(None, String::new())],
            was: None,
            focus: Some((0, false)),
        }
    }

    fn text(&self) -> Text {
        match self.fields.as_slice() {
            [(None, text)] => Text::One(text.clone()),
            fields => {
                let there = fields.iter().filter(|(_, text)| !text.is_empty());
                Text::Forms(
                    there
                        .filter_map(|(form, text)| Some(((*form)?, text.clone())))
                        .collect(),
                )
            }
        }
    }

    /// The text as it is now, and what to call the change; `None` if it is
    /// as before.
    pub fn done(&self, book: &Book) -> Option<(Option<Text>, String)> {
        let table = book.tables.get(self.column.checked_sub(1)?)?;
        let now = Some(self.text()).filter(|text| !text.is_empty());
        let was = self.was.clone().filter(|text| !text.is_empty());
        if now == was {
            return None;
        }
        // The key stays there without its first text.
        let now = now.or_else(|| (self.column == 1).then(|| Text::One(String::new())));
        Some((now, format!("{} in {}", self.key, table.title)))
    }

    /// What the file says by now, if somebody else wrote it while this was
    /// typed.
    pub fn overtaken<'b>(&self, book: &'b Book) -> Option<&'b Text> {
        let table = book.tables.get(self.column.checked_sub(1)?)?;
        let now = table.texts.get(&self.key).filter(|text| !text.is_empty());
        now.filter(|now| Some(*now) != self.was.as_ref() && **now != self.text())
    }

    /// Draws it over `cell`; how it was left, once it is.
    pub fn ui(
        &mut self,
        ui: &Ui,
        cell: Rect,
        body: Rect,
        book: &Book,
        written: &mut Written,
        editor: &Editor,
    ) -> Option<Went> {
        let t = theme(ui);
        let id = Id::unique("texts typed");
        let ids: Vec<Id> = (0..self.fields.len()).map(|n| id.with(n)).collect();
        let now = ui
            .memory(egui::Memory::focused)
            .and_then(|has| ids.iter().position(|id| *id == has));
        let mut went = None;
        if let Some(at) = now {
            let last = at + 1 == ids.len();
            let pressed = |modifiers, key| ui.input_mut(|i| i.consume_key(modifiers, key));
            if pressed(Modifiers::SHIFT, Key::Tab) {
                went = Some(Went::Left);
            } else if pressed(Modifiers::NONE, Key::Tab) {
                went = Some(Went::Right);
            } else if pressed(Modifiers::COMMAND, Key::Enter) {
                went = Some(Went::Down);
            } else if pressed(Modifiers::NONE, Key::Escape) {
                went = Some(Went::Back);
            } else if ui.input(|i| i.modifiers.is_none()) && pressed(Modifiers::NONE, Key::Enter) {
                if last {
                    went = Some(Went::Down);
                } else {
                    self.focus = Some((at + 1, true));
                }
            } else if !last && pressed(Modifiers::NONE, Key::ArrowDown) {
                self.focus = Some((at + 1, true));
            } else if at > 0 && pressed(Modifiers::NONE, Key::ArrowUp) {
                self.focus = Some((at - 1, true));
            }
        }
        // Saving and closing the window count what is typed at this moment.
        let ends = ui.input(|i| (i.modifiers.command && i.key_down(Key::S)) || i.viewport().close_requested());
        if ends && went.is_none() {
            went = Some(Went::Stay);
        }
        let table = self.column.checked_sub(1).and_then(|at| book.tables.get(at));
        let many = self.fields.len() > 1;
        let wide = cell
            .width()
            .max(if many { 400.0 } else { 120.0 })
            .min(body.width().max(120.0));
        let at = egui::pos2(cell.left().min(body.right() - wide).max(body.left()), cell.top());
        let area = egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(at);
        let shown = area.show(ui.ctx(), |ui| {
            let frame = Frame::new()
                .fill(t.field)
                .stroke(Stroke::new(1.5, t.accent))
                .corner_radius(CornerRadius::same(2))
                .shadow(ui.visuals().popup_shadow)
                .inner_margin(Margin::symmetric(6, 3));
            frame.show(ui, |ui| {
                ui.set_width(wide - 15.0);
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.spacing_mut().interact_size.y = 18.0;
                for (n, (form, text)) in self.fields.iter_mut().enumerate() {
                    let mut field = |ui: &mut Ui| match table.filter(|t| t.rtl || has_from_right(text)) {
                        Some(table) => written.typed(ui, editor, text, ids[n], table),
                        None => ui.add(text_box(text, ids[n])),
                    };
                    let response = match (form, table) {
                        (Some(form), Some(table)) => {
                            let needed = table.forms().contains(form);
                            let row = ui.horizontal(|ui| {
                                ui.allocate_ui(vec2(92.0, 18.0), |ui| {
                                    ui.set_width(92.0);
                                    let such = if needed {
                                        examples(&table.plural, *form)
                                    } else {
                                        "never used".to_string()
                                    };
                                    let color = if needed { t.text_dim } else { t.warn };
                                    ui.label(RichText::new(such).size(size::SMALL).color(color))
                                        .on_hover_text(format!("The form \"{}\"", form.name()));
                                });
                                field(ui)
                            });
                            row.inner
                        }
                        _ => field(ui),
                    };
                    if let Some((_, all)) = self.focus.filter(|(at, _)| *at == n) {
                        response.request_focus();
                        let len = text.chars().count();
                        let mut state = TextEdit::load_state(ui.ctx(), ids[n]).unwrap_or_default();
                        let end = egui::text::CCursor::new(len);
                        let from = if all { egui::text::CCursor::new(0) } else { end };
                        state
                            .cursor
                            .set_char_range(Some(egui::text::CCursorRange::two(from, end)));
                        state.store(ui.ctx(), ids[n]);
                    }
                }
                self.wrong(ui, book);
            });
        });
        // The first frame only finds out how large it is.
        if self.focus.take().is_some() {
            ui.ctx().request_repaint();
        }
        let pressed = ui.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten());
        if went.is_none() && pressed.is_some_and(|at| !shown.response.rect.contains(at) && !cell.contains(at)) {
            went = Some(Went::Stay);
        }
        went
    }

    /// Says under the text what is wrong with it while it is typed.
    fn wrong(&self, ui: &mut Ui, book: &Book) {
        let t = theme(ui);
        let say = |ui: &mut Ui, text: &str, color| {
            ui.label(
                RichText::new(format!("{}  {text}", icons::WARNING_CIRCLE))
                    .size(size::SMALL)
                    .color(color),
            );
        };
        let Some(at) = self.column.checked_sub(1) else {
            let name = self.fields[0].1.trim();
            if name != self.key && book.row(name).is_some() {
                say(ui, "There is a text with this key already", t.error);
            } else if name.is_empty() {
                let text = "A name for it that stays, such as menu.start";
                ui.label(RichText::new(text).size(size::SMALL).color(t.text_faint));
            }
            return;
        };
        let text = self.text();
        if text.is_empty() {
            return;
        }
        let original = book.tables[0].text(&self.key).filter(|_| at > 0);
        for problem in check::problems(&book.tables[at], &text, original, book.lacks(at)) {
            // What isn't typed yet isn't wrong yet.
            if !matches!(problem, check::Problem::NoForm(_)) {
                say(ui, &problem.words(), t.error);
            }
        }
    }
}

/// A box without a frame that grows with its text.
pub fn text_box(text: &mut String, id: Id) -> TextEdit<'_> {
    TextEdit::multiline(text)
        .id(id)
        .desired_rows(1)
        .desired_width(f32::INFINITY)
        .frame(Frame::NONE)
        .margin(Margin::symmetric(2, 1))
        .font(theme::regular(size::BODY))
        .min_size(Vec2::new(0.0, 18.0))
        .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
        .event_filter(EventFilter {
            horizontal_arrows: true,
            vertical_arrows: true,
            escape: true,
            tab: true,
        })
}
