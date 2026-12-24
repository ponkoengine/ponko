//! Drags the dots of `dots/`: draws the shapes of what is selected, with a
//! dot on every size, point and angle of the last one, and writes what a
//! drag makes of them. It works beside each of the basic tools, which wait
//! while the pointer is on a dot.

use eframe::egui::{Color32, CursorIcon, Event, Key, PointerButton, Pos2, Shape, Stroke};
use ponko::prelude::*;
use serde_json::Value;

use super::gizmo::Ray;
use super::motion::Pose;
use super::{Switch, View, handles, typed};
use crate::components;
use crate::document::Document;
use crate::dots::{self, Does, Dot, Form, Frame, Of, Pull, Steps, Way};
use crate::schema::Catalog;
use crate::theme::Theme;

/// Joins the changes of one drag into one step.
const DRAG: u64 = 0x646f_7473;
/// How near the pointer takes a dot, and a line.
const REACH: f32 = 9.0;
const NEAR: f32 = 6.0;
/// Dots nearer than this to what they are measured from would cover it.
const APART: f32 = 16.0;
const RADIUS: f32 = 4.5;
/// So many of the other selected things show their shapes.
const OTHERS: usize = 200;

/// The dots of the level view. Only one view has the pointer at a time.
#[derive(Default)]
pub struct Dots {
    list: Vec<(Of, Vec<Form>)>,
    hot: Option<Hot>,
    drag: Option<Drag>,
    /// The point that Delete takes out: what it is of, the list and its
    /// place there.
    chosen: Option<(Of, String, usize)>,
}

/// What is under the pointer.
#[derive(Clone, Debug, PartialEq)]
enum Hot {
    /// Number `.2` of form `.1` of component `.0`.
    Dot(usize, usize, usize),
    /// Between two points of a list, for one more.
    Line {
        of: usize,
        form: usize,
        list: String,
        after: usize,
        at: Vec3,
    },
}

struct Drag {
    of: Of,
    frame: Frame,
    dot: Dot,
    /// The component when it began.
    start: Value,
    /// Where the pointer took hold of it, on what the dot goes along.
    from: Vec3,
    switch: Switch,
    label: String,
    typed: String,
    /// Enter was pressed: the pointer changes nothing any more.
    done: bool,
    written: Option<Value>,
    text: String,
}

/// What the level's look is for: where the camera starts.
const LOOK: &str = "LevelLook";

fn color(t: &Theme, of: &Of) -> Color32 {
    match of {
        Of::Level(_) => t.kind_2d,
        Of::Entity(_, name) if name.starts_with("Collider") || name.starts_with("Character") => t.ok,
        Of::Entity(_, name) if name.contains("Light") => t.kind_light,
        Of::Entity(..) => t.guide,
    }
}

impl Dots {
    pub fn is_busy(&self) -> bool {
        self.drag.is_some()
    }

    pub fn has_handle(&self) -> bool {
        self.hot.is_some() || self.is_busy()
    }

    /// Puts back what is dragged.
    pub fn cancel(&mut self, doc: &mut Document) {
        if self.drag.take().is_some() {
            doc.take_back(DRAG);
        }
        self.hot = None;
    }

    /// Takes the chosen point out of its list; `None` if none is chosen,
    /// `false` if it has to stay.
    pub fn remove_chosen(&mut self, doc: &mut Document, catalog: &Catalog) -> Option<bool> {
        let (of, list, i) = self.chosen.take()?;
        let value = of.value(catalog, doc)?;
        let Some(new) = dots::without_point(&value, &list, i) else {
            return Some(false);
        };
        write(doc, catalog, &of, new, "Remove Point", None);
        Some(true)
    }

