//! What the mouse does in the picture of a menu: picking, moving with a line
//! where a thing will land, sizes, the gaps between things, pins, and text
//! that is written where it stands.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, DragAndDrop, Id, Key, Modifiers, Painter, Pos2, Rect, Response,
    Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2, pos2, vec2,
};
use serde_json::{Value, json};

use super::preview::Placed;
use super::tree::{self, Flow, Path};
use super::{Adding, Load, kinds, state};
use crate::editor::Editor;
use crate::panels::files::DraggedFile;
use crate::panels::hierarchy::beside_pointer;
use crate::texts::Texts;
use crate::theme::{self, Theme, size, space, theme};

/// How near, in points of the editor, the mouse must be to an edge.
const NEAR: f32 = 5.0;
/// How far something moves to be in line with another.
const SNAPS: f32 = 6.0;
/// The least that is drawn and hit of a box with nothing in it.
const LEAST: f32 = 22.0;

/// Between the points of the game's window and those of the editor's.
#[derive(Clone, Copy)]
pub struct Map {
    pub origin: Pos2,
    pub zoom: f32,
}

impl Map {
    pub fn out(&self, at: Pos2) -> Pos2 {
        self.origin + at.to_vec2() * self.zoom
    }

    pub fn rect(&self, rect: Rect) -> Rect {
        Rect::from_min_max(self.out(rect.min), self.out(rect.max))
    }

    pub fn back(&self, at: Pos2) -> Pos2 {
        ((at - self.origin) / self.zoom).to_pos2()
    }
}

/// What the mouse is in the middle of.
#[derive(Debug, Clone, Default)]
pub enum Drag {
    #[default]
    None,
    /// Things in the flow, or one that is pinned, by this much of it.
    Move { paths: Vec<Path>, from: Pos2 },
    /// A pinned thing: its corner was here.
    Pinned {
        path: Path,
        from: Pos2,
        rect: Rect,
        step: u64,
    },
    /// An edge or a corner: -1, 0 or 1 across and down.
    Size {
        path: Path,
        side: [i8; 2],
        from: Pos2,
        rect: Rect,
        offset: Vec2,
        step: u64,
    },
    /// The gap between the children of a box.
    Gap {
        path: Path,
        across: bool,
        from: Pos2,
        gap: f32,
        step: u64,
    },
    /// A frame around things to pick.
    Frame { from: Pos2 },
}

#[derive(Default)]
pub struct Canvas {
    drag: Drag,
    /// The number typed while a size or a gap is dragged.
    typed: String,
    /// Where all was when the drag of an edge began. What it is in line with
    /// is measured there: a box grows with what is in it.
    before: Vec<Placed>,
    /// The text being written, for this node, as one step.
    writing: Option<(Path, String, u64)>,
}

/// Where something would land.
#[derive(Debug, Clone, PartialEq)]
pub struct Landing {
    pub parent: Path,
    pub at: usize,
    /// The box it goes into, and the line at its place there.
    pub into: Rect,
    pub line: [Pos2; 2],
}

/// The place of a node, large enough to be hit while nothing is in it.
fn body(json: &Value, placed: &Placed) -> Rect {
    let empty = tree::node(json, &placed.path)
        .is_some_and(|node| kinds::holds(tree::kind(node)) && tree::children(node).is_empty());
    if !empty {
        return placed.rect;
    }
    let mut rect = placed.rect;
    rect.max.x = rect.max.x.max(rect.min.x + LEAST * 2.0);
    rect.max.y = rect.max.y.max(rect.min.y + LEAST);
    rect
}

/// The nodes under `at`, the one in front first.
fn under<'p>(json: &Value, placed: &'p [Placed], at: Pos2) -> Vec<&'p Placed> {
    let hit = |p: &&Placed| {
        let rect = body(json, p);
        rect.width() > 0.0 && rect.height() > 0.0 && rect.contains(at)
    };
    placed.iter().rev().filter(hit).collect()
}

/// Where a thing of `kind` would land that is let go at `at`; `without` are
/// the things that are moved.
pub fn landing(json: &Value, placed: &[Placed], at: Pos2, kind: &str, without: &[Path]) -> Option<Landing> {
    let moved = |path: &[usize]| without.iter().any(|of| tree::is_in(path, of));
    let mut hit: Vec<&Placed> = under(json, placed, at);
    if hit.is_empty() {
        // Beside a small box: it is all there is.
        hit.extend(placed.first());
    }
    let takes = |p: &Placed| {
        let Some(node) = tree::node(json, &p.path) else {
            return false;
        };
        // A button is one thing, unless something is in it already.
        let closed = matches!(tree::kind(node), "button" | "part") && tree::children(node).is_empty();
        tree::takes(node, kind) && !closed && !moved(&p.path)
    };
    let mut into = hit.iter().find(|p| takes(p))?;
    // Close to its edge, it is the box around that is meant.
    if let Some((_, up)) = into.path.split_last()
        && let Some(around) = hit.iter().find(|p| p.path == up).filter(|p| takes(p))
        && let Some(flow) = tree::node(json, up).map(tree::flow)
    {
        let rect = body(json, into);
        let reach = |long: f32| (long * 0.22).min(8.0);
        let (x, y) = (reach(rect.width()), reach(rect.height()));
        let edge = match flow {
            Flow::Row => at.x < rect.left() + x || at.x > rect.right() - x,
            Flow::Column => at.y < rect.top() + y || at.y > rect.bottom() - y,
            Flow::Grid => at.x < rect.left() + x || at.x > rect.right() - x,
        };
        if edge {
            into = around;
        }
    }
    let node = tree::node(json, &into.path)?;
    let around = body(json, into);
    let room = if into.room.width() > 1.0 && into.room.height() > 1.0 {
        into.room
    } else {
        around
    };
    let wraps = node["layout"]["wrap"] == true;
    let flow = tree::flow(node);
    // Those it goes between.
    let mut inside: Vec<(usize, Rect)> = Vec::new();
    for (i, child) in tree::children(node).iter().enumerate() {
        let path = [&into.path[..], &[i]].concat();
        let place = placed.iter().find(|p| p.path == path);
        if let Some(place) = place.filter(|p| p.rect.is_positive() || p.rect.size().max_elem() > 0.0)
            && tree::pin(child).is_none()
        {
            inside.push((i, body(json, place)));
        }
    }
    let upright = |x: f32, rect: Rect| [pos2(x, rect.top()), pos2(x, rect.bottom())];
    let level = |y: f32, rect: Rect| [pos2(rect.left(), y), pos2(rect.right(), y)];
    let before = |(_, rect): &&(usize, Rect)| match flow {
        Flow::Column => at.y < rect.center().y,
        Flow::Row if !wraps => at.x < rect.center().x,
        // Line by line.
        _ => at.y < rect.top() || (at.y <= rect.bottom() && at.x < rect.center().x),
    };
    let next = inside.iter().position(|one| before(&one));
    let index = next.map_or_else(|| tree::children(node).len(), |i| inside[i].0);
    let last = next.unwrap_or(inside.len()).checked_sub(1).map(|i| inside[i].1);
    let next = next.map(|i| inside[i].1);
    let line = match (flow, last, next) {
        (_, None, None) => {
            let middle = room.center();
            match flow {
                Flow::Row => upright(middle.x.min(room.left() + 6.0), room),
                _ => level(middle.y.min(room.top() + 6.0), room),
            }
        }
        (Flow::Column, last, next) => {
            let y = match (last, next) {
                (Some(a), Some(b)) => (a.bottom() + b.top()) / 2.0,
                (Some(a), None) => (a.bottom() + 4.0).min(around.bottom().max(a.bottom())),
                (None, Some(b)) => b.top() - 4.0,
                (None, None) => room.top(),
            };
            level(y, room)
        }
        (_, last, next) => {
            // In a grid the line is beside the one it comes before.
            let same = |a: Rect, b: Rect| a.y_range().intersects(b.y_range()) && a.right() <= b.left() + 1.0;
            match (last, next) {
                (Some(a), Some(b)) if same(a, b) => upright((a.right() + b.left()) / 2.0, a.union(b)),
                (_, Some(b)) => upright(b.left() - 4.0, b),
                (Some(a), None) => upright(a.right() + 4.0, a),
                (None, None) => upright(room.left(), room),
            }
        }
    };
    Some(Landing {
        parent: into.path.clone(),
        at: index,
        into: around,
        line,
    })
}

