//! The table of texts: a key in each row, a language in each column. It is
//! typed in as in a spreadsheet, and draws only what can be seen, so ten
//! thousand rows scroll as ten do.

use std::collections::HashMap;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Event, EventFilter, Key, Modifiers, Pos2, Rect, Response, ScrollArea, Sense,
    Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2,
};

use super::typed::{Edit, Went};
use super::written::Written;
use crate::texts::{Book, Problem, Set, State, Text, has_from_right};
use crate::theme::{self, size, theme};
use crate::{icons, widgets};

pub const ROW: f32 = 26.0;
const HEAD: f32 = 28.0;
/// Between the edge of a cell and its text.
const EDGE: f32 = 8.0;
/// The widths a column may be drawn to.
const WIDTHS: std::ops::RangeInclusive<f32> = 70.0..=1200.0;

/// What somebody asks for in the table.
pub enum Act {
    Set(Vec<Set>, String),
    Rename(String, String),
    Remove(Vec<String>),
    New(String),
    /// Look only at what is to be done in this language.
    Open(usize),
    /// Show the level in this language.
    View(usize),
    Font(usize, Option<String>),
    File(usize),
    /// The translations are right for the original as it is now.
    Right(Vec<(usize, String)>),
    /// Whether these keys have a text for each number.
    Plural(Vec<String>, bool),
    /// Show a place that names a text.
    Go(crate::texts::uses::Place),
    Note(String, crate::texts::Note),
    /// A whole table was pasted, with the languages in its first line.
    Table(String),
    Say(String),
}

/// A place in the table: the key, and its column. The first column is the
/// key itself, the others are the languages.
type Cell = (String, usize);

#[derive(Default)]
pub struct Grid {
    /// The cell that has the keys, and the one at the other end of what is
    /// selected.
    at: Option<Cell>,
    end: Option<Cell>,
    edit: Option<Edit>,
    /// By the code of the language; the key's under no code.
    widths: HashMap<String, f32>,
    /// Scroll to the cell that has the keys.
    reveal: bool,
    /// The row after the last is being typed.
    pub adds: bool,
    written: Written,
    /// It has the keys: they are for its cells, not for the level.
    pub has_keys: bool,
}

pub struct Shown<'a> {
    pub book: &'a Book,
    /// Places in the keys of the book.
    pub rows: &'a [usize],
    pub editor: &'a crate::editor::Editor,
    pub fonts: &'a [String],
}

impl Grid {
    /// The key whose row has the keys, and its language.
    pub fn place(&self) -> Option<(&str, Option<usize>)> {
        let (key, column) = self.at.as_ref()?;
        Some((key, column.checked_sub(1)))
    }

    pub fn go(&mut self, key: &str, column: usize) {
        self.at = Some((key.to_string(), column));
        self.end = None;
        self.reveal = true;
    }

    /// Goes to `key` and types in the column of the original.
    pub fn begin(&mut self, book: &Book, key: &str) {
        self.go(key, 1);
        self.edit = Edit::of(book, key, 1, None);
    }

    /// Leaves the columns of languages that aren't there: there may be only
    /// one, or a file was deleted.
    pub fn fit(&mut self, book: &Book) {
        let last = book.tables.len();
        for (_, column) in self.at.iter_mut().chain(&mut self.end) {
            *column = (*column).min(last);
        }
        self.edit.take_if(|edit| edit.column > last);
    }

    fn width(&self, code: &str, usual: f32) -> f32 {
        self.widths.get(code).copied().unwrap_or(usual)
    }

    /// The rows and columns that are selected, first and last.
    fn area(&self, shown: &Shown<'_>) -> Option<[(usize, usize); 2]> {
        let row = |cell: &Cell| {
            let key = shown.book.row(&cell.0)?;
            shown.rows.iter().position(|r| *r == key)
        };
        let at = self.at.as_ref()?;
        let from = (row(at)?, at.1);
        let to = self
            .end
            .as_ref()
            .and_then(|end| Some((row(end)?, end.1)))
            .unwrap_or(from);
        let columns = shown.book.tables.len();
        Some([
            (from.0.min(to.0), from.1.min(to.1).min(columns)),
            (from.0.max(to.0), from.1.max(to.1).min(columns)),
        ])
    }

