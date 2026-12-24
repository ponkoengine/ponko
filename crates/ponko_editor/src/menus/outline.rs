//! The hierarchy panel while a menu is in front: the tree of its nodes, and
//! under it everything that can be dragged in.

use eframe::egui::{
    self, Align2, CornerRadius, CursorIcon, DragAndDrop, EventFilter, Id, Key, Modifiers, Rect, Response, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2, pos2, vec2,
};
use serde_json::{Value, json};

use super::tree::{self, Path};
use super::{Adding, Load, change, context_menu, kinds, rules, state};
use crate::editor::Editor;
use crate::panels::files::DraggedFile;
use crate::panels::hierarchy::beside_pointer;
use crate::project::AssetKind;
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

const ROW: f32 = space::ROW;
const STEP: f32 = 14.0;

/// A line of the tree.
struct Row {
    path: Path,
    parent: bool,
}

/// What the panel remembers between frames.
#[derive(Clone, Default)]
struct Kept {
    search: String,
    /// The name being typed.
    name: String,
    named: Option<Path>,
}

/// What of the nodes is dragged in the tree.
struct Dragged(Vec<Path>);

/// Shows the tree of the menu in front; whether there is one.
pub fn outline(ui: &mut Ui, editor: &mut Editor) -> bool {
    let Some(name) = super::front(editor) else { return false };
    let json = super::json(editor, &name);
    if !json["root"].is_object() {
        widgets::empty(ui, icons::LAYOUT, "This menu can't be read", "", |_| {});
        return true;
    }
    super::tidy(editor, &name, &json);
    let id = Id::unique(("menu outline", &name));
    let mut kept: Kept = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let high = ui.available_height();
    egui::Panel::bottom(id.with("add"))
        .resizable(true)
        .default_size((high * 0.52).min(420.0))
        .size_range(70.0..=(high - 90.0).max(80.0))
        .frame(egui::Frame::NONE)
        .show(ui, |ui| palette(ui, editor, &name, &mut kept));
    tree_of(ui, editor, &name, &json, &mut kept);
    ui.data_mut(|d| d.insert_temp(id, kept));
    true
}

fn rows(json: &Value, closed: &std::collections::BTreeSet<Path>) -> Vec<Row> {
    let mut rows = Vec::new();
    tree::each(json, &mut |path, node| {
        let hidden = (0..path.len()).any(|n| closed.contains(&path[..n]));
        if !hidden {
            rows.push(Row {
                path: path.to_vec(),
                parent: !tree::children(node).is_empty(),
            });
        }
    });
    rows
}

/// Whether the game has it away, as the example values say.
fn is_away(state: &super::State, path: &[usize], node: &Value) -> bool {
    node["shown"].is_string() && state.placed(path).is_some_and(|p| p.rect.width() <= 0.0)
}

/// What is odd about a node, for a mark beside it.
fn trouble(json: &Value, state: &super::State, path: &[usize], node: &Value) -> Option<String> {
    if let Some(name) = node["name"].as_str() {
        let same = tree::names(json).iter().filter(|n| *n == name).count();
        if same > 1 {
            return Some(format!(
                "{same} things are called \u{201c}{name}\u{201d}: code finds only the first"
            ));
        }
    }
    let placed = state.placed(path)?;
    let window = state.window?;
    let there = |up: &[usize]| {
        state
            .placed(up)
            .is_none_or(|p| p.rect.width() > 0.0 && p.rect.height() > 0.0)
    };
    let holds = kinds::holds(tree::kind(node));
    if !holds && !there(path) && path.split_last().is_none_or(|(_, up)| there(up)) && node["shown"].is_null() {
        return Some("It has no size, so nothing of it is seen".into());
    }
    let seen = placed.rect.width() <= 0.0 || window.intersects(placed.rect);
    (!seen).then(|| "It is outside of the screen".into())
}

