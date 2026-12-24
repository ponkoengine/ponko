//! The cells of a table. Its names stay in sight while the rest moves, and
//! only what can be seen is drawn.

use std::collections::{HashMap, HashSet};
use std::ops::RangeInclusive;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Event, EventFilter, FontId, Frame, Id, Key, Margin, Modifiers, Painter, Pos2,
    Rect, Response, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2,
};
use ponko::csv;

use super::{Set, Table};
use crate::panels::texts::text_box;
use crate::theme::{self, size, theme};
use crate::{icons, widgets};

const ROW: f32 = 26.0;
const HEAD: f32 = 28.0;
/// Between the edge of a cell and its text.
const EDGE: f32 = 8.0;
/// Where the numbers of the rows are.
const NUMBERS: f32 = 40.0;
const WIDTHS: RangeInclusive<f32> = 48.0..=900.0;

/// What somebody asks for in the table.
pub enum Act {
    Set(Vec<Set>),
    /// A new row behind this one.
    Row(usize),
    Column,
    Remove(usize, usize),
    Say(String),
}

struct Edit {
    at: (usize, usize),
    text: String,
    /// Set until it has the keys: whether all of it is marked then.
    begins: Option<bool>,
}

/// A row and a column of the table; row 0 has the names of the columns.
#[derive(Default)]
pub struct Grid {
    at: Option<(usize, usize)>,
    end: Option<(usize, usize)>,
    edit: Option<Edit>,
    /// By the names of the columns, where somebody dragged one.
    widths: HashMap<String, f32>,
    /// What the columns are wide by themselves, and of how long a text.
    usual: (usize, Vec<f32>),
    reveal: bool,
}

impl Grid {
    pub fn row(&self) -> Option<usize> {
        self.at.map(|(row, _)| row)
    }

    pub fn go(&mut self, row: usize, column: usize) {
        self.at = Some((row, column));
        self.end = None;
        self.reveal = true;
    }

    /// The first and the last cell that are selected.
    fn area(&self) -> Option<[(usize, usize); 2]> {
        let at = self.at?;
        let to = self.end.unwrap_or(at);
        Some([(at.0.min(to.0), at.1.min(to.1)), (at.0.max(to.0), at.1.max(to.1))])
    }

    fn widths(&mut self, ui: &Ui, table: &Table) -> Vec<f32> {
        if self.usual.0 != table.text.len() || self.usual.1.len() != table.columns {
            let longest = |column: usize| {
                let text = |row: usize| table.cell(row, column).lines().next().unwrap_or("");
                // A table with very many rows is judged by its first ones.
                let longest = (1..table.rows.len().min(2000))
                    .map(text)
                    .max_by_key(|t| t.chars().count());
                let wide = |text: &str, font: FontId| {
                    let text: String = text.chars().take(80).collect();
                    ui.ctx()
                        .fonts_mut(|f| f.layout_no_wrap(text, font, Color32::WHITE).size().x)
                };
                let head = wide(table.title(column), theme::medium(size::BODY)) + 8.0;
                let own = longest.map_or(0.0, |text| wide(text, theme::regular(size::BODY)));
                (head.max(own) + 2.0 * EDGE + 4.0).clamp(64.0, 320.0)
            };
            self.usual = (table.text.len(), (0..table.columns).map(longest).collect());
        }
        let of = |(column, usual): (usize, &f32)| self.widths.get(table.title(column)).copied().unwrap_or(*usual);
        self.usual.1.iter().enumerate().map(of).collect()
    }

