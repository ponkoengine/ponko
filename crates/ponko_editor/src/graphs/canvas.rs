//! The states of an animation graph as boxes with arrows between them: what
//! the mouse does with them, and what is lit while the character moves.

use std::collections::HashMap;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, DragAndDrop, Painter, PointerButton, Pos2, Rect, Response, Sense,
    Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use serde_json::Value;

use super::checks::Flaws;
use super::file::{self, ANY};
use super::preview::Now;
use super::{DraggedClip, Picked};
use crate::icons;
use crate::theme::{self, Mode, Theme, size, space, theme};

/// How large a state is drawn.
pub const NODE: Vec2 = Vec2::new(148.0, 44.0);
/// How close to its edge an arrow is pulled out of it.
const EDGE: f32 = 9.0;
/// How far apart what leads there and back is.
const APART: f32 = 7.0;
/// What the states are put on.
const GRID: f32 = 20.0;

/// How it is looked at: where the middle is, and how large it is.
#[derive(Debug, Clone, Copy)]
pub struct View {
    pub center: Vec2,
    pub zoom: f32,
}

impl Default for View {
    fn default() -> Self {
        Self {
            center: Vec2::ZERO,
            zoom: 1.0,
        }
    }
}

impl View {
    fn out(&self, rect: Rect, at: Vec2) -> Pos2 {
        rect.center() + (at - self.center) * self.zoom
    }

    fn back(&self, rect: Rect, at: Pos2) -> Vec2 {
        (at - rect.center()) / self.zoom + self.center
    }
}

#[derive(Debug, Clone, Default)]
enum Drag {
    #[default]
    None,
    /// The picked states, by this much.
    Move { from: Vec2, places: Vec<(String, Vec2)> },
    /// An arrow out of this state.
    Pull(String),
    /// A frame around states to pick.
    Frame(Vec2),
}

/// What was done, to be made a change of the file.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// States went to new places.
    Moved(Vec<(String, [f32; 2])>),
    Connect(String, String),
    /// A clip was let go: on a state, or beside them all.
    Clip(String, Option<String>, [f32; 2]),
    /// A new state where the menu was opened.
    New([f32; 2]),
    Paste([f32; 2]),
    /// Somebody wants to see this state at once.
    Try(String),
    /// Runs a command on what is picked.
    Run(&'static str),
    Begin(String),
}

#[derive(Default)]
pub struct Canvas {
    pub view: View,
    /// It has been looked at as a whole.
    pub framed: bool,
    drag: Drag,
    /// Where the menu was opened, in the picture of the states.
    menu: Vec2,
    /// What is being looked for: all others step back.
    pub search: String,
}

/// Where every state is, as the file says or in rows.
pub fn places(machine: &Value) -> Vec<(String, Vec2)> {
    let states = file::names(&machine["states"]);
    let any = file::list(machine, "transitions")
        .iter()
        .any(|t| t.get("from").is_none());
    let mut free = 0;
    let mut out: Vec<(String, Vec2)> = states
        .into_iter()
        .map(|name| {
            let at = file::placed(machine, &name).map_or_else(
                || {
                    let at = vec2((free % 4) as f32 * 200.0, (free / 4) as f32 * 100.0);
                    free += 1;
                    at
                },
                |at| vec2(at[0], at[1]),
            );
            (name, at)
        })
        .collect();
    if any {
        let corner = out.iter().fold(Vec2::splat(f32::INFINITY), |a, (_, b)| a.min(*b));
        let at = file::placed(machine, ANY).map_or(corner - vec2(0.0, 100.0), |at| vec2(at[0], at[1]));
        out.push((ANY.into(), at));
    }
    out
}

fn text_line(state: &Value) -> String {
    let clips = file::clips(state);
    let by = state["blend1d"]["parameter"].as_str();
    let names: Vec<&str> = clips.iter().map(|c| file::plain(c)).collect();
    match (names.as_slice(), by) {
        ([], _) => "shows what is below".into(),
        ([one], _) => (*one).to_string(),
        (all, Some(by)) => format!("{} by {by}", all.join(" \u{2022} ")),
        (all, None) => all.join(" \u{2022} "),
    }
}