fn tree_of(ui: &mut Ui, editor: &mut Editor, name: &str, json: &Value, kept: &mut Kept) {
    let t = theme(ui);
    ui.spacing_mut().item_spacing.y = 0.0;
    let body = ui.available_rect_before_wrap();
    let rows = rows(json, &state(editor, name).closed);
    let list = ui.scope_id().with("menu rows");
    let mut top = body.top();
    ScrollArea::vertical()
        .id_salt("menu tree")
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.add_space(4.0);
            top = ui.cursor().top();
            for row in &rows {
                draw(ui, list, editor, name, json, row, kept);
            }
            // Below the last row nothing is picked.
            let rest = ui.available_size_before_wrap().max(vec2(0.0, 12.0));
            let (_, rest) = ui.allocate_exact_size(rest, Sense::click());
            if rest.clicked() {
                state(editor, name).picked.clear();
            }
            if rest.secondary_clicked() {
                state(editor, name).here.clear();
            }
            rest.context_menu(|ui| context_menu(ui, editor, name));
        });
    if ui.rect_contains_pointer(body)
        || ui
            .memory(|m| m.focused())
            .is_some_and(|f| rows.iter().any(|r| f == list.with(&r.path)))
    {
        keys(ui, editor, name, &rows);
    }
    drop_here(ui, editor, name, json, &rows, body, top, &t);
}

fn keys(ui: &Ui, editor: &mut Editor, name: &str, rows: &[Row]) {
    if ui.ctx().text_edit_focused() || egui::Popup::is_any_open(ui.ctx()) {
        return;
    }
    let state = state(editor, name);
    let Some(now) = state.primary().cloned() else { return };
    let Some(at) = rows.iter().position(|r| r.path == now) else {
        return;
    };
    let pressed = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
    if pressed(Key::ArrowDown) && at + 1 < rows.len() {
        state.pick(rows[at + 1].path.clone());
    }
    if pressed(Key::ArrowUp) && at > 0 {
        state.pick(rows[at - 1].path.clone());
    }
    if pressed(Key::ArrowLeft) {
        if rows[at].parent && !state.closed.contains(&now) {
            state.closed.insert(now);
        } else if let Some((_, up)) = now.split_last() {
            state.pick(up.to_vec());
        }
    } else if pressed(Key::ArrowRight) && rows[at].parent && !state.closed.remove(&now) {
        state.pick(rows[(at + 1).min(rows.len() - 1)].path.clone());
    }
}