    pub fn ui(&mut self, ui: &mut Ui, name: &str, table: &Table, wrong: &HashSet<usize>, acts: &mut Vec<Act>) {
        let t = theme(ui);
        let whole = ui.available_rect_before_wrap();
        ui.allocate_rect(whole, Sense::hover());
        let last = (table.rows.len().saturating_sub(1), table.columns.saturating_sub(1));
        for at in self.at.iter_mut().chain(&mut self.end) {
            *at = (at.0.min(last.0), at.1.min(last.1));
        }
        self.edit.take_if(|edit| edit.at.0 > last.0 || edit.at.1 > last.1);
        let widths = self.widths(ui, table);
        // The column with the names stays, and those before it.
        let fixed: f32 = NUMBERS + widths.iter().take(table.key + 1).sum::<f32>().min(whole.width() * 0.6);
        let head = Rect::from_min_size(whole.min, vec2(whole.width(), HEAD));
        let body = Rect::from_min_max(pos2(whole.left(), head.bottom()), whole.max);
        ui.painter().rect_filled(body, 0.0, t.field);
        let mut inside = ui.new_child(UiBuilder::new().max_rect(body).id_salt(("table", name)));
        inside.set_clip_rect(body.intersect(ui.clip_rect()));
        let mut place = Place {
            origin: body.min,
            body,
            fixed,
            first: table.key + 1,
            widths: &widths,
        };
        let mut scroll = ScrollArea::both().auto_shrink(false);
        if let (true, Some((row, column))) = (std::mem::take(&mut self.reveal), self.at) {
            let id = inside.make_persistent_id(egui::IdSalt::new("cells"));
            let now = egui::scroll_area::State::load(inside.ctx(), id)
                .unwrap_or_default()
                .unclamped_offset();
            let mut to = now;
            if let Some(row) = row.checked_sub(1) {
                let top = row as f32 * ROW;
                to.y = to.y.clamp((top + ROW * 2.0 - body.height()).max(0.0), top.max(0.0));
            }
            if column >= place.first {
                let (left, right) = place.column(column);
                let (left, right) = (left - body.left() - fixed, right - body.left());
                to.x = to.x.clamp((right + 12.0 - body.width()).max(0.0).min(left), left);
            }
            if to != now {
                scroll = scroll.scroll_offset(to);
            }
        }
        let count = table.rows.len().saturating_sub(1);
        let wide = fixed + widths.iter().skip(table.key + 1).sum::<f32>();
        let out = scroll.id_salt("cells").show_viewport(&mut inside, |ui, view| {
            let all = vec2(wide + 20.0, (count + 1) as f32 * ROW + 40.0).max(view.size());
            let (space, response) = ui.allocate_exact_size(all, Sense::click_and_drag());
            let info = || egui::WidgetInfo::labeled(egui::Role::Grid, true, format!("The table {name}"));
            response.widget_info(info);
            let first = (view.top() / ROW).max(0.0) as usize;
            let last = ((view.bottom() / ROW).ceil() as usize).min(count + 1);
            let place = Place {
                origin: space.min,
                ..place
            };
            self.pointer(ui, &response, &place, table, acts);
            self.rows(ui, &place, table, wrong, first + 1..last + 1);
            (response, space.min)
        });
        let (response, origin) = out.inner;
        place.origin = origin;
        self.head(ui, head, &place, table, acts);
        ui.painter()
            .vline(body.left() + fixed, whole.y_range(), Stroke::new(1.0, t.line));
        self.keys(ui, &response, table, acts);
        self.typing(ui, &response, head, &place, table, acts);
    }