    pub fn ui(&mut self, ui: &mut Ui, shown: &Shown<'_>, acts: &mut Vec<Act>) {
        let t = theme(ui);
        let whole = ui.available_rect_before_wrap();
        ui.allocate_rect(whole, Sense::hover());
        if self.at.as_ref().is_none_or(|(key, _)| shown.book.row(key).is_none()) {
            // Where one was deleted the next takes its place.
            let (was, column) = self.at.take().unwrap_or_else(|| (String::new(), 1));
            let keys = || shown.rows.iter().map(|row| &shown.book.keys[*row]);
            let next = keys().find(|key| **key >= was).or(keys().next_back());
            self.at = next.map(|key| (key.clone(), column));
            self.end = None;
        }
        let tables = &shown.book.tables;
        let key = self.width("", 200.0).min(whole.width() * 0.5);
        let share = ((whole.width() - key - 10.0) / tables.len().max(1) as f32).clamp(150.0, 420.0);
        let widths: Vec<f32> = tables.iter().map(|t| self.width(&t.code, share)).collect();
        let head = Rect::from_min_size(whole.min, vec2(whole.width(), HEAD));
        let body = Rect::from_min_max(pos2(whole.left(), head.bottom()), whole.max);
        ui.painter().rect_filled(body, 0.0, t.field);
        // What only the engine can write goes under everything else.
        self.written.begin(ui, body);

        let area = self.area(shown);
        let wide = key + widths.iter().sum::<f32>();
        let mut inside = ui.new_child(UiBuilder::new().max_rect(body).id_salt("texts"));
        inside.set_clip_rect(body.intersect(ui.clip_rect()));
        let mut scroll = ScrollArea::both().auto_shrink(false);
        if std::mem::take(&mut self.reveal)
            && let Some([(row, column), _]) = area
        {
            let id = inside.make_persistent_id(egui::IdSalt::new("table"));
            let now = egui::scroll_area::State::load(inside.ctx(), id).unwrap_or_default();
            let now = now.unclamped_offset();
            let mut to = now;
            let top = row as f32 * ROW;
            to.y = to.y.clamp((top + ROW * 2.0 - body.height()).max(0.0), top.max(0.0));
            if let Some(language) = column.checked_sub(1) {
                let left: f32 = widths[..language].iter().sum();
                let last = (left + widths[language] + key + 12.0 - body.width()).max(0.0);
                to.x = to.x.clamp(last.min(left), left);
            }
            if to != now {
                scroll = scroll.scroll_offset(to);
            }
        }
        let count = shown.rows.len() + 1;
        let out = scroll.id_salt("table").show_viewport(&mut inside, |ui, view| {
            let all = vec2(wide, count as f32 * ROW + 40.0).max(view.size());
            let (space, response) = ui.allocate_exact_size(all, Sense::click_and_drag());
            let first = (view.top() / ROW).max(0.0) as usize;
            let last = ((view.bottom() / ROW).ceil() as usize).min(count);
            let place = Place {
                space,
                body,
                key,
                widths: &widths,
            };
            self.pointer(ui, &response, &place, shown, acts);
            self.rows(ui, &place, shown, first..last, area);
            (response, space)
        });
        let (response, space) = out.inner;
        let place = Place {
            space,
            body,
            key,
            widths: &widths,
        };
        self.head(ui, head, &place, shown, acts);
        self.keys(ui, &response, shown, acts);
        self.typing(ui, &response, &place, shown, acts);
        self.has_keys = response.has_focus();
        self.written.end(ui, shown.editor);
        // A line where the keys end.
        let x = body.left() + key;
        ui.painter().vline(x, whole.y_range(), Stroke::new(1.0, t.line));
    }

