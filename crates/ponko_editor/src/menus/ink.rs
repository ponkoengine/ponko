//! A colour of a menu or of a theme: a field that shows it, and a list of
//! those that the theme names, with a picker for any other.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Popup, PopupCloseBehavior, Rect, RichText, Sense, Stroke, StrokeKind, Ui,
    Vec2, pos2, vec2,
};
use serde_json::{Value, json};

use crate::document::words;
use crate::fields::{Env, color};
use crate::theme::{self, size, space, theme};
use crate::widgets;

/// Two colours no further apart than this look the same.
const ALMOST: f32 = 0.075;

/// What was done with a colour.
pub enum Ink {
    /// Another one was chosen, or none.
    Once(Option<Value>),
    /// One is being dragged.
    Live(Value),
}

/// A colour that can be changed.
pub struct Colored<'c> {
    /// What it is called, for a screen reader.
    pub name: &'c str,
    /// Those that the theme names.
    pub named: &'c [(String, Color32)],
    /// As it stands in the file.
    pub now: Option<&'c str>,
    /// What is seen, while the file says nothing.
    pub seen: Option<Color32>,
    /// Where that comes from.
    pub from: &'c str,
    /// Whether one of its own is chosen here; else only names.
    pub own: bool,
}

/// The colour that `word` is: a code, or a name of the theme.
pub fn color_of(named: &[(String, Color32)], word: &str) -> Option<Color32> {
    if word.starts_with('#') {
        let color: ponko::prelude::Color = word.parse().ok()?;
        let [r, g, b, a] = [color.r, color.g, color.b, color.a].map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
        return Some(Color32::from_rgba_unmultiplied(r, g, b, a));
    }
    if word == "transparent" {
        return Some(Color32::TRANSPARENT);
    }
    named.iter().find(|(name, _)| name == word).map(|(_, color)| *color)
}

/// The name whose colour nobody can tell from `color`.
fn almost(named: &[(String, Color32)], color: Color32) -> Option<&str> {
    let parts = |c: Color32| c.to_srgba_unmultiplied().map(|c| f32::from(c) / 255.0);
    let far = |other: Color32| {
        let (a, b) = (parts(color), parts(other));
        (0..4).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
    };
    let nearest = named.iter().min_by(|a, b| far(a.1).total_cmp(&far(b.1)))?;
    (far(nearest.1) < ALMOST).then_some(nearest.0.as_str())
}

/// A tile with `color`, which may be seen through.
pub fn tile(ui: &Ui, rect: Rect, color: Color32) {
    if color.a() < 255 {
        color::checkers(ui, rect);
    }
    ui.painter().rect_filled(rect, 3.0, color);
    let line = Stroke::new(1.0, theme(ui).active);
    ui.painter().rect_stroke(rect, 3.0, line, StrokeKind::Inside);
}

/// The field for a colour, as wide as there is room.
pub fn field(ui: &mut Ui, env: &mut Env, of: &Colored) -> Option<Ink> {
    let t = theme(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), space::ROW), Sense::click());
    let info = egui::WidgetInfo::labeled(egui::Role::Button, true, of.name);
    response.widget_info(|| info.clone());
    let round = CornerRadius::same(space::ROUND);
    let line = if response.hovered() || response.has_focus() {
        t.active
    } else {
        t.line
    };
    ui.painter()
        .rect(rect, round, t.field, Stroke::new(1.0, line), StrokeKind::Inside);
    let swatch = Rect::from_min_size(rect.min + vec2(4.0, 4.0), vec2(26.0, rect.height() - 8.0));
    let shown = match of.now {
        Some(word) => color_of(of.named, word),
        None => of.seen,
    };
    let (text, ink) = match (of.now, shown) {
        (None, _) => (of.from.to_string(), t.text_faint),
        (Some(word), Some(_)) if word.starts_with('#') => (word.to_string(), t.text),
        (Some(word), Some(_)) => (words(word), t.text),
        (Some(word), None) => (format!("{word}?"), t.warn),
    };
    match shown {
        Some(color) => tile(ui, swatch, color),
        None => color::dash(ui, swatch, Stroke::new(1.0, t.text_faint)),
    }
    let painter = ui.painter().with_clip_rect(rect.shrink(3.0).intersect(ui.clip_rect()));
    let at = pos2(swatch.right() + 8.0, rect.center().y);
    painter.text(at, Align2::LEFT_CENTER, text, theme::regular(size::BODY), ink);
    let mut done = None;
    Popup::menu(&response)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .width(250.0)
        .show(|ui| done = list(ui, env, of, shown));
    done
}

/// The names to choose from, and a picker.
pub fn list(ui: &mut Ui, env: &mut Env, of: &Colored, shown: Option<Color32>) -> Option<Ink> {
    let t = theme(ui);
    let mut done = None;
    ui.set_width(236.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Of the Theme").size(size::SMALL).color(t.text_faint));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if of.now.is_some() && widgets::small_button(ui, "As Usual").clicked() {
                done = Some(Ink::Once(None));
                ui.close();
            }
        });
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(4.0);
        for (word, color) in of.named {
            let (rect, response) = ui.allocate_exact_size(vec2(36.0, 24.0), Sense::click());
            tile(ui, rect, *color);
            let on = of.now == Some(word);
            let line = if on {
                t.accent
            } else if response.hovered() || response.has_focus() {
                t.text
            } else {
                t.line
            };
            let line = Stroke::new(if on { 2.0 } else { 1.0 }, line);
            ui.painter().rect_stroke(rect, 4.0, line, StrokeKind::Outside);
            if response.on_hover_text(words(word)).clicked() {
                done = Some(Ink::Once(Some(json!(word))));
            }
        }
    });
    if !of.own {
        return done;
    }
    ui.add_space(space::S);
    ui.horizontal(|ui| {
        ui.set_min_height(space::ROW - 4.0);
        ui.label(RichText::new("Its Own").size(size::SMALL).color(t.text_faint));
        let own = of.now.filter(|word| word.starts_with('#'));
        let near = own.and_then(|_| almost(of.named, shown?));
        if let Some(name) = near {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let text = format!("Use \u{201c}{}\u{201d}", words(name));
                let help = "It is almost this colour of the theme. With its name it follows when the theme changes";
                if widgets::small_button(ui, &text).on_hover_text(help).clicked() {
                    done = Some(Ink::Once(Some(json!(name))));
                }
            });
        }
    });
    if let Some(value) = picker(ui, env, shown.unwrap_or(Color32::WHITE)) {
        done = Some(Ink::Live(value));
    }
    done
}

/// A picker that starts at `now`; the code of the colour that was chosen.
pub fn picker(ui: &mut Ui, env: &mut Env, now: Color32) -> Option<Value> {
    let mut rgba = now.to_srgba_unmultiplied().map(|c| f32::from(c) / 255.0);
    env.dull = true;
    let changed = color::editor(ui, env, &mut rgba, None);
    env.dull = false;
    changed.then(|| json!(color::hex(rgba)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_nobody_can_tell_from_a_named_one_is_offered_its_name() {
        let named = [
            ("accent".to_string(), Color32::from_rgb(0xf2, 0x8c, 0x28)),
            ("panel".to_string(), Color32::from_rgb(0x20, 0x24, 0x30)),
        ];
        assert_eq!(almost(&named, Color32::from_rgb(0xf0, 0x90, 0x2c)), Some("accent"));
        assert_eq!(almost(&named, Color32::from_rgb(0xf2, 0x5c, 0x28)), None);
    }
}
