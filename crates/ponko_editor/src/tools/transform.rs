//! The move, turn and scale tools: their handles, and everything a drag
//! can do. The maths is in `gizmo.rs`, `drag.rs`, `motion.rs`, `guides.rs`
//! and `typed.rs`; how it looks in `handles.rs`.

use eframe::egui::{CursorIcon, Event, Key, PointerButton, Ui};
use ponko::prelude::*;
use serde_json::{Value, json};

use super::drag::{Drag, Grab};
use super::gizmo::{Frame, Grip, Handles, LENGTH, Mode, Ray, point_size};
use super::guides::{Area, Guide, line_up};
use super::motion::{Motion, Pose, Steps, WORLD};
use super::select::Select;
use super::{Switch, Tool, ToolDef, View, handles, motion, pick, typed};
use crate::document::Id;
use crate::editor::Editor;
use crate::ids::{ById, Ids};
use crate::sizes::{self, Size};
use crate::{entities, icons, keys, overlay, places};

macro_rules! tool {
    ($id:literal $name:literal $icon:ident $key:ident $order:literal $mode:ident) => {
        inventory::submit! {
            ToolDef {
                id: $id,
                name: $name,
                icon: icons::$icon,
                key: Key::$key,
                order: $order,
                basic: true,
                make: || Box::new(Transform::new(Mode::$mode)),
            }
        }
    };
}

tool!("move" "Move" ARROWS_OUT_CARDINAL W 1 Move);
tool!("rotate" "Turn" ARROWS_CLOCKWISE E 2 Turn);
tool!("scale" "Scale" RESIZE R 3 Scale);

/// Joins the changes of one drag into one step.
pub const DRAG: u64 = 0x6769_7a6d;

/// How near a corner or a guide line pulls, in points.
const PULL: f32 = 18.0;
const GUIDE: f32 = 6.0;

struct Transform {
    mode: Mode,
    state: State,
    select: Select,
    held: Held,
    /// The handle under the pointer.
    hot: Option<Grip>,
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    /// A copy was asked for by a drag with Alt; the drag begins with it.
    Copy(Grip, Vec2),
    Drag(Box<Going>),
}

/// The selection as the handles need it, as of a revision of the level.
#[derive(Default)]
struct Held {
    of: Option<(u64, usize, bool)>,
    ids: Vec<Id>,
    /// What moves, and where it is: what was selected last first, those
    /// that hang off another one left out.
    starts: Vec<(Id, Pose)>,
    /// Everything that goes along.
    along: Ids,
}

impl Held {
    fn learn(&mut self, view: &View) {
        let of = Some((view.doc.placed(), view.locked.len(), view.is_solid()));
        if self.of == of && self.ids == view.selection.ids() {
            return;
        }
        self.of = of;
        self.ids = view.selection.ids().to_vec();
        let tops = entities::topmost(view.doc, &self.ids).into_iter().rev();
        let tops = tops.filter(|id| !view.locked.contains(id));
        let pose = |id| Some((id, Pose::of(view.doc, id, view.is_solid())?));
        self.starts = tops.filter_map(pose).collect();
        let tree = view.doc.tree();
        let along = self.starts.iter().flat_map(|(id, _)| tree.with_descendants(*id));
        self.along = along.collect();
    }

    fn middle(&self) -> Vec3 {
        let sum: Vec3 = self.starts.iter().map(|(_, at)| at.position()).sum();
        sum / self.starts.len().max(1) as f32
    }

    /// The corners of what can be seen of it in 2D; its points where that
    /// is nothing.
    fn outline(&self, view: &View) -> Vec<Vec2> {
        let quads = self.along.iter().filter_map(|id| view.stage.spot(*id)?.quad.as_ref());
        let corners: Vec<Vec2> = quads.flat_map(|quad| quad.corners).collect();
        if corners.is_empty() {
            return self.starts.iter().map(|(_, at)| at.position().truncate()).collect();
        }
        corners
    }