    fn head(&mut self, ui: &mut Ui, head: Rect, place: &Place<'_>, table: &Table, acts: &mut Vec<Act>) {
        let t = theme(ui);
        ui.painter().rect_filled(head, 0.0, t.panel);
        ui.painter()
            .hline(head.x_range(), head.bottom(), Stroke::new(1.0, t.line));
        for column in 0..place.widths.len() {
            let (left, right) = place.column(column);
            let rect = Rect::from_x_y_ranges(left..=right, head.y_range());
            let seen = rect.intersect(place.sight(column, head));
            if seen.width() < 4.0 {
                continue;
            }
            let painter = ui.painter().with_clip_rect(seen.intersect(ui.clip_rect()));
            let id = ui.scope_id().with(("column", column));
            let response = ui.interact(seen.with_max_x(seen.right() - 6.0), id, Sense::click());
            let title = table.title(column).to_string();
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ColumnHeader, true, &title));
            if response.hovered() {
                painter.rect_filled(rect.shrink(2.0), CornerRadius::same(4), t.hover);
            }
            painter.vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0, t.line));
            let color = if table.is_note(column) { t.text_dim } else { t.text };
            let room = rect.shrink2(vec2(EDGE, 0.0));
            line(
                ui,
                &painter,
                room,
                &title,
                theme::medium(size::BODY),
                color,
                table.is_numbers(column),
            );
            if self.at.is_some_and(|at| at == (0, column)) {
                painter.rect_stroke(rect, 0.0, Stroke::new(1.5, t.accent), StrokeKind::Inside);
            }
            let hint = if column == table.key {
                "Names the rows: the game finds them by it. A double click renames the column"
            } else if table.is_note(column) {
                "Only for people: the game leaves out what begins with #"
            } else {
                "A field of each row. A double click renames it"
            };
            if response.double_clicked() {
                self.at = Some((0, column));
                self.edit = Some(Edit::new((0, column), title.clone(), true));
            } else if response.clicked() {
                // All of the column, for copying it.
                self.at = Some((1, column));
                self.end = Some((table.rows.len().saturating_sub(1).max(1), column));
                ui.memory_mut(|m| m.request_focus(ui.scope_id().with("cells")));
            }
            let response = response.on_hover_text(hint);
            egui::Popup::context_menu(&response).show(|ui| {
                ui.set_min_width(200.0);
                if widgets::menu_item(ui, icons::PENCIL_SIMPLE, "Rename", None, true).clicked() {
                    self.at = Some((0, column));
                    self.edit = Some(Edit::new((0, column), title.clone(), true));
                }
                let note = table.is_note(column);
                let text = if note { "For the Game" } else { "Only for People" };
                if widgets::menu_item(ui, icons::EYE, text, None, column != table.key).clicked() {
                    let new = if note {
                        title.trim_start_matches('#').trim().to_string()
                    } else {
                        format!("#{title}")
                    };
                    acts.push(Act::Set(vec![(0, column, new)]));
                }
            });
            let grip = Rect::from_center_size(pos2(rect.right() - 2.0, rect.center().y), vec2(8.0, rect.height()));
            let grip = ui.interact(grip.intersect(seen), id.with("grip"), Sense::click_and_drag());
            if grip.hovered() || grip.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                painter.vline(rect.right() - 1.0, rect.y_range(), Stroke::new(2.0, t.accent));
            }
            if grip.double_clicked() {
                self.widths.remove(&title);
            } else if grip.dragged() {
                let wide = (rect.width() + grip.drag_delta().x).clamp(*WIDTHS.start(), *WIDTHS.end());
                self.widths.insert(title, wide);
            }
        }
    }

    fn rows(&self, ui: &Ui, place: &Place<'_>, table: &Table, wrong: &HashSet<usize>, seen: std::ops::Range<usize>) {
        let t = theme(ui);
        let faint = Stroke::new(1.0, t.line.gamma_multiply(0.6));
        let area = self.area();
        // Those that move first, then the names over them.
        for column in (place.first..place.widths.len()).chain(0..place.first.min(place.widths.len())) {
            let (left, right) = place.column(column);
            let sight = place.sight(column, place.body);
            if right < sight.left() || left > sight.right() {
                continue;
            }
            let painter = ui.painter().with_clip_rect(sight.intersect(ui.clip_rect()));
            if column < place.first {
                painter.rect_filled(Rect::from_x_y_ranges(left..=right, place.body.y_range()), 0.0, t.panel);
            }
            painter.vline(right - 0.5, place.body.y_range(), faint);
            let numbers = table.is_numbers(column);
            for row in seen.clone().filter(|row| *row < table.rows.len()) {
                let rect = Rect::from_x_y_ranges(left..=right, place.row(row));
                let text = table.cell(row, column);
                let note = table.is_note(column) || table.is_note_row(row);
                let bad = column == table.key && wrong.contains(&row);
                if bad {
                    painter.rect_filled(rect, 0.0, t.error.gamma_multiply(0.12));
                }
                let color = if bad {
                    t.error
                } else if note {
                    t.text_faint
                } else {
                    t.text
                };
                let room = rect.shrink2(vec2(EDGE, 0.0));
                line(
                    ui,
                    &painter,
                    room,
                    &text.replace('\n', " ⏎ "),
                    theme::regular(size::BODY),
                    color,
                    numbers,
                );
            }
            if let Some([from, to]) = area.filter(|[from, to]| (from.1..=to.1).contains(&column) && to.0 > 0) {
                let y = *place.row(from.0.max(1)).start()..=*place.row(to.0).end();
                let rect = Rect::from_x_y_ranges(left..=right, y);
                if from != to {
                    painter.rect_filled(rect, 0.0, t.accent.gamma_multiply(0.14));
                }
                if self.at.is_some_and(|at| at.1 == column) {
                    let at = Rect::from_x_y_ranges(left..=right, place.row(self.row().unwrap_or(1)));
                    painter.rect_stroke(at, 0.0, Stroke::new(1.5, t.accent), StrokeKind::Inside);
                }
            }
        }
        let side = Rect::from_min_max(place.body.min, pos2(place.body.left() + NUMBERS, place.body.bottom()));
        let painter = ui.painter();
        painter.rect_filled(side, 0.0, t.panel);
        painter.vline(side.right() - 0.5, side.y_range(), faint);
        for row in seen {
            let y = place.row(row);
            painter.hline(
                place.body.x_range(),
                y.end() - 0.5,
                Stroke::new(1.0, t.line.gamma_multiply(0.45)),
            );
            let middle = pos2(side.right() - EDGE, (y.start() + y.end()) / 2.0);
            let font = theme::regular(size::SMALL);
            match table.rows.get(row) {
                Some(row) => drop(painter.text(middle, Align2::RIGHT_CENTER, row.number, font, t.text_faint)),
                None => {
                    let at = pos2(side.right() + EDGE, middle.y);
                    let text = format!("{}  New row", icons::PLUS);
                    painter.text(at, Align2::LEFT_CENTER, text, theme::regular(size::BODY), t.text_faint);
                }
            }
        }
    }

    fn pointer(&mut self, ui: &Ui, response: &Response, place: &Place<'_>, table: &Table, acts: &mut Vec<Act>) {
        if response.drag_started() || response.clicked() || response.secondary_clicked() {
            response.request_focus();
        }
        let point = response.interact_pointer_pos().or(response.hover_pos());
        let Some((row, column)) = point.and_then(|at| place.at(at)) else {
            return;
        };
        if row >= table.rows.len() {
            if response.clicked() && row == table.rows.len() && self.edit.is_none() {
                acts.push(Act::Row(row.saturating_sub(1)));
            }
            return;
        }
        // The number stands for the whole row.
        let (from, to) = match column {
            Some(column) => ((row, column), None),
            None => ((row, 0), Some((row, table.columns.saturating_sub(1)))),
        };
        let pressed = ui.input(|i| i.pointer.any_pressed()) && response.is_pointer_button_down_on();
        if pressed && ui.input(|i| i.pointer.secondary_down()) {
            let inside = |[a, b]: [(usize, usize); 2]| {
                (a.0..=b.0).contains(&row) && column.is_none_or(|column| (a.1..=b.1).contains(&column))
            };
            if !self.area().is_some_and(inside) {
                (self.at, self.end) = (Some(from), to);
            }
        } else if pressed {
            if ui.input(|i| i.modifiers.shift) && self.at.is_some() {
                self.end = Some(to.unwrap_or(from));
            } else {
                (self.at, self.end) = (Some(from), to);
            }
        } else if response.dragged_by(egui::PointerButton::Primary) && self.at.is_some() {
            self.end = Some(to.unwrap_or(from)).filter(|end| Some(*end) != self.at);
        } else if response.double_clicked()
            && let Some(column) = column
        {
            self.edit = Some(Edit::new((row, column), table.cell(row, column).to_string(), true));
        } else if response.hovered() {
            let problem = (column == Some(table.key)).then(|| table.problem(row)).flatten();
            let long = column
                .map(|column| table.cell(row, column))
                .filter(|text| text.contains('\n') || text.len() > 40);
            if let Some(text) = problem.as_deref().or(long) {
                response.clone().on_hover_text_at_pointer(text);
            }
        }
        response.context_menu(|ui| {
            ui.set_min_width(200.0);
            let Some([first, last]) = self.area().filter(|[first, _]| first.0 > 0) else {
                return;
            };
            if widgets::menu_item(ui, icons::PENCIL_SIMPLE, "Edit", None, first == last).clicked() {
                self.edit = Some(Edit::new(first, table.cell(first.0, first.1).to_string(), true));
            }
            if widgets::menu_item(ui, icons::PLUS, "New Row Below", None, true).clicked() {
                acts.push(Act::Row(last.0));
            }
            ui.separator();
            let text = match last.0 - first.0 {
                0 => "Delete the Row".to_string(),
                more => format!("Delete {} Rows", more + 1),
            };
            if widgets::menu_item(ui, icons::TRASH, &text, None, true).clicked() {
                acts.push(Act::Remove(first.0, last.0));
            }
        });
    }

    fn keys(&mut self, ui: &Ui, response: &Response, table: &Table, acts: &mut Vec<Act>) {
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
        let Some(area) = self.area() else {
            if table.rows.len() > 1 {
                self.at = Some((1, table.key));
            }
            return;
        };
        let at = self.at.unwrap_or_default();
        for event in ui.input(|i| i.events.clone()) {
            match event {
                Event::Copy | Event::Cut => {
                    ui.ctx().copy_text(copied(table, area));
                    if event == Event::Cut {
                        empty(table, area, acts);
                    }
                }
                Event::Paste(text) => paste(table, area, &text, acts),
                Event::Text(text) if !text.chars().any(char::is_control) => {
                    self.edit = Some(Edit::new(at, text, false));
                }
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => self.key(table, key, modifiers, area, acts),
                _ => {}
            }
            if self.edit.is_some() {
                break;
            }
        }
    }

    fn key(&mut self, table: &Table, key: Key, modifiers: Modifiers, area: [(usize, usize); 2], acts: &mut Vec<Act>) {
        let far = modifiers.command;
        let one = |by: isize| if far { by * isize::MAX } else { by };
        let step = match key {
            Key::ArrowUp => (one(-1), 0),
            Key::ArrowDown => (one(1), 0),
            Key::ArrowLeft => (0, one(-1)),
            Key::ArrowRight => (0, one(1)),
            Key::PageUp => (-20, 0),
            Key::PageDown => (20, 0),
            Key::Home => (-isize::MAX, 0),
            Key::End => (isize::MAX, 0),
            Key::Tab => (0, if modifiers.shift { -1 } else { 1 }),
            Key::Enter | Key::F2 if !modifiers.any() => {
                let at = self.at.unwrap_or_default();
                self.edit = Some(Edit::new(at, table.cell(at.0, at.1).to_string(), true));
                return;
            }
            Key::Delete | Key::Backspace => return empty(table, area, acts),
            Key::A if far => {
                self.at = Some((1, 0));
                self.end = Some((table.rows.len().saturating_sub(1), table.columns.saturating_sub(1)));
                return;
            }
            _ => return,
        };
        self.step(table, step, modifiers.shift && key != Key::Tab);
    }

    fn step(&mut self, table: &Table, by: (isize, isize), longer: bool) {
        let Some(at) = (if longer { self.end.or(self.at) } else { self.at }) else {
            return;
        };
        let row =
            at.0.saturating_add_signed(by.0)
                .clamp(1, table.rows.len().saturating_sub(1).max(1));
        let column = at.1.saturating_add_signed(by.1).min(table.columns.saturating_sub(1));
        if longer {
            self.end = Some((row, column)).filter(|end| Some(*end) != self.at);
        } else {
            self.go(row, column);
        }
    }

    /// The box over the cell that is typed in.
    fn typing(&mut self, ui: &Ui, cells: &Response, head: Rect, place: &Place<'_>, table: &Table, acts: &mut Vec<Act>) {
        let Some(edit) = &mut self.edit else { return };
        let (row, column) = edit.at;
        let (left, right) = place.column(column);
        let top = if row == 0 {
            head.top()
        } else {
            let last = (place.body.bottom() - ROW).max(place.body.top());
            place.row(row).start().clamp(place.body.top(), last)
        };
        let wide = (right - left).max(120.0);
        let left = left.clamp(place.body.left(), (place.body.right() - wide).max(place.body.left()));
        let t = theme(ui);
        let id = Id::unique("table typed");
        let mut went = None;
        if ui.memory(|m| m.has_focus(id)) {
            let pressed = |modifiers, key| ui.input_mut(|i| i.consume_key(modifiers, key));
            went = if pressed(Modifiers::SHIFT, Key::Tab) {
                Some(Some((0, -1)))
            } else if pressed(Modifiers::NONE, Key::Tab) {
                Some(Some((0, 1)))
            } else if pressed(Modifiers::NONE, Key::Escape) {
                self.edit = None;
                cells.request_focus();
                return;
            } else if ui.input(|i| i.modifiers.is_none()) && pressed(Modifiers::NONE, Key::Enter) {
                Some(Some((1, 0)))
            } else {
                None
            };
        }
        let area = egui::Area::new(id.with("area"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(left, top));
        let shown = area.show(ui.ctx(), |ui| {
            let frame = Frame::new()
                .fill(t.field)
                .stroke(Stroke::new(1.5, t.accent))
                .corner_radius(CornerRadius::same(2))
                .shadow(ui.visuals().popup_shadow)
                .inner_margin(Margin::symmetric(6, 3));
            frame.show(ui, |ui| {
                ui.set_width(wide - 15.0);
                let response = ui.add(text_box(&mut edit.text, id));
                if let Some(all) = edit.begins.take() {
                    response.request_focus();
                    let end = egui::text::CCursor::new(edit.text.chars().count());
                    let from = if all { egui::text::CCursor::new(0) } else { end };
                    let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                    state
                        .cursor
                        .set_char_range(Some(egui::text::CCursorRange::two(from, end)));
                    state.store(ui.ctx(), id);
                    ui.ctx().request_repaint();
                }
            });
        });
        let pressed = ui.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten());
        // Saving and closing the window count what is typed at this moment.
        let ends = ui.input(|i| (i.modifiers.command && i.key_down(Key::S)) || i.viewport().close_requested());
        if went.is_none() && (ends || pressed.is_some_and(|at| !shown.response.rect.contains(at))) {
            went = Some(None);
        }
        let Some(step) = went else { return };
        let Some(edit) = self.edit.take() else { return };
        if table.cell(row, column) != edit.text {
            acts.push(Act::Set(vec![(row, column, edit.text)]));
        }
        if let Some(step) = step {
            cells.request_focus();
            self.step(table, step, false);
        }
    }
}