/// The pin that is nearest to where `own` is in `room`, and how far it is
/// from there.
pub fn pin_for(own: Rect, room: Rect) -> (&'static str, Vec2) {
    let third = |at: f32, from: f32, to: f32| {
        let part = (at - from) / (to - from).max(1.0);
        if part < 1.0 / 3.0 {
            0
        } else if part <= 2.0 / 3.0 {
            1
        } else {
            2
        }
    };
    let (x, y) = (
        third(own.center().x, room.left(), room.right()),
        third(own.center().y, room.top(), room.bottom()),
    );
    let pin = PINS[y][x];
    (pin, offset_from(pin, own, room))
}

pub const PINS: [[&str; 3]; 3] = [
    ["top_left", "top", "top_right"],
    ["left", "center", "right"],
    ["bottom_left", "bottom", "bottom_right"],
];

/// Which part of its parent a pin is at, across and down.
pub fn part_of(pin: &str) -> Vec2 {
    for (y, row) in PINS.iter().enumerate() {
        if let Some(x) = row.iter().position(|p| *p == pin) {
            return vec2(x as f32 / 2.0, y as f32 / 2.0);
        }
    }
    Vec2::ZERO
}

/// How far `own` is from where `pin` puts it in `room`.
fn offset_from(pin: &str, own: Rect, room: Rect) -> Vec2 {
    own.min - (room.min + (room.size() - own.size()) * part_of(pin))
}

/// An offset as it is written: whole points, nothing for none.
pub fn offset(by: Vec2) -> Option<Value> {
    let (x, y) = (by.x.round(), by.y.round());
    (x != 0.0 || y != 0.0).then(|| json!([x as i64, y as i64]))
}

impl Canvas {
    /// Whether the mouse is in the middle of something.
    pub fn is_busy(&self) -> bool {
        !matches!(self.drag, Drag::None)
    }