    /// Finds what there is to drag, draws its lines and uses the pointer;
    /// whether it has that. `gizmo` says that the tool has handles in the
    /// middle of things; without `active` nothing can be dragged.
    pub fn ui(&mut self, view: &mut View, catalog: &Catalog, window: Vec2, gizmo: bool, active: bool) -> bool {
        if !active {
            let list = std::mem::take(&mut self.list);
            self.learn(view, catalog, window);
            self.lines(view);
            self.list = list;
            return false;
        }
        if let Some(mut drag) = self.drag.take() {
            *view.hover = None;
            drag.go_on(view, catalog);
            if view.response.drag_stopped() || !view.ui.input(|i| i.pointer.primary_down()) {
                view.doc.seal();
            } else {
                self.drag = Some(drag);
            }
        }
        self.learn(view, catalog, window);
        self.lines(view);
        if self.is_busy() {
            return true;
        }
        // In 2D the scale tool has its own handles on the same sides.
        let primary = view.selection.primary();
        let locked = primary.is_some_and(|id| view.locked.contains(&id));
        let looking = view.ui.input(|i| crate::keys::is_down(i, "view.hand"));
        if locked || looking {
            self.hot = None;
            return false;
        }
        let pressed = view.pressed_at().filter(|_| view.response.is_pointer_button_down_on());
        let at = pressed.or_else(|| view.pointer());
        self.hot = at.and_then(|at| self.under(view, at, gizmo));
        let click = view.response.clicked_by(PointerButton::Primary);
        let drag = view.response.drag_started_by(PointerButton::Primary);
        if click && self.hot.is_none() {
            self.chosen = None;
        }
        let Some(hot) = self.hot.clone() else { return false };
        *view.hover = None;
        match hot {
            Hot::Line {
                of,
                form,
                list,
                after,
                at,
            } if click || drag => {
                self.add_point(view, catalog, (of, form, &list), after, at, drag);
            }
            Hot::Dot(of, form, i) => {
                let (of, forms) = &self.list[of];
                let (frame, dot) = (forms[form].frame, &forms[form].dots[i]);
                let corner = dot.corner().map(|(list, i)| (of.clone(), list.to_string(), i));
                if click && corner.is_none() && dot.at == dot.from {
                    // A click in the middle still means what is there.
                    return false;
                }
                if (click || drag) && corner.is_some() {
                    self.chosen = corner;
                }
                if drag && let Some(at) = view.pressed_at() {
                    self.drag = Drag::new(view, catalog, of.clone(), frame, dot.clone(), at);
                }
            }
            Hot::Line { .. } => {}
        }
        true
    }

    fn learn(&mut self, view: &View, catalog: &Catalog, window: Vec2) {
        let solid = view.is_solid();
        self.list.clear();
        let Some(id) = view.selection.primary() else {
            let of = Of::Level(LOOK.into());
            if view.options.camera
                && let Some(look) = of.value(catalog, view.doc)
            {
                self.list.push((of, dots::camera(&look, window, solid)));
            }
            return;
        };
        for name in dots::names(view.doc, id) {
            let forms = dots::of(catalog, view.doc, id, &name, solid);
            if !forms.is_empty() {
                self.list.push((Of::Entity(id, name), forms));
            }
        }
        if let Some((of, list, i)) = &self.chosen {
            let there = |(other, forms): &(Of, Vec<Form>)| {
                let is = |dot: &Dot| dot.corner() == Some((list, *i));
                other == of && forms.iter().flat_map(|f| &f.dots).any(is)
            };
            if !self.list.iter().any(there) {
                self.chosen = None;
            }
        }
    }

    /// The lines of everything selected.
    fn lines(&self, view: &View) {
        for (of, forms) in &self.list {
            for form in forms {
                draw_form(view, form, color(&view.theme, of));
            }
        }
    }

    /// The shapes of the others that are selected, without dots.
    pub fn others(view: &View, catalog: &Catalog) {
        let primary = view.selection.primary();
        let others = view.selection.ids().iter().rev().filter(|id| Some(**id) != primary);
        for &id in others.take(OTHERS) {
            for name in dots::names(view.doc, id) {
                let of = Of::Entity(id, name);
                let Of::Entity(_, name) = &of else { continue };
                for form in dots::of(catalog, view.doc, id, name, view.is_solid()) {
                    draw_form(view, &form, color(&view.theme, &of).gamma_multiply(0.6));
                }
            }
        }
    }

