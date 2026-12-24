//! What a player would stumble over in a menu, as a line under its pictures
//! that opens into a list.

use eframe::egui::{self, Align2, CornerRadius, Rect, RichText, ScrollArea, Sense, Ui, pos2, vec2};
use ponko::ui::UiFlawKind;
use serde_json::{Value, json};

use super::frames::{Frame, View, same_everywhere};
use super::tree::{self, Path};
use super::{change, state};
use crate::editor::Editor;
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

/// How high the line is.
pub const HIGH: f32 = 27.0;

/// Something to look at.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub paths: Vec<Path>,
    /// What the file calls it, for one that can be meant to be so.
    pub kind: Option<UiFlawKind>,
    pub what: String,
    /// The frames it is in.
    pub frames: Vec<usize>,
}

/// All that is wrong in `frames`, each thing once.
pub fn gather(frames: &[Frame], json: &Value, view: View) -> Vec<Line> {
    let mut all: Vec<Line> = Vec::new();
    for (i, frame) in frames.iter().enumerate() {
        for flaw in frame.ready().into_iter().flat_map(|p| &p.flaws) {
            let same = |line: &&mut Line| line.kind == Some(flaw.kind) && line.paths[0] == flaw.path;
            match all.iter_mut().find(same) {
                Some(line) if line.frames.contains(&i) => {}
                Some(line) => line.frames.push(i),
                None => all.push(Line {
                    paths: vec![flaw.path.clone()],
                    kind: Some(flaw.kind),
                    what: flaw.what.clone(),
                    frames: vec![i],
                }),
            }
        }
    }
    if view == View::Languages {
        let same = same_everywhere(json);
        if !same.is_empty() {
            let mut names: Vec<String> = same
                .iter()
                .take(3)
                .map(|(_, t)| format!("\u{201c}{}\u{201d}", short(t)))
                .collect();
            if same.len() > 3 {
                names.push(format!("{} more", same.len() - 3));
            }
            let is = if same.len() == 1 { "is" } else { "are" };
            all.push(Line {
                paths: same.into_iter().map(|(path, _)| path).collect(),
                kind: None,
                what: format!(
                    "{} {is} in no table of texts: the same in every language",
                    names.join(", ")
                ),
                frames: Vec::new(),
            });
        }
    }
    all
}

fn short(text: &str) -> String {
    let line = text.lines().next().unwrap_or("");
    match line.char_indices().nth(24) {
        Some((at, _)) => format!("{}\u{2026}", &line[..at]),
        None => line.to_string(),
    }
}

/// The nodes that something is said to be fine about.
fn meant(json: &Value) -> Vec<Path> {
    let mut all = Vec::new();
    tree::each(json, &mut |path, node| {
        if node["fine"].as_array().is_some_and(|words| !words.is_empty()) {
            all.push(path.to_vec());
        }
    });
    all
}

/// The line in `rect`. The frame to look at, when somebody wants to see one.
pub fn bar(
    ui: &mut Ui,
    editor: &mut Editor,
    name: &str,
    json: &Value,
    rect: Rect,
    frames: &[Frame],
    lines: &[Line],
) -> Option<usize> {
    let t = theme(ui);
    ui.painter().rect_filled(rect, 0.0, t.panel);
    let edge = egui::Stroke::new(1.0, t.line);
    ui.painter().hline(rect.x_range(), rect.top() + 0.5, edge);
    let meant = meant(json);
    let busy = frames.iter().any(|f| f.ready().is_none_or(|p| p.is_busy()));
    let (icon, color, text) = match lines.len() {
        0 if busy => (
            icons::CIRCLE_DASHED,
            t.text_faint,
            "Looking it over\u{2026}".to_string(),
        ),
        0 => (icons::CHECK_CIRCLE, t.text_faint, "Nothing to stumble over".to_string()),
        1 => (icons::WARNING, t.warn, "1 thing to look at".to_string()),
        n => (icons::WARNING, t.warn, format!("{n} things to look at")),
    };
    let response = ui.interact(rect, ui.scope_id().with("checks"), Sense::click());
    let info = egui::WidgetInfo::labeled(egui::Role::Button, true, &text);
    response.widget_info(|| info.clone());
    let opens = !lines.is_empty() || !meant.is_empty();
    if opens && (response.hovered() || response.has_focus()) {
        ui.painter().rect_filled(rect.shrink2(vec2(0.0, 1.0)), 0.0, t.hover);
    }
    let y = rect.center().y;
    let painter = ui.painter().with_clip_rect(rect.shrink2(vec2(8.0, 0.0)));
    painter.text(
        pos2(rect.left() + 18.0, y),
        Align2::CENTER_CENTER,
        icon,
        theme::regular(size::ICON),
        color,
    );
    let color = if lines.is_empty() { t.text_faint } else { t.text };
    let said = painter.text(
        pos2(rect.left() + 32.0, y),
        Align2::LEFT_CENTER,
        text,
        theme::regular(size::SMALL),
        color,
    );
    if let Some(first) = lines.first() {
        let room = rect.right() - 40.0 - said.right();
        let galley = one_line(ui, &first.what, room - 14.0, t.text_dim);
        painter.galley(pos2(said.right() + 14.0, y - galley.size().y / 2.0), galley, t.text_dim);
    }
    if !opens {
        return None;
    }
    let at = pos2(rect.right() - 18.0, y);
    painter.text(
        at,
        Align2::CENTER_CENTER,
        icons::CARET_UP,
        theme::regular(size::SMALL),
        t.text_dim,
    );
    let mut go = None;
    egui::Popup::menu(&response)
        .align(egui::RectAlign::TOP_START)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            let wide = (rect.width() - 24.0).min(620.0);
            ui.set_width(wide);
            ui.spacing_mut().item_spacing.y = 0.0;
            ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                ui.set_width(wide);
                for (i, line) in lines.iter().enumerate() {
                    if let Some(to) = row(ui, editor, name, i, line, frames) {
                        go = Some(to);
                        ui.close();
                    }
                }
                if !meant.is_empty() {
                    let count = meant.len();
                    let text = if count == 1 {
                        "1 thing is said to be fine".to_string()
                    } else {
                        format!("{count} things are said to be fine")
                    };
                    if widgets::menu_item(ui, icons::CHECK, &text, None, true)
                        .on_hover_text("Pick them. The inspector has it under What It Does: Is Fine")
                        .clicked()
                    {
                        state(editor, name).picked = meant.clone();
                        ui.close();
                    }
                }
            });
        });
    go
}