    /// Everything over the picture: `whole` is the page, `window` the
    /// picture in it.
    #[expect(clippy::too_many_arguments, reason = "the page and where its picture is")]
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        name: &str,
        json: &Value,
        whole: Rect,
        window: Rect,
        map: Map,
        response: &Response,
    ) {
        let t = theme(ui);
        let placed = state(editor, name).placed.clone();
        let painter = ui.painter().with_clip_rect(whole);
        let pointer = ui.input(|i| i.pointer.latest_pos()).filter(|at| whole.contains(*at));
        let at = pointer.map(|at| map.back(at));
        let modifiers = ui.input(|i| i.modifiers);
        self.empty_boxes(&painter, &t, json, &placed, map);
        if self.write(ui, editor, name, json, &placed, map) {
            return;
        }
        let carried = carried(ui, editor, name);
        if let Some((load, node, title)) = carried {
            if let Some(at) = at.filter(|_| response.contains_pointer() || ui.rect_contains_pointer(whole)) {
                self.drop_here(ui, editor, name, json, &placed, map, at, load, &node, &title);
            }
            return;
        }
        let over = response.hovered().then_some(at).flatten();
        let picked = state(editor, name).picked.clone();
        let alone = match &picked[..] {
            [one] => placed.iter().find(|p| p.path == *one).cloned(),
            _ => None,
        };
        let hit = over.and_then(|at| under(json, &placed, at).first().map(|p| p.path.clone()));
        let gap_at = |at: Pos2| gap_at(json, &placed, &picked, map, at);
        // What a press here would take: an edge, a gap, or a thing.
        let edge = alone.as_ref().and_then(|own| {
            let at = pointer.filter(|_| response.contains_pointer())?;
            edge_at(json, own, map.rect(own.rect), at)
        });
        let gap = pointer
            .filter(|_| edge.is_none() && response.contains_pointer())
            .and_then(gap_at);
        if let Some(side) = edge {
            ui.ctx().set_cursor_icon(cursor(side));
        } else if let Some(gap) = &gap {
            let icon = if gap.across {
                CursorIcon::ResizeHorizontal
            } else {
                CursorIcon::ResizeVertical
            };
            ui.ctx().set_cursor_icon(icon);
        }
        if !self.is_busy() {
            let state = state(editor, name);
            match &hit {
                Some(path) => state.points_at(ui, path.clone()),
                None if over.is_some() => state.over = None,
                None => state.points_no_more(ui),
            }
        }
        if response.double_clicked() {
            match (edge, &alone, hit) {
                (Some(side), Some(own), _) => automatic(editor, name, json, &own.path, side),
                (_, _, Some(path)) => go_in(editor, name, json, &path),
                _ => {}
            }
        } else if response.clicked() && edge.is_none() {
            click(editor, name, hit, modifiers.shift || modifiers.command);
        } else if response.secondary_clicked()
            && let Some(path) = hit
        {
            let here = over.map_or_else(Vec::new, |at| under(json, &placed, at));
            state(editor, name).here = here.iter().map(|p| p.path.clone()).collect();
            if !picked.iter().any(|p| tree::is_in(&path, p)) {
                state(editor, name).pick(path);
            }
        }
        if response.drag_started_by(egui::PointerButton::Primary)
            && let Some(from) = ui.input(|i| i.pointer.press_origin())
        {
            // The edge is where the press was, not where the mouse is now.
            let edge = alone
                .as_ref()
                .and_then(|own| Some((own, edge_at(json, own, map.rect(own.rect), from)?)));
            let gap = if edge.is_none() { gap_at(from) } else { None };
            self.begin(
                editor,
                name,
                json,
                &placed,
                map.back(from),
                edge,
                gap.as_ref(),
                modifiers,
            );
        }
        self.go_on(ui, editor, name, json, &placed, map, at, modifiers);
        // The marks over the picture.
        let state = state(editor, name);
        if let Some(own) = state
            .over
            .as_ref()
            .and_then(|path| placed.iter().find(|p| p.path == *path))
            && !picked.contains(&own.path)
            && !self.is_busy()
        {
            let rect = map.rect(body(json, own));
            painter.rect_stroke(
                rect,
                0.0,
                Stroke::new(1.0, t.accent.gamma_multiply(0.75)),
                StrokeKind::Outside,
            );
            if picked.is_empty() || modifiers.alt {
                tag(&painter, &t, json, own, rect, window);
            }
            if modifiers.alt
                && let Some(from) = &alone
            {
                distances(&painter, &t, map, from.rect, own.rect);
            }
        }
        for path in &picked {
            let Some(own) = placed.iter().find(|p| p.path == *path) else {
                continue;
            };
            let rect = map.rect(body(json, own));
            painter.rect_stroke(rect, 0.0, Stroke::new(1.5, t.accent), StrokeKind::Outside);
        }
        if let Some(own) = &alone {
            let rect = map.rect(body(json, own));
            if tree::node(json, &own.path).is_some_and(|n| tree::pin(n).is_some())
                && let Some((_, up)) = own.path.split_last()
                && let Some(around) = placed.iter().find(|p| p.path == up)
            {
                pins(&painter, &t, json, own, around, map);
            }
            for side in sides(json, own) {
                let at = rect.center() + rect.size() / 2.0 * vec2(f32::from(side[0]), f32::from(side[1]));
                let dot = Rect::from_center_size(at, Vec2::splat(7.0));
                painter.rect(
                    dot,
                    1.5,
                    Color32::WHITE,
                    Stroke::new(1.0, t.accent),
                    StrokeKind::Outside,
                );
            }
        }
        if let Some(gap) = gap.filter(|_| !self.is_busy()) {
            hatch(&painter, &t, map.rect(gap.rect), gap.across);
            let text = format!("Gap {}", short(gap.gap));
            let rect = map.rect(gap.rect);
            let at = if gap.across {
                rect.center_top() - vec2(0.0, 14.0)
            } else {
                rect.right_center() + vec2(28.0, 0.0)
            };
            label(&painter, &t, at, &text, t.guide);
        }
    }

    /// Boxes with nothing in them would be nothing to see.
    fn empty_boxes(&self, painter: &Painter, t: &Theme, json: &Value, placed: &[Placed], map: Map) {
        for own in placed.iter().filter(|p| !p.path.is_empty()) {
            let Some(node) = tree::node(json, &own.path) else {
                continue;
            };
            let bare = matches!(tree::kind(node), "row" | "column" | "grid" | "slot" | "scroll" | "tab");
            if bare && tree::children(node).is_empty() && own.rect.min != own.rect.max {
                dashes(painter, map.rect(body(json, own)), t.accent.gamma_multiply(0.6));
            }
        }
    }

    // Writing -----------------------------------------------------------

    /// The text of a node written where it stands; whether one is.
    fn write(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        name: &str,
        json: &Value,
        placed: &[Placed],
        map: Map,
    ) -> bool {
        let wanted = state(editor, name).writing.clone();
        let Some(path) = wanted else {
            self.writing = None;
            return false;
        };
        let place = placed.iter().find(|p| p.path == path);
        let node = tree::node(json, &path).filter(|node| kinds::has_text(tree::kind(node)));
        let Some(node) = node else {
            state(editor, name).writing = None;
            return false;
        };
        // One that was just added is drawn in the next frame.
        let Some(place) = place.filter(|p| p.rect.width() > 0.0) else {
            ui.ctx().request_repaint();
            return true;
        };
        let key = node["text_key"].as_str().map(str::to_string);
        let new = self.writing.as_ref().is_none_or(|(of, ..)| *of != path);
        if new {
            let text = match &key {
                Some(key) => editor.texts.text(editor.texts.language(), key).unwrap_or_default(),
                None => node["text"].as_str().unwrap_or("").to_string(),
            };
            self.writing = Some((path.clone(), text, super::step()));
        }
        let Some((_, text, step)) = &mut self.writing else {
            return false;
        };
        let step = *step;
        let t = theme(ui);
        let mut rect = map.rect(place.rect);
        rect = Rect::from_center_size(rect.center(), rect.size().max(vec2(90.0, 28.0)) + vec2(8.0, 4.0));
        let high = node["text_size"]
            .as_f64()
            .unwrap_or(if tree::kind(node) == "title" { 28.0 } else { 18.0 }) as f32;
        let font = egui::FontId::proportional((high * map.zoom * 0.82).clamp(11.0, 60.0));
        let layer = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        let mut child = layer;
        child.painter().rect(
            rect,
            CornerRadius::same(space::ROUND),
            t.field,
            Stroke::new(1.5, t.accent),
            StrokeKind::Outside,
        );
        let id = Id::unique(("menu text", name));
        let edit = TextEdit::multiline(text)
            .id(id)
            .font(font)
            .desired_rows(1)
            .desired_width(rect.width() - 12.0)
            .frame(egui::Frame::NONE)
            .align(Align2::CENTER_TOP)
            .return_key(egui::KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
            .event_filter(crate::fields::KEYS);
        let edit = child.put(rect.shrink2(vec2(6.0, 3.0)), edit);
        if new {
            crate::widgets::go_to(ui, &edit, text);
        }
        let done = edit.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        let back = crate::fields::escaped(ui, &edit);
        let text = text.clone();
        if edit.changed() && key.is_none() {
            super::write_text(editor, name, &path, &text, step);
        }
        if back && let Ok(sheet) = editor.sheet(name) {
            sheet.cancel();
        }
        if done || back || (!new && edit.lost_focus()) {
            // A text by its key is one of the languages, which are all written at once.
            if let Some(key) = key
                .as_ref()
                .filter(|key| !back && editor.texts.text(editor.texts.language(), key) != Some(text.clone()))
            {
                Texts::write(editor, key, &text);
            }
            super::seal(editor, name);
            self.writing = None;
            state(editor, name).writing = None;
        }
        true
    }

    // Dropping ----------------------------------------------------------

    /// Shows where what is carried would land, and puts it there.
    #[expect(clippy::too_many_arguments, reason = "one step of a drag, which knows all of this")]
    fn drop_here(
        &self,
        ui: &Ui,
        editor: &mut Editor,
        name: &str,
        json: &Value,
        placed: &[Placed],
        map: Map,
        at: Pos2,
        load: Load,
        node: &Value,
        title: &str,
    ) {
        let t = theme(ui);
        let released = ui.input(|i| i.pointer.any_released());
        beside_pointer(ui, Rect::NOTHING, title.to_string());
        let landing = landing(json, placed, at, tree::kind(node), &[]);
        let Some(landing) = landing else {
            ui.ctx().set_cursor_icon(CursorIcon::NotAllowed);
            return;
        };
        show_landing(ui.painter(), &t, json, map, &landing);
        if released {
            DragAndDrop::clear_payload(ui.ctx());
            let kind = tree::kind(node).to_string();
            if super::put(editor, name, &load, &landing.parent, landing.at) && kinds::has_text(&kind) {
                let state = state(editor, name);
                state.writing = state.primary().cloned();
            }
        }
    }

    // Dragging ----------------------------------------------------------

    #[expect(clippy::too_many_arguments, reason = "one step of a drag, which knows all of this")]
    fn begin(
        &mut self,
        editor: &mut Editor,
        name: &str,
        json: &Value,
        placed: &[Placed],
        from: Pos2,
        edge: Option<(&Placed, [i8; 2])>,
        gap: Option<&Gap>,
        modifiers: Modifiers,
    ) {
        let step = super::step();
        if let Some((own, side)) = edge {
            let offset = &tree::node(json, &own.path).map_or(Value::Null, |n| n["layout"]["offset"].clone());
            let number = |i: usize| offset[i].as_f64().unwrap_or(0.0) as f32;
            self.before = placed.to_vec();
            self.drag = Drag::Size {
                path: own.path.clone(),
                side,
                from,
                rect: own.rect,
                offset: vec2(number(0), number(1)),
                step,
            };
            return;
        }
        if let Some(gap) = gap {
            self.drag = Drag::Gap {
                path: gap.path.clone(),
                across: gap.across,
                from,
                gap: gap.gap,
                step,
            };
            return;
        }
        let hit = under(json, placed, from);
        let picked = state(editor, name).picked.clone();
        // What is picked is moved, also by what is in it; else what is hit.
        let own = picked.iter().any(|p| !p.is_empty() && hit.iter().any(|h| h.path == *p));
        let paths = if own {
            tree::tops(&picked)
        } else {
            match hit.first().filter(|p| !p.path.is_empty()) {
                Some(hit) => {
                    state(editor, name).pick(hit.path.clone());
                    vec![hit.path.clone()]
                }
                None => {
                    self.drag = Drag::Frame { from };
                    return;
                }
            }
        };
        if let [path] = &paths[..]
            && !modifiers.alt
            && tree::node(json, path).is_some_and(|n| tree::pin(n).is_some_and(|pin| pin != "fill"))
            && let Some(own) = placed.iter().find(|p| p.path == *path)
        {
            self.drag = Drag::Pinned {
                path: path.clone(),
                from,
                rect: own.rect,
                step,
            };
            return;
        }
        self.drag = Drag::Move { paths, from };
    }

    #[expect(clippy::too_many_arguments, reason = "one step of a drag, which knows all of this")]
    fn go_on(
        &mut self,
        ui: &Ui,
        editor: &mut Editor,
        name: &str,
        json: &Value,
        placed: &[Placed],
        map: Map,
        at: Option<Pos2>,
        modifiers: Modifiers,
    ) {
        if !self.is_busy() {
            return;
        }
        let t = theme(ui);
        let painter = ui.painter();
        let at = at.or_else(|| Some(map.back(ui.input(|i| i.pointer.latest_pos())?)));
        let released = ui.input(|i| !i.pointer.primary_down());
        let back = ui.input_mut_escape();
        if back {
            if let Ok(sheet) = editor.sheet(name) {
                sheet.cancel();
            }
            self.drag = Drag::None;
            self.typed.clear();
            return;
        }
        let Some(at) = at else { return };
        let typed = self.type_number(ui);
        match self.drag.clone() {
            Drag::None => {}
            Drag::Move { paths, from } => {
                let moved: Vec<&Placed> = placed.iter().filter(|p| paths.contains(&p.path)).collect();
                let copies = modifiers.alt;
                ui.ctx()
                    .set_cursor_icon(if copies { CursorIcon::Copy } else { CursorIcon::Grabbing });
                for own in &moved {
                    let rect = map.rect(own.rect);
                    if !copies {
                        painter.rect_filled(rect, 0.0, t.panel.gamma_multiply(0.55));
                    }
                    let ghost = rect.translate((at - from) * map.zoom);
                    painter.rect(
                        ghost,
                        2.0,
                        t.accent.gamma_multiply(0.14),
                        Stroke::new(1.0, t.accent),
                        StrokeKind::Inside,
                    );
                }
                let kind = paths
                    .first()
                    .and_then(|p| tree::node(json, p))
                    .map_or("", tree::kind)
                    .to_string();
                let without = if copies { &[][..] } else { &paths[..] };
                let landing = landing(json, placed, at, &kind, without);
                if let Some(landing) = &landing {
                    show_landing(painter, &t, json, map, landing);
                }
                if released && let Some(landing) = landing {
                    let load = if copies {
                        Load::Copies(paths)
                    } else {
                        Load::Nodes(paths)
                    };
                    super::put(editor, name, &load, &landing.parent, landing.at);
                }
            }
            Drag::Pinned { path, from, rect, step } => {
                self.move_pinned(
                    ui,
                    editor,
                    name,
                    json,
                    placed,
                    map,
                    (&path, from, rect, step),
                    at,
                    modifiers,
                );
            }
            Drag::Size {
                path,
                side,
                from,
                rect,
                offset,
                step,
            } => {
                ui.ctx().set_cursor_icon(cursor(side));
                resize(
                    ui,
                    editor,
                    name,
                    json,
                    placed,
                    map,
                    &Sizing {
                        path,
                        side,
                        by: at - from,
                        rect,
                        offset,
                        step,
                        typed,
                        before: &self.before,
                    },
                    modifiers,
                );
            }
            Drag::Gap {
                path,
                across,
                from,
                gap,
                step,
            } => {
                let by = if across { at.x - from.x } else { at.y - from.y };
                let to = typed.unwrap_or_else(|| (gap + by).max(0.0).round());
                let old = tree::node(json, &path)
                    .map(|n| n["layout"]["gap"].clone())
                    .unwrap_or_default();
                let value = match old {
                    Value::Array(mut both) if both.len() == 2 => {
                        both[usize::from(!across)] = tree::number(to);
                        Value::Array(both)
                    }
                    _ => tree::number(to),
                };
                let picked = state(editor, name).picked.clone();
                super::change(editor, name, "Change Gap", Some(step), |json| {
                    tree::set(json, &path, "layout.gap", Some(value));
                    Some(picked)
                });
                for gap in gaps(json, placed, std::slice::from_ref(&path)) {
                    hatch(painter, &t, map.rect(gap.rect), gap.across);
                }
                label(
                    painter,
                    &t,
                    map.out(at) + vec2(0.0, -20.0),
                    &format!("Gap {}", short(to)),
                    t.guide,
                );
            }
            Drag::Frame { from } => {
                let frame = Rect::from_two_pos(from, at);
                painter.rect(
                    map.rect(frame),
                    0.0,
                    t.accent.gamma_multiply(0.12),
                    Stroke::new(1.0, t.accent),
                    StrokeKind::Inside,
                );
                // Things that are all in the frame, and nothing in them.
                let all: Vec<Path> = placed
                    .iter()
                    .filter(|p| !p.path.is_empty() && p.rect.width() > 0.0 && frame.contains_rect(p.rect))
                    .map(|p| p.path.clone())
                    .collect();
                state(editor, name).picked = tree::tops(&all);
            }
        }
        if released {
            super::seal(editor, name);
            self.drag = Drag::None;
            self.typed.clear();
        }
        ui.ctx().request_repaint();
    }

    /// The number that is typed during a drag of a size or a gap.
    fn type_number(&mut self, ui: &Ui) -> Option<f32> {
        if !matches!(self.drag, Drag::Size { .. } | Drag::Gap { .. }) {
            return None;
        }
        ui.input_mut(|i| {
            i.events.retain(|event| match event {
                egui::Event::Text(text) if text.chars().all(|c| c.is_ascii_digit() || c == '.') => {
                    self.typed.push_str(text);
                    false
                }
                _ => true,
            });
            if i.consume_key(Modifiers::NONE, Key::Backspace) {
                self.typed.pop();
            }
        });
        self.typed.parse().ok()
    }

    /// Moves a pinned thing, in line with what is around it.
    #[expect(clippy::too_many_arguments, reason = "one step of a drag, which knows all of this")]
    fn move_pinned(
        &self,
        ui: &Ui,
        editor: &mut Editor,
        name: &str,
        json: &Value,
        placed: &[Placed],
        map: Map,
        (path, from, rect, step): (&Path, Pos2, Rect, u64),
        at: Pos2,
        modifiers: Modifiers,
    ) {
        let t = theme(ui);
        let painter = ui.painter();
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        let up = &path[..path.len() - 1];
        let Some(room) = placed.iter().find(|p| p.path == up).map(|p| p.room) else {
            return;
        };
        let mut to = rect.translate(at - from);
        if !modifiers.command {
            let others = placed.iter().filter(|p| {
                p.path.len() == path.len() && p.path[..up.len()] == *up && p.path != *path && p.rect.width() > 0.0
            });
            let mut around = vec![room];
            around.extend(others.map(|p| p.rect));
            let (by, lines) = snap(to, &around, SNAPS / map.zoom);
            to = to.translate(by);
            for [a, b] in lines {
                painter.line_segment([map.out(a), map.out(b)], Stroke::new(1.0, t.guide));
            }
        }
        // Shift keeps the pin; otherwise it is the nearest one.
        let now = tree::node(json, path)
            .and_then(tree::pin)
            .unwrap_or("top_left")
            .to_string();
        let (pin, by) = if modifiers.shift {
            (now.as_str(), offset_from(&now, to, room))
        } else {
            pin_for(to, room)
        };
        let picked = vec![path.clone()];
        let label_of = tree::node(json, path).map_or_else(String::new, tree::title);
        super::change(editor, name, &format!("Move {label_of}"), Some(step), |json| {
            tree::set(json, path, "layout.pin", Some(pin.into()));
            tree::set(json, path, "layout.offset", offset(by));
            Some(picked)
        });
        // Lines to the sides it keeps its distance from.
        let part = part_of(pin);
        let shown = map.rect(to);
        let stroke = Stroke::new(1.0, t.guide);
        if part.x != 0.5 {
            let (a, b) = if part.x == 0.0 {
                (map.out(room.min).x, shown.left())
            } else {
                (shown.right(), map.out(room.max).x)
            };
            painter.hline(a.min(b)..=a.max(b), shown.center().y, stroke);
            label(
                painter,
                &t,
                pos2((a + b) / 2.0, shown.center().y),
                &short(by.x.abs()),
                t.guide,
            );
        }
        if part.y != 0.5 {
            let (a, b) = if part.y == 0.0 {
                (map.out(room.min).y, shown.top())
            } else {
                (shown.bottom(), map.out(room.max).y)
            };
            painter.vline(shown.center().x, a.min(b)..=a.max(b), stroke);
            label(
                painter,
                &t,
                pos2(shown.center().x, (a + b) / 2.0),
                &short(by.y.abs()),
                t.guide,
            );
        }
    }
}