impl Edit {
    const fn new(at: (usize, usize), text: String, all: bool) -> Self {
        Self {
            at,
            text,
            begins: Some(all),
        }
    }
}

impl Table {
    /// Whether the column has nothing but numbers, which stand at the right.
    fn is_numbers(&self, column: usize) -> bool {
        let number = |text: &str| {
            text.trim_end_matches('%')
                .replace(',', ".")
                .trim()
                .parse::<f64>()
                .is_ok()
        };
        let mut texts = (1..self.rows.len().min(60))
            .filter(|row| !self.is_note_row(*row))
            .map(|row| self.cell(row, column).trim())
            .filter(|text| !text.is_empty())
            .peekable();
        texts.peek().is_some() && texts.all(number)
    }
}

/// The cells from `from` to `to`, as spreadsheets take them.
fn copied(table: &Table, [from, to]: [(usize, usize); 2]) -> String {
    let row = |row: usize| {
        let cells: Vec<String> = (from.1..=to.1)
            .map(|column| match table.cell(row, column) {
                text if text.contains(['\t', '\n', '"']) => csv::cell(text).into_owned(),
                text => text.to_string(),
            })
            .collect();
        cells.join("\t")
    };
    (from.0..=to.0).map(row).collect::<Vec<_>>().join("\n")
}