    /// Every dot that is drawn, with where it is in the view.
    fn shown<'s>(&'s self, view: &'s View, gizmo: bool) -> impl Iterator<Item = (Hot, Vec2)> + 's {
        let scales = view.scales && !view.is_solid();
        let middle = view.selection.primary().filter(|_| gizmo);
        let middle = middle
            .and_then(|id| Pose::of(view.doc, id, view.is_solid()))
            .and_then(|at| view.project_point(at.position()));
        let all = self.list.iter().enumerate().flat_map(|(i, (_, forms))| {
            let forms = forms.iter().enumerate();
            forms.flat_map(move |(j, form)| form.dots.iter().enumerate().map(move |(k, dot)| (i, j, k, form, dot)))
        });
        all.filter_map(move |(i, j, k, form, dot)| {
            let at = place(view, &form.frame, dot)?;
            // The gizmo is there already.
            let covered = dot.at == dot.from && middle.is_some_and(|middle| middle.distance(at) < 14.0);
            (!covered && !scales).then_some((Hot::Dot(i, j, k), at))
        })
    }

    fn under(&self, view: &View, at: Vec2, gizmo: bool) -> Option<Hot> {
        let shown: Vec<(Hot, Vec2)> = self.shown(view, gizmo).collect();
        let near = shown.iter().map(|(hot, p)| (hot, p.distance(at)));
        let nearest = near.filter(|(_, far)| *far < REACH).min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((hot, _)) = nearest {
            return Some(hot.clone());
        }
        if view.scales {
            return None;
        }
        // Between the points of a list.
        let mut best: Option<(f32, Hot)> = None;
        for (of, (_, forms)) in self.list.iter().enumerate() {
            for (form, shape) in forms.iter().enumerate() {
                let corners: Vec<(&Dot, (&str, usize))> =
                    shape.dots.iter().filter_map(|dot| Some((dot, dot.corner()?))).collect();
                for (i, (dot, (list, after))) in corners.iter().enumerate() {
                    let next = match corners.get(i + 1) {
                        Some(next) => next,
                        None if shape.ring && corners.len() > 2 => &corners[0],
                        None => continue,
                    };
                    for w in way(shape, dot.at, next.0.at).windows(2) {
                        let Some((far, on)) = beside(view, &shape.frame, [w[0], w[1]], at) else {
                            continue;
                        };
                        if far > NEAR || best.as_ref().is_some_and(|b| b.0 <= far) {
                            continue;
                        }
                        let hot = Hot::Line {
                            of,
                            form,
                            list: list.to_string(),
                            after: *after,
                            at: on,
                        };
                        best = Some((far, hot));
                    }
                }
            }
        }
        best.map(|(_, hot)| hot)
    }

    /// One more point where a line was clicked, which goes on with the
    /// pointer while that is down.
    fn add_point(
        &mut self,
        view: &mut View,
        catalog: &Catalog,
        (of, form, list): (usize, usize, &str),
        after: usize,
        at: Vec3,
        drag: bool,
    ) {
        let (of, forms) = &self.list[of];
        let form = &forms[form];
        let corner = form.dots.iter().find(|dot| dot.corner().is_some());
        let Some(corner) = corner.cloned() else { return };
        let Does::Point { scale, .. } = corner.does else { return };
        let Some(value) = of.value(catalog, view.doc) else {
            return;
        };
        // Those of a polygon are counted from its middle.
        let first = corner
            .corner()
            .and_then(|(list, i)| dots::vector(&value, &format!("{list}/{i}")));
        let from = corner.at - first.unwrap_or_default() * scale;
        let by = scale.map(|v| if v == 0.0 { 1.0 } else { v });
        let Some(value) = dots::with_point(&value, list, after, (at - from) / by) else {
            return;
        };
        let (of, frame, field) = (of.clone(), form.frame, format!("{list}/{}", after + 1));
        write(view.doc, catalog, &of, value, "Add Point", Some(DRAG));
        self.chosen = Some((of.clone(), list.to_string(), after + 1));
        if !drag {
            view.doc.seal();
            return;
        }
        let mut dot = Dot { at, ..corner };
        if let Does::Point { field: to, .. } = &mut dot.does {
            *to = field;
        }
        if let Some(pressed) = view.pressed_at() {
            self.drag = Drag::new(view, catalog, of, frame, dot, pressed);
            if let Some(drag) = &mut self.drag {
                drag.label = "Add Point".into();
            }
        }
    }