    fn frame(&self, view: &View) -> Option<Frame> {
        let axes = match self.starts.as_slice() {
            [(_, only)] => only.axes(),
            _ => WORLD,
        };
        let axes = [axes[0].truncate(), axes[1].truncate()];
        Frame::around(self.outline(view), axes, 28.0 / view.camera.zoom)
    }
}

/// A drag with what only the view knows of it.
struct Going {
    drag: Drag,
    /// The pointer as the drag sees it: slower than the real one with Shift.
    at: Vec2,
    last: Vec2,
    switch: Switch,
    /// What was selected before.
    before: Vec<Id>,
    copied: bool,
    along: Ids,
    label: String,
    /// In 2D, around what moves, and around what it can line up with.
    area: Option<Area>,
    others: Vec<Area>,
    guides: Vec<Guide>,
    /// The point that stands on the surface under the pointer.
    foot: Option<Vec3>,
    /// The corner it was laid on.
    meets: Option<Vec3>,
    /// What the document has.
    written: Option<(Motion, Option<Motion>)>,
    /// The scale and the slice of sprites of any size, as they were: the
    /// scale tool changes how big the slice is.
    slices: ById<(Vec2, Value)>,
}

impl Transform {
    fn new(mode: Mode) -> Self {
        Self {
            mode,
            state: State::Idle,
            select: Select::default(),
            held: Held::default(),
            hot: None,
        }
    }

    /// The axes of the handles.
    fn axes(&self, view: &View) -> [Vec3; 3] {
        let one = self.mode == Mode::Scale && self.held.starts.len() == 1;
        match self.held.starts.first() {
            // Things are stretched along their own sides.
            Some((_, first)) if one || view.options.own_axes => first.axes(),
            _ => WORLD,
        }
    }

    /// The handles around the selection as it is.
    fn handles(&self, view: &View) -> Option<Handles> {
        if self.held.starts.is_empty() {
            return None;
        }
        if self.mode == Mode::Scale && !view.is_solid() {
            return Some(Handles::framed(&self.held.frame(view)?, |p| view.project_point(p)));
        }
        handles_at(view, self.mode, self.held.middle(), &self.axes(view))
    }

    fn label(&self, view: &View) -> String {
        let verb = match self.mode {
            Mode::Move => "Move",
            Mode::Turn => "Turn",
            Mode::Scale => "Scale",
        };
        let ids: Vec<Id> = self.held.starts.iter().map(|(id, _)| *id).collect();
        format!("{verb} {}", entities::describe(view.doc, &ids))
    }

    /// What a press at `at` takes hold of.
    fn grip(&self, view: &mut View, handles: Option<&Handles>, at: Vec2) -> Option<Grip> {
        if self.mode == Mode::Move
            && view.ui.input(|i| keys::is_down(i, "move.corner"))
            && let Some(corner) = pick::corner(view, at, f32::INFINITY, |id| self.held.along.contains(&id))
        {
            return Some(Grip::Corner(corner));
        }
        handles.and_then(|h| h.hit(at))
    }

    /// The move tool also takes hold of things themselves: in 2D, and in 3D
    /// when they are to stand on what is under the pointer.
    fn by_hand(&mut self, view: &mut View, at: Vec2) -> Option<Grip> {
        let adding = view.ui.input(|i| i.modifiers.shift || i.modifiers.command);
        if self.mode != Mode::Move || adding || (view.is_solid() && !view.options.surface) {
            return None;
        }
        let under = pick::under(view, at);
        let first = *under.first()?;
        // A tree of a forest: the whole forest isn't meant.
        if crate::scatter::is_scatter(view.doc, first) {
            return None;
        }
        if !under.iter().any(|id| self.held.along.contains(id)) {
            // A background fills the view: over it one draws a rectangle.
            let quad = view.stage.spot(first).and_then(|s| s.quad.as_ref());
            let large = quad.is_some_and(|quad| {
                let [min, max] = quad.bounds();
                ((max - min) * view.camera.zoom).cmpgt(view.size() * 0.6).any()
            });
            let ground = view.is_solid() && pick::fills(view, first);
            if large || ground {
                return None;
            }
            view.selection.set([first]);
            self.held.learn(view);
        }
        Some(Grip::Thing)
    }