/// Writes lines and columns from the first selected cell on; one single text
/// into all that are selected.
fn paste(table: &Table, [from, to]: [(usize, usize); 2], text: &str, acts: &mut Vec<Act>) {
    let lines = match csv::rows(text.trim_end_matches(['\r', '\n']), '\t') {
        Ok(lines) => lines,
        Err(why) => return acts.push(Act::Say(format!("That can't be pasted: {why}"))),
    };
    let mut sets: Vec<Set> = Vec::new();
    if let [one] = lines.as_slice()
        && let [cell] = one.cells.as_slice()
    {
        for row in from.0..=to.0 {
            sets.extend((from.1..=to.1).map(|column| (row, column, cell.text.clone())));
        }
    }
    let mut beyond = 0;
    if sets.is_empty() {
        for line in lines {
            let row = from.0 + line.number - 1;
            if row >= table.rows.len() {
                beyond += 1;
                continue;
            }
            let cells = line.cells.into_iter().enumerate();
            let cells = cells.map(|(n, cell)| (row, from.1 + n, cell.text));
            sets.extend(cells.filter(|(_, column, _)| *column < table.columns));
        }
    }
    if beyond > 0 {
        acts.push(Act::Say(format!(
            "{beyond} lines more than the table has rows were left out: add rows first"
        )));
    }
    sets.retain(|(row, column, text)| table.cell(*row, *column) != text);
    if !sets.is_empty() {
        acts.push(Act::Set(sets));
    }
}