/// The gaps that can be dragged: those in the picked box, or in the one
/// around what is picked.
fn gaps(json: &Value, placed: &[Placed], picked: &[Path]) -> Vec<Gap> {
    let [path] = picked else { return Vec::new() };
    let mut out = gaps_in(json, placed, path);
    if out.is_empty()
        && let Some((_, up)) = path.split_last()
    {
        out = gaps_in(json, placed, up);
    }
    out
}

/// The gap that a press at `at` takes.
fn gap_at(json: &Value, placed: &[Placed], picked: &[Path], map: Map, at: Pos2) -> Option<Gap> {
    let hit = under(json, placed, map.back(at)).first().map(|p| p.path.clone());
    let mut all = gaps(json, placed, picked);
    if let Some(path) = hit.as_ref().filter(|path| !picked.contains(path)) {
        // A wide one of a box that isn't picked is there to take the box.
        let small = |gap: &Gap| if gap.across { gap.rect.width() } else { gap.rect.height() } * map.zoom <= 40.0;
        all.extend(gaps_in(json, placed, path).into_iter().filter(small));
    }
    // What lies over a gap is what a press is for.
    let free = |gap: &Gap| {
        hit.as_ref().is_none_or(|hit| {
            let inside = hit.len() > gap.path.len() && hit.starts_with(&gap.path);
            let pinned = || tree::node(json, hit).is_some_and(|node| tree::pin(node).is_some());
            !inside || (hit.len() == gap.path.len() + 1 && !pinned())
        })
    };
    all.into_iter()
        .find(|gap| map.rect(gap.rect).expand(1.0).contains(at) && free(gap))
}

