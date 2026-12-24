//! Text that the engine writes in the table, as the game does: what runs
//! from right to left, which the editor's own letters can't.

use eframe::egui::{self, Color32, Painter, Pos2, Rect, Shape, TextEdit, Ui, pos2, vec2};
use ponko::prelude::Vec2 as Point;

use crate::editor::Editor;
use crate::preview::{color, look};
use crate::stage::{Stage, Words};
use crate::texts::{Table, is_from_right};
use crate::theme::theme;
use crate::view::Camera;

/// The height of a line.
const LINE: f32 = 17.0;

#[derive(Default)]
pub struct Written {
    stage: Option<Stage>,
    /// Why there is none.
    failed: bool,
    body: Option<(Rect, Painter, egui::layers::ShapeIdx)>,
    words: Vec<Words>,
    /// The boxes that are typed in: they are under the table in the picture.
    boxes: Vec<(Rect, Painter, egui::layers::ShapeIdx, f32)>,
    below: f32,
}

impl Written {
    /// A new frame, with a table in `body`.
    pub fn begin(&mut self, ui: &Ui, body: Rect) {
        self.words.clear();
        self.boxes.clear();
        self.below = body.height();
        let painter = ui.painter().with_clip_rect(body);
        let under = painter.add(Shape::Noop);
        self.body = Some((body, painter, under));
    }

    /// Writes one line of `table` in `room`.
    pub fn add(&mut self, text: &str, room: Rect, table: &Table, text_color: Color32) {
        let Some((body, ..)) = &self.body else { return };
        let from_right = is_from_right(text);
        let x = if from_right { room.right() } else { room.left() };
        self.words.push(Words {
            text: text.to_string(),
            at: Point::new(x - body.left(), room.center().y - LINE / 2.0 - body.top()),
            size: LINE,
            color: color(text_color),
            from_right,
            font: table.font.clone(),
            width: Some(room.width()),
        });
    }

    fn stage(&mut self, editor: &Editor) -> Option<&mut Stage> {
        if self.stage.is_none() && !self.failed {
            let assets = editor.project.as_ref().map(crate::project::Project::assets_folder);
            let made = editor
                .gpu
                .as_ref()
                .and_then(|gpu| Stage::new(gpu, assets.as_deref()).ok());
            self.failed = made.is_none();
            self.stage = made;
        }
        self.stage.as_mut()
    }

