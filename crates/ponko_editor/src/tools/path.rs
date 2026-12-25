//! Draws paths, a click for every point, and shows all there are in the
//! level as lines. The points of a selected one are dragged with the dots
//! of `dots.rs`.

use std::cell::Cell;
use std::sync::Arc;

use eframe::egui::{Color32, CursorIcon, Key, Stroke, Ui};
use ponko::prelude::*;
use serde_json::{Value, json};

use super::motion::Pose;
use super::{Tool, ToolDef, View, dots as dot_tools, handles, ruler};
use crate::document::{Document, Entity, Id};
use crate::dots::{self, Form, Line, path};
use crate::editor::Editor;
use crate::ids::Ids;
use crate::level::Selection;
use crate::schema::Catalog;
use crate::stage::Place;
use crate::view::Kind;
use crate::{entities, icons, overlay, placing};

pub const PATH: &str = "path";
/// The component.
const NAME: &str = "Path";

inventory::submit! {
    ToolDef {
        id: PATH,
        name: "Draw a Path",
        icon: icons::PATH,
        key: Key::C,
        order: 30,
        basic: false,
        make: || Box::new(Draw::default()),
    }
}

/// Joins what one press of the button does into one step.
const PRESS: u64 = 0x7061_7468;
/// How near the first point a click closes the path, in points.
const CLOSE: f32 = 11.0;
/// How near a click still means a path's line.
const NEAR: f32 = 6.0;

const CURVES: [(&str, &str, Key); 3] = [
    ("Straight", "Straight lines from point to point   1", Key::Num1),
    ("Smooth", "A curve through all points   2", Key::Num2),
    (
        "Handles",
        "Drag as you click: the line bends as you pull   3",
        Key::Num3,
    ),
];

/// Whether entity `id` is a path.
pub fn is_path(doc: &Document, id: Id) -> bool {
    doc.component(id, NAME).is_some()
}

thread_local! {
    /// The path that the tool is to go on with.
    static GO_ON: Cell<Option<Id>> = const { Cell::new(None) };
}

/// Has the tool go on with path `id` once it is taken; else it begins one.
pub fn go_on(id: Id) {
    GO_ON.set(Some(id));
}

struct Draw {
    /// The path that is drawn, and the frame that was in: one that was put
    /// away in between begins another.
    on: Option<Id>,
    seen: u64,
    /// The kind the next path is of.
    curve: &'static str,
    /// The point that was put down with the button that is still held.
    held: Option<usize>,
    done: bool,
}

impl Default for Draw {
    fn default() -> Self {
        Self {
            on: None,
            seen: 0,
            curve: "Smooth",
            held: None,
            done: false,
        }
    }
}

/// The path being drawn.
struct On {
    id: Id,
    value: Value,
    place: dots::Place,
}

impl On {
    /// Path `id`, while it is what is selected.
    fn of(doc: &Document, selection: &Selection, id: Option<Id>, solid: bool) -> Option<Self> {
        let id = id.filter(|id| selection.primary() == Some(*id))?;
        let mut value = doc.component(id, NAME)?.clone();
        for (field, usual) in [("points", json!([])), ("handles", json!([])), ("closed", json!(false))] {
            if value.get(field).is_none() {
                value[field] = usual;
            }
        }
        if value.get("curve").is_none() {
            value["curve"] = "Smooth".into();
        }
        let place = dots::place(doc, id, solid)?;
        Some(Self { id, value, place })
    }

    fn count(&self) -> usize {
        self.value["points"].as_array().map_or(0, Vec::len)
    }

    /// Point `i` in the world.
    fn point(&self, i: usize) -> Option<Vec3> {
        let own = dots::vector(&self.value, &format!("{}/{i}", path::POINTS))?;
        Some(self.place.frame.put(own * self.place.scale))
    }

    /// A place in the world as the path counts.
    fn own(&self, at: Vec3) -> Vec3 {
        self.place.frame.back(at) / self.place.scale.map(|v| if v.abs() < 1e-6 { 1.0 } else { v })
    }

    fn closed(&self) -> bool {
        self.value["closed"] == true
    }