/// `text` as long as it has room in `wide`.
fn cut(ui: &Ui, text: &str, font: &egui::FontId, wide: f32, color: Color32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font.clone(), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(wide);
    ui.painter().layout_job(job)
}

/// Where the line from `from`, in `rect`, towards `to` leaves it.
fn leaves(rect: Rect, from: Pos2, to: Pos2) -> Pos2 {
    let way = to - from;
    let part = |at: f32, way: f32, low: f32, high: f32| {
        let edge = if way > 0.0 { high } else { low };
        if way.abs() < 1e-3 { 1.0 } else { (edge - at) / way }
    };
    let across = part(from.x, way.x, rect.left(), rect.right());
    let down = part(from.y, way.y, rect.top(), rect.bottom());
    from + way * across.min(down).clamp(0.0, 1.0)
}

fn distance(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
    (a + ab * t).distance(p)
}

/// The arrows of a machine: for each pair the transitions between them, the
/// first of which is waited for first.
struct Arrow {
    all: Vec<usize>,
    a: Pos2,
    b: Pos2,
    /// From a state to itself: a loop over it.
    own: bool,
}

fn arrows(machine: &Value, rects: &HashMap<String, Rect>, zoom: f32) -> Vec<Arrow> {
    let mut pairs: Vec<((String, String), Vec<usize>)> = Vec::new();
    for (i, t) in file::list(machine, "transitions").iter().enumerate() {
        let from = t["from"].as_str().unwrap_or(ANY).to_string();
        let pair = (from, t["to"].as_str().unwrap_or_default().to_string());
        match pairs.iter_mut().find(|(p, _)| *p == pair) {
            Some((_, all)) => all.push(i),
            None => pairs.push((pair, vec![i])),
        }
    }
    let mut out = Vec::new();
    for ((from, to), all) in pairs {
        let (Some(a), Some(b)) = (rects.get(&from), rects.get(&to)) else {
            continue;
        };
        if from == to {
            let top = a.center_top();
            let half = 14.0 * zoom;
            out.push(Arrow {
                all,
                a: top - vec2(half, 0.0),
                b: top + vec2(half, 0.0),
                own: true,
            });
            continue;
        }
        let side = (b.center() - a.center()).normalized().rot90() * APART * zoom;
        let (from, to) = (a.center() + side, b.center() + side);
        let gap = 3.0 * zoom;
        out.push(Arrow {
            all,
            a: leaves(a.expand(gap), from, to),
            b: leaves(b.expand(gap), to, from),
            own: false,
        });
    }
    out
}

impl Arrow {
    fn near(&self, at: Pos2) -> f32 {
        if self.own {
            let top = self.a + (self.b - self.a) / 2.0 - vec2(0.0, self.a.distance(self.b) * 0.7);
            return distance(at, self.a, top).min(distance(at, top, self.b));
        }
        distance(at, self.a, self.b)
    }

    fn draw(&self, painter: &Painter, stroke: Stroke, zoom: f32) {
        let head = |tip: Pos2, way: Vec2| {
            let (way, size) = (way.normalized(), 8.0 * zoom.max(0.5) + stroke.width);
            let side = way.rot90() * size * 0.55;
            let points = vec![tip, tip - way * size + side, tip - way * size - side];
            painter.add(Shape::convex_polygon(points, stroke.color, Stroke::NONE));
        };
        if self.own {
            let up = vec2(0.0, -self.a.distance(self.b) * 0.9);
            let points = [self.a, self.a + up, self.b + up, self.b];
            painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                points,
                false,
                Color32::TRANSPARENT,
                stroke,
            ));
            head(self.b, vec2(-0.15, 1.0));
        } else {
            let way = (self.b - self.a).normalized();
            painter.line_segment([self.a, self.b - way * 6.0 * zoom.max(0.5)], stroke);
            head(self.b, way);
        }
    }
}