fn empty(table: &Table, [from, to]: [(usize, usize); 2], acts: &mut Vec<Act>) {
    let mut sets = Vec::new();
    for row in from.0..=to.0 {
        let there = (from.1..=to.1).filter(|column| !table.cell(row, *column).is_empty());
        sets.extend(there.map(|column| (row, column, String::new())));
    }
    if !sets.is_empty() {
        acts.push(Act::Set(sets));
    }
}

/// Where the rows and columns are in the window.
#[derive(Clone, Copy)]
struct Place<'a> {
    /// Where the first row would begin, moved as the table is.
    origin: Pos2,
    body: Rect,
    /// How much at the left stays.
    fixed: f32,
    /// The first column that moves.
    first: usize,
    widths: &'a [f32],
}

impl Place<'_> {
    fn column(&self, column: usize) -> (f32, f32) {
        let left = if column < self.first {
            self.body.left() + NUMBERS + self.widths[..column].iter().sum::<f32>()
        } else {
            self.origin.x + self.fixed + self.widths[self.first..column].iter().sum::<f32>()
        };
        let right = left + self.widths[column];
        if column + 1 == self.first {
            return (left, right.min(self.body.left() + self.fixed));
        }
        (left, right)
    }

    /// The part of `within` where column `column` can be seen.
    fn sight(&self, column: usize, within: Rect) -> Rect {
        let edge = self.body.left() + self.fixed;
        if column < self.first {
            within.with_max_x(edge.min(within.right()))
        } else {
            within.with_min_x(edge.min(within.right()))
        }
    }

    /// Row 0 stands in the head.
    fn row(&self, row: usize) -> RangeInclusive<f32> {
        let top = self.origin.y + (row as f32 - 1.0) * ROW;
        top..=top + ROW
    }

    /// The row and the column at `at`; no column for the row's number.
    fn at(&self, at: Pos2) -> Option<(usize, Option<usize>)> {
        let row = ((at.y - self.origin.y) / ROW).max(0.0) as usize + 1;
        if at.x < self.body.left() + NUMBERS {
            return Some((row, None));
        }
        let fixed = at.x < self.body.left() + self.fixed;
        let mut all = if fixed {
            0..self.first.min(self.widths.len())
        } else {
            self.first..self.widths.len()
        };
        let column = all.find(|column| at.x < self.column(*column).1)?;
        Some((row, Some(column)))
    }
}

/// `text` in the middle of `rect`, cut where it is too long.
fn line(ui: &Ui, painter: &Painter, rect: Rect, text: &str, font: FontId, color: Color32, right: bool) {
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
