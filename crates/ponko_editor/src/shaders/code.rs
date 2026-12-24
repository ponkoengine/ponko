//! The text of a shader, to write in: with colors, numbers of the lines,
//! what is wrong beside the line it is in, and the words that fit.

use std::ops::Range;
use std::sync::Arc;

use eframe::egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Event, FontId, Galley, Id, Key, Modifiers, Order, Rect, RichText, ScrollArea,
    Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2, pos2, vec2,
};
use ponko::render::{ShaderKind, ShaderValues};

use super::check::Flaw;
use super::words::{self, Word};
use crate::theme::{self, Theme, size, space, theme};
use crate::widgets;

/// So wide is one step to the right.
const STEP: &str = "    ";
/// The most words that are offered at once.
const OFFERED: usize = 8;

/// The words that fit what is being typed.
struct Offer {
    typed: Range<usize>,
    words: Vec<Word>,
    picked: usize,
}

#[derive(Default)]
pub struct Code {
    /// The byte the cursor is at.
    pub cursor: usize,
    offer: Option<Offer>,
    /// The text that was laid out last, with whose colors and where a
    /// value is shown.
    galley: Option<(String, theme::Mode, f32, Arc<Galley>)>,
    /// A line that is to be seen, and the cursor put into it.
    pub go_to: Option<(u32, u32)>,
    /// It was clicked with the right button, here.
    pub asked_at: Option<usize>,
}

/// What came of a frame.
#[derive(Default)]
pub struct Done {
    pub changed: bool,
    /// Something ended that was typed, or the text was changed at once.
    pub step: bool,
}

fn font() -> FontId {
    theme::mono(12.5)
}

/// The character that byte `at` of `text` is.
fn chars(text: &str, at: usize) -> usize {
    text[..at.min(text.len())].chars().count()
}

fn bytes(text: &str, at: usize) -> usize {
    text.char_indices().nth(at).map_or(text.len(), |(i, _)| i)
}

/// The colors of the code: of comments, numbers, what the language has,
/// types and functions.
struct Colors {
    comment: Color32,
    number: Color32,
    keyword: Color32,
    kind: Color32,
    call: Color32,
    text: Color32,
}

impl Colors {
    fn of(t: &Theme) -> Self {
        Self {
            comment: t.text_faint,
            number: t.kind_light,
            keyword: t.kind_group,
            kind: t.kind_2d,
            call: t.kind_3d,
            text: t.text,
        }
    }
}

fn color(colors: &Colors, word: &str, called: bool) -> Color32 {
    const KEYWORDS: [&str; 22] = [
        "fn",
        "let",
        "var",
        "const",
        "return",
        "if",
        "else",
        "for",
        "while",
        "loop",
        "break",
        "continue",
        "discard",
        "struct",
        "switch",
        "case",
        "default",
        "true",
        "false",
        "private",
        "continuing",
        "override",
    ];
    const TYPES: [&str; 5] = ["f32", "i32", "u32", "bool", "array"];
    let is_type = TYPES.contains(&word)
        || ["vec2", "vec3", "vec4", "mat", "texture_"]
            .iter()
            .any(|start| word.starts_with(start))
        || word.starts_with(|c: char| c.is_ascii_uppercase());
    if word.starts_with(|c: char| c.is_ascii_digit()) {
        colors.number
    } else if KEYWORDS.contains(&word) {
        colors.keyword
    } else if is_type {
        colors.kind
    } else if called {
        colors.call
    } else {
        colors.text
    }
}

fn job(text: &str, t: &Theme) -> LayoutJob {
    let colors = Colors::of(t);
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    job.keep_trailing_whitespace = true;
    let mut add = |piece: &str, color| {
        if !piece.is_empty() {
            job.append(piece, 0.0, TextFormat::simple(font(), color));
        }
    };
    for line in text.split_inclusive('\n') {
        let (code, comment) = line.find("//").map_or((line, ""), |i| line.split_at(i));
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let mut rest = code;
        while let Some(first) = rest.chars().next() {
            let word = is_word(first);
            // 0.5 is one number.
            let number = first.is_ascii_digit();
            let end = rest
                .find(|c: char| {
                    if word {
                        !(is_word(c) || number && c == '.')
                    } else {
                        is_word(c)
                    }
                })
                .unwrap_or(rest.len());
            let piece = &rest[..end];
            rest = &rest[end..];
            let shown = if word {
                color(&colors, piece, rest.starts_with('('))
            } else {
                t.text_dim
            };
            add(piece, shown);
        }
        // A range or a help is more than a comment.
        let says = comment.starts_with("///") || comment.trim_start_matches('/').trim_start().starts_with("value");
        add(comment, if says { t.text_dim } else { colors.comment });
    }
    if text.is_empty() {
        job.append("", 0.0, TextFormat::simple(font(), t.text));
    }
    job
}