    fn head(&mut self, ui: &mut Ui, head: Rect, place: &Place<'_>, shown: &Shown<'_>, acts: &mut Vec<Act>) {
        let t = theme(ui);
        ui.painter().rect_filled(head, 0.0, t.panel);
        ui.painter()
            .hline(head.x_range(), head.bottom(), Stroke::new(1.0, t.line));
        let clip = ui.clip_rect();
        for column in (1..=place.widths.len()).chain([0]) {
            let (left, right) = place.column(column);
            let rect = Rect::from_x_y_ranges(left..=right, head.y_range());
            let edge = if column == 0 {
                head.left()
            } else {
                head.left() + place.key
            };
            let seen = rect.intersect(Rect::from_x_y_ranges(edge..=head.right(), head.y_range()));
            if seen.width() < 4.0 {
                continue;
            }
            let mut ui = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(("head", column)));
            ui.set_clip_rect(seen.intersect(clip));
            let code = match column.checked_sub(1) {
                None => {
                    let at = pos2(rect.left() + EDGE + 2.0, rect.center().y);
                    let font = theme::regular(size::SMALL);
                    ui.painter().text(at, Align2::LEFT_CENTER, "Key", font, t.text_dim);
                    String::new()
                }
                Some(language) => {
                    self.language(&mut ui, rect, language, shown, acts);
                    shown.book.tables[language].code.clone()
                }
            };
            // Its right edge can be dragged.
            let grip = Rect::from_center_size(pos2(rect.right() - 2.0, rect.center().y), vec2(8.0, rect.height()));
            let grip = ui.interact(
                grip.intersect(seen),
                ui.scope_id().with("grip"),
                Sense::click_and_drag(),
            );
            if grip.hovered() || grip.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                ui.painter()
                    .vline(rect.right() - 1.0, rect.y_range(), Stroke::new(2.0, t.accent));
            }
            if grip.double_clicked() {
                self.widths.remove(&code);
            } else if grip.dragged() {
                let wide = (rect.width() + grip.drag_delta().x).clamp(*WIDTHS.start(), *WIDTHS.end());
                self.widths.insert(code, wide);
            }
        }
    }

    /// The top of a column: the language, how much of it is there, a menu.
    fn language(&self, ui: &mut Ui, rect: Rect, at: usize, shown: &Shown<'_>, acts: &mut Vec<Act>) {
        let t = theme(ui);
        let (book, table) = (shown.book, &shown.book.tables[at]);
        ui.painter()
            .vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0, t.line));
        let response = ui.interact(
            rect.with_max_x(rect.right() - 6.0),
            ui.scope_id().with("menu"),
            Sense::click(),
        );
        if response.hovered() {
            ui.painter()
                .rect_filled(rect.shrink(2.0), CornerRadius::same(4), t.hover);
        }
        let share = match book.keys.len() {
            0 => 100,
            all => book.done[at] * 100 / all,
        };
        let right = rect.right() - 12.0;
        let (word, color) = match share {
            _ if table.wrong.is_some() => (icons::WARNING_CIRCLE.to_string(), t.error),
            100 => (icons::CHECK.to_string(), t.ok),
            _ => (format!("{share}%"), t.text_dim),
        };
        let font = theme::regular(size::SMALL);
        let done = ui
            .painter()
            .text(pos2(right, rect.center().y), Align2::RIGHT_CENTER, word, font, color);
        let room = Rect::from_min_max(
            pos2(rect.left() + EDGE, rect.top()),
            pos2(done.left() - 6.0, rect.bottom()),
        );
        let title = plain(&table.title, &table.code);
        line(ui, room, &title, theme::medium(size::BODY), t.text, false);
        let hint = match &table.wrong {
            Some(why) => format!("The game can't read {}: {why}", table.file),
            None if at == 0 => format!("{}  ·  The original: the others are translated from it", table.code),
            None => format!(
                "{}  ·  {} of {} texts are there and right",
                table.code,
                book.done[at],
                book.keys.len()
            ),
        };
        let response = response.on_hover_text(hint);
        egui::Popup::menu(&response).show(|ui| {
            ui.set_min_width(220.0);
            if widgets::menu_item(ui, icons::WARNING, "What Is to Be Done", None, share < 100).clicked() {
                acts.push(Act::Open(at));
            }
            if widgets::menu_item(ui, icons::EYE, "Show the Level in It", None, true).clicked() {
                acts.push(Act::View(at));
            }
            let marked: Vec<(usize, String)> = {
                let old = |row: &usize| book.states[*row][at].outdated.is_some();
                let rows = (0..book.keys.len()).filter(old);
                rows.map(|row| (at, book.keys[row].clone())).collect()
            };
            if at > 0 && !marked.is_empty() {
                let text = format!("All {} Are Still Right", marked.len());
                if widgets::menu_item(ui, icons::CHECK, &text, None, true).clicked() {
                    acts.push(Act::Right(marked));
                }
            }
            ui.separator();
            let line = widgets::sub_menu(ui, icons::TEXT_AA, "Font");
            egui::containers::menu::SubMenu::new().show(ui, &line, |ui| {
                font_menu(ui, table.font.as_deref(), shown.fonts, |font| {
                    acts.push(Act::Font(at, font))
                });
            });
            if widgets::menu_item(ui, icons::FILE_TEXT, "Show the File", None, true).clicked() {
                acts.push(Act::File(at));
            }
        });
    }

    fn rows(
        &mut self,
        ui: &Ui,
        place: &Place<'_>,
        shown: &Shown<'_>,
        seen: std::ops::Range<usize>,
        area: Option<[(usize, usize); 2]>,
    ) {
        let t = theme(ui);
        let book = shown.book;
        let edge = place.body.left() + place.key;
        let cells = ui.painter().with_clip_rect(ui.clip_rect().with_min_x(edge));
        for column in 1..=place.widths.len() {
            let (left, right) = place.column(column);
            if right < edge || left > place.body.right() {
                continue;
            }
            cells.vline(
                right - 0.5,
                place.body.y_range(),
                Stroke::new(1.0, t.line.gamma_multiply(0.6)),
            );
            let table = &book.tables[column - 1];
            for at in seen.clone().filter(|at| *at < shown.rows.len()) {
                let row = shown.rows[at];
                let rect = Rect::from_x_y_ranges(left..=right, place.row(at));
                let state = &book.states[row][column - 1];
                self.cell(
                    ui,
                    &cells,
                    rect,
                    table.text(&book.keys[row]),
                    state,
                    (shown.editor, table, column > 1),
                );
            }
        }
        // The keys stay where they are while the languages move.
        let keys = ui.painter();
        let side = Rect::from_min_max(place.body.min, pos2(edge, place.body.bottom()));
        keys.rect_filled(side, 0.0, t.panel);
        for at in seen {
            let rect = Rect::from_x_y_ranges(side.x_range(), place.row(at));
            keys.hline(
                place.body.x_range(),
                rect.bottom() - 0.5,
                Stroke::new(1.0, t.line.gamma_multiply(0.45)),
            );
            let room = rect.with_min_x(rect.left() + EDGE + 2.0).with_max_x(rect.right() - 6.0);
            let Some(&row) = shown.rows.get(at) else {
                if !self.adds {
                    let text = format!("{}  New text", icons::PLUS);
                    line(ui, room, &text, theme::regular(size::BODY), t.text_faint, false);
                }
                continue;
            };
            let forms = book
                .tables
                .iter()
                .any(|t| matches!(t.texts.get(&book.keys[row]), Some(Text::Forms(_))));
            let room = if forms {
                let at = pos2(room.right(), rect.center().y);
                let font = theme::regular(size::SMALL);
                keys.text(at, Align2::RIGHT_CENTER, icons::HASH, font, t.text_faint);
                room.with_max_x(room.right() - 16.0)
            } else {
                room
            };
            let used = shown.editor.texts.uses.found.is_used(&book.keys[row]);
            let color = if used { t.text_dim } else { t.text_faint };
            line(ui, room, &book.keys[row], theme::regular(size::BODY), color, false);
        }
        if let Some([(top, left), (bottom, right)]) = area {
            let last = right.max(left);
            let from = place.column(left).0;
            let to = place.column(last).1;
            let rect = Rect::from_x_y_ranges(from..=to, place.row(top).start().to_owned()..=*place.row(bottom).end());
            let painter = if left == 0 { keys } else { &cells };
            if (top, left) != (bottom, right) {
                painter.rect_filled(rect, 0.0, t.accent.gamma_multiply(0.12));
            }
            painter.rect_stroke(rect, 0.0, Stroke::new(1.5, t.accent), StrokeKind::Inside);
        }
    }

    fn cell(
        &mut self,
        ui: &Ui,
        painter: &egui::Painter,
        rect: Rect,
        text: Option<&Text>,
        state: &State,
        (editor, table, translated): (&crate::editor::Editor, &crate::texts::Table, bool),
    ) {
        let t = theme(ui);
        let Some(text) = text else {
            // An empty box: here something is to be written.
            let at = Rect::from_center_size(pos2(rect.left() + EDGE + 5.0, rect.center().y), Vec2::splat(9.0));
            painter.rect_stroke(at, 2.0, Stroke::new(1.0, t.text_faint), StrokeKind::Inside);
            return;
        };
        let mut room = Rect::from_min_max(
            pos2(rect.left() + EDGE, rect.top()),
            pos2(rect.right() - EDGE, rect.bottom()),
        );
        let mark = if !state.problems.is_empty() {
            Some((icons::WARNING_CIRCLE, t.error))
        } else if state.outdated.is_some() && translated {
            Some((icons::CLOCK_COUNTER_CLOCKWISE, t.warn))
        } else {
            None
        };
        if let Some((icon, color)) = mark {
            painter.rect_filled(rect.shrink2(vec2(0.5, 0.5)), 0.0, color.gamma_multiply(0.07));
            let font = theme::regular(size::BODY);
            painter.text(room.left_center(), Align2::LEFT_CENTER, icon, font, color);
            room.min.x += 20.0;
        }
        let words = text.line();
        let color = if state.outdated.is_some() && translated {
            t.text_dim
        } else {
            t.text
        };
        let lacks = state.problems.iter().find_map(|p| match p {
            Problem::Letters(letters) => Some(letters.as_str()),
            _ => None,
        });
        if has_from_right(&words) {
            let color = if lacks.is_some() { t.error } else { color };
            self.written.add(editor, &words, room, table, color);
            return;
        }
        let font = theme::regular(size::BODY);
        let Some(lacks) = lacks else {
            let painter = painter.clone();
            return line_with(&painter, ui, room, &words, font, color, table.rtl);
        };
        // The letters no font has are red.
        let mut job = egui::text::LayoutJob::default();
        for c in words.chars().take(400) {
            let color = if lacks.contains(c) { t.error } else { color };
            job.append(
                c.encode_utf8(&mut [0; 4]),
                0.0,
                egui::TextFormat::simple(font.clone(), color),
            );
        }
        job.wrap = egui::text::TextWrapping::truncate_at_width(room.width());
        let galley = ui.ctx().fonts_mut(|fonts| fonts.layout_job(job));
        painter.galley(
            pos2(room.left(), rect.center().y - galley.size().y / 2.0),
            galley,
            color,
        );
    }

    fn pointer(&mut self, ui: &Ui, response: &Response, place: &Place<'_>, shown: &Shown<'_>, acts: &mut Vec<Act>) {
        let point = response.interact_pointer_pos().or(response.hover_pos());
        let over = point.and_then(|at| place.at(at));
        if response.drag_started() || response.clicked() || response.secondary_clicked() {
            response.request_focus();
        }
        let Some((row, column)) = over else { return };
        let Some(&key) = shown.rows.get(row) else {
            if column == 0 && response.clicked() {
                self.adds = true;
                self.edit = Some(Edit::new_key());
            }
            return;
        };
        let cell = (shown.book.keys[key].clone(), column);
        let pressed = ui.input(|i| i.pointer.any_pressed()) && response.is_pointer_button_down_on();
        let shift = ui.input(|i| i.modifiers.shift);
        let selected = || {
            let [from, to] = self.area(shown)?;
            Some((from.0..=to.0).contains(&row) && (from.1..=to.1).contains(&column))
        };
        if pressed && ui.input(|i| i.pointer.secondary_down()) {
            // A menu for all that is selected, if it is about one of them.
            if selected() != Some(true) {
                self.at = Some(cell);
                self.end = None;
            }
        } else if pressed {
            if shift && self.at.is_some() {
                self.end = Some(cell);
            } else {
                self.at = Some(cell);
                self.end = None;
            }
        } else if response.dragged_by(egui::PointerButton::Primary) && self.at.is_some() {
            self.end = Some(cell).filter(|end| Some(end) != self.at.as_ref());
        } else if response.double_clicked() {
            self.edit = Edit::of(shown.book, &cell.0, cell.1, None);
        } else if response.hovered()
            && let Some(language) = column.checked_sub(1)
        {
            let state = &shown.book.states[key][language];
            let text = said(shown.book, state);
            if !text.is_empty() {
                response.clone().on_hover_text_at_pointer(text);
            }
        }
        response.context_menu(|ui| self.menu(ui, shown, acts));
    }

    fn menu(&mut self, ui: &mut Ui, shown: &Shown<'_>, acts: &mut Vec<Act>) {
        ui.set_min_width(230.0);
        let Some([from, to]) = self.area(shown) else { return };
        let keys: Vec<&String> = shown.rows[from.0..=to.0]
            .iter()
            .map(|row| &shown.book.keys[*row])
            .collect();
        let one = keys.len() == 1;
        let book = shown.book;
        if from.1 > 0 && widgets::menu_item(ui, icons::PENCIL_SIMPLE, "Edit", None, one).clicked() {
            self.edit = Edit::of(book, keys[0], from.1, None);
        }
        if widgets::menu_item(ui, icons::KEYBOARD, "Rename the Key", None, one).clicked() {
            self.at = Some((keys[0].clone(), 0));
            self.end = None;
            self.edit = Edit::of(book, keys[0], 0, None);
        }
        if widgets::menu_item(ui, icons::COPY, "Copy the Key", None, one).clicked() {
            ui.ctx().copy_text(keys[0].clone());
        }
        let forms = keys
            .iter()
            .all(|key| matches!(book.tables[0].texts.get(*key), Some(Text::Forms(_))));
        let name = if forms {
            "The Same for Every Number"
        } else {
            "A Text for Each Number"
        };
        if widgets::menu_item(ui, icons::HASH, name, None, true).clicked() {
            acts.push(Act::Plural(keys.iter().map(|k| (*k).clone()).collect(), !forms));
        }
        let old: Vec<(usize, String)> = self.marked(shown, [from, to]);
        if !old.is_empty() && widgets::menu_item(ui, icons::CHECK, "Still Right", None, true).clicked() {
            acts.push(Act::Right(old));
        }
        ui.separator();
        let text = if one {
            "Delete the Text".to_string()
        } else {
            format!("Delete {} Texts", keys.len())
        };
        if widgets::menu_item(ui, icons::TRASH, &text, None, true).clicked() {
            acts.push(Act::Remove(keys.into_iter().cloned().collect()));
        }
    }

    /// The translations in `area` whose original has changed.
    fn marked(&self, shown: &Shown<'_>, [from, to]: [(usize, usize); 2]) -> Vec<(usize, String)> {
        let mut all = Vec::new();
        for &row in &shown.rows[from.0..=to.0] {
            for language in from.1.max(2) - 1..to.1 {
                if shown.book.states[row][language].outdated.is_some() {
                    all.push((language, shown.book.keys[row].clone()));
                }
            }
        }
        all
    }

    fn keys(&mut self, ui: &Ui, response: &Response, shown: &Shown<'_>, acts: &mut Vec<Act>) {
        if self.edit.is_some() || !response.has_focus() {
            return;
        }
        let filter = EventFilter {
            tab: true,
            horizontal_arrows: true,
            vertical_arrows: true,
            escape: false,
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, filter));
        let Some([from, to]) = self.area(shown) else {
            if let Some(&row) = shown.rows.first() {
                let down = ui.input(|i| i.key_pressed(Key::ArrowDown));
                if down {
                    self.go(&shown.book.keys[row], 1);
                }
            }
            return;
        };
        let book = shown.book;
        let events = ui.input(|i| i.events.clone());
        for event in events {
            match event {
                Event::Copy | Event::Cut => {
                    ui.ctx().copy_text(self.copied(shown, [from, to]));
                    if event == Event::Cut {
                        self.empty(shown, [from, to], acts);
                    }
                }
                Event::Paste(text) => self.paste(shown, [from, to], &text, acts),
                Event::Text(text) if !text.chars().any(char::is_control) => {
                    let (key, column) = self.at.clone().unwrap_or_default();
                    if column > 0 {
                        self.edit = Edit::of(book, &key, column, Some(text));
                    }
                }
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => self.key(shown, key, modifiers, [from, to], acts),
                _ => {}
            }
            if self.edit.is_some() {
                break;
            }
        }
    }

    fn key(
        &mut self,
        shown: &Shown<'_>,
        key: Key,
        modifiers: Modifiers,
        area: [(usize, usize); 2],
        acts: &mut Vec<Act>,
    ) {
        let whole = modifiers.command;
        let step = match key {
            Key::ArrowUp => (if whole { isize::MIN } else { -1 }, 0),
            Key::ArrowDown => (if whole { isize::MAX } else { 1 }, 0),
            Key::ArrowLeft => (0, if whole { isize::MIN } else { -1 }),
            Key::ArrowRight => (0, if whole { isize::MAX } else { 1 }),
            Key::PageUp => (-20, 0),
            Key::PageDown => (20, 0),
            Key::Home => (isize::MIN, 0),
            Key::End => (isize::MAX, 0),
            Key::Tab if !modifiers.shift => return self.next(shown),
            Key::Tab => return self.step((0, -1), false, shown),
            Key::Enter | Key::F2 if !modifiers.any() => {
                let (key, column) = self.at.clone().unwrap_or_default();
                self.edit = Edit::of(shown.book, &key, column, None);
                return;
            }
            Key::Delete | Key::Backspace => return self.empty(shown, area, acts),
            Key::A if whole => {
                if let (Some(first), Some(last)) = (shown.rows.first(), shown.rows.last()) {
                    self.at = Some((shown.book.keys[*first].clone(), 1));
                    self.end = Some((shown.book.keys[*last].clone(), shown.book.tables.len()));
                }
                return;
            }
            _ => return,
        };
        self.step(step, modifiers.shift, shown);
    }

    /// On to the next cell, from the last of a row to the next row, and from
    /// the last of all to a new text: whoever types on there would write over
    /// what they just typed.
    fn next(&mut self, shown: &Shown<'_>) {
        let last = self.at.as_ref().and_then(|(key, column)| {
            let key = shown.book.row(key).filter(|_| *column >= shown.book.tables.len())?;
            shown.rows.iter().position(|row| *row == key)
        });
        match last {
            None => self.step((0, 1), false, shown),
            Some(row) if row + 1 < shown.rows.len() => {
                let first = isize::MIN + 1;
                self.step((1, first), false, shown);
                self.step((0, 1), false, shown);
            }
            Some(_) => {
                self.adds = true;
                self.edit = Some(Edit::new_key());
            }
        }
    }

    /// Moves the cell that has the keys, or with `longer` the end of what is
    /// selected.
    fn step(&mut self, by: (isize, isize), longer: bool, shown: &Shown<'_>) {
        let from = if longer {
            self.end.clone().or(self.at.clone())
        } else {
            self.at.clone()
        };
        let Some((key, column)) = from else { return };
        let Some(row) = shown
            .book
            .row(&key)
            .and_then(|key| shown.rows.iter().position(|r| *r == key))
        else {
            return;
        };
        let to = |now: usize, by: isize, last: usize| now.saturating_add_signed(by).min(last);
        let row = to(row, by.0, shown.rows.len().saturating_sub(1));
        let column = to(column, by.1, shown.book.tables.len());
        let cell = (shown.book.keys[shown.rows[row]].clone(), column);
        if longer {
            self.end = Some(cell).filter(|end| Some(end) != self.at.as_ref());
        } else {
            self.at = Some(cell);
            self.end = None;
            self.reveal = true;
        }
    }

    /// What is selected, as spreadsheets take it.
    fn copied(&self, shown: &Shown<'_>, [from, to]: [(usize, usize); 2]) -> String {
        let mut out = String::new();
        for (n, &row) in shown.rows[from.0..=to.0].iter().enumerate() {
            if n > 0 {
                out.push('\n');
            }
            for column in from.1..=to.1 {
                if column > from.1 {
                    out.push('\t');
                }
                let key = &shown.book.keys[row];
                let text = match column.checked_sub(1) {
                    None => key.clone(),
                    Some(at) => match shown.book.tables[at].texts.get(key) {
                        Some(Text::One(text)) => text.clone(),
                        Some(forms) => forms.line().into_owned(),
                        None => String::new(),
                    },
                };
                if text.contains(['\t', '\n', '"']) {
                    out.push_str(&format!("\"{}\"", text.replace('"', "\"\"")));
                } else {
                    out.push_str(&text);
                }
            }
        }
        out
    }

    /// Writes lines and columns from the first selected cell on; one single
    /// text into all that are selected.
    fn paste(&mut self, shown: &Shown<'_>, area: [(usize, usize); 2], text: &str, acts: &mut Vec<Act>) {
        let [from, to] = area;
        let book = shown.book;
        let head = text.lines().next().unwrap_or("");
        if head.contains('\t') && head.split('\t').any(|cell| cell.trim().eq_ignore_ascii_case("key")) {
            return acts.push(Act::Table(text.to_string()));
        }
        if from.1 == 0 {
            return acts.push(Act::Say(
                "Click a cell of a language first: keys aren't pasted over".into(),
            ));
        }
        let lines = match ponko::csv::rows(text.trim_end_matches(['\r', '\n']), '\t') {
            Ok(lines) => lines,
            Err(why) => return acts.push(Act::Say(why)),
        };
        let mut sets: Vec<Set> = Vec::new();
        let mut plural = 0;
        let mut put = |row: usize, column: usize, text: &str| {
            let (Some(&row), true) = (shown.rows.get(row), column <= book.tables.len()) else {
                return;
            };
            let key = &book.keys[row];
            let old = book.tables[column - 1].texts.get(key);
            if matches!(old, Some(Text::Forms(_))) {
                plural += 1;
            } else if old != Some(&Text::One(text.to_string())) {
                sets.push((
                    column - 1,
                    key.clone(),
                    Some(Text::One(text.to_string())).filter(|t| !t.is_empty()),
                ));
            }
        };
        match lines.as_slice() {
            [one] if one.cells.len() == 1 => {
                for row in from.0..=to.0 {
                    for column in from.1..=to.1 {
                        put(row, column, &one.cells[0].text);
                    }
                }
            }
            lines => {
                for (n, line) in lines.iter().enumerate() {
                    for (m, cell) in line.cells.iter().enumerate() {
                        put(from.0 + n, from.1 + m, &cell.text);
                    }
                }
            }
        }
        if plural > 0 {
            acts.push(Act::Say(format!(
                "{plural} with a text for each number stay as they are: type those in the cell"
            )));
        }
        // An original that is emptied stays a line of the table.
        sets.retain(|(at, _, text)| *at > 0 || text.is_some());
        if !sets.is_empty() {
            let label = format!("Paste {} texts", sets.len());
            acts.push(Act::Set(sets, label));
        }
    }

    /// Takes the selected translations away; the keys and the originals stay.
    fn empty(&mut self, shown: &Shown<'_>, [from, to]: [(usize, usize); 2], acts: &mut Vec<Act>) {
        let mut sets = Vec::new();
        for &row in &shown.rows[from.0..=to.0] {
            let key = &shown.book.keys[row];
            for column in from.1.max(1)..=to.1 {
                let old = shown.book.tables[column - 1].text(key);
                if old.is_some() {
                    let new = (column == 1).then(|| Text::One(String::new()));
                    sets.push((column - 1, key.clone(), new));
                }
            }
        }
        if !sets.is_empty() {
            let label = if sets.len() == 1 {
                "Empty a text".into()
            } else {
                format!("Empty {} texts", sets.len())
            };
            acts.push(Act::Set(sets, label));
        }
    }

    /// The box over the cell that is typed in.
    fn typing(&mut self, ui: &Ui, table: &Response, place: &Place<'_>, shown: &Shown<'_>, acts: &mut Vec<Act>) {
        let Some(mut edit) = self.edit.take() else { return };
        let row = if self.adds {
            Some(shown.rows.len())
        } else {
            let key = shown.book.row(&edit.key);
            key.and_then(|key| shown.rows.iter().position(|r| *r == key))
        };
        let Some(row) = row else {
            self.adds = false;
            return;
        };
        let (left, right) = place.column(edit.column);
        let mut rect = Rect::from_x_y_ranges(left..=right, place.row(row));
        // It stays in sight when the table is moved under it.
        let inside = place.body.shrink2(vec2(0.0, 2.0));
        let x = rect
            .left()
            .clamp(inside.left(), (inside.right() - rect.width()).max(inside.left()));
        let y = rect
            .top()
            .clamp(inside.top(), (inside.bottom() - ROW).max(inside.top()));
        rect = Rect::from_min_size(pos2(x, y), rect.size());
        let went = edit.ui(ui, rect, place.body, shown.book, &mut self.written, shown.editor);
        let step = match went {
            None => {
                self.edit = Some(edit);
                return;
            }
            Some(Went::Back) => {
                self.adds = false;
                table.request_focus();
                return;
            }
            Some(Went::Stay) => (0, 0),
            Some(Went::Down) => (1, 0),
            Some(Went::Right) => (0, 1),
            Some(Went::Left) => (0, -1),
        };
        if went != Some(Went::Stay) {
            table.request_focus();
        }
        if edit.column == 0 {
            let name = edit.fields[0].1.trim().to_string();
            let new = std::mem::take(&mut self.adds);
            if name.is_empty() || name == edit.key {
                return;
            }
            if shown.book.row(&name).is_some() {
                acts.push(Act::Say(format!("There is a text \"{name}\" already")));
                self.go(&name, 0);
            } else if new {
                acts.push(Act::New(name));
            } else {
                acts.push(Act::Rename(edit.key.clone(), name));
            }
            return;
        }
        if let Some((text, label)) = edit.done(shown.book) {
            if let Some(other) = edit.overtaken(shown.book) {
                let other = other.line();
                acts.push(Act::Say(format!(
                    "{} was changed outside meanwhile, to \"{other}\". What you typed is there now; undo brings the other back",
                    edit.key
                )));
            }
            acts.push(Act::Set(vec![(edit.column - 1, edit.key.clone(), text)], label));
        }
        if went == Some(Went::Right) {
            self.next(shown);
        } else if step != (0, 0) {
            self.step(step, false, shown);
        }
    }
}