/// The room between two things that follow each other.
#[derive(Debug, Clone, PartialEq)]
struct Gap {
    path: Path,
    rect: Rect,
    across: bool,
    gap: f32,
}

fn gaps_in(json: &Value, placed: &[Placed], path: &[usize]) -> Vec<Gap> {
    let Some(node) = tree::node(json, path) else {
        return Vec::new();
    };
    let flow = tree::flow(node);
    if flow == Flow::Grid || node["layout"]["wrap"] == true || node["layout"]["spread"] == "between" {
        return Vec::new();
    }
    let across = flow == Flow::Row;
    let inside: Vec<Rect> = (0..tree::children(node).len())
        .filter(|i| tree::pin(&tree::children(node)[*i]).is_none())
        .filter_map(|i| {
            let path = [path, &[i]].concat();
            placed.iter().find(|p| p.path == path).map(|p| p.rect)
        })
        .filter(|rect| rect.width() > 0.0 && rect.height() > 0.0)
        .collect();
    let between = |two: &[Rect]| {
        let (a, b) = (two[0], two[1]);
        let rect = if across {
            Rect::from_x_y_ranges(a.right()..=b.left(), a.top().min(b.top())..=a.bottom().max(b.bottom()))
        } else {
            Rect::from_x_y_ranges(a.left().min(b.left())..=a.right().max(b.right()), a.bottom()..=b.top())
        };
        let measured = if across { rect.width() } else { rect.height() };
        let said = &node["layout"]["gap"];
        let said = said.as_f64().or_else(|| said[usize::from(!across)].as_f64());
        // One of nothing can still be taken hold of.
        let rect = if measured < 6.0 {
            rect.expand2(if across { vec2(3.0, 0.0) } else { vec2(0.0, 3.0) })
        } else {
            rect
        };
        (measured >= 0.0).then(|| Gap {
            path: path.to_vec(),
            rect,
            across,
            gap: said.map_or(measured, |n| n as f32),
        })
    };
    inside.windows(2).filter_map(between).collect()
}