    /// How large what is scaled is along the axes of the handles.
    fn size(&self, view: &View, frame: Option<&Frame>) -> Option<Vec3> {
        if let [(only, _)] = self.held.starts.as_slice()
            && let Some(size) = Size::of(view.stage, *only)
        {
            return Some(size.own);
        }
        if let Some(frame) = frame {
            return Some((frame.max - frame.min).extend(0.0));
        }
        // Each by itself: there is no one size.
        if view.options.own_points || view.options.own_axes {
            return None;
        }
        let ids: Vec<Id> = self.held.starts.iter().map(|(id, _)| *id).collect();
        sizes::of_all(view.stage, &ids).map(|(size, _)| size)
    }

    fn begin(&mut self, view: &View, grip: Grip, at: Vec2, copied: Option<Vec<Id>>) {
        let solid = view.is_solid();
        let mode = match grip {
            Grip::Outside => Mode::Turn,
            Grip::Corner(_) | Grip::Thing => Mode::Move,
            _ => self.mode,
        };
        let middle = self.held.middle();
        let frame = (self.mode == Mode::Scale && !solid)
            .then(|| self.held.frame(view))
            .flatten();
        let (pivot, from) = match grip {
            Grip::Corner(corner) => (corner, view.project_point(corner).unwrap_or(at)),
            _ => (middle, at),
        };
        let axes = match &frame {
            Some(frame) => [frame.axes[0].extend(0.0), frame.axes[1].extend(0.0), Vec3::Z],
            None => self.axes(view),
        };
        let grab = Grab {
            mode,
            grip,
            starts: self.held.starts.clone(),
            pivot,
            each: view.options.own_points && self.held.starts.len() > 1,
            axes,
            solid,
            size: (mode == Mode::Scale).then(|| self.size(view, frame.as_ref())).flatten(),
            view: if solid { view.camera.forward() } else { Vec3::NEG_Z },
            length: view.length_at(pivot),
            frame,
            from: view.ray(from),
        };
        let free = mode == Mode::Move && matches!(grip, Grip::Thing | Grip::Middle);
        let foot = (solid && free && view.options.surface).then(|| {
            let low = pick::heights(view.stage, &self.held.along).map_or(middle.y, |[low, _]| low);
            vec3(middle.x, low, middle.z)
        });
        let Some(drag) = Drag::new(grab) else { return };
        let (mut area, mut others) = (None, Vec::new());
        if !solid && mode == Mode::Move && !matches!(grip, Grip::Corner(_)) {
            let [min, max] = crate::places::bounds(&self.held.outline(view));
            area = Some(Area { min, max });
            others = pick::areas(view, |id| !self.held.along.contains(&id));
        }
        let slices = self.held.starts.iter().filter_map(|(id, start)| match start {
            Pose::Flat(at) if mode == Mode::Scale => {
                Some((*id, (at.scale, view.doc.component(*id, "SpriteSlice")?.clone())))
            }
            _ => None,
        });
        let slices = slices.collect();
        self.state = State::Drag(Box::new(Going {
            drag,
            at: from,
            last: at,
            switch: Switch::default(),
            before: copied.clone().unwrap_or_else(|| view.selection.ids().to_vec()),
            copied: copied.is_some(),
            along: self.held.along.clone(),
            label: self.label(view),
            area,
            others,
            guides: Vec::new(),
            foot,
            meets: None,
            written: None,
            slices,
        }));
    }