    /// Draws the dots, over what the tool drew.
    pub fn draw(&self, view: &View, catalog: &Catalog, gizmo: bool) {
        let t = view.theme;
        let painter = view.painter();
        if let Some(drag) = &self.drag {
            // Those of the component that is dragged stay to be seen.
            for (hot, at) in self.shown(view, gizmo) {
                let Hot::Dot(i, j, k) = hot else { continue };
                let (of, forms) = &self.list[i];
                let same = *of == drag.of && forms[j].dots[k].does == drag.dot.does;
                circle(view, at, color(&t, of), same, false, &forms[j].dots[k]);
            }
            if let Some(at) = view.pointer() {
                let typed = !drag.typed.is_empty() && !drag.done;
                let text = if typed {
                    format!("{}▏ {}", drag.typed, drag.text)
                } else {
                    drag.text.clone()
                };
                handles::readout(view, at, &text, drag.note());
            }
            view.ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            return;
        }
        for (hot, at) in self.shown(view, gizmo) {
            let Hot::Dot(i, j, k) = hot else { continue };
            let (of, forms) = &self.list[i];
            let dot = &forms[j].dots[k];
            let chosen = self.chosen.as_ref().is_some_and(|(chosen, list, i)| {
                chosen == of && dot.corner().is_some_and(|(other, at)| other == list && at == *i)
            });
            circle(view, at, color(&t, of), self.hot.as_ref() == Some(&hot), chosen, dot);
        }
        match &self.hot {
            Some(Hot::Dot(i, j, k)) => {
                let (of, forms) = &self.list[*i];
                let dot = &forms[*j].dots[*k];
                let Some(at) = view.pointer() else { return };
                let value = of.value(catalog, view.doc).unwrap_or_default();
                let now = Pull {
                    to: dot.at,
                    ..Pull::default()
                };
                let text = dot.pull(&value, &forms[*j].frame, &now, unit(view)).1;
                handles::readout(view, at, &format!("{}  {text}", dot.name), None);
                view.ui.ctx().set_cursor_icon(CursorIcon::Grab);
            }
            Some(Hot::Line { of, form, at, .. }) => {
                let (of, forms) = &self.list[*of];
                if let Some(at) = view.project_point(forms[*form].frame.put(*at)) {
                    let color = color(&t, of).gamma_multiply(0.7);
                    painter.circle(view.on_screen(at), RADIUS, color, Stroke::NONE);
                    handles::readout(view, at, "Add a point", None);
                }
                view.ui.ctx().set_cursor_icon(CursorIcon::Copy);
            }
            None => {}
        }
    }
}

/// The way from one point of a form to the next: straight, or along its
/// first line if that goes through both.
fn way(form: &Form, from: Vec3, to: Vec3) -> Vec<Vec3> {
    let line = form.lines.first().map_or(&[][..], |line| &line.points);
    let find = |at: Vec3, start: usize| {
        let there = line.iter().skip(start).position(|p| p.distance(at) < 1e-3);
        there.map(|i| i + start)
    };
    let ends = find(from, 0).and_then(|a| Some((a, find(to, a + 1)?)));
    ends.map_or_else(|| vec![from, to], |(a, b)| line[a..=b].to_vec())
}

/// How far point `at` of the view is from the piece of a line between
/// `ends`, and the place there; `None` if it lies before or behind it.
pub(super) fn beside(view: &View, frame: &Frame, ends: [Vec3; 2], at: Vec2) -> Option<(f32, Vec3)> {
    let [a, b] = ends.map(|p| view.project_point(frame.put(p)));
    let (a, along) = (a?, b? - a?);
    let part = (at - a).dot(along) / along.length_squared().max(1e-6);
    let far = (a + along * part.clamp(0.0, 1.0)).distance(at);
    (0.0..=1.0).contains(&part).then(|| (far, ends[0].lerp(ends[1], part)))
}

fn unit(view: &View) -> &'static str {
    if view.is_solid() { "m" } else { "px" }
}