fn draw(ui: &mut Ui, list: Id, editor: &mut Editor, name: &str, json: &Value, row: &Row, kept: &mut Kept) {
    let t = theme(ui);
    let Some(node) = tree::node(json, &row.path) else {
        return;
    };
    let kind = tree::kind(node);
    // What it says, in the language that is shown.
    let key = node["text_key"].as_str();
    let said = key.map(|key| editor.texts.said(key).unwrap_or(key.into()));
    let said = said.or(node["text"].as_str().map(Into::into));
    let said = said.map(|said| said.lines().next().unwrap_or("").to_string());
    let label = match &said {
        Some(said) if key.is_some() && !node["name"].is_string() => said.clone(),
        _ => tree::title(node),
    };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let response = ui.interact(rect, list.with(&row.path), Sense::click_and_drag());
    let on = state(editor, name).is_picked(&row.path);
    let info = egui::WidgetInfo::selected(egui::Role::ListItem, true, on, &label);
    response.widget_info(|| info.clone());
    if response.has_focus() {
        let filter = EventFilter {
            vertical_arrows: true,
            horizontal_arrows: true,
            ..EventFilter::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, filter));
    }
    let carried = DragAndDrop::has_any_payload(ui.ctx());
    let over = state(editor, name).over.as_deref() == Some(&row.path[..]);
    let hot = response.contains_pointer() && !carried;
    if hot {
        state(editor, name).points_at(ui, row.path.clone());
    }
    let inner = rect.shrink2(vec2(4.0, 0.5));
    let round = CornerRadius::same(space::ROUND);
    if on {
        ui.painter().rect_filled(inner, round, t.selected);
    } else if hot || over {
        ui.painter().rect_filled(inner, round, t.raised);
    }
    let y = rect.center().y;
    let left = rect.left() + 10.0 + row.path.len() as f32 * STEP;
    for step in 0..row.path.len() {
        let x = rect.left() + 16.0 + step as f32 * STEP;
        ui.painter().vline(x, rect.y_range(), Stroke::new(1.0, t.line));
    }
    let sign = |x: f32, icon: &str, size: f32, color| {
        ui.painter()
            .text(pos2(x, y), Align2::CENTER_CENTER, icon, theme::regular(size), color)
    };
    if row.parent {
        let closed = state(editor, name).closed.contains(&row.path);
        let at = Rect::from_center_size(pos2(left + 6.0, y), Vec2::splat(18.0));
        let fold = ui.interact(at, response.id.with("fold"), Sense::click());
        let icon = if closed { icons::CARET_RIGHT } else { icons::CARET_DOWN };
        sign(
            left + 6.0,
            icon,
            size::SMALL,
            if fold.hovered() { t.text } else { t.text_faint },
        );
        if fold.clicked() {
            let state = state(editor, name);
            if !state.closed.remove(&row.path) {
                state.closed.insert(row.path.clone());
            }
        }
    }
    let gone = node["shown"] == false;
    let color = match (gone, kinds::holds(kind) && kind != "button") {
        (true, _) => t.text_faint,
        (_, true) => t.kind_group,
        _ => t.kind_2d,
    };
    let icon = match kind {
        // Which way things go in it says more than that it is a box.
        "panel" | "column" | "row" => match tree::flow(node) {
            tree::Flow::Row if kind != "panel" => icons::COLUMNS,
            tree::Flow::Column if kind != "panel" => icons::ROWS,
            _ => kinds::icon(kind),
        },
        _ => kinds::icon(kind),
    };
    sign(left + 22.0, icon, size::ICON, color);
    let text = left + 34.0;
    let mut right = rect.right() - 8.0;
    if is_away(state(editor, name), &row.path, node) {
        let at = Rect::from_center_size(pos2(right - 7.0, y), Vec2::splat(18.0));
        sign(right - 7.0, icons::EYE_SLASH, size::BODY, t.text_faint);
        let hint = "It isn't there with these example values";
        ui.interact(at, response.id.with("away"), Sense::hover())
            .on_hover_text(hint);
        right -= 20.0;
    }
    if let Some(why) = trouble(json, state(editor, name), &row.path, node) {
        let at = Rect::from_center_size(pos2(right - 7.0, y), Vec2::splat(18.0));
        sign(right - 7.0, icons::WARNING, size::BODY, t.warn);
        ui.interact(at, response.id.with("trouble"), Sense::hover())
            .on_hover_text(why);
        right -= 20.0;
    }
    if let Some(id) = node["name"].as_str() {
        // While a rule is chosen, what it changes; else what any does.
        let by = rules::that_change(json, id, None);
        let chosen = state(editor, name).rule;
        if chosen.map_or(!by.is_empty(), |at| by.contains(&at)) {
            let titles: Vec<String> = by.iter().map(|at| rules::title(&json["when"][*at])).collect();
            let at = Rect::from_center_size(pos2(right - 7.0, y), Vec2::splat(18.0));
            let color = if chosen.is_some() {
                t.guide
            } else {
                t.guide.gamma_multiply(0.6)
            };
            ui.painter().circle_filled(at.center(), 3.0, color);
            ui.interact(at, response.id.with("ruled"), Sense::hover())
                .on_hover_text(format!("Something of it is different when: {}", titles.join("; ")));
            right -= 20.0;
        }
    }
    if tree::pin(node).is_some() {
        sign(right - 7.0, icons::PUSH_PIN, size::BODY, t.text_faint);
        right -= 20.0;
    }
    if state(editor, name).renaming.as_ref() == Some(&row.path) {
        let at = Rect::from_min_max(pos2(text - 4.0, rect.top()), pos2(right, rect.bottom()));
        rename(ui, editor, name, node, &row.path, at, kept);
        return;
    }
    let named = node["name"].is_string();
    let color = if gone { t.text_faint } else { t.text };
    let words = Rect::from_x_y_ranges(text..=right.max(text), rect.y_range());
    let font = theme::regular(size::BODY);
    let galley = ui.painter().layout_no_wrap(label.clone(), font, color);
    let painter = ui.painter().with_clip_rect(words.intersect(ui.clip_rect()));
    let shown = Rect::from_min_size(pos2(text, y - galley.size().y / 2.0), galley.size());
    painter.galley(shown.min, galley, color);
    if named || tree::title(node) != kinds::name(kind) {
        // What it is, or what it says, after its name.
        let about = said.filter(|_| named).unwrap_or_else(|| kinds::name(kind).to_string());
        if about.to_lowercase() != label.to_lowercase() {
            let small = theme::regular(size::SMALL);
            painter.text(
                pos2(shown.right() + 7.0, y),
                Align2::LEFT_CENTER,
                about,
                small,
                t.text_faint,
            );
        }
    }
    act(ui, editor, name, json, row, &response, on, label);
}