/// Which edge or corner of a thing is at `at`, if it can be dragged.
fn edge_at(json: &Value, own: &Placed, rect: Rect, at: Pos2) -> Option<[i8; 2]> {
    // Of a small thing the middle stays for moving it.
    let near = |long: f32| NEAR.min(long * 0.25).max(2.0);
    let (x, y) = (near(rect.width()), near(rect.height()));
    if !rect.expand(NEAR).contains(at) {
        return None;
    }
    let side = |at: f32, from: f32, to: f32, near: f32| {
        if (at - to).abs() <= NEAR && at > to - near {
            1
        } else if (at - from).abs() <= NEAR && at < from + near {
            -1
        } else {
            0
        }
    };
    let side = [
        side(at.x, rect.left(), rect.right(), x),
        side(at.y, rect.top(), rect.bottom(), y),
    ];
    let can = sides(json, own);
    if can.contains(&side) {
        return Some(side);
    }
    // At a corner that isn't one of them, the edge.
    [[side[0], 0], [0, side[1]]].into_iter().find(|side| can.contains(side))
}

/// The edges and corners that change the size of a thing.
fn sides(json: &Value, own: &Placed) -> Vec<[i8; 2]> {
    let Some(node) = tree::node(json, &own.path) else {
        return Vec::new();
    };
    let root = own.path.is_empty();
    if matches!(tree::kind(node), "slot" | "tab") || (root && tree::kind(node) != "panel") {
        return Vec::new();
    }
    match tree::pin(node) {
        Some("fill") => Vec::new(),
        Some(_) => vec![[-1, -1], [0, -1], [1, -1], [-1, 0], [1, 0], [-1, 1], [0, 1], [1, 1]],
        // The others would push it along, not follow the mouse.
        None => vec![[1, 0], [0, 1], [1, 1]],
    }
}

const fn cursor(side: [i8; 2]) -> CursorIcon {
    match side {
        [_, 0] => CursorIcon::ResizeHorizontal,
        [0, _] => CursorIcon::ResizeVertical,
        [1, 1] | [-1, -1] => CursorIcon::ResizeNwSe,
        _ => CursorIcon::ResizeNeSw,
    }
}

struct Sizing<'a> {
    path: Path,
    side: [i8; 2],
    by: Vec2,
    rect: Rect,
    offset: Vec2,
    step: u64,
    /// The size that was typed.
    typed: Option<f32>,
    /// Where all was before.
    before: &'a [Placed],
}

#[expect(clippy::too_many_arguments, reason = "one step of a drag, which knows all of this")]
fn resize(
    ui: &Ui,
    editor: &mut Editor,
    name: &str,
    json: &Value,
    placed: &[Placed],
    map: Map,
    of: &Sizing,
    modifiers: Modifiers,
) {
    let t = theme(ui);
    let Some(node) = tree::node(json, &of.path) else { return };
    let around = of
        .path
        .split_last()
        .and_then(|(_, up)| of.before.iter().find(|p| p.path == up));
    let parent = of.path.split_last().and_then(|(_, up)| tree::node(json, up));
    let pin = tree::pin(node).map(str::to_string);
    let part = pin.as_deref().map(part_of);
    let root = of.path.is_empty();
    let mut said = Vec::new();
    let mut offset_by = of.offset;
    for axis in 0..2 {
        if of.side[axis] == 0 {
            continue;
        }
        let across = axis == 0;
        let long = |rect: Rect| if across { rect.width() } else { rect.height() };
        let by = if across { of.by.x } else { of.by.y } * f32::from(of.side[axis]);
        // What stands in the middle grows to both sides.
        let along = parent.map(tree::flow).is_some_and(|f| (f == Flow::Row) == across);
        let middle = |node: &Value| {
            let own = node["layout"]["align_self"].as_str();
            let align = own.or_else(|| parent?["layout"]["align"].as_str());
            !along && align == Some("center")
        };
        let part = part.map(|p| if across { p.x } else { p.y });
        let centred = root || part.map_or_else(|| middle(node), |p| p == 0.5);
        let mut to = (long(of.rect) + by * if centred { 2.0 } else { 1.0 }).max(0.0);
        let mut value = None;
        let typed = of.typed.filter(|_| axis == 0 || of.side[0] == 0);
        if let Some(typed) = typed {
            to = typed;
        } else if !modifiers.command {
            let near = SNAPS / map.zoom;
            let room = around.filter(|_| pin.is_none()).map(|p| long(p.room));
            // All there is, if it is alone across the flow.
            if let Some(room) = room.filter(|room| !along && (to - room).abs() < near) {
                to = room;
                value = Some(json!("fill"));
            } else {
                let beside = of.before.iter().filter(|p| {
                    p.path.len() == of.path.len()
                        && p.path != of.path
                        && !p.path.is_empty()
                        && p.path[..p.path.len() - 1] == of.path[..of.path.len() - 1]
                });
                let same = beside
                    .map(|p| (long(p.rect), &p.path))
                    .filter(|(l, _)| (to - l).abs() < near);
                if let Some((long, path)) = same.min_by(|a, b| (to - a.0).abs().total_cmp(&(to - b.0).abs())) {
                    to = long;
                    let stroke = Stroke::new(1.0, t.guide);
                    if let Some(now) = placed.iter().find(|p| p.path == *path) {
                        ui.painter()
                            .rect_stroke(map.rect(now.rect), 0.0, stroke, StrokeKind::Outside);
                    }
                }
            }
        }
        let to = to.round();
        said.push((
            if across { "layout.width" } else { "layout.height" },
            value.unwrap_or_else(|| tree::number(to)),
        ));
        // The side across from the pin stays where it is.
        if let Some(part) = part.filter(|p| *p != 0.5) {
            let grown = to - long(of.rect);
            let pinned = if part == 0.0 { -1 } else { 1 };
            if of.side[axis] == pinned {
                let by = grown * f32::from(pinned);
                if across {
                    offset_by.x += by;
                } else {
                    offset_by.y += by;
                }
            }
        }
    }
    let picked = vec![of.path.clone()];
    let title = tree::title(node);
    super::change(editor, name, &format!("Resize {title}"), Some(of.step), |json| {
        for (key, value) in said {
            tree::set(json, &of.path, key, Some(value));
        }
        if pin.is_some() && offset_by != of.offset {
            tree::set(json, &of.path, "layout.offset", offset(offset_by));
        }
        Some(picked)
    });
    // The numbers go along.
    if let Some(own) = placed.iter().find(|p| p.path == of.path) {
        let rect = map.rect(own.rect);
        let size = |key: &str, long: f32| match tree::node(json, &of.path).and_then(|n| tree::get(n, key)) {
            Some(value) if value == "fill" => "Fill".to_string(),
            _ => short(long),
        };
        let text = format!(
            "{} \u{d7} {}",
            size("layout.width", own.rect.width()),
            size("layout.height", own.rect.height())
        );
        label(
            ui.painter(),
            &t,
            rect.center_bottom() + vec2(0.0, 16.0),
            &text,
            t.accent,
        );
    }
}