    /// Draws the handles and waits for a press; whether it has the pointer.
    fn rest(&mut self, view: &mut View) -> bool {
        let handles = self.handles(view);
        let pressed = view.pressed_at().filter(|_| view.response.is_pointer_button_down_on());
        let at = pressed.or_else(|| view.pointer());
        self.hot = at.and_then(|at| self.grip(view, handles.as_ref(), at));
        match &handles {
            Some(handles) => handles::draw(view, handles, self.hot),
            None => handles::locked(view),
        }
        if let Some(Grip::Corner(corner)) = self.hot {
            handles::corner(view, corner);
        }
        if let Some(cursor) = self.hot.and_then(|grip| self.cursor(grip, handles.as_ref())) {
            view.ui.ctx().set_cursor_icon(cursor);
        }
        if view.response.drag_started_by(PointerButton::Primary)
            && let Some(at) = view.pressed_at()
            && let Some(grip) = self.hot.or_else(|| self.by_hand(view, at))
        {
            if view.ui.input(|i| i.modifiers.alt) {
                self.state = State::Copy(grip, at);
                // Made before the next frame.
                view.ui.ctx().request_repaint();
            } else {
                self.begin(view, grip, at, None);
            }
            return true;
        }
        match self.hot {
            _ if self.select.is_busy() => false,
            None => false,
            // A click in the middle still means what is there.
            Some(Grip::Middle) => view.response.is_pointer_button_down_on(),
            Some(_) => true,
        }
    }

    fn cursor(&self, grip: Grip, handles: Option<&Handles>) -> Option<CursorIcon> {
        let Grip::Frame(side) = grip else {
            return Some(match grip {
                Grip::Outside => CursorIcon::Alias,
                Grip::Corner(_) => CursorIcon::Crosshair,
                _ => CursorIcon::Grab,
            });
        };
        // The way the side goes in the view, whichever way it is turned.
        let handles = handles?;
        let at = handles.frame.iter().find(|(s, _)| *s == side)?.1;
        let way = at - handles.center;
        let eighth = (way.to_angle() / std::f32::consts::FRAC_PI_4).round() as i32;
        Some(match eighth.rem_euclid(4) {
            0 => CursorIcon::ResizeHorizontal,
            1 => CursorIcon::ResizeNwSe,
            2 => CursorIcon::ResizeVertical,
            _ => CursorIcon::ResizeNeSw,
        })
    }
}

/// The handles around `pivot`.
fn handles_at(view: &View, mode: Mode, pivot: Vec3, axes: &[Vec3; 3]) -> Option<Handles> {
    let length = view.length_at(pivot);
    Handles::new(mode, view.is_solid(), pivot, axes, length, |p| view.project_point(p))
}

