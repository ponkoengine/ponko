//! A picture as the frame of a style: four lines on the picture itself show
//! which edge of it keeps its size, and are dragged. Beside it is the frame
//! small, wide and high.

use std::hash::{DefaultHasher, Hash, Hasher};

use eframe::egui::{self, Color32, CursorIcon, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use serde_json::{Value, json};

use super::board::{Board, Cell};
use super::{change, look, sample};
use crate::editor::Editor;
use crate::fields::color;
use crate::menus::{file_from, tree};
use crate::theme::{self, size, space, theme};

/// The sides of the picture, drawn as large as this.
const LARGE: f32 = 200.0;
const SAMPLES: [Vec2; 3] = [vec2(76.0, 44.0), vec2(230.0, 44.0), vec2(76.0, 150.0)];

/// The picture of `style` if it has one: the file and the edge that stays.
pub fn of(json: &Value, name: &str, style: &str) -> Option<(String, f32)> {
    let chain = look::chain(json, style);
    let find = |key: &str| chain.iter().find_map(|name| look::own(json, name, "", key));
    let texture = find("texture")?
        .as_str()
        .filter(|t| !t.is_empty() && !t.starts_with("shape:"))?;
    let slice = find("slice").and_then(Value::as_f64).unwrap_or(0.0);
    Some((file_from(name, texture), slice as f32))
}

/// Whether `style` is drawn with a picture, one that is built in as well.
pub fn is_pictured(json: &Value, style: &str) -> bool {
    let chain = look::chain(json, style);
    chain.iter().any(|name| look::own(json, name, "", "texture").is_some())
}

/// Shows the picture and the samples; `kind` is what has the style.
pub fn show(ui: &mut Ui, editor: &mut Editor, name: &str, style: &str, kind: &str, board: &mut Board, behind: Color32) {
    let json = super::json(editor, name);
    let Some((texture, slice)) = of(&json, name, style) else {
        return;
    };
    let t = theme(ui);
    let picture = editor
        .project
        .as_ref()
        .and_then(|project| editor.thumbnails.get(ui.ctx(), project, &texture));
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 28.0;
        let Some(picture) = picture else {
            ui.label(RichText::new(format!("{texture} is not there, or still being read")).color(t.text_dim));
            return;
        };
        let whole = vec2(picture.size[0] as f32, picture.size[1] as f32).max(Vec2::splat(1.0));
        let zoom = (LARGE / whole.max_elem()).min(12.0);
        let (around, _) = ui.allocate_exact_size(whole * zoom + Vec2::splat(20.0), Sense::hover());
        let rect = Rect::from_center_size(around.center(), whole * zoom);
        color::checkers(ui, rect);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter().image(picture.texture.id(), rect, uv, Color32::WHITE);
        ui.painter()
            .rect_stroke(rect, 0.0, Stroke::new(1.0, t.line), StrokeKind::Outside);
        let most = (whole.min_elem() / 2.0).floor();
        if let Some(new) = lines(ui, rect, slice, most, zoom) {
            let mut hasher = DefaultHasher::new();
            ("slice", name, style).hash(&mut hasher);
            change(editor, name, "Change the Fixed Edge", Some(hasher.finish()), |json| {
                look::set(json, style, "", "slice", Some(tree::number(new)));
            });
        }
        // The frame in three sizes, with nothing else to see.
        let mut at = pos2(16.0, 16.0);
        let mut cells = Vec::new();
        for (i, size) in SAMPLES.into_iter().enumerate() {
            let mut node = sample(style, kind);
            node["layout"] = json!({ "width": size.x, "height": size.y });
            if node["text"].is_string() {
                node["text"] = json!("");
            }
            if node["children"].is_array() {
                node["children"] = json!([]);
            }
            cells.push(Cell {
                rect: Rect::from_min_size(at, size),
                node,
                pose: None,
                on: None,
            });
            at = if i == 1 {
                pos2(16.0 + SAMPLES[1].x + 24.0, 16.0)
            } else {
                at + vec2(0.0, size.y + 24.0)
            };
        }
        let size = vec2(SAMPLES[1].x + SAMPLES[2].x + 56.0, 182.0);
        ui.vertical(|ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            board.show(editor, name, &cells, size, behind, false);
            super::page::picture(ui, rect, board, behind);
            ui.add_space(space::S);
            let text = if slice == 0.0 {
                "Drag a line from the edge of the picture: what is outside keeps its size.".to_string()
            } else {
                format!("{slice} pixels at each edge keep their size.")
            };
            ui.label(RichText::new(text).size(size::SMALL).color(t.text_dim));
        });
    });
}