impl Code {
    /// Shows `text` in all of `ui`. `name` keeps its place apart from others.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        name: &str,
        text: &mut String,
        kind: Option<ShaderKind>,
        values: &ShaderValues,
        flaws: &[Flaw],
    ) -> Done {
        let t = theme(ui);
        let id = Id::unique(("shader code", name));
        let mut done = Done::default();
        let focused = ui.memory(|m| m.has_focus(id));
        if focused {
            done = self.keys(ui, id, text, kind, values);
        }
        let gutter = 46.0;
        // What the panels around it have left.
        let whole = ui.available_rect_before_wrap();
        ui.painter().rect_filled(whole, CornerRadius::ZERO, t.field);
        let scroll = ScrollArea::both().auto_shrink(false).id_salt(("shader", name));
        scroll.show(ui, |ui| {
            let origin = ui.cursor().min;
            let scale = ui.ctx().pixels_per_point();
            let kept = &mut self.galley;
            let mut lay = |ui: &Ui, text: &dyn egui::TextBuffer, _: f32| {
                let text = text.as_str();
                if let Some((of, mode, at, galley)) = kept.as_ref()
                    && (of, *mode, *at) == (&text.to_string(), t.mode, scale)
                {
                    return galley.clone();
                }
                let galley = ui.fonts_mut(|f| f.layout_job(job(text, &t)));
                *kept = Some((text.to_string(), t.mode, scale, galley.clone()));
                galley
            };
            // Room for what is said at the right of the longest line.
            let long = lay(ui, &text.as_str(), 0.0).size().x;
            let wide = (long + 320.0).max(whole.width() - gutter - 12.0);
            let rows = ((whole.height() - 16.0) / ui.text_style_height(&egui::TextStyle::Monospace)).max(4.0) as usize;
            let at = Rect::from_min_size(origin + vec2(gutter, 6.0), vec2(wide, 10.0));
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(at));
            let marks = inner.painter().add(egui::Shape::Noop);
            let edit = TextEdit::multiline(text)
                .id(id)
                .font(font())
                .lock_focus(true)
                .frame(egui::Frame::new())
                .margin(egui::Margin::ZERO)
                .desired_width(wide)
                .desired_rows(rows)
                .layouter(&mut lay)
                .show(&mut inner);
            let response = edit.response.response;
            if response.changed() {
                done.changed = true;
                self.look(text, edit.cursor_range, kind, values, false);
            } else if let Some(range) = edit.cursor_range {
                let now = bytes(text, range.primary.index.0);
                if now != self.cursor {
                    self.cursor = now;
                    if self
                        .offer
                        .as_ref()
                        .is_some_and(|o| !(o.typed.start..=o.typed.end).contains(&now))
                    {
                        self.offer = None;
                    }
                }
            }
            if response.lost_focus() {
                self.offer = None;
            }
            let (galley, from) = (edit.galley, edit.galley_pos);
            if response.secondary_clicked()
                && let Some(at) = response.interact_pointer_pos()
            {
                self.asked_at = Some(bytes(text, galley.cursor_from_pos(at - from).index.0));
            }
            let end = (response.rect.bottom() + 12.0).max(origin.y + whole.height());
            ui.allocate_rect(
                Rect::from_min_max(origin, pos2(from.x + wide, end.min(response.rect.bottom() + 12.0))),
                Sense::hover(),
            );
            self.rows(ui, &t, &galley, from, whole, gutter, flaws, marks, focused);
            if let Some((line, column)) = self.go_to.take() {
                let start = text
                    .split_inclusive('\n')
                    .take(line as usize - 1)
                    .map(|l| l.chars().count())
                    .sum::<usize>();
                let within = text.lines().nth(line as usize - 1).map_or(0, |l| l.chars().count());
                let at = CCursor::new(start + (column as usize - 1).min(within));
                self.cursor = bytes(text, at.index.0);
                let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                state.cursor.set_char_range(Some(CCursorRange::one(at)));
                TextEdit::store_state(ui.ctx(), id, state);
                ui.memory_mut(|m| m.request_focus(id));
                let spot = galley.pos_from_cursor(at).translate(from.to_vec2());
                ui.scroll_to_rect(spot.expand2(vec2(60.0, 80.0)), None);
            }
            if focused {
                self.offers(ui, &t, &galley, from, id, text, &mut done);
            }
        });
        done
    }

    /// The numbers of the lines, and what is wrong beside them.
    #[expect(clippy::too_many_arguments)]
    fn rows(
        &self,
        ui: &Ui,
        t: &Theme,
        galley: &Galley,
        from: egui::Pos2,
        whole: Rect,
        gutter: f32,
        flaws: &[Flaw],
        marks: egui::layers::ShapeIdx,
        focused: bool,
    ) {
        let painter = ui.painter();
        let left = ui.clip_rect().left();
        let strip = Rect::from_min_max(pos2(left, whole.top()), pos2(left + gutter - 8.0, whole.bottom()));
        let mut behind = Vec::new();
        let small = theme::mono(size::SMALL);
        let mut numbers = Vec::new();
        for (n, row) in galley.rows.iter().enumerate() {
            let line = n as u32 + 1;
            let rect = row.rect().translate(from.to_vec2());
            if rect.bottom() < whole.top() || rect.top() > whole.bottom() {
                continue;
            }
            let here: Vec<&Flaw> = flaws.iter().filter(|f| f.line == line).collect();
            let color = if here.is_empty() { t.text_faint } else { t.error };
            numbers.push((pos2(left + gutter - 16.0, rect.center().y), line, color));
            let Some(first) = here.first() else { continue };
            let band = Rect::from_min_max(pos2(left, rect.top()), pos2(whole.right(), rect.bottom()));
            behind.push(egui::Shape::rect_filled(
                band,
                CornerRadius::ZERO,
                t.error.gamma_multiply(0.10),
            ));
            for flaw in &here {
                let at = row.x_offset((flaw.column as usize - 1).into()) + rect.left();
                let to = (at + 16.0).max(at).min(rect.right().max(at + 7.0));
                painter.hline(at..=to, rect.bottom() - 1.0, Stroke::new(1.5, t.error));
            }
            // Beside the line, as far as there is room; all of it under the
            // pointer and below the code.
            let start = rect.right() + 22.0;
            let mut said = first.text.lines().next().unwrap_or("").to_string();
            if here.len() > 1 {
                said += &format!("  (and {} more)", here.len() - 1);
            }
            let galley = painter.layout_no_wrap(said, theme::regular(size::SMALL), t.error);
            let place = Rect::from_min_size(pos2(start, rect.center().y - galley.size().y / 2.0), galley.size());
            painter.galley(place.min, galley, t.error);
            let more: Vec<String> = here
                .iter()
                .map(|f| format!("{}\n{}", f.text, f.more).trim().to_string())
                .collect();
            let id = ui.scope_id().with(("flaw", line));
            ui.interact(place, id, Sense::hover()).on_hover_text(more.join("\n\n"));
        }
        if focused && let Some(row) = galley.rows.get(self.line_of(galley)) {
            let rect = row.rect().translate(from.to_vec2());
            let band = Rect::from_min_max(pos2(left, rect.top()), pos2(whole.right(), rect.bottom()));
            behind.insert(
                0,
                egui::Shape::rect_filled(band, CornerRadius::ZERO, t.hover.gamma_multiply(0.35)),
            );
        }
        painter.set(marks, egui::Shape::Vec(behind));
        // The numbers stay where they are when long lines are looked at.
        if from.x - gutter < left - 1.0 {
            painter.rect_filled(strip, CornerRadius::ZERO, t.field);
        }
        for (at, line, color) in numbers {
            painter.text(at, Align2::RIGHT_CENTER, line, small.clone(), color);
        }
    }

    fn line_of(&self, galley: &Galley) -> usize {
        galley
            .text()
            .get(..self.cursor)
            .map_or(0, |before| before.matches('\n').count())
    }

    /// Looks for words that fit at the cursor; `asked` for them, also
    /// without a letter.
    fn look(
        &mut self,
        text: &str,
        range: Option<CCursorRange>,
        kind: Option<ShaderKind>,
        values: &ShaderValues,
        asked: bool,
    ) {
        self.offer = None;
        let Some(range) = range.filter(CCursorRange::is_empty) else {
            return;
        };
        self.cursor = bytes(text, range.primary.index.0);
        let kind = kind.unwrap_or(ShaderKind::Material);
        let (typed, words) = words::fitting(text, self.cursor, kind, values);
        let after_point = text[..typed.start].ends_with('.');
        let enough = asked || after_point || typed.len() >= 2;
        let whole = words.len() == 1 && words[0].name == text[typed.clone()];
        if enough && !words.is_empty() && !whole {
            self.offer = Some(Offer {
                typed,
                words,
                picked: 0,
            });
        }
    }

    /// The keys that a text box doesn't know, before it sees them.
    fn keys(&mut self, ui: &Ui, id: Id, text: &mut String, kind: Option<ShaderKind>, values: &ShaderValues) -> Done {
        let mut done = Done::default();
        let Some(mut state) = TextEdit::load_state(ui.ctx(), id) else {
            return done;
        };
        let Some(range) = state.cursor.char_range() else {
            return done;
        };
        let pressed = |modifiers, key| ui.input_mut(|i| i.consume_key(modifiers, key));
        if let Some(offer) = &mut self.offer {
            let many = offer.words.len().min(OFFERED);
            if pressed(Modifiers::NONE, Key::ArrowDown) {
                offer.picked = (offer.picked + 1) % many;
            } else if pressed(Modifiers::NONE, Key::ArrowUp) {
                offer.picked = (offer.picked + many - 1) % many;
            } else if pressed(Modifiers::NONE, Key::Escape) {
                self.offer = None;
            } else if pressed(Modifiers::NONE, Key::Tab) || pressed(Modifiers::NONE, Key::Enter) {
                self.take(ui.ctx(), id, text);
                done.changed = true;
                return done;
            }
        }
        if pressed(Modifiers::CTRL, Key::Space) {
            self.look(text, Some(range), kind, values, true);
            return done;
        }
        let ends = range.as_sorted_char_range();
        let (from, to) = (bytes(text, ends.start.0), bytes(text, ends.end.0));
        let mut put = |text: &mut String, at: Range<usize>, new: &str, cursor: CCursorRange| {
            text.replace_range(at, new);
            state.cursor.set_char_range(Some(cursor));
        };
        let one = |at: usize| CCursorRange::one(CCursor::new(at));
        let line = text[..from].rfind('\n').map_or(0, |i| i + 1);
        let indent = |line: &str| line.len() - line.trim_start_matches(' ').len();
        let start = ends.start.0;
        if pressed(Modifiers::NONE, Key::Enter) {
            let deep = indent(&text[line..from]);
            let opens = text[line..from].trim_end().ends_with('{');
            let mut new = format!("\n{}", " ".repeat(deep));
            if opens {
                new += STEP;
            }
            let at = start + new.len();
            if opens && text[to..].starts_with('}') {
                new += &format!("\n{}", " ".repeat(deep));
            }
            put(text, from..to, &new, one(at));
            (done.changed, done.step) = (true, true);
        } else if pressed(Modifiers::SHIFT, Key::Tab) || pressed(Modifiers::COMMAND, Key::OpenBracket) {
            self.shift(text, line, from, to, &mut state, |l| {
                l.strip_prefix(STEP)
                    .unwrap_or_else(|| l.trim_start_matches(' '))
                    .to_string()
            });
            (done.changed, done.step) = (true, true);
        } else if from != to && pressed(Modifiers::NONE, Key::Tab) || pressed(Modifiers::COMMAND, Key::CloseBracket) {
            self.shift(text, line, from, to, &mut state, |l| format!("{STEP}{l}"));
            (done.changed, done.step) = (true, true);
        } else if pressed(Modifiers::NONE, Key::Tab) {
            let wide = STEP.len() - (from - line) % STEP.len();
            put(text, from..to, &STEP[..wide], one(start + wide));
            done.changed = true;
        } else if pressed(Modifiers::COMMAND, Key::Slash) {
            let end = text[to..].find('\n').map_or(text.len(), |i| to + i);
            let off = text[line..end]
                .lines()
                .filter(|l| !l.trim().is_empty())
                .all(|l| l.trim_start().starts_with("//"));
            self.shift(text, line, from, to, &mut state, |l| {
                let deep = indent(l);
                match l[deep..].strip_prefix("//").filter(|_| off) {
                    Some(rest) => format!("{}{}", &l[..deep], rest.strip_prefix(' ').unwrap_or(rest)),
                    None if l.trim().is_empty() || off => l.to_string(),
                    None => format!("{}// {}", &l[..deep], &l[deep..]),
                }
            });
            (done.changed, done.step) = (true, true);
        } else if from == to && from > line && text[line..from].trim().is_empty() {
            // A brace that closes goes back to where the one that opened is.
            let closes = |e: &Event| matches!(e, Event::Text(typed) if typed == "}");
            if ui.input(|i| i.events.iter().any(closes)) {
                ui.input_mut(|i| i.events.retain(|e| !closes(e)));
                let back = (from - line).min(STEP.len());
                put(text, from - back..to, "}", one(start - back + 1));
                done.changed = true;
            }
        }
        if done.changed {
            self.offer = None;
            TextEdit::store_state(ui.ctx(), id, state);
        }
        done
    }

    /// Changes the marked lines each with `by`, and keeps them marked.
    #[expect(clippy::unused_self)]
    fn shift(
        &self,
        text: &mut String,
        line: usize,
        from: usize,
        to: usize,
        state: &mut egui::text_edit::TextEditState,
        by: impl Fn(&str) -> String,
    ) {
        let last = if to > from && text[..to].ends_with('\n') {
            to - 1
        } else {
            to
        };
        let end = text[last..].find('\n').map_or(text.len(), |i| last + i);
        let new: Vec<String> = text[line..end].split('\n').map(by).collect();
        let new = new.join("\n");
        let (start, long) = (chars(text, line), new.chars().count());
        let grown = new.len() as isize - (end - line) as isize;
        text.replace_range(line..end, &new);
        let range = if from == to {
            let at = chars(text, (from as isize + grown).max(line as isize) as usize);
            CCursorRange::one(CCursor::new(at))
        } else {
            CCursorRange::two(CCursor::new(start), CCursor::new(start + long))
        };
        state.cursor.set_char_range(Some(range));
    }

    /// Writes the picked word instead of what was typed.
    fn take(&mut self, ctx: &egui::Context, id: Id, text: &mut String) {
        let Some(offer) = self.offer.take() else { return };
        let Some(word) = offer.words.get(offer.picked) else {
            return;
        };
        text.replace_range(offer.typed.clone(), &word.name);
        self.cursor = offer.typed.start + word.name.len();
        let calls = word.sign.starts_with('(') && !text[self.cursor..].starts_with('(');
        if calls {
            text.insert_str(self.cursor, "()");
            self.cursor += 1;
        }
        let mut state = TextEdit::load_state(ctx, id).unwrap_or_default();
        let at = CCursor::new(chars(text, self.cursor));
        state.cursor.set_char_range(Some(CCursorRange::one(at)));
        TextEdit::store_state(ctx, id, state);
        ctx.memory_mut(|m| m.request_focus(id));
    }

    /// The words that fit, in a list below the cursor.
    #[expect(clippy::too_many_arguments)]
    fn offers(
        &mut self,
        ui: &Ui,
        t: &Theme,
        galley: &Galley,
        from: egui::Pos2,
        id: Id,
        text: &mut String,
        done: &mut Done,
    ) {
        let Some(offer) = &mut self.offer else { return };
        let at = CCursor::new(chars(text, offer.typed.start));
        let at = galley.pos_from_cursor(at).translate(from.to_vec2());
        if !ui.clip_rect().intersects(at.expand(1.0)) {
            return;
        }
        let mut taken = false;
        let area = egui::Area::new(id.with("words"))
            .order(Order::Foreground)
            .fixed_pos(at.left_bottom() + vec2(-8.0, 4.0))
            .constrain_to(ui.ctx().content_rect());
        area.show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).inner_margin(4.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                ui.set_width(330.0);
                for (i, word) in offer.words.iter().take(OFFERED).enumerate() {
                    let (rect, line) = ui.allocate_exact_size(vec2(330.0, space::ROW - 3.0), Sense::click());
                    let on = i == offer.picked;
                    if on || line.hovered() {
                        let fill = if on { t.selected } else { t.hover };
                        ui.painter().rect_filled(rect, CornerRadius::same(space::ROUND), fill);
                    }
                    let name = ui.painter().text(
                        rect.left_center() + vec2(8.0, 0.0),
                        Align2::LEFT_CENTER,
                        &word.name,
                        font(),
                        t.text,
                    );
                    let room = Rect::from_min_max(pos2(name.right() + 10.0, rect.top()), rect.max - vec2(8.0, 0.0));
                    ui.painter().with_clip_rect(room).text(
                        room.left_center(),
                        Align2::LEFT_CENTER,
                        &word.sign,
                        theme::mono(size::SMALL),
                        t.text_faint,
                    );
                    // Not a click: the text box would lose the keys.
                    if line.is_pointer_button_down_on() {
                        offer.picked = i;
                        taken = true;
                    }
                }
                let about = offer.words.get(offer.picked).map_or("", |word| word.about.as_str());
                if !about.is_empty() {
                    ui.add_space(4.0);
                    ui.separator();
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(8.0);
                        ui.label(RichText::new(about).size(size::SMALL).color(t.text_dim));
                    });
                    ui.add_space(2.0);
                }
            });
        });
        if taken {
            self.take(ui.ctx(), id, text);
            done.changed = true;
        }
    }
}