impl Canvas {
    /// Looks at all states.
    pub fn frame(&mut self, machine: &Value, room: Vec2) {
        let places = places(machine);
        let mut all = Rect::NOTHING;
        for (_, at) in &places {
            all = all.union(Rect::from_min_size(at.to_pos2(), NODE));
        }
        if !all.is_finite() || !all.is_positive() {
            self.view = View::default();
            return;
        }
        let all = all.expand2(vec2(28.0, 40.0));
        self.view = View {
            center: all.center().to_vec2(),
            zoom: (room.x / all.width()).min(room.y / all.height()).clamp(0.25, 1.15),
        };
    }

    /// The middle of what is seen.
    pub fn middle(&self) -> [f32; 2] {
        let at = self.view.center - NODE / 2.0;
        [at.x, at.y]
    }

    fn look_around(&mut self, ui: &Ui, response: &Response, rect: Rect) {
        let pans = response.dragged_by(PointerButton::Middle)
            || response.dragged_by(PointerButton::Secondary)
            || response.dragged() && ui.input(|i| i.key_down(egui::Key::Space));
        if pans {
            self.view.center -= response.drag_delta() / self.view.zoom;
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
        if !response.contains_pointer() {
            return;
        }
        let (scrolled, pinch) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta()));
        self.view.center -= scrolled / self.view.zoom;
        if (pinch - 1.0).abs() > 1e-4
            && let Some(at) = ui.input(|i| i.pointer.hover_pos())
        {
            let held = self.view.back(rect, at);
            self.view.zoom = (self.view.zoom * pinch).clamp(0.2, 2.5);
            self.view.center += held - self.view.back(rect, at);
        }
    }

    /// Shows `machine` in all of `ui`; what is picked, and what was done.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        machine: &Value,
        picked: &mut Picked,
        flaws: &Flaws,
        now: Option<&Now>,
    ) -> Vec<Act> {
        let t = theme(ui);
        let rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        if !self.framed && rect.width() > 40.0 {
            self.framed = true;
            self.frame(machine, rect.size());
        }
        self.look_around(ui, &response, rect);
        let mut acts = Vec::new();
        let mut places = places(machine);
        if let Drag::Move { from, places: before } = &self.drag
            && let Some(at) = ui.input(|i| i.pointer.latest_pos())
        {
            let by = self.view.back(rect, at) - *from;
            for (name, at) in &mut places {
                if let Some((_, was)) = before.iter().find(|(n, _)| n == name) {
                    *at = ((*was + by) / GRID).round() * GRID;
                }
            }
        }
        let zoom = self.view.zoom;
        let rects: HashMap<String, Rect> = places
            .iter()
            .map(|(name, at)| (name.clone(), Rect::from_min_size(self.view.out(rect, *at), NODE * zoom)))
            .collect();
        let arrows = arrows(machine, &rects, zoom);
        let pointer = ui.input(|i| i.pointer.latest_pos()).filter(|at| rect.contains(*at));
        let on = |at: Pos2| {
            let mut hit = places.iter().rev();
            hit.find(|(name, _)| rects[name].contains(at))
                .map(|(name, _)| name.clone())
        };
        let under = pointer.filter(|_| response.contains_pointer()).and_then(on);
        let arrow = pointer
            .filter(|_| under.is_none() && response.contains_pointer())
            .and_then(|at| {
                let near = arrows.iter().map(|a| (a, a.near(at))).filter(|(_, d)| *d < 7.0);
                near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(a, _)| a)
            });
        let at_edge = |name: &String, at: Pos2| *name == ANY || !rects[name].shrink(EDGE * zoom.min(1.0)).contains(at);

        self.press(ui, &response, rect, &places, &rects, &under, &at_edge, picked);
        self.release(ui, &response, rect, &places, &rects, &mut acts, picked);
        if response.clicked() {
            let more = ui.input(|i| i.modifiers.command || i.modifiers.shift);
            match (&under, arrow) {
                (Some(name), _) if name == ANY => *picked = Picked::Nothing,
                (Some(name), _) => picked.click(name, more),
                // Again on the same arrow: the next of those that go this way.
                (None, Some(arrow)) => {
                    let now = match picked {
                        Picked::Transition(i) => arrow.all.iter().position(|a| a == i),
                        _ => None,
                    };
                    *picked = Picked::Transition(arrow.all[now.map_or(0, |i| (i + 1) % arrow.all.len())]);
                }
                _ => *picked = Picked::Nothing,
            }
        }
        if response.double_clicked()
            && let Some(name) = under.as_ref().filter(|name| *name != ANY)
        {
            acts.push(Act::Try(name.clone()));
        }
        if response.secondary_clicked()
            && let Some(at) = pointer
        {
            self.menu = self.view.back(rect, at) - NODE / 2.0;
            match (&under, arrow) {
                (Some(name), _) if name != ANY && !picked.has(name) => *picked = Picked::States(vec![name.clone()]),
                (None, Some(arrow)) => *picked = Picked::Transition(arrow.all[0]),
                (None, None) => *picked = Picked::Nothing,
                _ => {}
            }
        }
        let dropped = self.take_clip(ui, rect, &under, &mut acts);

        // The picture.
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, t.view_2d);
        self.grid(&painter, rect, &t);
        let looked_for = self.search.trim().to_lowercase();
        let fits = |name: &str| {
            looked_for.is_empty()
                || name.to_lowercase().contains(&looked_for)
                || file::state(machine, name).is_some_and(|s| text_line(s).to_lowercase().contains(&looked_for))
        };
        let transitions = file::list(machine, "transitions");
        for one in &arrows {
            let is_picked = matches!(picked, Picked::Transition(i) if one.all.contains(i));
            let lit = now.and_then(|n| n.came_by).filter(|i| one.all.contains(i));
            let hovered = arrow.is_some_and(|a| std::ptr::eq(a, one));
            let never = one.all.iter().all(|i| flaws.of_transition(*i).is_some());
            let mut color = if is_picked || lit.is_some() {
                t.accent
            } else if hovered {
                t.text
            } else if never {
                t.warn
            } else {
                t.text_dim.lerp_to_gamma(t.view_2d, 0.2)
            };
            let ends = |i: &usize| {
                fits(transitions[*i]["from"].as_str().unwrap_or(ANY))
                    && fits(transitions[*i]["to"].as_str().unwrap_or(""))
            };
            if !one.all.iter().any(ends) {
                color = color.gamma_multiply(0.3);
            }
            let width = if is_picked || lit.is_some() { 2.5 } else { 1.5 };
            one.draw(&painter, Stroke::new(width * zoom.clamp(0.6, 1.4), color), zoom);
            if one.all.len() > 1 && zoom > 0.5 {
                let middle = one.a + (one.b - one.a) / 2.0;
                painter.circle(middle, 7.5, t.raised, Stroke::new(1.0, color));
                let font = theme::medium(10.0);
                painter.text(middle, Align2::CENTER_CENTER, one.all.len(), font, t.text);
            }
        }
        if let (Drag::Pull(from), Some(at)) = (&self.drag, pointer) {
            let from = rects[from];
            let to = under.as_ref().filter(|n| *n != ANY).map(|name| rects[name]);
            let b = to.map_or(at, |r| leaves(r.expand(3.0), r.center(), from.center()));
            let pulled = Arrow {
                all: Vec::new(),
                a: leaves(from.expand(3.0), from.center(), b),
                b,
                own: false,
            };
            pulled.draw(&painter, Stroke::new(2.0, t.accent), zoom);
        }
        for (name, _) in &places {
            let node = Node {
                name,
                rect: rects[name],
                state: file::state(machine, name),
                first: file::initial(machine) == Some(name),
                picked: picked.has(name),
                hovered: under.as_ref() == Some(name) && !matches!(self.drag, Drag::Move { .. }),
                target: matches!(&self.drag, Drag::Pull(from) if from != name) && under.as_ref() == Some(name)
                    || dropped && under.as_ref() == Some(name),
                flaw: flaws.of_state(name),
                share: now.map_or(0.0, |n| n.share(name)),
                way: now.filter(|n| n.state == *name).map(|n| n.part),
                faint: !fits(name),
            };
            node.draw(ui, &painter, zoom, &t);
        }
        if let (Drag::Frame(from), Some(at)) = (&self.drag, pointer) {
            let frame = Rect::from_two_pos(self.view.out(rect, *from), at);
            painter.rect(
                frame,
                CornerRadius::same(2),
                t.accent.gamma_multiply(0.12),
                Stroke::new(1.0, t.accent),
                StrokeKind::Inside,
            );
        }
        self.pointer(ui, &under, pointer, &at_edge);
        self.say(ui, &response, machine, under.as_ref(), arrow, flaws);
        self.menu(&response, machine, picked, &mut acts);
        acts
    }

    fn grid(&self, painter: &Painter, rect: Rect, t: &Theme) {
        let step = GRID * 2.0 * self.view.zoom;
        if step < 12.0 {
            return;
        }
        let first = self.view.out(rect, Vec2::ZERO) - rect.min;
        let mut x = first.x.rem_euclid(step);
        while x < rect.width() {
            let mut y = first.y.rem_euclid(step);
            while y < rect.height() {
                painter.circle_filled(rect.min + vec2(x, y), 1.0, t.grid);
                y += step;
            }
            x += step;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn press(
        &mut self,
        ui: &Ui,
        response: &Response,
        rect: Rect,
        places: &[(String, Vec2)],
        rects: &HashMap<String, Rect>,
        _under: &Option<String>,
        at_edge: &impl Fn(&String, Pos2) -> bool,
        picked: &mut Picked,
    ) {
        let (space, more) = ui.input(|i| (i.key_down(egui::Key::Space), i.modifiers.command || i.modifiers.shift));
        if !response.drag_started_by(PointerButton::Primary) || space {
            return;
        }
        let Some(at) = ui.input(|i| i.pointer.press_origin()) else {
            return;
        };
        let hit = places.iter().rev().find(|(name, _)| rects[name].contains(at));
        self.drag = match hit {
            Some((name, _)) if at_edge(name, at) => Drag::Pull(name.clone()),
            Some((name, _)) => {
                if !picked.has(name) {
                    picked.click(name, more);
                }
                Drag::Move {
                    from: self.view.back(rect, at),
                    places: places.iter().filter(|(name, _)| picked.has(name)).cloned().collect(),
                }
            }
            None => Drag::Frame(self.view.back(rect, at)),
        };
    }

    #[allow(clippy::too_many_arguments)]
    fn release(
        &mut self,
        ui: &Ui,
        response: &Response,
        rect: Rect,
        places: &[(String, Vec2)],
        rects: &HashMap<String, Rect>,
        acts: &mut Vec<Act>,
        picked: &mut Picked,
    ) {
        if ui.input_mut(|i| !matches!(self.drag, Drag::None) && i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.drag = Drag::None;
        }
        if !response.drag_stopped() && ui.input(|i| i.pointer.any_down()) {
            return;
        }
        let at = ui.input(|i| i.pointer.latest_pos());
        match (std::mem::take(&mut self.drag), at) {
            (Drag::Move { places: before, .. }, _) => {
                let moved = places.iter().filter(|(name, at)| {
                    let was = before.iter().find(|(n, _)| n == name);
                    was.is_some_and(|(_, was)| was != at)
                });
                let moved: Vec<_> = moved.map(|(name, at)| (name.clone(), [at.x, at.y])).collect();
                if !moved.is_empty() {
                    acts.push(Act::Moved(moved));
                }
            }
            (Drag::Pull(from), Some(at)) => {
                let to = places.iter().rev().find(|(name, _)| rects[name].contains(at));
                if let Some((to, _)) = to.filter(|(to, _)| to != ANY && *to != from) {
                    acts.push(Act::Connect(from, to.clone()));
                }
            }
            (Drag::Frame(from), Some(at)) => {
                let frame = Rect::from_two_pos(self.view.out(rect, from), at);
                let inside = places
                    .iter()
                    .filter(|(name, _)| name != ANY && rects[name].intersects(frame));
                let inside: Vec<String> = inside.map(|(name, _)| name.clone()).collect();
                *picked = if inside.is_empty() {
                    Picked::Nothing
                } else {
                    Picked::States(inside)
                };
            }
            _ => {}
        }
    }

    /// A clip that is dragged over it; whether there is one.
    fn take_clip(&self, ui: &Ui, rect: Rect, under: &Option<String>, acts: &mut Vec<Act>) -> bool {
        let Some(clip) = DragAndDrop::payload::<DraggedClip>(ui.ctx()) else {
            return false;
        };
        let Some(at) = ui.input(|i| i.pointer.latest_pos()).filter(|at| rect.contains(*at)) else {
            return false;
        };
        if ui.input(|i| i.pointer.any_released()) {
            DragAndDrop::clear_payload(ui.ctx());
            let place = ((self.view.back(rect, at) - NODE / 2.0) / GRID).round() * GRID;
            let onto = under.clone().filter(|name| name != ANY);
            acts.push(Act::Clip(clip.0.clone(), onto, [place.x, place.y]));
        }
        true
    }

    fn pointer(&self, ui: &Ui, under: &Option<String>, at: Option<Pos2>, at_edge: &impl Fn(&String, Pos2) -> bool) {
        let icon = match (&self.drag, under, at) {
            (Drag::Move { .. }, ..) => CursorIcon::Grabbing,
            (Drag::Pull(_), ..) => CursorIcon::Crosshair,
            (Drag::None, Some(name), Some(at)) if at_edge(name, at) => CursorIcon::Crosshair,
            (Drag::None, Some(_), _) => CursorIcon::Grab,
            _ => return,
        };
        ui.ctx().set_cursor_icon(icon);
    }

    fn say(
        &self,
        ui: &Ui,
        response: &Response,
        machine: &Value,
        under: Option<&String>,
        arrow: Option<&Arrow>,
        flaws: &Flaws,
    ) {
        if !matches!(self.drag, Drag::None) || ui.input(|i| i.pointer.any_down()) {
            return;
        }
        let text = if let Some(name) = under {
            let help = if name == ANY {
                "Pull an arrow out of it: it leads there from every state"
            } else {
                "Pull an arrow out of its edge to go on to another state"
            };
            flaws.of_state(name).map_or_else(|| help.to_string(), str::to_string)
        } else if let Some(arrow) = arrow {
            let all = file::list(machine, "transitions");
            let line = |i: &usize| {
                let when = file::when(&all[*i]);
                flaws
                    .of_transition(*i)
                    .map_or_else(|| format!("When {when}"), |why| format!("When {when}\n{why}"))
            };
            arrow.all.iter().map(line).collect::<Vec<_>>().join("\n")
        } else {
            return;
        };
        response.clone().on_hover_text_at_pointer(text);
    }

    fn menu(&self, response: &Response, machine: &Value, picked: &Picked, acts: &mut Vec<Act>) {
        let at = [self.menu.x, self.menu.y];
        response.context_menu(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut item = |ui: &mut Ui, icon: &str, name: &str, act: Act| {
                let keys = match &act {
                    Act::Run(command) => crate::keys::of(command),
                    Act::Paste(_) => crate::keys::of("edit.paste"),
                    _ => None,
                };
                if crate::widgets::menu_item(ui, icon, name, keys.as_ref(), true).clicked() {
                    acts.push(act);
                    ui.close();
                }
            };
            match picked {
                Picked::Nothing => {
                    item(ui, icons::PLUS, "New State", Act::New(at));
                    item(ui, icons::CLIPBOARD, "Paste", Act::Paste(at));
                }
                Picked::Transition(_) => item(ui, icons::TRASH, "Delete", Act::Run("edit.delete")),
                Picked::States(all) => {
                    if let [one] = all.as_slice() {
                        item(ui, icons::PLAY, "Show It", Act::Try(one.clone()));
                        if file::initial(machine) != Some(one) {
                            item(ui, icons::FLAG_BANNER, "Begin with It", Act::Begin(one.clone()));
                        }
                        ui.separator();
                    }
                    item(ui, icons::COPY, "Copy", Act::Run("edit.copy"));
                    item(ui, icons::COPY_SIMPLE, "Duplicate", Act::Run("edit.duplicate"));
                    item(ui, icons::TRASH, "Delete", Act::Run("edit.delete"));
                }
            }
        });
    }
}