    /// With one more point at the end.
    fn and(&self, at: Vec3) -> Value {
        let mut value = self.value.clone();
        path::push(&mut value, self.own(at));
        value
    }
}

impl Draw {
    /// Where the next point goes, with the pointer at `at`.
    fn aim(view: &View, at: Vec2, last: Option<Vec3>) -> Option<Vec3> {
        let to = ruler::catch(view, at, last)?;
        let steps = view.steps().filter(|steps| steps.length > 0.0 && !to.caught);
        let mut to = to.at;
        if view.ui.input(|i| i.modifiers.shift)
            && let Some(last) = last
        {
            // On the eight ways of the compass, as far as the pointer is.
            let up = if view.is_solid() { Vec3::Y } else { Vec3::Z };
            let by = (to - last) - up * (to - last).dot(up);
            let flat = if view.is_solid() {
                vec2(by.x, by.z)
            } else {
                by.truncate()
            };
            let turn = (flat.y.atan2(flat.x) / std::f32::consts::FRAC_PI_4).round() * std::f32::consts::FRAC_PI_4;
            let way = Vec2::from_angle(turn);
            let mut far = flat.dot(way);
            if let Some(steps) = &steps {
                far = (far / steps.length).round() * steps.length;
            }
            let to = way * far;
            let to = if view.is_solid() {
                vec3(to.x, 0.0, to.y)
            } else {
                to.extend(0.0)
            };
            return Some(last + to);
        }
        if let (Some(steps), true) = (steps, view.is_solid()) {
            for axis in [0, 2] {
                to[axis] = (to[axis] / steps.length).round() * steps.length;
            }
        }
        Some(to)
    }

    /// Starts a path at `at`.
    fn begin(&mut self, view: &mut View, at: Vec3) {
        let curve = self.curve;
        let path = Entity::new(json!({ "EntityName": "Path", NAME: { "curve": curve, "points": [[0.0, 0.0, 0.0]] } }));
        let place = if view.is_solid() {
            Place::Solid(at)
        } else {
            Place::Flat(at.truncate())
        };
        self.on = Some(entities::add_to(view.doc, view.selection, path, place));
    }

    /// Takes the last point back; with the first one, the path goes.
    fn back(view: &mut View, on: &On) {
        let mut value = on.value.clone();
        if on.count() < 2 {
            view.doc.edit("Remove Path", |tx| tx.despawn(&[on.id]));
            view.selection.clear();
            return;
        }
        path::pop(&mut value);
        view.doc.edit("Remove Point", |tx| tx.set(on.id, NAME, value));
    }

    fn set_curve(&mut self, doc: &mut Document, on: Option<On>, curve: &'static str) {
        self.curve = curve;
        if let Some(mut on) = on.filter(|on| on.value["curve"] != curve) {
            on.value["curve"] = curve.into();
            doc.edit("Change the Curve", |tx| tx.set(on.id, NAME, on.value));
        }
    }

    fn set_closed(doc: &mut Document, mut on: On, closed: bool) {
        on.value["closed"] = closed.into();
        let label = if closed { "Close the Path" } else { "Open the Path" };
        doc.edit(label, |tx| tx.set(on.id, NAME, on.value));
    }

    fn keys(&mut self, view: &mut View, on: Option<On>) -> bool {
        let pressed = |key: Key| {
            view.keys
                && view
                    .ui
                    .input(|i| i.key_pressed(key) && !i.modifiers.command && !i.modifiers.alt)
        };
        if let Some((curve, ..)) = CURVES.iter().find(|(_, _, key)| pressed(*key)) {
            self.set_curve(view.doc, on, curve);
            return true;
        }
        self.done |= pressed(Key::Enter);
        let Some(on) = on else { return false };
        if pressed(Key::O) {
            let closed = on.closed();
            Self::set_closed(view.doc, on, !closed);
            return true;
        }
        if pressed(Key::Backspace) || pressed(Key::Delete) {
            Self::back(view, &on);
            return true;
        }
        false
    }
}

