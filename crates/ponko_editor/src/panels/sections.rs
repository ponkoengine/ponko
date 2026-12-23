//! What the pages of settings share: parts with a head that folds, and
//! lines of help between the fields.

use std::collections::BTreeMap;

use eframe::egui::{self, Align2, Color32, CornerRadius, Frame, Margin, Rect, RichText, Sense, Stroke, Ui, Vec2, pos2};

use crate::theme::{self, size, theme};
use crate::{icons, widgets};

/// The head of a part.
pub struct Head {
    /// Whether what is in the part is shown.
    pub open: bool,
    /// The way back to what is usual was clicked.
    pub reset: bool,
}

/// What a part is called.
pub struct Part<'p> {
    /// By this it is remembered whether it is open.
    pub key: &'p str,
    pub icon: &'p str,
    pub title: &'p str,
    /// In faint letters at the right: what is in it, while it is closed.
    pub about: &'p str,
    /// Something in it isn't as usual, and what puts that back.
    pub reset: Option<&'p str>,
    /// Whether it is open until somebody closes it.
    pub open: bool,
}

/// Draws the head of a part, which opens and closes it.
pub fn head(ui: &mut Ui, open: &mut BTreeMap<String, bool>, part: &Part) -> Head {
    let t = theme(ui);
    let mut is_open = *open.get(part.key).unwrap_or(&part.open);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::hover());
    let response = ui.interact(rect, ui.scope_id().with(("part", part.key)), Sense::click());
    let info = egui::WidgetInfo::selected(egui::Role::DisclosureTriangle, true, is_open, part.title);
    response.widget_info(|| info.clone());
    if response.clicked() {
        is_open = !is_open;
        open.insert(part.key.to_string(), is_open);
    }
    let hot = ui.rect_contains_pointer(rect);
    let fill = if hot || response.has_focus() { t.hover } else { t.raised };
    ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
    ui.painter()
        .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, t.panel));
    let at = |x: f32| pos2(rect.left() + x, rect.center().y);
    let caret = if is_open { icons::CARET_DOWN } else { icons::CARET_RIGHT };
    let text = |x, align: Align2, text: &str, font, color| ui.painter().text(at(x), align, text, font, color);
    let small = theme::regular(size::SMALL);
    text(14.0, Align2::CENTER_CENTER, caret, small.clone(), t.text_faint);
    let font = theme::regular(size::ICON);
    text(33.0, Align2::CENTER_CENTER, part.icon, font, t.text_dim);
    let title = text(48.0, Align2::LEFT_CENTER, part.title, theme::medium(size::BODY), t.text);
    let mut reset = false;
    let mut right = rect.right() - 10.0;
    if let Some(hint) = part.reset.filter(|_| hot) {
        let button = Rect::from_center_size(pos2(right - 8.0, rect.center().y), Vec2::splat(24.0));
        let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(button).id_salt(("reset", part.key)));
        reset = widgets::icon_button(&mut corner, icons::ARROW_COUNTER_CLOCKWISE, false, hint).clicked();
        right -= 26.0;
    } else if part.reset.is_some() {
        ui.painter()
            .circle_filled(pos2(right - 3.0, rect.center().y), 2.5, t.accent);
        right -= 14.0;
    }
    if !is_open && !part.about.is_empty() {
        let galley = ui.painter().layout_no_wrap(part.about.to_string(), small, t.text_faint);
        if right - galley.size().x > title.right() + 10.0 {
            let at = pos2(right - galley.size().x, rect.center().y - galley.size().y / 2.0);
            ui.painter().galley(at, galley, t.text_faint);
        }
    }
    Head { open: is_open, reset }
}

/// The place for the fields of a part.
pub fn body(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let margin = Margin {
        left: 6,
        right: 10,
        top: 6,
        bottom: 9,
    };
    Frame::new().inner_margin(margin).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        ui.set_width(ui.available_width());
        add(ui);
    });
}

/// A line that says something about what is around it.
pub fn note(ui: &mut Ui, icon: &str, color: Color32, text: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add_space(8.0);
        ui.label(RichText::new(icon).size(size::BODY).color(color));
        ui.add(egui::Label::new(RichText::new(text).size(size::SMALL).color(color)).wrap());
    });
}

/// A few words of help, as wide as the fields.
pub fn hint(ui: &mut Ui, text: &str) {
    let t = theme(ui);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(14.0);
        ui.add(egui::Label::new(RichText::new(text).size(size::SMALL).color(t.text_faint)).wrap());
    });
}

/// A row of things to choose from, as many lines as it takes; the one that
/// was clicked. Each has a text and a line of help.
pub fn chips(ui: &mut Ui, now: Option<usize>, list: &[(String, String)]) -> Option<usize> {
    let t = theme(ui);
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(4.0);
        for (i, (text, help)) in list.iter().enumerate() {
            let on = now == Some(i);
            let color = if on { t.accent } else { t.text };
            let text = RichText::new(text).font(theme::medium(size::BODY)).color(color);
            let line = Stroke::new(1.0, if on { t.accent } else { t.line });
            let button = egui::Button::new(text)
                .fill(if on { t.selected } else { t.field })
                .stroke(line)
                .min_size(Vec2::new(0.0, 26.0));
            let mut response = ui.add(button);
            if !help.is_empty() {
                response = response.on_hover_text(help);
            }
            if response.clicked() {
                picked = Some(i);
            }
        }
    });
    picked
}