#[expect(
    clippy::too_many_arguments,
    reason = "the second half of a row, which knows all of this"
)]
fn act(
    ui: &Ui,
    editor: &mut Editor,
    name: &str,
    json: &Value,
    row: &Row,
    response: &Response,
    on: bool,
    label: String,
) {
    if response.double_clicked() {
        let node = tree::node(json, &row.path);
        if let Some(file) = node.and_then(tree::inside) {
            super::page::open(editor, name, file);
        } else {
            state(editor, name).framing = Some(true);
        }
    } else if response.clicked() {
        response.request_focus();
        let more = ui.input(|i| i.modifiers.command || i.modifiers.shift);
        let state = state(editor, name);
        if more {
            state.toggle(row.path.clone());
        } else {
            state.pick(row.path.clone());
        }
    }
    if response.secondary_clicked() && !on {
        state(editor, name).pick(row.path.clone());
    }
    if response.drag_started() && !row.path.is_empty() {
        let paths = if on {
            state(editor, name)
                .picked
                .iter()
                .filter(|p| !p.is_empty())
                .cloned()
                .collect()
        } else {
            vec![row.path.clone()]
        };
        response.dnd_set_drag_payload(Dragged(paths));
    }
    if response.dragged() && !row.path.is_empty() {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        beside_pointer(ui, response.rect, label);
    }
    response.context_menu(|ui| context_menu(ui, editor, name));
}

/// Writes the name of a node, which code finds it by.
fn rename(ui: &mut Ui, editor: &mut Editor, name: &str, node: &Value, path: &Path, at: Rect, kept: &mut Kept) {
    let start = kept.named.as_ref() != Some(path);
    let before = node["name"].as_str().unwrap_or("").to_string();
    if start {
        kept.named = Some(path.clone());
        kept.name.clone_from(&before);
        if before.is_empty() {
            kept.name = tree::name_of_text(&tree::title(node));
        }
    }
    let edit = TextEdit::singleline(&mut kept.name)
        .font(theme::regular(size::BODY))
        .margin(egui::Margin::symmetric(4, 1));
    let edit = ui
        .new_child(egui::UiBuilder::new().max_rect(at))
        .put(at.shrink2(vec2(0.0, 1.0)), edit);
    if start {
        widgets::go_to(ui, &edit, &kept.name);
    } else if edit.lost_focus() {
        if !ui.input(|i| i.key_pressed(Key::Escape)) && kept.name != before {
            set_name(editor, name, path, kept.name.trim());
        }
        state(editor, name).renaming = None;
        kept.named = None;
    }
}

/// Gives a node another name, wherever the file says it.
pub fn set_name(editor: &mut Editor, name: &str, path: &Path, new: &str) {
    let label = if new.is_empty() {
        "Take the Name Away".to_string()
    } else {
        format!("Rename to {new}")
    };
    change(editor, name, &label, None, |json| {
        let old = tree::node(json, path)?["name"].as_str().map(str::to_string);
        tree::set(json, path, "name", (!new.is_empty()).then(|| new.into()));
        if old.is_some() && json["focus"].as_str() == old.as_deref() {
            match new {
                "" => drop(json.as_object_mut()?.remove("focus")),
                new => json["focus"] = new.into(),
            }
        }
        Some(vec![path.clone()])
    });
}