/// Has an edge that was double-clicked be as its content wants it.
fn automatic(editor: &mut Editor, name: &str, json: &Value, path: &[usize], side: [i8; 2]) {
    let title = tree::node(json, path).map_or_else(String::new, tree::title);
    let picked = vec![path.to_vec()];
    super::change(editor, name, &format!("Automatic Size of {title}"), None, |json| {
        for (key, on) in [("layout.width", side[0] != 0), ("layout.height", side[1] != 0)] {
            if on {
                tree::set(json, path, key, None);
            }
        }
        Some(picked)
    });
}

/// A thing was clicked: it is picked, and its box when it is clicked again.
fn click(editor: &mut Editor, name: &str, hit: Option<Path>, more: bool) {
    let state = state(editor, name);
    let Some(hit) = hit else {
        if !more {
            state.picked.clear();
        }
        return;
    };
    if more {
        state.toggle(hit);
        return;
    }
    let up = match &state.picked[..] {
        [one] if !one.is_empty() && tree::is_in(&hit, one) => Some(one[..one.len() - 1].to_vec()),
        _ => None,
    };
    state.pick(up.unwrap_or(hit));
}

/// A double click: a text is written, a part opens its own file.
fn go_in(editor: &mut Editor, name: &str, json: &Value, path: &Path) {
    let Some(node) = tree::node(json, path) else { return };
    state(editor, name).pick(path.clone());
    if let Some(file) = tree::inside(node) {
        super::page::open(editor, name, file);
    } else if kinds::has_text(tree::kind(node)) {
        state(editor, name).writing = Some(path.clone());
    }
}

/// How far `rect` has to go to be in line with one of `around`, and the
/// lines that show with what.
fn snap(rect: Rect, around: &[Rect], near: f32) -> (Vec2, Vec<[Pos2; 2]>) {
    let marks = |r: Rect| [[r.left(), r.center().x, r.right()], [r.top(), r.center().y, r.bottom()]];
    let own = marks(rect);
    let mut by = Vec2::ZERO;
    let mut lines = Vec::new();
    for axis in 0..2 {
        let mut best: Option<(f32, f32, Rect)> = None;
        for other in around {
            for a in own[axis] {
                for b in marks(*other)[axis] {
                    let far = b - a;
                    if far.abs() < near && best.is_none_or(|(now, ..)| far.abs() < now.abs()) {
                        best = Some((far, b, *other));
                    }
                }
            }
        }
        if let Some((far, line, other)) = best {
            by[axis] = far;
            let both = other.union(rect);
            lines.push(if axis == 0 {
                [pos2(line, both.top()), pos2(line, both.bottom())]
            } else {
                [pos2(both.left(), line), pos2(both.right(), line)]
            });
        }
    }
    (by, lines)
}

// What is carried in ------------------------------------------------------

/// What is dragged over the page from the Add list, the tree or the files.
fn carried(ui: &Ui, editor: &Editor, name: &str) -> Option<(Load, Value, String)> {
    if let Some(adding) = DragAndDrop::payload::<Adding>(ui.ctx()) {
        let node = adding.0.clone();
        let title = format!("{}  {}", kinds::icon(tree::kind(&node)), tree::title(&node));
        return Some((Load::New(node.clone()), node, title));
    }
    let files = DragAndDrop::payload::<DraggedFile>(ui.ctx())?;
    let node = super::node_of_file(editor, name, files.1.first()?)?;
    let title = format!("{}  {}", kinds::icon(tree::kind(&node)), tree::title(&node));
    Some((Load::New(node.clone()), node, title))
}

// Marks -------------------------------------------------------------------

fn show_landing(painter: &Painter, t: &Theme, json: &Value, map: Map, landing: &Landing) {
    let into = map.rect(landing.into);
    painter.rect(
        into,
        2.0,
        t.accent.gamma_multiply(0.06),
        Stroke::new(1.0, t.accent.gamma_multiply(0.7)),
        StrokeKind::Outside,
    );
    let [a, b] = landing.line.map(|at| map.out(at));
    painter.line_segment([a, b], Stroke::new(3.0, t.accent));
    painter.circle_filled(a, 4.0, t.accent);
    painter.circle_filled(b, 4.0, t.accent);
    if let Some(node) = tree::node(json, &landing.parent) {
        let text = format!("{}  {}", kinds::icon(tree::kind(node)), tree::title(node));
        label(painter, t, into.left_top() + vec2(0.0, -11.0), &text, t.accent);
    }
}

/// The name of a thing at its corner.
fn tag(painter: &Painter, t: &Theme, json: &Value, own: &Placed, rect: Rect, window: Rect) {
    let Some(node) = tree::node(json, &own.path) else {
        return;
    };
    let text = format!("{}  {}", kinds::icon(tree::kind(node)), tree::title(node));
    let galley = painter.layout_no_wrap(text, theme::medium(size::SMALL), t.on_accent);
    let high = galley.size().y + 4.0;
    // Under it if there is no room above, and in it if there is none there.
    let top = if rect.top() - high >= window.top().min(painter.clip_rect().top() + 4.0) {
        rect.top() - high - 1.0
    } else if rect.bottom() + high + 1.0 <= painter.clip_rect().bottom() {
        rect.bottom() + 1.0
    } else {
        rect.top()
    };
    let place = Rect::from_min_size(pos2(rect.left() - 1.0, top), galley.size() + vec2(12.0, 4.0));
    painter.rect_filled(place, 3.0, t.accent);
    painter.galley(place.min + vec2(6.0, 2.0), galley, t.on_accent);
}

/// Words on a small plate, in the middle of `at`.
pub fn label(painter: &Painter, t: &Theme, at: Pos2, text: &str, color: Color32) {
    let ink = if color == t.accent { t.on_accent } else { Color32::WHITE };
    let galley = painter.layout_no_wrap(text.to_string(), theme::medium(size::SMALL), ink);
    let mut place = Rect::from_center_size(at, galley.size() + vec2(10.0, 4.0));
    if color == t.accent && text.contains("  ") {
        place = place.translate(vec2(place.width() / 2.0, 0.0));
    }
    painter.rect_filled(place, 3.0, color);
    painter.galley(place.min + vec2(5.0, 2.0), galley, ink);
}

/// The nine places something can be pinned to, and where it is now.
fn pins(painter: &Painter, t: &Theme, json: &Value, own: &Placed, around: &Placed, map: Map) {
    let Some(pin) = tree::node(json, &own.path).and_then(tree::pin) else {
        return;
    };
    let room = map.rect(around.room);
    for name in PINS.iter().flatten() {
        let at = room.min + room.size() * part_of(name);
        let on = *name == pin;
        painter.circle(
            at,
            if on { 5.0 } else { 3.0 },
            if on { t.accent } else { t.panel },
            Stroke::new(1.0, t.accent),
        );
    }
}