/// The four lines; the new edge while one is dragged. All sides have the
/// same.
fn lines(ui: &mut Ui, rect: Rect, slice: f32, most: f32, zoom: f32) -> Option<f32> {
    let t = theme(ui);
    let far = slice.min(most) * zoom;
    let ppp = ui.ctx().pixels_per_point();
    let sharp = |n: f32| ((n * ppp).floor() + 0.5) / ppp;
    let mut new = None;
    let mut hot = false;
    let mut all = Vec::new();
    for side in 0..4 {
        let wide = |low: f32, high: f32| [low, high];
        let (points, cursor) = match side {
            0 | 1 => {
                let x = sharp(if side == 0 {
                    rect.left() + far
                } else {
                    rect.right() - far
                });
                let [top, bottom] = wide(rect.top() - 7.0, rect.bottom() + 7.0);
                ([pos2(x, top), pos2(x, bottom)], CursorIcon::ResizeHorizontal)
            }
            _ => {
                let y = sharp(if side == 2 {
                    rect.top() + far
                } else {
                    rect.bottom() - far
                });
                let [left, right] = wide(rect.left() - 7.0, rect.right() + 7.0);
                ([pos2(left, y), pos2(right, y)], CursorIcon::ResizeVertical)
            }
        };
        let grip = Rect::from_two_pos(points[0], points[1]).expand(5.0);
        let response = ui.interact(grip, ui.scope_id().with(("slice", side)), Sense::drag());
        let info = egui::WidgetInfo::labeled(egui::Role::Slider, true, "Fixed edge");
        response.widget_info(|| info.clone());
        let response = response.on_hover_cursor(cursor);
        hot |= response.hovered() || response.dragged();
        if response.dragged()
            && let Some(at) = response.interact_pointer_pos()
        {
            let from = match side {
                0 => at.x - rect.left(),
                1 => rect.right() - at.x,
                2 => at.y - rect.top(),
                _ => rect.bottom() - at.y,
            };
            new = Some((from / zoom).round().clamp(0.0, most));
        }
        all.push(points);
    }
    for points in all {
        // Seen on any picture: light in dark.
        ui.painter()
            .line_segment(points, Stroke::new(3.0, Color32::from_black_alpha(140)));
        let line = if hot { Color32::WHITE } else { t.accent };
        ui.painter().line_segment(points, Stroke::new(1.0, line));
    }
    if hot {
        let at = rect.center_bottom() + vec2(0.0, -14.0);
        let text = format!("{} px", new.unwrap_or(slice));
        let galley = ui
            .painter()
            .layout_no_wrap(text, theme::medium(size::SMALL), Color32::WHITE);
        let back = Rect::from_center_size(at, galley.size() + vec2(12.0, 6.0));
        ui.painter().rect_filled(back, 4.0, Color32::from_black_alpha(190));
        ui.painter().galley(back.min + vec2(6.0, 3.0), galley, Color32::WHITE);
    }
    new.filter(|new| *new != slice)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_may_be_that_of_the_base() {
        let json = json!({ "styles": {
            "wood": { "texture": "wood.png", "slice": 8 }, "plank": { "based_on": "wood", "slice": 4 },
            "round": { "texture": "shape:circle" } } });
        assert_eq!(of(&json, "ui/theme.json", "plank"), Some(("wood.png".into(), 4.0)));
        assert_eq!(of(&json, "ui/theme.json", "round"), None);
        assert_eq!(of(&json, "ui/theme.json", "button"), None);
    }
}