impl Going {
    /// X, Y, Z, numbers, Backspace and Enter.
    fn keys(&mut self, view: &View) {
        let events = view.ui.input(|i| i.events.clone());
        for event in events {
            match event {
                Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } if !modifiers.command => {
                    let axis = ["drag.x", "drag.y", "drag.z"]
                        .iter()
                        .position(|id| keys::of(id).is_some_and(|k| k.logical_key == key));
                    match (axis, key) {
                        (Some(axis), _) if !repeat => self.drag.press_axis(axis, modifiers.shift),
                        (_, Key::Backspace) => drop(self.drag.typed.pop()),
                        (_, Key::Enter) => self.drag.done = true,
                        _ => {}
                    }
                }
                Event::Text(text) if !self.drag.done => {
                    self.drag.typed.extend(text.chars().filter(|c| typed::is_part(*c)));
                }
                _ => {}
            }
        }
    }

    fn go_on(&mut self, view: &mut View) {
        self.keys(view);
        if let Some(pointer) = view.pointer() {
            let fine = view.ui.input(|i| i.modifiers.shift);
            self.at += (pointer - self.last) * if fine { 0.1 } else { 1.0 };
            self.last = pointer;
        }
        let steps = view.steps_of_drag(&mut self.switch);
        self.drag.update(&view.ray(self.at), steps.as_ref());
        if self.drag.typed.is_empty() && !self.drag.done {
            self.pull(view, steps);
        }
        let now = (self.drag.motion, self.drag.lean);
        if self.written == Some(now) || (self.written.is_none() && self.drag.is_nothing()) {
            return;
        }
        self.written = Some(now);
        view.doc.edit_merged(self.label.clone(), DRAG, |tx| {
            for (id, mut pose) in self.drag.poses() {
                let slice = self.slices.get(&id);
                if let (Pose::Flat(at), Some((scale, slice))) = (&mut pose, slice) {
                    // Longer, not stretched: its corners stay as they are.
                    let mut slice = slice.clone();
                    let size = places::slice_size(&slice) * (at.scale / *scale).abs();
                    slice["size"] = json!(size.round().max(Vec2::ONE).to_array());
                    tx.set(id, "SpriteSlice", slice);
                    at.scale = scale.abs().copysign(at.scale);
                }
                pose.put(tx, id);
            }
        });
    }

    /// What is near the pointer has its say: corners, surfaces, and what
    /// to line up with.
    fn pull(&mut self, view: &View, steps: Option<Steps>) {
        self.guides.clear();
        self.meets = None;
        self.drag.lean = None;
        if self.drag.grab.mode != Mode::Move {
            return;
        }
        let others = |id: Id| !self.along.contains(&id) && !self.before.contains(&id);
        if let Grip::Corner(corner) = self.drag.grab.grip {
            if let Some(to) = pick::corner(view, self.at, PULL, others) {
                let by = motion::only(to - corner, &self.drag.axes(), self.drag.free());
                self.drag.motion = Motion::Move(by);
                self.meets = Some(to);
            }
        } else if let Some(foot) = self.foot.filter(|_| self.drag.lock.is_none()) {
            self.stand(view, foot, steps);
        } else if view.options.guides && steps.is_some() && self.drag.axes() == WORLD {
            self.line_up(view);
        }
    }

    /// Has it stand on what is under the pointer.
    fn stand(&mut self, view: &View, foot: Vec3, steps: Option<Steps>) {
        let ray = view.ray(self.at);
        let others = |id: Id| !self.along.contains(&id);
        let ground = || (ray.dir.y < -1e-3).then(|| (ray.ground(0.0, 0.0), Vec3::Y));
        let Some((mut to, mut normal)) = pick::surface(view.doc, view.stage, &ray, others).or_else(ground) else {
            return;
        };
        if let Some(steps) = steps {
            let first = self.drag.grab.starts[0].1.position();
            let by = steps.length(to - foot, &WORLD, [true, false, true], first);
            let above = vec3(foot.x + by.x, to.y + steps.length * 2.0 + 0.1, foot.z + by.z);
            let down = Ray::new(above, Vec3::NEG_Y);
            to = vec3(above.x, to.y, above.z);
            if let Some((there, facing)) = pick::surface(view.doc, view.stage, &down, others) {
                (to, normal) = (there, facing);
            }
        }
        self.drag.motion = Motion::Move(to - foot);
        if view.options.lean && normal.y > 0.05 {
            let (axis, angle) = Quat::from_rotation_arc(Vec3::Y, normal).to_axis_angle();
            self.drag.lean = Some(Motion::Turn {
                axis,
                angle,
                about: Some(foot),
            });
        }
    }

    /// Lines it up with what is around, where that is nearer than a step.
    fn line_up(&mut self, view: &View) {
        let (Some(area), Motion::Move(mut by)) = (self.area, self.drag.motion) else {
            return;
        };
        let raw = self.drag.raw;
        let free = self.drag.free();
        let reach = GUIDE / view.camera.zoom;
        let (more, guides) = line_up(area.moved(raw.truncate()), &self.others, reach, [free[0], free[1]]);
        for i in 0..2 {
            if let Some(more) = more[i] {
                by[i] = raw[i] + more;
            }
        }
        self.drag.motion = Motion::Move(by);
        self.guides = guides;
    }

    fn draw(&self, view: &View) {
        let drag = &self.drag;
        let grab = &drag.grab;
        if let Some(lock) = drag.lock.filter(|_| !drag.done) {
            handles::held_to(view, drag.motion.point(grab.pivot), &drag.axes(), lock, grab.solid);
        }
        handles::guides(view, &self.guides);
        if let Some(frame) = &grab.frame {
            handles::frame(
                view,
                &frame.corners().map(|p| drag.motion.point(p.extend(0.0))),
                Some(grab.grip),
            );
        } else if let Grip::Corner(corner) = grab.grip {
            handles::corner(view, self.meets.unwrap_or_else(|| drag.motion.point(corner)));
        } else {
            let pivot = drag.motion.point(grab.pivot);
            if let Some(handles) = handles_at(view, grab.mode, pivot, &grab.axes) {
                handles::draw(view, &handles, Some(grab.grip));
            }
        }
        let skewed = grab.mode == Mode::Turn && grab.starts.iter().any(|(id, _)| skews(view, *id));
        let note = skewed.then_some("Its parent is stretched, so it looks skewed when turned");
        handles::readout(view, self.last, &drag.text(), note);
        view.ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    }
}