impl Tool for Draw {
    fn ui(&mut self, view: &mut View) {
        *view.hover = None;
        if !view.active {
            return;
        }
        let frame = view.ui.ctx().cumulative_frame_nr();
        if self.seen + 1 < frame {
            self.on = None;
        }
        self.seen = frame;
        self.on = GO_ON.take().or(self.on);
        let solid = view.is_solid();
        let find = |view: &View, id| On::of(view.doc, view.selection, id, solid);
        if self.held.is_none() && self.keys(view, find(view, self.on)) {
            view.ui.ctx().request_repaint();
        }
        let mut on = find(view, self.on);
        let count = on.as_ref().map_or(0, On::count);
        let last = |on: &Option<On>, before: usize| {
            let on = on.as_ref()?;
            on.point(on.count().checked_sub(before)?)
        };
        let pointer = view.pointer();
        let down = view.ui.input(|i| i.pointer.primary_down());
        if let (Some(i), Some(path)) = (self.held, &on) {
            // The point goes along until the button is up; one with handles
            // stays, and the line bends.
            let bends = path::bends(&path.value);
            let from = if bends { path.point(i) } else { last(&on, 2) };
            if let Some(to) = pointer.and_then(|at| Self::aim(view, at, from)) {
                let mut value = path.value.clone();
                let own = path.own(to);
                if bends {
                    let by = own - dots::vector(&value, &format!("{}/{i}", path::POINTS)).unwrap_or_default();
                    path::pull_out(&mut value, i, by);
                } else {
                    path::put(&mut value, i, own);
                }
                if value != path.value {
                    let id = path.id;
                    view.doc.edit_merged("Draw a Path", PRESS, |tx| tx.set(id, NAME, value));
                }
            }
            if !down {
                view.doc.seal();
                self.held = None;
            }
            on = find(view, self.on);
            draw(view, on.as_ref(), None, false);
            return;
        }
        self.held = None;
        let to = pointer.and_then(|at| Self::aim(view, at, last(&on, 1)));
        let first = on
            .as_ref()
            .filter(|on| count > 2 && !on.closed())
            .and_then(|on| on.point(0));
        let closes = first.is_some_and(|first| {
            let near = |at: Vec2| view.project_point(first).is_some_and(|p| p.distance(at) < CLOSE);
            // Also where the grid would put it there.
            pointer.is_some_and(near) || to.is_some_and(|to| to.distance(first) < 1e-3)
        });
        let pressed = view.ui.input(|i| i.pointer.primary_pressed()) && view.response.is_pointer_button_down_on();
        if view.response.contains_pointer() {
            view.ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        if !pressed {
            draw(
                view,
                on.as_ref(),
                to.filter(|_| view.response.contains_pointer()),
                closes,
            );
            let note = match count {
                0 => "Click where the path starts",
                1 => "Click for the next point",
                _ => return,
            };
            placing::note(view, note, true);
            return;
        }
        let double = view
            .ui
            .input(|i| i.pointer.button_double_clicked(eframe::egui::PointerButton::Primary));
        match (on, to) {
            (Some(on), _) if closes => {
                Self::set_closed(view.doc, on, true);
                self.done = true;
            }
            (Some(_), _) if double => self.done = true,
            (Some(on), Some(to)) => {
                let value = on.and(to);
                self.held = Some(on.count());
                view.doc
                    .edit_merged("Draw a Path", PRESS, |tx| tx.set(on.id, NAME, value));
            }
            (None, Some(to)) => {
                self.begin(view, to);
                self.held = path_with_handles(self.curve).then_some(0);
            }
            _ => {}
        }
    }

    fn is_busy(&self) -> bool {
        self.held.is_some()
    }

    fn has_keys(&self) -> bool {
        true
    }

    fn ends(&mut self) -> bool {
        std::mem::take(&mut self.done)
    }

    fn cancel(&mut self, view: &mut View) {
        if self.held.take().is_some() {
            view.doc.take_back(PRESS);
        }
    }

    fn has_bar(&self) -> bool {
        true
    }

    fn bar(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let Some(level) = editor.level_mut() else { return };
        let solid = level.camera.kind == Kind::Solid;
        let on = On::of(&level.doc, &level.selection, self.on, solid);
        let now = on
            .as_ref()
            .and_then(|on| on.value["curve"].as_str())
            .unwrap_or(self.curve);
        let now = CURVES.iter().position(|(curve, ..)| *curve == now);
        for (i, (curve, hint, _)) in CURVES.iter().enumerate() {
            if overlay::word_button(ui, curve, now == Some(i))
                .on_hover_text(*hint)
                .clicked()
            {
                self.set_curve(&mut level.doc, on, curve);
                return;
            }
        }
        overlay::line(ui);
        let closed = on.as_ref().is_some_and(On::closed);
        let hint = "From the last point back to the first   O";
        let close = on.is_some() && overlay::word_button(ui, "Closed", closed).on_hover_text(hint).clicked();
        if let Some(on) = on.filter(|_| close) {
            Self::set_closed(&mut level.doc, on, !closed);
        }
        if overlay::word_button(ui, "Done", false)
            .on_hover_text("Stop drawing   Enter")
            .clicked()
        {
            self.done = true;
        }
    }
}

fn path_with_handles(curve: &str) -> bool {
    curve == "Handles"
}

/// The path that is drawn, as it is with one more point at `next`.
fn draw(view: &View, on: Option<&On>, next: Option<Vec3>, closes: bool) {
    let t = view.theme;
    let color = t.guide;
    let circle = |at: Vec3, fill: Color32, size: f32| {
        if let Some(at) = view.project_point(at) {
            let at = view.on_screen(at);
            view.painter()
                .circle(at, size + 1.5, t.view_2d.gamma_multiply(0.7), Stroke::NONE);
            view.painter().circle(at, size, fill, Stroke::new(1.75, color));
        }
    };
    let Some(on) = on else {
        next.into_iter().for_each(|at| circle(at, color, 4.5));
        return;
    };
    let count = on.count();
    let mut value = match next {
        Some(next) if !closes => on.and(next),
        _ => on.value.clone(),
    };
    if closes {
        value["closed"] = true.into();
    }
    if let Some(path) = path::read(&value) {
        // What is there, and what a click would add, which is less strong.
        let points = path::line(&path, on.place.scale, view.is_solid());
        let there = path.distance_of(count.saturating_sub(1)).unwrap_or(0.0);
        let there = if on.closed() { path.length() } else { there };
        let at = |i: usize| points[..=i].windows(2).map(|w| w[0].distance(w[1])).sum::<f32>();
        let whole = at(points.len().saturating_sub(1)).max(1e-6);
        let part = there / path.length().max(1e-6);
        let split = (0..points.len()).find(|&i| at(i) / whole >= part - 1e-4).unwrap_or(0);
        let line = |points: &[Vec3], faint: bool| Line {
            points: points.to_vec(),
            faint,
            goes: !faint,
        };
        let form = Form {
            frame: on.place.frame,
            lines: vec![line(&points[split..], true), line(&points[..=split], false)],
            dots: Vec::new(),
            ring: false,
        };
        dot_tools::draw_form(view, &form, color);
    }
    for i in 0..count {
        let Some(at) = on.point(i) else { continue };
        circle(at, if i + 1 == count { color } else { t.panel }, 4.0);
    }
    if closes && let Some(first) = on.point(0) {
        circle(first, handles::HOT, 5.0);
        if let Some(at) = view.project_point(first) {
            handles::readout(view, at, "Close it", None);
        }
    } else if let Some(next) = next {
        circle(next, color, 3.0);
    }
}

/// A path of the level as it lies in the world.
#[derive(Debug)]
pub struct Shown {
    pub id: Id,
    line: Vec<Vec3>,
    /// Whether it is walked along, and not only an outline.
    goes: bool,
}

/// The outline of a room for the camera, drawn like a path so that all of a
/// level's are seen together.
fn area(doc: &Document, id: Id) -> Option<Shown> {
    let place = dots::place(doc, id, false)?;
    let form = dots::camera_area(doc.component(id, dots::AREA)?, place)?;
    let line = form.lines.first()?.points.iter().map(|p| form.frame.put(*p)).collect();
    Some(Shown { id, line, goes: false })
}

/// The paths of a level, worked out again when something changed.
#[derive(Debug, Default)]
pub struct Paths {
    from: Option<(u64, Kind, usize)>,
    list: Arc<Vec<Shown>>,
}

impl Paths {
    pub fn update(&mut self, doc: &Document, hidden: &Ids, kind: Kind) -> Arc<Vec<Shown>> {
        let from = Some((doc.revision(), kind, hidden.len()));
        if self.from != from {
            self.from = from;
            let solid = kind == Kind::Solid;
            let ids = doc.ids().iter().copied();
            let ids = ids.filter(|id| !hidden.contains(id));
            let shown = |id| {
                if !is_path(doc, id) {
                    return area(doc, id).filter(|_| !solid);
                }
                let place = dots::place(doc, id, solid)?;
                let path = path::read(doc.component(id, NAME)?)?;
                let line = path::line(&path, place.scale, solid);
                let line = line.into_iter().map(|p| place.frame.put(p)).collect();
                Some(Shown { id, line, goes: true })
            };
            self.list = Arc::new(ids.filter_map(shown).collect());
        }
        self.list.clone()
    }
}

/// Draws the paths that aren't selected: those have their dots.
pub fn draw_all(view: &View) {
    for path in view.paths {
        if view.selection.contains(path.id) {
            continue;
        }
        let hot = *view.hover == Some(path.id);
        let form = Form {
            frame: dots::Frame::WORLD,
            lines: vec![Line {
                points: path.line.clone(),
                faint: false,
                goes: path.goes,
            }],
            dots: Vec::new(),
            ring: false,
        };
        let color = view.theme.guide.gamma_multiply(if hot { 1.0 } else { 0.55 });
        dot_tools::draw_form(view, &form, color);
    }
}

/// The paths whose lines are at point `at` of the view.
pub fn under(view: &View, at: Vec2) -> impl Iterator<Item = Id> {
    let near = move |path: &&Shown| {
        let mut pieces = path.line.windows(2);
        pieces.any(|w| {
            let on = dot_tools::beside(view, &dots::Frame::WORLD, [w[0], w[1]], at);
            on.is_some_and(|(far, _)| far < NEAR)
        })
    };
    view.paths.iter().filter(near).map(|path| path.id)
}

/// What a new follower goes along: the path nearest to entity `id`.
pub fn nearest(doc: &Document, id: Id) -> Option<Id> {
    let at = |solid: bool| {
        let own = Pose::of(doc, id, solid)?.position();
        let far = |path: Id| {
            let place = dots::place(doc, path, solid)?;
            let line = path::read(doc.component(path, NAME)?)?;
            let line = line.map(|p| place.frame.put(p * place.scale));
            Some((line.nearest(own).position.distance(own), path))
        };
        let paths = doc
            .ids()
            .iter()
            .copied()
            .filter(|&other| other != id && is_path(doc, other));
        paths.filter_map(far).min_by(|a, b| a.0.total_cmp(&b.0))
    };
    at(false).or_else(|| at(true)).map(|(_, id)| id)
}

/// The component of a new follower, on the nearest path.
pub fn follower(catalog: &Catalog, doc: &Document, id: Id) -> Value {
    let mut value = catalog.new_value("PathFollower");
    if let Some(path) = nearest(doc, id) {
        value["path"] = path.into();
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_follower_takes_the_path_nearest_to_it() {
        let mut doc = Document::new();
        let [near, far, guard] = doc.edit("Add", |tx| {
            let mut path = |x: f32| {
                let points = json!([[0.0, 0.0, 0.0], [0.0, 500.0, 0.0]]);
                let at = json!({ "position": [x, 0.0] });
                tx.spawn(Entity::new(json!({ "Transform2D": at, NAME: { "points": points } })))
            };
            let (far, near) = (path(900.0), path(130.0));
            let guard = json!({ "Transform2D": { "position": [100.0, 400.0] } });
            [near, far, tx.spawn(Entity::new(guard))]
        });
        assert_eq!(nearest(&doc, guard), Some(near));
        assert_eq!(nearest(&doc, near), Some(far), "never itself");
    }
}
