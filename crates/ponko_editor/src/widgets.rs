//! Small pieces of interface that several panels share.

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Frame, Layout, Margin, Panel, Rect, Response, RichText, Sense, Stroke,
    TextEdit, Ui, Vec2,
};

use crate::commands::{self, Command};
use crate::editor::{Editor, Request};
use crate::icons;
use crate::theme::{self, size, space, theme};

/// A number to drag, or to type: as it is, as a sum (`3*4`), or as a change
/// to what is there (`+1`, `*2`). It changes when the typing is done.
pub fn drag<N: egui::emath::Numeric>(value: &mut N) -> egui::DragValue<'_> {
    let now = value.to_f64();
    egui::DragValue::new(value)
        .update_while_editing(false)
        .custom_parser(move |text| typed(text, now))
}

/// What `now` becomes with `text` typed over it, whatever unit is behind it.
fn typed(text: &str, now: f64) -> Option<f64> {
    let text = text.trim_end_matches(|c: char| c.is_alphabetic() || c.is_whitespace() || "°%×".contains(c));
    crate::fields::sums::read(text, "", false).ok().map(|op| op.of(now))
}

/// An icon as text of the usual size.
pub fn icon(name: &str) -> RichText {
    RichText::new(name).size(size::ICON)
}

/// A square button with only an icon; `on` keeps it lit.
pub fn icon_button(ui: &mut Ui, name: &str, on: bool, hint: &str) -> Response {
    let t = theme(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(space::ROW + 2.0), Sense::click());
    let label = egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), hint);
    response.widget_info(|| label.clone());
    if ui.is_rect_visible(rect) {
        let fill = if on {
            t.selected
        } else if response.is_pointer_button_down_on() {
            t.active
        } else if response.hovered() || response.has_focus() {
            t.hover
        } else {
            Color32::TRANSPARENT
        };
        let color = match (ui.is_enabled(), on) {
            (false, _) => t.text_faint,
            (true, true) => t.accent,
            (true, false) if response.hovered() => t.text,
            (true, false) => t.text_dim,
        };
        ui.painter().rect_filled(rect, CornerRadius::same(space::ROUND), fill);
        let font = theme::regular(size::ICON + 1.0);
        ui.painter()
            .text(rect.center(), Align2::CENTER_CENTER, name, font, color);
    }
    if hint.is_empty() {
        return response;
    }
    response.on_hover_text(hint)
}

/// The icon button of a command; says its shortcut.
pub fn command_button(ui: &mut Ui, editor: &mut Editor, id: &str, on: bool) -> Response {
    let Some(command) = commands::find(id) else {
        return ui.label(id);
    };
    let enabled = command.can(editor);
    let hint = hint(ui.ctx(), command);
    let response = ui
        .add_enabled_ui(enabled, |ui| icon_button(ui, command.icon, on, &hint))
        .inner;
    if response.clicked() {
        editor.request(Request::Command(command.id));
    }
    response
}

/// A command's name and its shortcut.
pub fn hint(ctx: &egui::Context, command: &Command) -> String {
    match &command.shortcut() {
        Some(keys) => format!("{}   {}", command.name, commands::keys_text(ctx, keys)),
        None => command.name.to_string(),
    }
}

/// A line of a menu that runs a command.
pub fn command_item(ui: &mut Ui, editor: &mut Editor, id: &str) {
    let Some(command) = commands::find(id) else { return };
    let enabled = command.can(editor);
    let name = commands::says(editor, command);
    if menu_item(ui, command.icon, &name, command.shortcut().as_ref(), enabled).clicked() {
        editor.request(Request::Command(command.id));
        ui.close();
    }
}