/// How far two things are from each other.
fn distances(painter: &Painter, t: &Theme, map: Map, a: Rect, b: Rect) {
    let stroke = Stroke::new(1.0, t.guide);
    let across = |from: f32, to: f32, y: f32| {
        if to - from > 0.5 {
            let (p, q) = (map.out(pos2(from, y)), map.out(pos2(to, y)));
            painter.line_segment([p, q], stroke);
            label(painter, t, p + (q - p) / 2.0, &short(to - from), t.guide);
        }
    };
    let y = a.center().y.clamp(b.top().min(a.top()), b.bottom().max(a.bottom()));
    if b.contains_rect(a) {
        across(b.left(), a.left(), y);
        across(a.right(), b.right(), y);
    } else {
        across(b.right(), a.left(), y);
        across(a.right(), b.left(), y);
    }
    let down = |from: f32, to: f32, x: f32| {
        if to - from > 0.5 {
            let (p, q) = (map.out(pos2(x, from)), map.out(pos2(x, to)));
            painter.line_segment([p, q], stroke);
            label(painter, t, p + (q - p) / 2.0, &short(to - from), t.guide);
        }
    };
    let x = a.center().x;
    if b.contains_rect(a) {
        down(b.top(), a.top(), x);
        down(a.bottom(), b.bottom(), x);
    } else {
        down(b.bottom(), a.top(), x);
        down(a.bottom(), b.top(), x);
    }
}

fn hatch(painter: &Painter, t: &Theme, rect: Rect, across: bool) {
    painter.rect_filled(rect, 0.0, t.guide.gamma_multiply(0.28));
    let grip = if across { vec2(2.0, 16.0) } else { vec2(16.0, 2.0) };
    painter.rect_filled(Rect::from_center_size(rect.center(), grip), 1.0, t.guide);
}

fn dashes(painter: &Painter, rect: Rect, color: Color32) {
    let corners = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
        rect.left_top(),
    ];
    painter.extend(egui::Shape::dashed_line(&corners, Stroke::new(1.0, color), 4.0, 3.0));
}

/// A number as short as it can be.
pub fn short(n: f32) -> String {
    let n = (n * 10.0).round() / 10.0;
    if n.fract() == 0.0 {
        format!("{n:.0}")
    } else {
        format!("{n:.1}")
    }
}

/// Whether Escape ends a drag; it means nothing else then.
trait Escapes {
    fn input_mut_escape(&self) -> bool;
}

impl Escapes for Ui {
    fn input_mut_escape(&self) -> bool {
        self.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
    }
}

/// The arrow keys: a pinned thing goes a point, another one place on.
pub fn nudge(editor: &mut Editor, name: &str, json: &Value, by: Vec2, far: bool) {
    let Some(path) = state(editor, name).primary().cloned().filter(|p| !p.is_empty()) else {
        return;
    };
    let Some(node) = tree::node(json, &path) else { return };
    if tree::pin(node).is_some() {
        let old = &node["layout"]["offset"];
        let old = vec2(
            old[0].as_f64().unwrap_or(0.0) as f32,
            old[1].as_f64().unwrap_or(0.0) as f32,
        );
        let new = old + by * if far { 10.0 } else { 1.0 };
        let picked = vec![path.clone()];
        super::change(editor, name, &format!("Move {}", tree::title(node)), None, |json| {
            tree::set(json, &path, "layout.offset", offset(new));
            Some(picked)
        });
        return;
    }
    let Some((&at, up)) = path.split_last() else { return };
    let parent = tree::node(json, up);
    let along = match parent.map(tree::flow) {
        Some(Flow::Row) => by.x,
        Some(Flow::Column) => by.y,
        _ => by.x + by.y,
    };
    let count = parent.map_or(0, |p| tree::children(p).len());
    if along < 0.0 && at > 0 {
        super::put(editor, name, &Load::Nodes(vec![path.clone()]), up, at - 1);
    } else if along > 0.0 && at + 1 < count {
        super::put(editor, name, &Load::Nodes(vec![path.clone()]), up, at + 2);
    }
}

/// The place of the page that takes the mouse.
pub fn sense(ui: &Ui, name: &str, rect: Rect) -> Response {
    ui.interact(rect, Id::unique(("menu canvas", name)), Sense::click_and_drag())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(all: &[(&[usize], [f32; 4])]) -> Vec<Placed> {
        let mut ui = ponko::ui::Ui::default();
        let id = ui.root().id();
        let place = |(path, [x, y, w, h]): &(&[usize], [f32; 4])| {
            let rect = Rect::from_min_size(pos2(*x, *y), vec2(*w, *h));
            Placed {
                path: path.to_vec(),
                id,
                rect,
                room: rect,
            }
        };
        all.iter().map(place).collect()
    }

    fn menu() -> (Value, Vec<Placed>) {
        let json = json!({ "root": { "kind": "column", "children": [
            { "kind": "title", "text": "Shop" },
            { "kind": "row", "children": [{ "kind": "button" }, { "kind": "button" }] },
            { "kind": "button" } ] } });
        let placed = placed(&[
            (&[], [0.0, 0.0, 400.0, 300.0]),
            (&[0], [0.0, 0.0, 400.0, 40.0]),
            (&[1], [0.0, 60.0, 400.0, 40.0]),
            (&[1, 0], [0.0, 60.0, 100.0, 40.0]),
            (&[1, 1], [120.0, 60.0, 100.0, 40.0]),
            (&[2], [0.0, 120.0, 400.0, 40.0]),
        ]);
        (json, placed)
    }

    #[test]
    fn the_line_shows_between_which_two_a_thing_lands() {
        let (json, placed) = menu();
        let at = |x: f32, y: f32| {
            let landing = landing(&json, &placed, pos2(x, y), "label", &[]).unwrap();
            (landing.parent, landing.at)
        };
        assert_eq!(at(300.0, 80.0), (vec![1], 2), "at the end of the row");
        assert_eq!(at(110.0, 80.0), (vec![1], 1), "between the two buttons");
        assert_eq!(at(20.0, 80.0), (vec![1], 0), "a button takes nothing itself");
        assert_eq!(at(200.0, 50.0), (vec![], 1), "between the title and the row");
        assert_eq!(at(300.0, 63.0), (vec![], 1), "the edge of the row is the column's");
        assert_eq!(at(200.0, 280.0), (vec![], 3));
        // What is moved is never put into itself.
        let own = landing(&json, &placed, pos2(300.0, 80.0), "row", &[vec![1]]).unwrap();
        assert_eq!(own.parent, Vec::<usize>::new());
    }

    #[test]
    fn a_pin_is_the_nearest_corner_and_keeps_the_place() {
        let room = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 600.0));
        let own = Rect::from_min_size(pos2(860.0, 20.0), vec2(120.0, 40.0));
        assert_eq!(pin_for(own, room), ("top_right", vec2(-20.0, 20.0)));
        let own = Rect::from_center_size(room.center() + vec2(0.0, 6.0), vec2(100.0, 40.0));
        assert_eq!(pin_for(own, room), ("center", vec2(0.0, 6.0)));
        assert_eq!(offset(vec2(0.2, -0.3)), None);
    }

    #[test]
    fn things_go_in_line_with_what_is_near() {
        let other = Rect::from_min_size(pos2(100.0, 100.0), vec2(80.0, 30.0));
        let own = Rect::from_min_size(pos2(103.0, 200.0), vec2(50.0, 20.0));
        let (by, lines) = snap(own, &[other], 6.0);
        assert_eq!(by, vec2(-3.0, 0.0));
        assert_eq!(lines.len(), 1);
    }
}