fn circle(view: &View, at: Vec2, color: Color32, hot: bool, chosen: bool, dot: &Dot) {
    let t = view.theme;
    // A handle is less than the point it belongs to.
    let handle = matches!(dot.does, Does::Bend { .. });
    let radius = if handle { RADIUS - 1.5 } else { RADIUS };
    let chosen = chosen || handle;
    let fill = match (hot, chosen) {
        (true, _) => handles::HOT,
        (_, true) => color,
        _ => t.panel,
    };
    let at = view.on_screen(at);
    let painter = view.painter();
    painter.circle(at, radius + 1.5, t.view_2d.gamma_multiply(0.7), Stroke::NONE);
    painter.circle(at, radius, fill, Stroke::new(1.75, color));
}

/// Writes `value`; as part of the step `merge`, if there is one.
fn write(doc: &mut Document, catalog: &Catalog, of: &Of, value: Value, label: &str, merge: Option<u64>) {
    let change = |tx: &mut crate::document::Tx| match of {
        Of::Entity(id, name) => components::put(tx, catalog, *id, name, value),
        Of::Level(name) => tx.set_resource(name, Some(value)),
    };
    match merge {
        Some(merge) => doc.edit_merged(label, merge, change),
        None => doc.edit(label, change),
    }
}

/// Where a dot is drawn: further out where it would lie on what it is
/// measured from. `None` for one that can't be seen or dragged there.
fn place(view: &View, frame: &Frame, dot: &Dot) -> Option<Vec2> {
    let world = frame.put(dot.at);
    let at = view.project_point(world)?;
    let way = match dot.way {
        Way::Along(way) => frame.turn * way,
        _ => return Some(at),
    };
    if view.is_solid() && way.dot(view.ray(at).dir).abs() > 0.97 {
        return None;
    }
    let from = view.project_point(frame.put(dot.from))?;
    if at.distance(from) >= APART {
        return Some(at);
    }
    if !dot.main {
        return None;
    }
    // Outwards, also for a size of zero.
    let sign = if (dot.at - dot.from).dot(match dot.way {
        Way::Along(way) => way,
        _ => Vec3::ZERO,
    }) < 0.0
    {
        -1.0
    } else {
        1.0
    };
    let step = view.length_at(world) * 0.5 * sign;
    let out = view.project_point(world + way * step)? - at;
    Some(from + out.try_normalize()? * APART)
}

pub(super) fn draw_form(view: &View, form: &Form, color: Color32) {
    let painter = view.painter();
    // Dark under light, so that it can be seen on anything.
    let under = Stroke::new(3.0, Color32::BLACK.gamma_multiply(0.25));
    for line in &form.lines {
        let color = if line.faint { color.gamma_multiply(0.5) } else { color };
        let mut parts: Vec<Vec<Pos2>> = vec![Vec::new()];
        for p in &line.points {
            // What is behind the camera leaves a gap.
            match view.project_point(form.frame.put(*p)) {
                Some(at) => parts
                    .last_mut()
                    .into_iter()
                    .for_each(|part| part.push(view.on_screen(at))),
                None => parts.push(Vec::new()),
            }
        }
        for part in parts.into_iter().filter(|part| part.len() > 1) {
            if !line.faint {
                let more = if line.goes { 1.0 } else { 0.0 };
                let under = Stroke::new(under.width + more, under.color);
                painter.add(Shape::line(part.clone(), under));
            }
            if line.goes {
                arrows(view, &part, color);
            }
            let width = if line.goes { 2.25 } else { 1.5 };
            painter.add(Shape::line(part, Stroke::new(width, color)));
        }
    }
}

/// Heads of arrows along a line, some way from each other.
pub(super) fn arrows(view: &View, line: &[Pos2], color: Color32) {
    const EVERY: f32 = 90.0;
    let long: f32 = line.windows(2).map(|w| w[0].distance(w[1])).sum();
    if long < 30.0 {
        return;
    }
    let count = (long / EVERY).round().clamp(1.0, 200.0);
    let mut next = long / count / 2.0;
    let mut gone = 0.0;
    for w in line.windows(2) {
        let way = w[1] - w[0];
        let far = way.length();
        while far > 0.0 && next <= gone + far {
            let along = way / far;
            let at = w[0] + along * (next - gone);
            let side = along.rot90() * 5.0;
            let head = [at + along * 6.0, at - along * 4.0 + side, at - along * 4.0 - side];
            view.painter()
                .add(Shape::convex_polygon(head.to_vec(), color, Stroke::NONE));
            next += long / count;
        }
        gone += far;
    }
}