/// A line of a menu: an icon, a name and maybe a shortcut.
pub fn menu_item(
    ui: &mut Ui,
    icon: &str,
    name: &str,
    keys: Option<&egui::KeyboardShortcut>,
    enabled: bool,
) -> Response {
    let t = theme(ui);
    // Without an end, lines between the entries make a menu very wide.
    ui.set_max_width(240.0);
    ui.set_min_width(210.0);
    ui.add_enabled_ui(enabled, |ui| {
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), space::ROW + 1.0), Sense::click());
        let info = egui::WidgetInfo::labeled(egui::Role::Button, enabled, name);
        response.widget_info(|| info.clone());
        let hot = enabled && (response.hovered() || response.has_focus());
        if hot {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(space::ROUND), t.active);
        }
        let color = if enabled { t.text } else { t.text_faint };
        let at = |x: f32| egui::pos2(x, rect.center().y);
        let painter = ui.painter();
        let dim = if hot { t.text } else { t.text_dim };
        let dim = if enabled { dim } else { t.text_faint };
        painter.text(
            at(rect.left() + 14.0),
            Align2::CENTER_CENTER,
            icon,
            theme::regular(size::ICON),
            dim,
        );
        let mut end = rect.right() - 8.0;
        if let Some(keys) = keys {
            let text = commands::keys_text(ui.ctx(), keys);
            let font = theme::regular(size::SMALL);
            let keys = painter.text(at(end), Align2::RIGHT_CENTER, text, font, t.text_faint);
            end = keys.left() - 10.0;
        }
        let words = egui::Rect::from_x_y_ranges(rect.left() + 30.0..=end, rect.y_range());
        crate::fields::field_text(ui, words, name, color);
        response
    })
    .inner
}

/// A line of a menu that opens another beside it.
pub fn sub_menu(ui: &mut Ui, icon: &str, name: &str) -> Response {
    let line = menu_item(ui, icon, name, None, true);
    let at = egui::pos2(line.rect.right() - 10.0, line.rect.center().y);
    let (font, color) = (theme::regular(size::SMALL), theme(ui).text_faint);
    ui.painter()
        .text(at, Align2::CENTER_CENTER, icons::CARET_RIGHT, font, color);
    line
}

/// The strip of tools at the top of a panel.
pub fn toolbar(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let t = theme(ui);
    let frame = egui::Frame::new()
        .fill(t.panel)
        .inner_margin(egui::Margin::symmetric(8, 4));
    let bar = frame.show(ui, |ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), space::TOOLBAR - 8.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing.x = space::S;
                add(ui);
            },
        );
    });
    let line = bar.response.rect.bottom();
    ui.painter()
        .hline(ui.max_rect().x_range(), line, Stroke::new(1.0, t.line));
}

/// A search box with a magnifying glass and a cross to empty it.
pub fn search(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    let t = theme(ui);
    let edit = TextEdit::singleline(text)
        .hint_text(RichText::new(hint).color(t.text_faint))
        .prefix(icon(icons::MAGNIFYING_GLASS).color(t.text_faint))
        .desired_width(width);
    let mut response = ui.add(edit);
    if !text.is_empty() {
        let at = Rect::from_center_size(response.rect.right_center() - Vec2::new(12.0, 0.0), Vec2::splat(16.0));
        let clear = ui.interact(at, response.id.with("clear"), Sense::click());
        let color = if clear.hovered() { t.text } else { t.text_faint };
        ui.painter().text(
            at.center(),
            Align2::CENTER_CENTER,
            icons::X,
            theme::regular(size::SMALL),
            color,
        );
        if clear.clicked() {
            text.clear();
            response.mark_changed();
        }
    }
    response
}

/// Has the text box `edit` with `text` in it take the keys, all of it marked.
pub fn go_to(ui: &Ui, edit: &Response, text: &str) {
    edit.request_focus();
    let mut state = TextEdit::load_state(ui.ctx(), edit.id).unwrap_or_default();
    let all = egui::text::CCursorRange::select_all_str(text);
    state.cursor.set_char_range(Some(all));
    state.store(ui.ctx(), edit.id);
}

/// What an empty panel shows: an icon, what is missing, and what to do.
pub fn empty(ui: &mut Ui, icon: &str, title: &str, text: &str, add: impl FnOnce(&mut Ui)) {
    let t = theme(ui);
    let height = ui.available_height();
    ui.vertical_centered(|ui| {
        // In a low panel the words are worth more than the picture.
        let low = height < 170.0;
        ui.add_space((height * 0.32 - 40.0).clamp(if low { 4.0 } else { 12.0 }, 220.0));
        if !low {
            ui.label(RichText::new(icon).size(30.0).color(t.text_faint));
            ui.add_space(space::S);
        }
        ui.label(RichText::new(title).font(theme::medium(size::BODY)).color(t.text_dim));
        ui.scope(|ui| {
            ui.set_max_width(ui.available_width().min(if low { 420.0 } else { 260.0 }));
            ui.label(RichText::new(text).size(size::SMALL).color(t.text_faint));
        });
        ui.add_space(space::M);
        add(ui);
    });
}