/// Where the rows and columns are in the window.
struct Place<'a> {
    space: Rect,
    body: Rect,
    key: f32,
    widths: &'a [f32],
}

impl Place<'_> {
    fn column(&self, column: usize) -> (f32, f32) {
        if column == 0 {
            return (self.body.left(), self.body.left() + self.key);
        }
        let left = self.space.left() + self.key + self.widths[..column - 1].iter().sum::<f32>();
        (left, left + self.widths[column - 1])
    }

    fn row(&self, row: usize) -> std::ops::RangeInclusive<f32> {
        let top = self.space.top() + row as f32 * ROW;
        top..=top + ROW
    }

    /// The row and the column at `at`.
    fn at(&self, at: Pos2) -> Option<(usize, usize)> {
        let row = ((at.y - self.space.top()) / ROW).max(0.0) as usize;
        if at.x < self.body.left() + self.key {
            return Some((row, 0));
        }
        let column = (1..=self.widths.len()).find(|c| at.x < self.column(*c).1)?;
        Some((row, column))
    }
}

/// What there is to say about a text, one line for each.
pub fn said(book: &Book, state: &State) -> String {
    let mut lines: Vec<String> = state.problems.iter().map(Problem::words).collect();
    if let Some(was) = &state.outdated {
        let was = Text::read(was).map(|t| t.line().into_owned()).unwrap_or_default();
        let title = book.tables.first().map_or("", |t| t.title.as_str());
        lines.push(format!("The original has changed since. It was: {was}  ({title})"));
    }
    lines.join("\n")
}