struct Node<'a> {
    name: &'a str,
    rect: Rect,
    /// Nothing for "any state".
    state: Option<&'a Value>,
    first: bool,
    picked: bool,
    hovered: bool,
    /// Something is about to be let go on it.
    target: bool,
    flaw: Option<&'a str>,
    /// How much of the character shows it.
    share: f32,
    /// How far it is.
    way: Option<f32>,
    faint: bool,
}

impl Node<'_> {
    fn draw(&self, ui: &Ui, painter: &Painter, zoom: f32, t: &Theme) {
        let rect = self.rect;
        let round = CornerRadius::same((f32::from(space::ROUND_LARGE) * zoom.min(1.2)) as u8);
        let dim = |c: Color32| if self.faint { c.gamma_multiply(0.35) } else { c };
        let solid = if t.mode == Mode::Dark { t.raised } else { t.field };
        let fill = if self.state.is_none() { t.panel } else { solid };
        let lit = t.ok.gamma_multiply(0.28 * self.share);
        painter.rect_filled(rect, round, dim(fill));
        painter.rect_filled(rect, round, lit);
        let line = if self.picked || self.target {
            Stroke::new(2.0, t.accent)
        } else if self.share > 0.02 {
            Stroke::new(1.5, t.ok)
        } else if self.flaw.is_some() {
            Stroke::new(1.0, t.warn)
        } else if self.hovered {
            Stroke::new(1.0, t.text_dim)
        } else {
            Stroke::new(1.0, t.line)
        };
        painter.rect_stroke(
            rect,
            round,
            Stroke::new(line.width, dim(line.color)),
            StrokeKind::Inside,
        );
        if zoom < 0.35 {
            return;
        }
        let pad = 11.0 * zoom;
        let font = |size: f32| egui::FontId::new(size * zoom, theme::medium(size).family);
        let mut left = rect.left() + pad;
        if self.first {
            let icon = painter.text(
                pos2(left, rect.top() + 14.0 * zoom),
                Align2::LEFT_CENTER,
                icons::FLAG_BANNER,
                font(12.0),
                dim(t.accent),
            );
            left = icon.right() + 4.0 * zoom;
        }
        let mut right = rect.right() - pad;
        if self.flaw.is_some() {
            let at = pos2(right, rect.top() + 14.0 * zoom);
            let icon = painter.text(at, Align2::RIGHT_CENTER, icons::WARNING, font(12.0), dim(t.warn));
            right = icon.left() - 3.0;
        }
        let Some(state) = self.state else {
            let name = cut(ui, self.name, &font(size::BODY), right - left, dim(t.text_dim));
            painter.galley(rect.center() - name.size() / 2.0, name, t.text_dim);
            return;
        };
        let name = cut(ui, self.name, &font(size::BODY), right - left, dim(t.text));
        painter.galley(pos2(left, rect.top() + 14.0 * zoom - name.size().y / 2.0), name, t.text);
        let small = egui::FontId::new(10.5 * zoom, theme::regular(10.5).family);
        let clips = cut(ui, &text_line(state), &small, rect.width() - pad * 2.0, dim(t.text_dim));
        painter.galley(
            pos2(rect.left() + pad, rect.bottom() - 13.0 * zoom - clips.size().y / 2.0),
            clips,
            t.text_dim,
        );
        if let Some(part) = self.way {
            let y = rect.bottom() - 2.5;
            let from = rect.left() + 6.0;
            let to = rect.right() - 6.0;
            let at = egui::lerp(from..=to, part.clamp(0.0, 1.0));
            painter.line_segment([pos2(from, y), pos2(at, y)], Stroke::new(2.0, t.ok));
        }
    }
}
