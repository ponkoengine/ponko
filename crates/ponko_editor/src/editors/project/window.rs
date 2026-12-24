//! How the game's picture fills screens of other shapes, as a sketch.

use eframe::egui::{Align2, Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use serde_json::Value;

use super::Values;
use crate::panels::sections::hint;
use crate::theme::{self, size, theme};

/// The screens the sketch has, with their sizes.
const SCREENS: [(&str, Vec2); 3] = [
    ("Its own window", Vec2::ZERO),
    ("A wide screen", Vec2::new(2560.0, 1080.0)),
    ("An upright phone", Vec2::new(430.0, 932.0)),
];

fn pair(value: &Value) -> Option<Vec2> {
    let [w, h] = value.as_array()?.as_slice() else {
        return None;
    };
    let size = Vec2::new(w.as_f64()? as f32, h.as_f64()? as f32);
    (size.min_elem() >= 1.0).then_some(size)
}

/// How many points of `screen` a pixel of the game's own size takes.
fn grows(own: Vec2, screen: Vec2, fit: Fit) -> f32 {
    let whole = (screen / own).min_elem();
    match fit {
        Fit::ShowMore => 1.0,
        Fit::Scale => whole,
        Fit::Steps if whole >= 1.0 => whole.floor(),
        Fit::Steps => whole,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Fit {
    ShowMore,
    Scale,
    /// By whole steps, for pixel art.
    Steps,
}

pub fn sketch(ui: &mut Ui, values: &Values) {
    let window = &values.said["window"];
    let own = pair(&window["size"]).unwrap_or(Vec2::new(1280.0, 720.0));
    let art = pair(&window["pixel_art"]);
    let bars = serde_json::from_value::<ponko::prelude::Color>(window["bars"].clone()).ok();
    let fit = match (art, window["fit"].as_str()) {
        (Some(_), _) => Fit::Steps,
        (None, Some("scale")) => Fit::Scale,
        _ if bars.is_some() => Fit::Scale,
        _ => Fit::ShowMore,
    };
    let made_for = art.unwrap_or(own);
    let t = theme(ui);
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        let (whole, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 112.0), Sense::hover());
        let painter = ui.painter_at(whole);
        let room = Vec2::new((whole.width() / 3.0 - 10.0).min(150.0), 84.0);
        // One scale for all, so that a larger screen looks larger.
        let screens = SCREENS.map(|(name, screen)| (name, if screen == Vec2::ZERO { own } else { screen }));
        let most = screens.iter().map(|(_, s)| *s).fold(Vec2::ZERO, Vec2::max);
        let scale = (room / most).min_elem();
        for (i, (name, screen)) in screens.into_iter().enumerate() {
            let left = whole.left() + i as f32 * (room.x + 10.0);
            let middle = Rect::from_min_size(eframe::egui::pos2(left, whole.top()), room).center();
            let rect = Rect::from_center_size(middle, screen * scale);
            let round = CornerRadius::same(3);
            let around = bars.map(|bars| {
                let [r, g, b] = [bars.r, bars.g, bars.b].map(|c| (c.clamp(0.0, 1.0) * 255.0) as u8);
                Color32::from_rgb(r, g, b)
            });
            painter.rect_filled(rect, round, around.unwrap_or(t.field));
            let inside = painter.with_clip_rect(rect.shrink(1.0).intersect(painter.clip_rect()));
            let grow = grows(made_for, screen, fit);
            let game = Rect::from_center_size(middle, made_for * grow * scale);
            if around.is_some() {
                inside.rect_filled(game, CornerRadius::ZERO, t.field);
            }
            inside.rect_filled(game, CornerRadius::ZERO, t.accent.gamma_multiply(0.22));
            // Something in the middle of it, to see how large it gets: as big
            // for each screen as the game draws it.
            let one = made_for.min_elem() * grow * scale * 0.3;
            inside.rect_filled(
                Rect::from_center_size(middle, Vec2::splat(one)),
                CornerRadius::same(1),
                t.accent,
            );
            painter.rect(
                rect,
                round,
                Color32::TRANSPARENT,
                Stroke::new(1.0, t.text_faint),
                StrokeKind::Inside,
            );
            let at = eframe::egui::pos2(middle.x, whole.bottom() - 4.0);
            painter.text(at, Align2::CENTER_BOTTOM, name, theme::regular(size::SMALL), t.text_dim);
        }
    });
    hint(
        ui,
        match fit {
            Fit::Steps if bars.is_some() => {
                "The picture grows by whole steps, so every pixel stays square, with the bars around it."
            }
            _ if bars.is_some() => {
                "Exactly the coloured part is seen. It grows with the window, and the bars are around it."
            }
            Fit::ShowMore => {
                "Things stay as big as they are. Where a screen is larger than the coloured part, more of the world is \
                 seen; where it is smaller, less."
            }
            Fit::Scale => {
                "The coloured part is always seen as a whole and grows with the window. What is left at two sides shows \
                 more of the world."
            }
            Fit::Steps => {
                "The picture grows by whole steps, so every pixel stays square. The rest shows more of the world."
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_grows_as_the_engine_does_it() {
        let own = Vec2::new(320.0, 180.0);
        let screen = Vec2::new(1366.0, 768.0);
        assert_eq!(grows(own, screen, Fit::ShowMore), 1.0);
        assert_eq!(grows(own, screen, Fit::Steps), 4.0);
        assert!((grows(own, screen, Fit::Scale) - 768.0 / 180.0).abs() < 1e-4);
    }
}