/// What the makers of the game call a language: the name it has for its
/// speakers may be in letters they can't read.
pub fn plain(title: &str, code: &str) -> String {
    crate::texts::names::english(code).unwrap_or(title).to_string()
}

/// The fonts of the project to choose from, and the engine's own.
pub fn font_menu(ui: &mut Ui, now: Option<&str>, fonts: &[String], mut chosen: impl FnMut(Option<String>)) {
    let mark = |on: bool| if on { icons::CHECK } else { "" };
    if widgets::menu_item(ui, mark(now.is_none()), "The engine's own", None, true).clicked() {
        chosen(None);
    }
    for font in fonts {
        if widgets::menu_item(ui, mark(now == Some(font)), font, None, true).clicked() {
            chosen(Some(font.clone()));
        }
    }
    if fonts.is_empty() {
        widgets::menu_item(ui, "", "Add a font to the project first", None, false);
    }
}

/// `text` in the middle of `rect`, cut where it is too long.
fn line(ui: &Ui, rect: Rect, text: &str, font: egui::FontId, color: Color32, right: bool) {
    line_with(ui.painter(), ui, rect, text, font, color, right);
}

fn line_with(
    painter: &egui::Painter,
    ui: &Ui,
    rect: Rect,
    text: &str,
    font: egui::FontId,
    color: Color32,
    right: bool,
) {
    // More than a row can show isn't laid out.
    let most = text.char_indices().nth(400).map_or(text.len(), |(at, _)| at);
    let mut job = egui::text::LayoutJob::simple_singleline(text[..most].to_string(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
    let galley = ui.ctx().fonts_mut(|fonts| fonts.layout_job(job));
    let x = if right {
        rect.right() - galley.size().x
    } else {
        rect.left()
    };
    painter.galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_that_is_gone_is_left() {
        let mut grid = Grid::default();
        grid.go("title.play", 2);
        grid.end = Some(("title.quit".into(), 2));
        grid.fit(&Book::default());
        assert_eq!(grid.place(), Some(("title.play", None)));
        assert_eq!(grid.end, Some(("title.quit".into(), 0)));
    }
}