/// Whether what `id` hangs off is not as wide as it is high or deep.
fn skews(view: &View, id: Id) -> bool {
    let parent = view.doc.entity(id).and_then(|e| e.parent());
    let scale = match parent.and_then(|up| Pose::of(view.doc, up, view.is_solid())) {
        Some(Pose::Solid(at)) => at.scale.abs(),
        Some(Pose::Flat(at)) => at.scale.abs().extend(at.scale.x.abs()),
        None => return false,
    };
    scale.max_element() - scale.min_element() > 1e-3 * scale.max_element()
}

impl Tool for Transform {
    fn ui(&mut self, view: &mut View) {
        // A drag knows what it moves, and thousands take a while.
        if !matches!(self.state, State::Drag(_)) {
            self.held.learn(view);
        }
        if let State::Copy(grip, at) = self.state {
            // By now the copies are there, and selected.
            let before = view.copied.take().unwrap_or_default();
            self.state = State::Idle;
            self.begin(view, grip, at, Some(before));
        }
        if let State::Drag(going) = &mut self.state {
            *view.hover = None;
            going.go_on(view);
            going.draw(view);
            if view.response.drag_stopped() || !view.ui.input(|i| i.pointer.primary_down()) {
                if going.copied && !going.drag.is_nothing() {
                    *view.again = Some(going.drag.motion);
                }
                view.doc.seal();
                self.state = State::Idle;
                self.hot = None;
            }
        } else if self.rest(view) {
            *view.hover = None;
        } else {
            self.select.ui(view);
        }
    }

    fn is_busy(&self) -> bool {
        !matches!(self.state, State::Idle) || self.select.is_busy()
    }

    fn cancel(&mut self, view: &mut View) {
        self.select.cancel(view);
        if let State::Drag(going) = std::mem::take(&mut self.state) {
            view.doc.take_back(DRAG);
            view.selection.set(going.before);
        }
        self.hot = None;
    }

    fn wants_copy(&self) -> bool {
        matches!(self.state, State::Copy(..))
    }

    fn has_handle(&self) -> bool {
        self.hot.is_some()
    }

    fn has_bar(&self) -> bool {
        true
    }

    fn bar(&mut self, ui: &mut Ui, editor: &mut Editor) {
        overlay::transform_bar(ui, editor);
    }
}

impl View<'_> {
    /// How long an axis of the handles at `pivot` is in the world.
    pub fn length_at(&self, pivot: Vec3) -> f32 {
        if self.is_solid() {
            LENGTH * point_size(&self.lens, pivot)
        } else {
            LENGTH / self.camera.zoom
        }
    }
}