/// The list of all that is wrong, below the code; the one that was clicked.
pub fn list(ui: &mut Ui, flaws: &[Flaw]) -> Option<(u32, u32)> {
    let t = theme(ui);
    let mut to = None;
    for (i, flaw) in flaws.iter().take(5).enumerate() {
        let wide = ui.available_width();
        let (rect, response) = ui.allocate_exact_size(vec2(wide, space::ROW), Sense::click());
        if response.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::ZERO, t.hover);
        }
        let place = format!("Line {}", flaw.line);
        let at = rect.left_center() + vec2(12.0, 0.0);
        let icon = ui.painter().text(
            at,
            Align2::LEFT_CENTER,
            crate::icons::X_CIRCLE,
            theme::regular(size::BODY),
            t.error,
        );
        let at = pos2(icon.right() + 8.0, rect.center().y);
        let line = ui
            .painter()
            .text(at, Align2::LEFT_CENTER, place, theme::medium(size::SMALL), t.text_dim);
        let room = Rect::from_min_max(pos2(line.right() + 10.0, rect.top()), rect.max - vec2(10.0, 0.0));
        crate::fields::field_text(ui, room, flaw.text.lines().next().unwrap_or(""), t.text);
        let all = format!("{}\n{}", flaw.text, flaw.more);
        if response.on_hover_text(all.trim()).clicked() {
            to = Some((flaw.line, flaw.column));
        }
        if i == 4 && flaws.len() > 5 {
            let more = format!("and {} more", flaws.len() - 5);
            ui.horizontal(|ui| {
                ui.add_space(14.0);
                ui.label(RichText::new(more).size(size::SMALL).color(t.text_faint));
            });
        }
    }
    to
}

