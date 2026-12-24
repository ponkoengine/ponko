//! The way of a controller through a menu: where each arrow key leads, seen
//! as arrows between the controls and changed by dragging one to another.
//! Which way that is without a word in the file, the game itself says.

use eframe::egui::epaint::CubicBezierShape;
use eframe::egui::{
    Align2, Color32, CornerRadius, CursorIcon, Painter, Pos2, Rect, Response, Shape, Stroke, StrokeKind, Ui, Vec2,
    pos2, vec2,
};
use ponko::ui::UiDirection;
use serde_json::{Value, json};

use super::canvas::{Map, label};
use super::preview::{Control, Route, WAYS, Way};
use super::tree;
use super::{change, kinds, state};
use crate::editor::Editor;
use crate::log::Level as Weight;
use crate::theme::{self, Theme, theme};
use crate::{icons, widgets};

/// How near the mouse must be to an arrow or its handle.
const NEAR: f32 = 7.0;

/// What is dragged.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Drag {
    /// Where a direction leads from a control.
    Way(usize, UiDirection),
    /// What has the focus first.
    First,
}

/// The mouse on the way of a controller.
#[derive(Default)]
pub struct Walk {
    drag: Option<Drag>,
    /// The control that the menu of the right button is of.
    here: Option<usize>,
}

/// What a direction is called in a file, and what people say.
fn word(way: UiDirection) -> &'static str {
    match way {
        UiDirection::Up => "up",
        UiDirection::Down => "down",
        UiDirection::Left => "left",
        UiDirection::Right => "right",
    }
}

fn along(way: UiDirection) -> Vec2 {
    match way {
        UiDirection::Up => vec2(0.0, -1.0),
        UiDirection::Down => vec2(0.0, 1.0),
        UiDirection::Left => vec2(-1.0, 0.0),
        UiDirection::Right => vec2(1.0, 0.0),
    }
}

/// How far there and back are from the middle of `rect`, to be beside each
/// other.
fn beside(rect: Rect, way: UiDirection) -> Vec2 {
    let along = along(way);
    let long = (along.yx() * rect.size()).length();
    vec2(-along.y, along.x) * (long * 0.2).min(9.0)
}

/// Where the handle of a direction is on `rect`.
fn side(rect: Rect, way: UiDirection) -> Pos2 {
    rect.center() + along(way) * rect.size() / 2.0 + beside(rect, way)
}

/// The least that is seen of an arrow.
const SHORTEST: f32 = 24.0;

/// The curve from one control to another.
fn curve(from: Rect, to: Rect, way: UiDirection) -> [Pos2; 4] {
    let along = along(way);
    let mut a = side(from, way);
    // It arrives on the side that it comes from.
    let mut b = to.center() - along * to.size() / 2.0 + beside(to, way);
    let gap = (b - a).dot(along);
    if gap < 0.0 {
        // Not ahead but off to the side: it comes in from there.
        let across = along.yx().abs();
        let across = across * (to.center() - from.center()).dot(across).signum();
        let end = to.center() - across * to.size() / 2.0;
        let far = (end - a).length().clamp(16.0, 60.0) * 0.5;
        return [a, a + along * far, end - across * far, end];
    }
    if (0.0..SHORTEST).contains(&gap) {
        // Close together: it begins and ends within them.
        let more = |rect: Rect| ((SHORTEST - gap) / 2.0).min((along * rect.size()).length() * 0.35);
        a -= along * more(from);
        b += along * more(to);
    }
    let far = ((b - a).dot(along).abs() * 0.4).max(((b - a).length() * 0.3).min(60.0));
    [a, a + along * far, b - along * far, b]
}

/// The point of `curve` at `t` of it.
fn point(curve: &[Pos2; 4], t: f32) -> Pos2 {
    let u = 1.0 - t;
    let [a, b, c, d] = curve.map(Pos2::to_vec2);
    (a * (u * u * u) + b * (3.0 * u * u * t) + c * (3.0 * u * t * t) + d * (t * t * t)).to_pos2()
}

fn distance(curve: &[Pos2; 4], at: Pos2) -> f32 {
    let near = |i| point(curve, i as f32 / 16.0).distance(at);
    (0..=16).map(near).fold(f32::INFINITY, f32::min)
}

fn arrow(painter: &Painter, curve: &[Pos2; 4], stroke: Stroke) {
    painter.add(CubicBezierShape::from_points_stroke(
        *curve,
        false,
        Color32::TRANSPARENT,
        stroke,
    ));
    let end = curve[3];
    let back = (point(curve, 0.9) - end).normalized() * (5.0 + stroke.width * 1.5);
    let across = vec2(-back.y, back.x) * 0.55;
    painter.add(Shape::convex_polygon(
        vec![end, end + back + across, end + back - across],
        stroke.color,
        Stroke::NONE,
    ));
}