/// Shows where what is dragged goes in the tree, and puts it there.
#[expect(clippy::too_many_arguments, reason = "one step of a drag, which knows all of this")]
fn drop_here(
    ui: &Ui,
    editor: &mut Editor,
    name: &str,
    json: &Value,
    rows: &[Row],
    body: Rect,
    top: f32,
    t: &theme::Theme,
) {
    let Some(at) = ui.input(|i| i.pointer.interact_pos()).filter(|at| body.contains(*at)) else {
        return;
    };
    let moved = DragAndDrop::payload::<Dragged>(ui.ctx()).map(|d| d.0.clone());
    let copies = ui.input(|i| i.modifiers.alt);
    let (load, kind) = if let Some(paths) = moved {
        let kind = paths
            .first()
            .and_then(|p| tree::node(json, p))
            .map_or("", tree::kind)
            .to_string();
        let load = if copies {
            Load::Copies(paths)
        } else {
            Load::Nodes(paths)
        };
        (load, kind)
    } else if let Some(adding) = DragAndDrop::payload::<Adding>(ui.ctx()) {
        (Load::New(adding.0.clone()), tree::kind(&adding.0).to_string())
    } else if let Some(files) = DragAndDrop::payload::<DraggedFile>(ui.ctx())
        && let Some(node) = files.1.first().and_then(|file| super::node_of_file(editor, name, file))
    {
        let kind = tree::kind(&node).to_string();
        (Load::New(node), kind)
    } else {
        return;
    };
    let i = ((at.y - top) / ROW).max(0.0);
    let (i, part) = (i.floor() as usize, i.fract());
    let line = |row: usize, depth: usize| {
        let y = top + row as f32 * ROW;
        Rect::from_x_y_ranges(body.left() + 12.0 + depth as f32 * STEP..=body.right() - 4.0, y..=y)
    };
    let count = tree::node(json, &[]).map_or(0, |root| tree::children(root).len());
    let (parent, place, shown, into) = match rows.get(i) {
        None => (Path::new(), count, line(rows.len(), 1), false),
        Some(row) => {
            let Some(node) = tree::node(json, &row.path) else {
                return;
            };
            let takes = tree::takes(node, &kind);
            let edge = if takes { 0.27 } else { 0.5 };
            let depth = row.path.len();
            match row.path.split_last() {
                Some((&at, up)) if part < edge => (up.to_vec(), at, line(i, depth), false),
                _ if takes && (part <= 1.0 - edge || row.path.is_empty()) => {
                    let rect = Rect::from_x_y_ranges(
                        body.left() + 4.0..=body.right() - 4.0,
                        top + i as f32 * ROW..=top + (i + 1) as f32 * ROW,
                    );
                    (row.path.clone(), tree::children(node).len(), rect, true)
                }
                // Below an open one with things in it is before the first.
                _ if rows.get(i + 1).is_some_and(|next| next.path.len() > depth) && takes => {
                    (row.path.clone(), 0, line(i + 1, depth + 1), false)
                }
                Some((&at, up)) => (up.to_vec(), at + 1, line(i + 1, depth), false),
                None => return,
            }
        }
    };
    let fits = tree::node(json, &parent).is_some_and(|node| tree::takes(node, &kind));
    let itself = matches!(&load, Load::Nodes(paths) if paths.iter().any(|p| tree::is_in(&parent, p)));
    if !fits || itself {
        ui.ctx().set_cursor_icon(CursorIcon::NotAllowed);
        return;
    }
    let painter = ui.painter().with_clip_rect(body);
    if into {
        let round = CornerRadius::same(space::ROUND);
        painter.rect_stroke(shown, round, Stroke::new(1.5, t.accent), StrokeKind::Inside);
    } else {
        painter.circle_filled(shown.left_center(), 3.0, t.accent);
        painter.hline(shown.x_range(), shown.center().y, Stroke::new(2.0, t.accent));
    }
    if ui.input(|i| i.pointer.any_released()) {
        DragAndDrop::clear_payload(ui.ctx());
        super::put(editor, name, &load, &parent, place);
    }
}

// The things to add -------------------------------------------------------