/// What the word at the cursor is, in one line; whether its value is to be
/// shown as a color.
pub fn about(ui: &mut Ui, word: Option<&Word>, name: &str, can_show: bool) -> bool {
    let t = theme(ui);
    let mut show = false;
    ui.horizontal(|ui| {
        ui.set_height(space::ROW);
        ui.add_space(12.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(8.0);
            if can_show {
                let text = format!("{}  Show as a Color", crate::icons::EYE);
                let help = format!("Draws what {name} is on every pixel, to see what the code works out");
                show = widgets::small_button(ui, &text).on_hover_text(help).clicked();
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let Some(word) = word else {
                    let text = "Click a word to read what it is. Ctrl+Space shows all that fit";
                    ui.label(RichText::new(text).size(size::SMALL).color(t.text_faint));
                    return;
                };
                ui.label(RichText::new(&word.name).font(theme::mono(size::SMALL)).color(t.text));
                ui.label(
                    RichText::new(&word.sign)
                        .font(theme::mono(size::SMALL))
                        .color(t.text_faint),
                );
                let about = RichText::new(&word.about).size(size::SMALL).color(t.text_dim);
                ui.add(egui::Label::new(about).truncate());
            });
        });
    });
    show
}

/// A line around something that isn't as the code says.
pub fn corner(ui: &Ui, rect: Rect, color: Color32) {
    let side = 26.0;
    let at = rect.right_top();
    let points = vec![at, at - vec2(side, 0.0), at + vec2(0.0, side)];
    ui.painter()
        .add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
    ui.painter()
        .rect_stroke(rect, CornerRadius::ZERO, Stroke::new(1.5, color), StrokeKind::Inside);
}