impl Walk {
    pub fn is_busy(&self) -> bool {
        self.drag.is_some()
    }

    /// Moves what is picked as a controller would. Whether it was one of the
    /// controls.
    pub fn step(editor: &mut Editor, name: &str, route: &Route, way: UiDirection) {
        let now = state(editor, name).primary().cloned();
        let at = now.and_then(|path| route.controls.iter().position(|c| c.path.as_ref() == Some(&path)));
        let to = match at {
            Some(at) => route
                .ways
                .iter()
                .find(|w| w.from == at && w.direction == way)
                .map(|w| w.to),
            None => route.first,
        };
        if let Some(path) = to.and_then(|to| route.controls[to].path.clone()) {
            state(editor, name).pick(path);
        }
    }

    /// The arrows over the picture, and what the mouse does with them.
    #[expect(clippy::too_many_arguments, reason = "the page and where its picture is")]
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        name: &str,
        json: &Value,
        whole: Rect,
        map: Map,
        route: &Route,
        response: &Response,
    ) {
        let t = theme(ui);
        let painter = ui.painter().with_clip_rect(whole);
        // The arrows are what this is about.
        let window = state(editor, name).window.unwrap_or(Rect::NOTHING);
        painter.rect_filled(map.rect(window), 0.0, t.view_2d.gamma_multiply(0.45));
        let rects: Vec<Rect> = route.controls.iter().map(|c| map.rect(c.rect)).collect();
        if rects.is_empty() {
            let text = "Nothing here can be chosen with a controller";
            label(&painter, &t, whole.center(), text, t.accent);
            return;
        }
        let picked = state(editor, name).primary().cloned();
        let picked = picked.and_then(|p| route.controls.iter().position(|c| c.path.as_ref() == Some(&p)));
        let pointer = ui.input(|i| i.pointer.latest_pos()).filter(|at| whole.contains(*at));
        let at = pointer.filter(|_| response.contains_pointer() || self.is_busy());
        // The smallest one there: a card of a list may hold a button.
        let over = at.and_then(|at| {
            let hit = (0..rects.len()).filter(|i| rects[*i].contains(at));
            hit.min_by(|a, b| rects[*a].area().total_cmp(&rects[*b].area()))
        });
        let shown: Vec<usize> = picked.into_iter().chain(over).collect();
        // What a press here would take.
        let flag = route.first.map(|i| flag_at(rects[i]));
        let grip = |at: Pos2| {
            if flag.is_some_and(|flag| flag.expand(3.0).contains(at)) {
                return Some(Drag::First);
            }
            let handles = shown.iter().flat_map(|i| WAYS.map(|way| (*i, way)));
            let handle = handles
                .filter(|(i, way)| side(rects[*i], *way).distance(at) < NEAR + 2.0)
                .min_by(|a, b| {
                    let far = |(i, way): &(usize, UiDirection)| side(rects[*i], *way).distance(at);
                    far(a).total_cmp(&far(b))
                });
            if let Some((from, way)) = handle {
                return Some(Drag::Way(from, way));
            }
            // An arrow anywhere, but not through the middle of a control.
            let far = |w: &Way| distance(&curve(rects[w.from], rects[w.to], w.direction), at);
            let near = route.ways.iter().filter(|w| over.is_none() && far(w) < NEAR);
            near.min_by(|a, b| far(a).total_cmp(&far(b)))
                .map(|w| Drag::Way(w.from, w.direction))
        };
        let from = ui.input(|i| i.pointer.press_origin());
        if response.drag_started() {
            self.drag = from.and_then(grip);
        }
        let hot = self.drag.or_else(|| at.and_then(grip));
        for (i, control) in route.controls.iter().enumerate() {
            let on = picked == Some(i);
            let (color, wide) = match control.reached {
                false => (t.error, 2.0),
                true if on || over == Some(i) => (t.accent, 2.0),
                true => (t.text_faint, 1.0),
            };
            let round = CornerRadius::same(3);
            painter.rect_stroke(rects[i], round, Stroke::new(wide, color), StrokeKind::Outside);
        }
        for way in &route.ways {
            let is = Drag::Way(way.from, way.direction);
            if self.drag == Some(is) {
                continue;
            }
            let near = hot == Some(is) || shown.contains(&way.from);
            let color = match (way.set, near) {
                (true, _) => t.accent,
                (false, true) => t.text,
                (false, false) => t.text_dim.gamma_multiply(0.75),
            };
            let wide = if way.set { 3.0 } else { 1.2 } + if hot == Some(is) { 0.8 } else { 0.0 };
            let curve = curve(rects[way.from], rects[way.to], way.direction);
            arrow(&painter, &curve, Stroke::new(wide, color));
        }
        for i in &shown {
            for way in WAYS {
                let on = hot == Some(Drag::Way(*i, way));
                let at = side(rects[*i], way);
                let (fill, edge) = if on { (t.accent, t.accent) } else { (t.panel, t.text) };
                painter.circle(at, if on { 5.0 } else { 4.0 }, fill, Stroke::new(1.2, edge));
            }
        }
        for (i, control) in route.controls.iter().enumerate() {
            if !control.reached {
                let at = rects[i].center_bottom() + vec2(0.0, 12.0);
                label(&painter, &t, at, "Not reached", t.error);
            }
        }
        if let Some(flag) = flag {
            draw_flag(&painter, &t, flag, hot == Some(Drag::First));
        }
        match self.drag {
            Some(drag) => {
                ui.set_cursor_icon(CursorIcon::Grabbing);
                self.go_on(ui, editor, name, json, &painter, route, &rects, drag, over, pointer);
            }
            None if hot.is_some() => ui.set_cursor_icon(CursorIcon::Grab),
            None => {}
        }
        if self.drag.is_none()
            && let (Some(at), Some(hot)) = (at, hot)
            && !response.context_menu_opened()
        {
            label(&painter, &t, at + vec2(0.0, 24.0), &says(route, hot), t.accent);
        }
        if response.clicked() || response.secondary_clicked() {
            match over.map(|i| (i, route.controls[i].path.clone())) {
                Some((_, Some(path))) => state(editor, name).pick(path),
                Some((_, None)) => {}
                None => state(editor, name).picked.clear(),
            }
        }
        if response.secondary_clicked() {
            self.here = match hot {
                Some(Drag::Way(from, _)) => Some(from),
                _ => over,
            };
        }
        let here = self.here.filter(|i| *i < route.controls.len());
        response.context_menu(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let control = here.map(|i| &route.controls[i]);
            let own = control.is_some_and(|c| c.path.is_some());
            let first = here.is_some() && here == route.first;
            if widgets::menu_item(ui, icons::FLAG_BANNER, "First Focus Here", None, own && !first).clicked() {
                if let Some(control) = control {
                    begin_at(editor, name, control);
                }
                ui.close();
            }
            let set = control
                .and_then(|c| tree::node(json, c.path.as_ref()?))
                .is_some_and(|node| node["neighbors"].is_object());
            if widgets::menu_item(ui, icons::ARROW_COUNTER_CLOCKWISE, "Back to Automatic", None, set).clicked() {
                if let Some(path) = control.and_then(|c| c.path.clone()) {
                    change(editor, name, "Back to Automatic", None, |json| {
                        tree::set(json, &path, "neighbors", None);
                        Some(vec![path.clone()])
                    });
                }
                ui.close();
            }
        });
    }

    #[expect(clippy::too_many_arguments, reason = "the drag and all that it may go to")]
    fn go_on(
        &mut self,
        ui: &Ui,
        editor: &mut Editor,
        name: &str,
        json: &Value,
        painter: &Painter,
        route: &Route,
        rects: &[Rect],
        drag: Drag,
        over: Option<usize>,
        pointer: Option<Pos2>,
    ) {
        let t = theme(ui);
        if ui.input_mut(|i| i.consume_key(eframe::egui::Modifiers::NONE, eframe::egui::Key::Escape)) {
            self.drag = None;
            return;
        }
        let from = match drag {
            Drag::Way(from, _) if from < rects.len() => Some(from),
            Drag::Way(..) => {
                self.drag = None;
                return;
            }
            Drag::First => None,
        };
        let to = over.filter(|to| Some(*to) != from);
        if let Some(to) = to {
            painter.rect_filled(rects[to], CornerRadius::same(3), t.accent.gamma_multiply(0.3));
        }
        if let Some(at) = pointer {
            match drag {
                Drag::Way(from, way) => {
                    let end = to.map_or(Rect::from_center_size(at, Vec2::ZERO), |to| rects[to]);
                    arrow(painter, &curve(rects[from], end, way), Stroke::new(3.0, t.accent));
                }
                Drag::First => draw_flag(painter, &t, Rect::from_center_size(at, vec2(20.0, 20.0)), true),
            }
            let title = |i: usize| title(json, &route.controls[i]);
            let text = match (drag, to) {
                (Drag::Way(from, way), Some(to)) => format!("{} from {} to {}", words(way), title(from), title(to)),
                (Drag::First, Some(to)) => format!("{} has the focus first", title(to)),
                (_, None) => "To another control".to_string(),
            };
            label(painter, &t, at + vec2(0.0, 26.0), &text, t.accent);
        }
        if ui.input(|i| i.pointer.primary_down()) {
            return;
        }
        self.drag = None;
        let Some(to) = to else { return };
        match drag {
            Drag::First => begin_at(editor, name, &route.controls[to]),
            Drag::Way(from, way) => lead(editor, name, &route.controls[from], way, &route.controls[to]),
        }
    }
}