impl Drag {
    fn new(view: &View, catalog: &Catalog, of: Of, frame: Frame, dot: Dot, at: Vec2) -> Option<Self> {
        let start = of.value(catalog, view.doc)?;
        let from = reach(view, &view.ray(at), &frame, &dot)?;
        let label = match &of {
            Of::Entity(id, _) => format!("Change {} of {}", dot.name, view.doc.label(*id)),
            Of::Level(_) => format!("Change {}", dot.name),
        };
        Some(Self {
            of,
            frame,
            dot,
            start,
            from,
            switch: Switch::default(),
            label,
            typed: String::new(),
            done: false,
            written: None,
            text: String::new(),
        })
    }

    fn keys(&mut self, view: &View) {
        for event in view.ui.input(|i| i.events.clone()) {
            match event {
                Event::Key {
                    key: Key::Backspace,
                    pressed: true,
                    ..
                } => drop(self.typed.pop()),
                Event::Key {
                    key: Key::Enter,
                    pressed: true,
                    ..
                } => self.done = true,
                Event::Text(text) if !self.done => {
                    self.typed.extend(text.chars().filter(|c| typed::is_part(*c)));
                }
                _ => {}
            }
        }
    }

    fn go_on(&mut self, view: &mut View, catalog: &Catalog) {
        self.keys(view);
        if self.done && self.written.is_some() {
            return;
        }
        let to = view.pointer().and_then(|at| {
            let now = reach(view, &view.ray(at), &self.frame, &self.dot)?;
            Some(self.dot.at + now - self.from)
        });
        let Some(to) = to else { return };
        let count = if matches!(self.dot.does, Does::Point { .. }) {
            3
        } else {
            1
        };
        let keys = view.ui.input(|i| i.modifiers);
        let pull = Pull {
            to,
            typed: typed::numbers(&self.typed, count),
            even: keys.shift,
            middle: keys.alt,
            steps: view.steps_of_drag(&mut self.switch).map(|s| Steps {
                length: s.length,
                angle: s.angle,
                on_grid: s.on_grid,
            }),
        };
        let (value, text) = self.dot.pull(&self.start, &self.frame, &pull, unit(view));
        self.text = text;
        if self.written.as_ref() == Some(&value) || (self.written.is_none() && value == self.start) {
            return;
        }
        write(view.doc, catalog, &self.of, value.clone(), &self.label, Some(DRAG));
        self.written = Some(value);
    }

    /// What one should know of where it is now.
    fn note(&self) -> Option<&'static str> {
        let Of::Entity(_, name) = &self.of else { return None };
        let (list, i) = self.dot.corner().filter(|_| name == "Collider")?;
        let value = self.written.as_ref()?;
        let count = dots::number(value, "/shape/Polygon/count")? as usize;
        let points: Option<Vec<Vec2>> = (0..count)
            .map(|i| dots::vector(value, &format!("{list}/{i}")).map(Vec3::truncate))
            .collect();
        let points = points?;
        let here = *points.get(i)?;
        let inside = !crate::fit::hull(&points).iter().any(|p| p.distance(here) < 1e-3);
        inside.then_some("Inside of the others, where it does nothing")
    }
}

/// Where `ray` meets what the dot goes along, in the frame of its form.
fn reach(view: &View, ray: &Ray, frame: &Frame, dot: &Dot) -> Option<Vec3> {
    let at = frame.put(dot.at);
    let met = match dot.way {
        Way::Along(way) => {
            let way = frame.turn * way;
            at + way * ray.along(at, way)?
        }
        Way::On(normal) => {
            let normal = frame.turn * normal;
            // Seen from its side, a plane is met too far away.
            let slanted = normal.dot(ray.dir).abs() < 0.15;
            let normal = if slanted { view.camera.forward() } else { normal };
            ray.plane(at, normal)?
        }
        Way::Free if view.is_solid() => ray.plane(at, view.camera.forward())?,
        Way::Free => ray.plane(at, Vec3::Z)?,
    };
    Some(frame.back(met))
}