/// A small window over everything else. Whether Escape or a click beside it
/// asks to close it.
pub fn modal(ctx: &egui::Context, id: &str, width: f32, add: impl FnOnce(&mut Ui)) -> bool {
    let t = theme::of(ctx);
    let window = ctx.content_rect();
    let shade = egui::Area::new(egui::Id::unique((id, "shade")))
        .order(egui::Order::Foreground)
        .fixed_pos(window.min)
        .show(ctx, |ui| {
            ui.painter().rect_filled(window, 0.0, Color32::from_black_alpha(70));
            ui.allocate_response(window.size(), Sense::click())
        });
    let width = width.min(window.width() - 24.0);
    let top = window.min + Vec2::new((window.width() - width) / 2.0, (window.height() * 0.12).max(12.0));
    let area = egui::Area::new(egui::Id::unique(id))
        .order(egui::Order::Foreground)
        .fixed_pos(top);
    let shown = area.show(ctx, |ui| {
        let frame = egui::Frame::new()
            .fill(t.raised)
            .stroke(Stroke::new(1.0, t.active))
            .corner_radius(CornerRadius::same(space::ROUND_LARGE + 2))
            .shadow(ui.visuals().window_shadow)
            .inner_margin(egui::Margin::same(16));
        frame.show(ui, |ui| {
            ui.set_width(width - 32.0);
            let room = window.bottom() - top.y - 48.0;
            // As high as what is in it, also when that has just grown.
            egui::ScrollArea::vertical()
                .max_height(room)
                .min_scrolled_height(room)
                .show(ui, add);
        });
    });
    // Nothing but a list of its own is over it.
    let menu = egui::Popup::is_any_open(ctx);
    if !menu {
        ctx.move_to_top(shown.response.layer_id);
    }
    !menu && (shade.inner.clicked() || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
}

/// A question or a notice as a bar under the top, with its buttons at the
/// right.
pub fn bar(ui: &mut Ui, id: &'static str, add: impl FnOnce(&mut Ui)) {
    let frame = Frame::new()
        .fill(theme(ui).selected)
        .inner_margin(Margin::symmetric(14, 8));
    Panel::top(id).frame(frame).show_separator_line(false).show(ui, |ui| {
        // As high as its highest button from the start, or what comes before
        // that stands too high.
        let row = Vec2::new(ui.available_width(), MAIN_BUTTON);
        ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), add);
    });
}

const MAIN_BUTTON: f32 = space::ROW + 4.0;

/// The one button of a place that stands out.
pub fn main_button(ui: &mut Ui, icon: &str, text: &str) -> Response {
    let t = theme(ui);
    let label = if icon.is_empty() {
        text.to_string()
    } else {
        format!("{icon}  {text}")
    };
    let text = RichText::new(label).font(theme::medium(size::BODY)).color(t.on_accent);
    let button = egui::Button::new(text)
        .fill(t.accent)
        .stroke(Stroke::NONE)
        .min_size(Vec2::new(0.0, MAIN_BUTTON));
    ui.add(button)
}

/// A button for a place with little room.
pub fn small_button(ui: &mut Ui, text: &str) -> Response {
    let text = RichText::new(text).size(size::SMALL);
    ui.add(egui::Button::new(text).min_size(Vec2::new(0.0, space::ROW - 4.0)))
}

/// A button with an icon and a name.
pub fn button(ui: &mut Ui, icon: &str, text: &str) -> Response {
    ui.add(egui::Button::new(format!("{icon}  {text}")).min_size(Vec2::new(0.0, space::ROW + 2.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_typed_as_a_sum_too() {
        for (text, is) in [
            ("3*4", Some(12.0)),
            ("90/2 °", Some(45.0)),
            ("(1+2)*2 m", Some(6.0)),
            ("+1", Some(11.0)),
            ("*2", Some(20.0)),
            ("-4.5%", Some(-4.5)),
            ("3*", None),
            ("—", None),
        ] {
            assert_eq!(typed(text, 10.0), is, "{text}");
        }
    }

    #[test]
    fn every_number_field_reads_sums() {
        let mut folders = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
        let plain = ["DragValue", "::new("].concat();
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else if !path.ends_with("src/widgets.rs") && path.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    assert!(!text.contains(&plain), "{}: take widgets::drag", path.display());
                }
            }
        }
    }
}
