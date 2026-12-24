//! A list to pick one from: under a field, with a search box if it is
//! long, for the mouse and the keyboard alike.

use eframe::egui::{
    self, Align2, CornerRadius, Id, Key, Modifiers, Popup, PopupCloseBehavior, Rect, Response, RichText, ScrollArea,
    Sense, Ui, Vec2, pos2,
};

use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

/// From this many on there is a box to search in.
const MANY: usize = 9;
const HEIGHT: f32 = 28.0;

/// Draws what is before a name of a [`List`].
pub type Icon<'l> = dyn FnMut(&Ui, usize, Rect) + 'l;

pub struct List<'l> {
    pub count: usize,
    /// The one chosen now.
    pub now: Option<usize>,
    pub name: &'l dyn Fn(usize) -> String,
    /// In faint letters behind the name.
    pub about: &'l dyn Fn(usize) -> String,
    /// Draws what is before the name, if anything is.
    pub icon: Option<&'l mut Icon<'l>>,
}

#[derive(Clone, Default)]
struct Now {
    typed: String,
    at: usize,
}

/// Shows `list` under `response` while it is open: a click on it, Return or
/// the space bar opens it. Returns what was picked.
pub fn list(ui: &Ui, response: &Response, list: List) -> Option<usize> {
    under(ui, response, Popup::default_response_id(response), true, list)
}

/// As [`list`], but opened only with [`Popup::open_id`] for `id`.
pub fn list_at(ui: &Ui, response: &Response, id: Id, list: List) -> Option<usize> {
    under(ui, response, id, false, list)
}

fn under(ui: &Ui, response: &Response, id: Id, by_click: bool, mut list: List) -> Option<usize> {
    let kept = id.with("list");
    if !Popup::is_id_open(ui.ctx(), id) && !response.clicked() {
        ui.data_mut(|d| d.remove::<Now>(kept));
        return None;
    }
    let mut picked = None;
    let popup = Popup::menu(response).id(id);
    let popup = if by_click { popup } else { popup.open_memory(None) };
    popup
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .width(response.rect.width().max(220.0))
        .show(|ui| {
            picked = contents(ui, kept, &mut list);
            if picked.is_some() {
                ui.close();
            }
        });
    if picked.is_some() {
        response.request_focus();
    }
    picked
}

fn contents(ui: &mut Ui, kept: Id, list: &mut List) -> Option<usize> {
    let t = theme(ui);
    let before = ui.data(|d| d.get_temp::<Now>(kept));
    let new = before.is_none();
    let mut now = before.unwrap_or_default();
    let mut picked = None;
    // The key that opened the list isn't one for the list.
    let (step, enter) = if new {
        (0, false)
    } else {
        ui.input_mut(|i| {
            let mut count = |key| i.count_and_consume_key(Modifiers::NONE, key) as isize;
            let step = count(Key::ArrowDown) - count(Key::ArrowUp);
            (step, i.consume_key(Modifiers::NONE, Key::Enter))
        })
    };
    let mut typed_now = false;
    if list.count >= MANY {
        let width = ui.available_width();
        let edit = widgets::search(ui, &mut now.typed, "Search", width);
        edit.request_focus();
        typed_now = edit.changed();
        ui.add_space(space::S);
    }
    let words: Vec<String> = now.typed.split_whitespace().map(str::to_lowercase).collect();
    let shown: Vec<usize> = (0..list.count)
        .filter(|&i| {
            let text = || format!("{} {}", (list.name)(i), (list.about)(i)).to_lowercase();
            words.is_empty() || {
                let text = text();
                words.iter().all(|word| text.contains(word))
            }
        })
        .collect();
    if new {
        now.at = shown.iter().position(|&i| Some(i) == list.now).unwrap_or(0);
    } else if typed_now {
        now.at = 0;
    }
    if !shown.is_empty() {
        now.at = (now.at as isize + step).rem_euclid(shown.len() as isize) as usize;
    }
    if enter {
        picked = shown.get(now.at).copied();
    }
    if shown.is_empty() {
        ui.label(RichText::new("Nothing found").color(t.text_faint));
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    let room = 10.0 * HEIGHT;
    let mut scroll = ScrollArea::vertical().max_height(room).auto_shrink([false, true]);
    if new || step != 0 || typed_now {
        scroll = scroll.vertical_scroll_offset((now.at as f32 * HEIGHT - room / 2.0).max(0.0));
    }
    scroll.show_rows(ui, HEIGHT, shown.len(), |ui, visible| {
        for at in visible {
            let i = shown[at];
            let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), HEIGHT), Sense::click());
            let name = (list.name)(i);
            let on = Some(i) == list.now;
            let info = egui::WidgetInfo::selected(egui::Role::Button, true, on, &name);
            response.widget_info(|| info.clone());
            if response.hovered() && ui.input(|input| input.pointer.is_moving()) {
                now.at = at;
            }
            if at == now.at {
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(space::ROUND), t.active);
            }
            let mut left = rect.left() + space::M;
            if let Some(icon) = &mut list.icon {
                let tile = Rect::from_min_size(pos2(left - 2.0, rect.top() + 3.0), Vec2::splat(HEIGHT - 6.0));
                icon(ui, i, tile);
                left = tile.right() + space::M;
            }
            let end = rect.right() - if on { 22.0 } else { space::M };
            let painter = ui
                .painter()
                .with_clip_rect(Rect::from_min_max(rect.min, pos2(end, rect.bottom())).intersect(ui.clip_rect()));
            let middle = rect.center().y;
            let text = painter.text(
                pos2(left, middle),
                Align2::LEFT_CENTER,
                &name,
                theme::regular(size::BODY),
                t.text,
            );
            painter.text(
                pos2(text.right() + space::M, middle),
                Align2::LEFT_CENTER,
                (list.about)(i),
                theme::regular(size::SMALL),
                t.text_faint,
            );
            if on {
                ui.painter().text(
                    pos2(rect.right() - 12.0, middle),
                    Align2::CENTER_CENTER,
                    icons::CHECK,
                    theme::regular(size::SMALL),
                    t.accent,
                );
            }
            if response.clicked() {
                picked = Some(i);
            }
        }
    });
    ui.data_mut(|d| d.insert_temp(kept, now));
    picked
}

/// A field that opens a list: a text and an arrow.
pub fn head(ui: &mut Ui, width: f32, text: &str, dim: bool) -> Response {
    let t = theme(ui);
    let (rect, response) = super::field_button(ui, width, false);
    let info = egui::WidgetInfo::labeled(egui::Role::ComboBox, ui.is_enabled(), text);
    response.widget_info(|| info.clone());
    let inside = Rect::from_min_max(
        pos2(rect.left() + 8.0, rect.top()),
        pos2(rect.right() - 20.0, rect.bottom()),
    );
    super::field_text(ui, inside, text, if dim { t.text_faint } else { t.text });
    caret(ui, rect);
    response
}

/// The arrow at the right end of a field that opens a list.
pub fn caret(ui: &Ui, rect: Rect) {
    let t = theme(ui);
    ui.painter().text(
        rect.right_center() - Vec2::new(11.0, 0.0),
        Align2::CENTER_CENTER,
        icons::CARET_DOWN,
        theme::regular(size::SMALL),
        t.text_faint,
    );
}