    /// A box to type in what runs from right to left: egui has the keys, the
    /// clipboard and what is selected, the engine the letters and the caret.
    pub fn typed(
        &mut self,
        ui: &mut Ui,
        editor: &Editor,
        text: &mut String,
        id: egui::Id,
        table: &Table,
    ) -> egui::Response {
        let t = theme(ui);
        // Left is where the text goes on.
        ui.input_mut(|i| {
            for event in &mut i.events {
                if let egui::Event::Key { key, .. } = event {
                    *key = match *key {
                        egui::Key::ArrowLeft => egui::Key::ArrowRight,
                        egui::Key::ArrowRight => egui::Key::ArrowLeft,
                        other => other,
                    };
                }
            }
        });
        let high = LINE * text.split('\n').count() as f32;
        let response = ui
            .scope(|ui| {
                let visuals = ui.visuals_mut();
                visuals.text_cursor.stroke.color = Color32::TRANSPARENT;
                visuals.text_cursor.preview = false;
                visuals.selection.bg_fill = Color32::TRANSPARENT;
                let edit = super::typed::text_box(text, id)
                    .text_color(Color32::TRANSPARENT)
                    .min_size(vec2(0.0, high));
                ui.add(edit)
            })
            .inner;
        let rect = response.rect;
        let painter = ui.painter().clone();
        let under = painter.add(Shape::Noop);
        let top = self.below;
        self.boxes.push((rect, painter.clone(), under, top));
        self.below += rect.height();
        let font = table.font.clone();
        let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        let range = state.cursor.char_range();
        let byte = |index: usize| text.char_indices().nth(index).map_or(text.len(), |(at, _)| at);
        let caret = range.map(|r| (byte(r.primary.index.into()), byte(r.secondary.index.into())));
        let press = response
            .interact_pointer_pos()
            .filter(|_| response.is_pointer_button_down_on());
        let mut at = 0;
        let mut hit = None;
        for (n, line) in text.split('\n').enumerate() {
            let y = rect.top() + n as f32 * LINE;
            let own = at..=at + line.len();
            let Some(stage) = self.stage(editor) else { break };
            let right = Text {
                line,
                font: font.as_deref(),
            };
            let wide = right.wide(stage);
            // The end that is typed at stays in the box.
            let mut left = rect.right() - 2.0 - wide;
            if let Some((now, _)) = caret.filter(|(now, _)| own.contains(now)) {
                let x = left + right.caret(stage, now - at);
                left += (rect.left() + 2.0 - x).max(0.0);
            }
            if let Some((now, other)) = caret.filter(|_| response.has_focus()) {
                let (first, last) = (now.min(other), now.max(other));
                if first < last && first <= *own.end() && last >= *own.start() {
                    let from = first.max(at) - at;
                    let to = last.min(at + line.len()) - at;
                    let (a, b) = (right.caret(stage, from), right.caret(stage, to));
                    let mark = Rect::from_x_y_ranges(left + a.min(b)..=left + a.max(b), y..=y + LINE);
                    painter.rect_filled(mark.intersect(rect), 0.0, t.accent.gamma_multiply(0.3));
                } else if own.contains(&now) {
                    let x = left + right.caret(stage, now - at);
                    painter.vline(x, y + 1.0..=y + LINE - 1.0, egui::Stroke::new(1.5, t.text));
                }
            }
            if let Some(press) = press.filter(|p| p.y < y + LINE && hit.is_none()) {
                hit = Some(at + right.spot(stage, press.x - left));
            }
            self.words.push(Words {
                text: line.to_string(),
                at: Point::new(left - rect.left(), top + n as f32 * LINE),
                size: LINE,
                color: color(t.text),
                from_right: false,
                font: font.clone(),
                width: None,
            });
            at += line.len() + 1;
        }
        // Where the pointer is among the engine's letters.
        if let Some(hit) = hit.or(press.map(|_| text.len())) {
            let index = text[..hit].chars().count();
            let now = egui::text::CCursor::new(index);
            let begins = ui.input(|i| i.pointer.any_pressed()) && !ui.input(|i| i.modifiers.shift);
            let other = if begins {
                now
            } else {
                range.map_or(now, |r| r.secondary)
            };
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::two(other, now)));
            state.store(ui.ctx(), id);
        }
        response
    }

    /// Has the engine write what was added.
    pub fn end(&mut self, ui: &Ui, editor: &Editor) {
        let Some((body, painter, under)) = self.body.take() else {
            return;
        };
        if self.words.is_empty() {
            return;
        }
        let back = theme(ui).field;
        let wide = self
            .boxes
            .iter()
            .map(|(rect, ..)| rect.width())
            .fold(body.width(), f32::max);
        let size = vec2(wide, self.below);
        let scale = ui.ctx().pixels_per_point();
        let pixels = [(size.x * scale).round() as u32, (size.y * scale).round() as u32];
        let words = std::mem::take(&mut self.words);
        let Some(stage) = self.stage(editor).filter(|_| pixels[0] > 7 && pixels[1] > 7) else {
            return;
        };
        if stage.write(words).is_err() {
            return;
        }
        let picture = stage.draw(&Camera::default(), pixels, scale, &look(back), Vec::new());
        let busy = stage.is_busy();
        let Some(picture) = picture else { return };
        let part = |at: Pos2, of: Rect| {
            let min = pos2(at.x / size.x, at.y / size.y);
            Rect::from_min_size(min, vec2(of.width() / size.x, of.height() / size.y))
        };
        painter.set(
            under,
            Shape::image(picture, body, part(Pos2::ZERO, body), Color32::WHITE),
        );
        for (rect, painter, under, top) in self.boxes.drain(..) {
            let shape = Shape::image(picture, rect, part(pos2(0.0, top), rect), Color32::WHITE);
            painter.set(under, shape);
        }
        if busy {
            ui.ctx().request_repaint();
        }
    }
}

/// A line in a font of the project.
struct Text<'a> {
    line: &'a str,
    font: Option<&'a str>,
}

impl Text<'_> {
    fn wide(&self, stage: &mut Stage) -> f32 {
        stage.measured(self.font, |gfx, font| gfx.measure_text_ex(self.line, font, LINE).x)
    }

    fn caret(&self, stage: &mut Stage, index: usize) -> f32 {
        stage.measured(self.font, |gfx, font| gfx.text_caret(self.line, font, LINE, index))
    }

    fn spot(&self, stage: &mut Stage, x: f32) -> usize {
        stage.measured(self.font, |gfx, font| gfx.text_index_at(self.line, font, LINE, x))
    }
}