fn palette(ui: &mut Ui, editor: &mut Editor, name: &str, kept: &mut Kept) {
    let t = theme(ui);
    let line = ui.max_rect().top();
    ui.painter()
        .hline(ui.max_rect().x_range(), line, Stroke::new(1.0, t.line));
    widgets::toolbar(ui, |ui| {
        ui.label(RichText::new("Add").font(theme::medium(size::BODY)));
        let width = ui.available_width();
        widgets::search(ui, &mut kept.search, "Button, health, list\u{2026}", width);
    });
    let words = kept.search.trim().to_lowercase();
    let found = kinds::search(&words);
    let parts: Vec<String> = editor
        .project
        .as_ref()
        .map_or_else(Vec::new, |p| p.of_kind(AssetKind::Menu))
        .into_iter()
        .filter(|file| file != name && (words.is_empty() || file.to_lowercase().contains(&words)))
        .collect();
    ScrollArea::vertical()
        .id_salt("menu palette")
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.add_space(space::S);
            // What a menu is mostly made of comes first.
            for group in [1, 2, 0, 3].map(|i| kinds::GROUPS[i]) {
                let kinds: Vec<_> = found.iter().filter(|k| k.group == group).collect();
                if kinds.is_empty() {
                    continue;
                }
                heading(ui, group);
                grid(ui, kinds.len(), |ui, i, rect| {
                    let kind = kinds[i];
                    tile(ui, editor, name, rect, kind.icon, kind.name, kind.help, || {
                        super::kinds::new(kind.kind)
                    });
                });
            }
            if !parts.is_empty() {
                heading(ui, "Your Menus as Parts");
                grid(ui, parts.len(), |ui, i, rect| {
                    let file = &parts[i];
                    let title = file
                        .rsplit('/')
                        .next()
                        .unwrap_or(file)
                        .trim_end_matches(".json")
                        .to_string();
                    let help = format!("{file}, put in here: a change in it shows wherever it is used");
                    let node = || json!({ "kind": "part", "file": file });
                    tile(ui, editor, name, rect, icons::PUZZLE_PIECE, &title, &help, node);
                });
            }
            if found.is_empty() && parts.is_empty() {
                widgets::empty(ui, icons::MAGNIFYING_GLASS, "Nothing found", "", |_| {});
            }
            ui.add_space(space::M);
        });
}

fn heading(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        let text = RichText::new(text).size(size::SMALL).color(theme(ui).text_faint);
        ui.set_min_height(24.0);
        ui.label(text);
    });
}

/// As many columns as there is room for.
fn grid(ui: &mut Ui, count: usize, mut add: impl FnMut(&mut Ui, usize, Rect)) {
    let room = ui.available_width() - 16.0;
    let columns = (room / 104.0).floor().max(1.0) as usize;
    let wide = room / columns as f32;
    let high = 28.0;
    let (rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), high * count.div_ceil(columns) as f32),
        Sense::hover(),
    );
    for i in 0..count {
        let at = vec2(8.0 + (i % columns) as f32 * wide, (i / columns) as f32 * high);
        add(ui, i, Rect::from_min_size(rect.min + at, vec2(wide, high)).shrink(1.5));
    }
}

/// One thing to add: a click puts it in, a drag where it is let go.
#[expect(clippy::too_many_arguments, reason = "what is drawn, and what it does")]
fn tile(
    ui: &Ui,
    editor: &mut Editor,
    name: &str,
    rect: Rect,
    icon: &str,
    title: &str,
    help: &str,
    node: impl Fn() -> Value,
) {
    let t = theme(ui);
    let id = ui.scope_id().with(("menu tile", title, icon));
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let info = egui::WidgetInfo::labeled(egui::Role::Button, true, title);
    response.widget_info(|| info.clone());
    let hot = response.hovered() || response.has_focus() || response.dragged();
    let round = CornerRadius::same(space::ROUND);
    ui.painter()
        .rect_filled(rect, round, if hot { t.hover } else { t.raised });
    let y = rect.center().y;
    let painter = ui
        .painter()
        .with_clip_rect(rect.shrink2(vec2(2.0, 0.0)).intersect(ui.clip_rect()));
    let color = if hot { t.accent } else { t.text_dim };
    painter.text(
        pos2(rect.left() + 14.0, y),
        Align2::CENTER_CENTER,
        icon,
        theme::regular(size::ICON),
        color,
    );
    let font = theme::regular(size::SMALL + 0.5);
    painter.text(pos2(rect.left() + 27.0, y), Align2::LEFT_CENTER, title, font, t.text);
    if response.clicked() {
        super::add(editor, name, node());
    }
    if response.drag_started() {
        response.dnd_set_drag_payload(Adding(node()));
    }
    if response.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        if !state(editor, name).placed.is_empty() {
            beside_pointer(ui, rect, format!("{icon}  {title}"));
        }
        return;
    }
    response.on_hover_text(help);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_box_hides_what_is_in_it() {
        let json = json!({ "root": { "kind": "panel", "children": [
            { "kind": "row", "children": [{ "kind": "label" }] }, { "kind": "label" } ] } });
        let count = |closed: &[Path]| rows(&json, &closed.iter().cloned().collect()).len();
        assert_eq!(count(&[]), 4);
        assert_eq!(count(&[vec![0]]), 3);
        assert_eq!(count(&[vec![]]), 1);
    }
}