fn words(way: UiDirection) -> &'static str {
    match way {
        UiDirection::Up => "Up",
        UiDirection::Down => "Down",
        UiDirection::Left => "Left",
        UiDirection::Right => "Right",
    }
}

fn title(json: &Value, control: &Control) -> String {
    let node = control.path.as_ref().and_then(|path| tree::node(json, path));
    match (node, &control.name) {
        (Some(node), _) => tree::title(node),
        (None, Some(name)) => name.clone(),
        (None, None) => "it".into(),
    }
}

/// What the thing under the mouse is.
fn says(route: &Route, drag: Drag) -> String {
    let Drag::Way(from, way) = drag else {
        return "What has the focus first. Drag it to another".into();
    };
    let now = route.ways.iter().find(|w| w.from == from && w.direction == way);
    match now {
        Some(way) if way.set => format!("{}, as you said. Drag it to change it", words(way.direction)),
        Some(way) => format!("{}, by itself. Drag it to change it", words(way.direction)),
        None => format!("{} leads nowhere. Drag it to a control", words(way)),
    }
}

/// The name of what `control` is in the file, which gets one if it has none.
fn named(json: &mut Value, control: &Control) -> Option<String> {
    let Some(path) = &control.path else {
        return control.name.clone();
    };
    let node = tree::node(json, path)?;
    if let Some(name) = node["name"].as_str() {
        return Some(name.to_string());
    }
    let text = node["text"].as_str().map(tree::name_of_text);
    let text = text.filter(|name| !name.is_empty());
    let name = text.unwrap_or_else(|| tree::kind(node).to_string());
    let name = tree::free(&name, &tree::names(json));
    tree::set(json, path, "name", Some(json!(name)));
    Some(name)
}