/// `text` as one line that is no wider than `wide`.
fn one_line(ui: &Ui, text: &str, wide: f32, color: egui::Color32) -> std::sync::Arc<egui::Galley> {
    let font = theme::regular(size::SMALL);
    let mut job = egui::text::LayoutJob::single_section(text.to_string(), egui::TextFormat::simple(font, color));
    job.wrap = egui::text::TextWrapping::truncate_at_width(wide.max(0.0));
    ui.painter().layout_job(job)
}

/// One line of the list; the frame to go to.
fn row(ui: &mut Ui, editor: &mut Editor, name: &str, i: usize, line: &Line, frames: &[Frame]) -> Option<usize> {
    let t = theme(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
    let info = egui::WidgetInfo::labeled(egui::Role::Button, true, &line.what);
    response.widget_info(|| info.clone());
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(space::ROUND), t.hover);
        if let Some(path) = line.paths.first() {
            state(editor, name).points_at(ui, path.clone());
        }
    }
    let icon = match line.kind {
        Some(UiFlawKind::Cut) => icons::SCISSORS,
        Some(UiFlawKind::Outside) => icons::ARROW_SQUARE_OUT,
        Some(UiFlawKind::Covered) => icons::DEVICE_MOBILE,
        Some(UiFlawKind::Letters) => icons::TEXT_AA,
        Some(UiFlawKind::Unreachable) => icons::GAME_CONTROLLER,
        Some(UiFlawKind::Target) => icons::HAND,
        Some(UiFlawKind::Action) => icons::KEYBOARD,
        _ => icons::TRANSLATE,
    };
    let painter = ui.painter();
    let at = pos2(rect.left() + 16.0, rect.center().y);
    painter.text(at, Align2::CENTER_CENTER, icon, theme::regular(size::ICON), t.warn);
    let names: Vec<&str> = line
        .frames
        .iter()
        .filter_map(|i| Some(frames.get(*i)?.title.as_str()))
        .collect();
    let buttons = if line.kind.is_some() { 92.0 } else { 8.0 };
    let wide = rect.width() - 34.0 - buttons;
    let words = one_line(ui, &line.what, wide, t.text);
    let below = if names.is_empty() {
        "In all of them".into()
    } else {
        names.join(", ")
    };
    let below = one_line(ui, &below, wide, t.text_faint);
    let left = rect.left() + 32.0;
    painter.galley(pos2(left, rect.center().y - 1.0 - words.size().y), words, t.text);
    painter.galley(pos2(left, rect.center().y + 2.0), below, t.text_faint);
    if let Some(kind) = line.kind {
        let place = Rect::from_center_size(pos2(rect.right() - 45.0, rect.center().y), vec2(80.0, 24.0));
        let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(place).id_salt(("fine", i)));
        let button = corner.add(egui::Button::new(RichText::new("It's Fine").size(size::SMALL)).fill(t.active));
        let hint = "It is meant to be so: don't say it again. The file keeps that";
        if button.on_hover_text(hint).clicked() {
            silence(editor, name, &line.paths[0], kind);
            return None;
        }
    }
    if response.clicked() {
        let state = state(editor, name);
        state.picked.clone_from(&line.paths);
        state.pose = None;
        return Some(line.frames.first().copied().unwrap_or(0));
    }
    None
}

/// Keeps in the file that `kind` is meant to be so at `path`.
fn silence(editor: &mut Editor, name: &str, path: &Path, kind: UiFlawKind) {
    change(editor, name, "Say It's Fine", None, |json| {
        let node = tree::node(json, path)?;
        let mut words = node["fine"].as_array().cloned().unwrap_or_default();
        words.push(json!(kind.word()));
        tree::set(json, path, "fine", Some(Value::Array(words)));
        Some(vec![path.clone()])
    });
}