const NO_NAME: &str = "It has no name. Give it one in the menu that it is a part of";

fn lead(editor: &mut Editor, name: &str, from: &Control, way: UiDirection, to: &Control) {
    let Some(path) = from.path.clone() else {
        editor.toast(Weight::Warn, "It is in a part of this menu: say it there".to_string());
        return;
    };
    if to.path.is_none() && to.name.is_none() {
        editor.toast(Weight::Warn, NO_NAME.to_string());
        return;
    }
    change(editor, name, "Change Where a Controller Goes", None, |json| {
        let to = named(json, to)?;
        let mut ways = tree::node(json, &path)?["neighbors"].clone();
        if !ways.is_object() {
            ways = json!({});
        }
        ways[word(way)] = json!(to);
        tree::set(json, &path, "neighbors", Some(ways));
        Some(vec![path.clone()])
    });
}

fn begin_at(editor: &mut Editor, name: &str, control: &Control) {
    if control.path.is_none() && control.name.is_none() {
        editor.toast(Weight::Warn, NO_NAME.to_string());
        return;
    }
    change(editor, name, "Change First Focus", None, |json| {
        let first = named(json, control)?;
        json["focus"] = json!(first);
        Some(control.path.clone().into_iter().collect())
    });
}

fn flag_at(rect: Rect) -> Rect {
    Rect::from_center_size(pos2(rect.left(), rect.top()), vec2(20.0, 20.0))
}

fn draw_flag(painter: &Painter, t: &Theme, at: Rect, hot: bool) {
    let (fill, color) = if hot {
        (t.text, t.accent)
    } else {
        (t.accent, t.on_accent)
    };
    painter.circle(at.center(), 10.0, fill, Stroke::new(1.0, t.panel));
    painter.text(
        at.center(),
        Align2::CENTER_CENTER,
        icons::FLAG_BANNER,
        theme::regular(12.0),
        color,
    );
}

/// The names in `json` of what can have the focus.
pub fn controls(json: &Value) -> Vec<String> {
    let mut all = Vec::new();
    tree::each(json, &mut |_, node| {
        if kinds::acts(tree::kind(node)) {
            all.extend(node["name"].as_str().map(str::to_string));
        }
    });
    all
}
