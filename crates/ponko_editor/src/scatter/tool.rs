//! The tool that paints forests, rocks and plants in the view, and puts single
//! pieces where the hand wants them.

use eframe::egui::{Color32, CursorIcon, DragValue, Key, Stroke as Line, Ui, vec2 as size2};
use ponko::prelude::*;
use ponko::terrain::{ScatterId, ScatterMap, ScatterPiece};

use super::stroke::{Brush, Stroke};
use super::{Mode, SCATTER, Target, Wood, store};
use crate::document::Id;
use crate::editor::Editor;
use crate::ids::Ids;
use crate::land::field::{self, Tile};
use crate::land::tool::{circle, percent, plain, wheel};
use crate::theme::space;
use crate::tools::gizmo::Ray;
use crate::tools::{self, Tool, ToolDef, View, pick};
use crate::{icons, overlay, placing, widgets};

inventory::submit! {
    ToolDef {
        id: SCATTER,
        name: "Scatter Trees, Rocks and Plants",
        icon: icons::TREE,
        key: Key::Y,
        order: 23,
        basic: false,
        make: || Box::new(Scatter::default()),
    }
}

/// How far the brush reaches at most.
pub const FAR: f32 = 100.0;
/// How far the pointer goes before a press on a piece moves it.
const SHAKE: f32 = 3.0;
/// So long a stroke goes on before it says that nothing comes of it.
const PATIENCE: f64 = 0.6;

/// What is under the pointer.
#[derive(Debug, Clone, Copy)]
struct Met {
    at: Vec3,
    normal: Vec3,
    along: f32,
    /// The model it is; none is the terrain.
    model: Option<Id>,
}

enum Drag {
    Paint {
        stroke: Box<Stroke>,
        target: Target,
        /// It began on a model, so it goes on over models. One that began on
        /// the ground stays there: a forest doesn't climb the roofs.
        on_models: bool,
        /// How many pieces there were, and when it began.
        had: usize,
        since: f64,
    },
    Piece(Box<Held>),
}

/// A single piece in the hand.
struct Held {
    target: Target,
    before: ScatterMap,
    dirty: bool,
    /// The scatter without the piece.
    without: ScatterMap,
    /// The piece it was, if it isn't a new one.
    was: Option<ScatterId>,
    item: usize,
    /// How high it is over the ground.
    lift: f32,
    rotation: Quat,
    scale: f32,
    /// Where it stands, and which way the ground faces there.
    at: Vec3,
    normal: Vec3,
    pressed: Vec2,
    pointer: Vec2,
    changed: bool,
}

#[derive(Default)]
struct Scatter {
    drag: Option<Drag>,
}

impl Tool for Scatter {
    fn ui(&mut self, view: &mut View) {
        *view.hover = None;
        if view.active && view.is_solid() {
            super::with(|wood| self.run(view, wood));
        }
    }

    fn is_busy(&self) -> bool {
        self.drag.is_some()
    }

    fn cancel(&mut self, view: &mut View) {
        match self.drag.take() {
            Some(Drag::Paint { stroke, .. }) => stroke.cancel(),
            Some(Drag::Piece(held)) => store::put_back(&held.target.file, held.before, held.dirty),
            None => {}
        }
        view.ui.ctx().request_repaint();
    }

    fn has_keys(&self) -> bool {
        true
    }

    fn takes_right(&self) -> bool {
        true
    }

    fn takes_wheel(&self) -> bool {
        matches!(self.drag, Some(Drag::Piece(_)))
    }

    fn has_bar(&self) -> bool {
        true
    }

    fn bar(&mut self, ui: &mut Ui, _editor: &mut Editor) {
        super::with(|wood| {
            for (i, (mode, icon, name)) in Mode::ALL.into_iter().enumerate() {
                let hint = format!("{name}   {}", i + 1);
                if widgets::icon_button(ui, icon, wood.mode == mode, &hint).clicked() {
                    wood.mode = mode;
                }
            }
            if wood.mode == Mode::Paint {
                overlay::line(ui);
                let speed = f64::from(wood.radius) * 0.01;
                let field = DragValue::new(&mut wood.radius).prefix("Size ").suffix(" m");
                let field = field.speed(speed).range(0.5..=FAR).max_decimals(1);
                ui.add_sized(size2(84.0, space::ROW), field)
                    .on_hover_text("How far the brush reaches from its middle   [ and ]");
                let hint = "How close together it grows   Shift with [ and ]";
                percent(ui, &mut wood.density, "Density ", 98.0, hint);
                let hint = "How much of it thins out to the side";
                percent(ui, &mut wood.edge, "Edge ", 78.0, hint);
            }
        });
    }
}

fn keys(view: &View, wood: &mut Wood) {
    view.ui.input(|i| {
        if !view.keys || i.modifiers.command || i.modifiers.alt || i.pointer.secondary_down() {
            return;
        }
        for (key, (mode, ..)) in [Key::Num1, Key::Num2].into_iter().zip(Mode::ALL) {
            if i.key_pressed(key) {
                wood.mode = mode;
            }
        }
        let less = i.key_pressed(Key::OpenBracket) || i.key_pressed(Key::OpenCurlyBracket);
        let more = i.key_pressed(Key::CloseBracket) || i.key_pressed(Key::CloseCurlyBracket);
        let by = f32::from(u8::from(more)) - f32::from(u8::from(less));
        if by != 0.0 && i.modifiers.shift {
            wood.density = ((wood.density * 20.0).round() / 20.0 + by * 0.05).clamp(0.05, 1.0);
        } else if by != 0.0 {
            wood.radius = plain(wood.radius * 1.15f32.powf(by)).clamp(0.5, FAR);
        }
    });
}

/// How high the terrain is at a place, in the world.
fn ground(tiles: &[Tile], at: Vec3) -> Option<f32> {
    tiles.iter().find_map(|tile| {
        let by = at - tile.corner;
        let height = crate::land::store::with(&tile.file, |map| map.height_at(by.x, by.z));
        Some(height.ok()?? + tile.corner.y)
    })
}

/// What the ray meets first: the terrain, or a model if `models` count.
fn met(view: &View, tiles: &[Tile], ray: &Ray, models: bool) -> Option<Met> {
    let land = field::met(tiles, ray).map(|met| {
        let high = |by: Vec3| ground(tiles, met.at + by).unwrap_or(met.at.y);
        let slope = |by: Vec3| (high(by) - high(-by)) / 2.0;
        Met {
            at: met.at,
            normal: vec3(-slope(Vec3::X), 1.0, -slope(Vec3::Z)).normalize(),
            along: (met.at - ray.from).dot(ray.dir),
            model: None,
        }
    });
    if !models {
        return land;
    }
    let may = |id| {
        let is = |name| view.doc.component(id, name).is_some();
        !is("TerrainFile") && !is("ScatterFile") && !view.locked.contains(&id)
    };
    let model = pick::hit(view.doc, view.stage, ray, may).map(|(id, hit)| Met {
        at: ray.at(hit.distance),
        normal: hit.normal,
        along: hit.distance,
        model: Some(id),
    });
    match (land, model) {
        (Some(land), Some(model)) if land.along <= model.along + 0.01 => Some(land),
        (land, model) => model.or(land),
    }
}

/// How high model `id` is under or over a place, seen from `top`.
fn model_height(view: &View, id: Id, at: Vec2, top: f32) -> Option<f32> {
    let down = Ray::new(vec3(at.x, top, at.y), Vec3::NEG_Y);
    let bodies = view.stage.shown([id]).filter_map(|spot| spot.body.as_ref());
    let hits = bodies.filter_map(|body| body.shape.hit(&body.at, down.from, down.dir));
    let hit = hits.min_by(|a, b| a.distance.total_cmp(&b.distance))?;
    // Not on its walls.
    (hit.normal.y > 0.2).then_some(top - hit.distance)
}

fn title(piece: &str) -> String {
    super::panel::title(piece)
}

impl Scatter {
    fn run(&mut self, view: &mut View, wood: &mut Wood) {
        keys(view, wood);
        let tiles = field::tiles(view.doc, view.stage, &Ids::default());
        let Some(pointer) = view.pointer() else {
            // The hand left the window, and may have let go out there.
            if !view.ui.input(|i| i.pointer.primary_down()) {
                self.finish(view);
            }
            return;
        };
        view.ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        if let Some(drag) = self.drag.take() {
            match drag {
                Drag::Paint { .. } => self.paint(view, wood, &tiles, pointer, drag),
                Drag::Piece(held) => self.carry(view, &tiles, pointer, held),
            }
            view.ui.ctx().request_repaint();
            return;
        }
        let target = super::target(view.doc, view.stage, view.selection.primary(), wood.last);
        let Some(target) = target else {
            let any = view.doc.ids().iter().any(|&id| super::is_scatter(view.doc, id));
            let text = if any {
                "The scatter's file can't be read"
            } else {
                "Nothing grows here yet: begin with trees, rocks or plants in the Scatter panel"
            };
            placing::note(view, text, !any);
            return;
        };
        if view.locked.contains(&target.id) {
            placing::note(view, &format!("{} is locked", view.doc.label(target.id)), false);
            return;
        }
        let count = store::with(&target.file, |map| map.items.len()).unwrap_or(0);
        if count == 0 {
            let text = "Drag trees, rocks or plants from the files onto the Scatter panel first";
            placing::note(view, text, true);
            return;
        }
        wood.item = wood.item.min(count - 1);
        if !view.response.contains_pointer() {
            return;
        }
        let ray = view.ray(pointer);
        let met = met(view, &tiles, &ray, true);
        match wood.mode {
            Mode::Paint => {
                if let Some(met) = met {
                    self.over_ground(view, wood, &tiles, pointer, target, met);
                }
            }
            Mode::Pieces => self.over_pieces(view, wood, &tiles, pointer, target, &ray, met),
        }
    }

    /// The brush over the ground, until it is pressed.
    fn over_ground(
        &mut self,
        view: &mut View,
        wood: &mut Wood,
        tiles: &[Tile],
        pointer: Vec2,
        target: Target,
        met: Met,
    ) {
        let (shift, pressed) = view.ui.input(|i| (i.modifiers.shift, i.pointer.primary_pressed()));
        if !(pressed && view.response.is_pointer_button_down_on()) {
            ring(view, tiles, wood, &met, shift);
            return;
        }
        view.doc.seal();
        wood.last = Some(target.id);
        let stroke = match Stroke::new(&target) {
            Ok(stroke) => stroke,
            Err(why) => return placing::note(view, &why, false),
        };
        let drag = Drag::Paint {
            stroke: Box::new(stroke),
            on_models: met.model.is_some(),
            had: view.stage.scatter_count(target.id),
            since: view.ui.input(|i| i.time),
            target,
        };
        self.paint(view, wood, tiles, pointer, drag);
        view.ui.ctx().request_repaint();
    }

    fn paint(&mut self, view: &mut View, wood: &Wood, tiles: &[Tile], pointer: Vec2, drag: Drag) {
        let Drag::Paint {
            mut stroke,
            target,
            on_models,
            had,
            since,
        } = drag
        else {
            return;
        };
        let (down, shift, now) = view.ui.input(|i| (i.pointer.primary_down(), i.modifiers.shift, i.time));
        let brush = Brush {
            radius: wood.radius,
            density: if shift { 0.0 } else { wood.density },
            edge: wood.edge,
        };
        let count = view.stage.scatter_count(target.id);
        match met(view, tiles, &view.ray(pointer), on_models) {
            Some(met) if down => {
                let top = met.at.y + wood.radius + 1.0;
                let view: &View = view;
                stroke.go(brush, met.at, &mut |at| model_height(view, met.model?, at, top));
                ring(view, tiles, wood, &met, shift);
                // The rules may allow nothing here, which would look broken.
                let barren = !shift && count <= had && now - since > PATIENCE && stroke.hopes_for() > 3.0;
                let note = barren.then_some("the rules keep this ground free");
                let text = format!("{} pieces", super::panel::thousands(count));
                tools::readout(view, pointer, &text, note);
            }
            Some(_) => {}
            None => stroke.lift(),
        }
        self.drag = Some(Drag::Paint {
            stroke,
            target,
            on_models,
            had,
            since,
        });
        if !down {
            self.finish(view);
        }
    }

    /// Looks for a piece under the pointer, or a place for a new one.
    #[allow(clippy::too_many_arguments)]
    fn over_pieces(
        &mut self,
        view: &mut View,
        wood: &mut Wood,
        tiles: &[Tile],
        pointer: Vec2,
        target: Target,
        ray: &Ray,
        met: Option<Met>,
    ) {
        let (shift, pressed, gone) = view.ui.input(|i| {
            let gone = view.keys && (i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace));
            (i.modifiers.shift, i.pointer.primary_pressed(), gone)
        });
        let pressed = pressed && view.response.is_pointer_button_down_on();
        // Grass that leans over the edge of a hill is still in front of it.
        let far = met.map_or(f32::MAX, |met| met.along + 0.3);
        let hit = view.stage.scatter_hit(ray).filter(|(along, _)| *along < far);
        let hit = hit.and_then(|(_, piece)| {
            let target = Target::of(view.doc, view.stage, piece.scatter.to_bits())?;
            (!view.locked.contains(&target.id)).then_some((target, piece))
        });
        if let Some((target, piece)) = hit {
            let item = item_of(&target, &piece);
            let t = view.theme;
            show_box(view, &piece, if shift { t.warn } else { t.accent });
            let hint = if shift { "takes it away" } else { "drag to move it" };
            tools::readout(view, pointer, &format!("{}   {hint}", title(&piece.piece)), None);
            view.ui
                .ctx()
                .set_cursor_icon(if shift { CursorIcon::Crosshair } else { CursorIcon::Grab });
            if view.response.secondary_clicked() {
                (wood.last, wood.item) = (Some(target.id), item);
                view.selection.set([target.id]);
            } else if gone || pressed && shift {
                view.doc.seal();
                let label = "Take a Piece away";
                if let Err(why) = super::change(view.doc, &target.file, label, None, |map| map.take_away(piece.id)) {
                    placing::note(view, &why, false);
                }
                view.doc.seal();
                view.ui.ctx().request_repaint();
            } else if pressed {
                wood.last = Some(target.id);
                self.take(view, tiles, pointer, target, &piece, item);
            }
            return;
        }
        let Some(met) = met.filter(|_| !shift) else { return };
        show_piece(view, met.at, 1.0, view.theme.accent.gamma_multiply(0.7));
        if !pressed {
            return;
        }
        view.doc.seal();
        wood.last = Some(target.id);
        let Ok(before) = store::with(&target.file, ScatterMap::clone) else {
            return;
        };
        // Turned and sized as the rules would, another way each time.
        let mut chance = met.at.x.to_bits() ^ met.at.z.to_bits().rotate_left(13) ^ before.placed.len() as u32;
        let mut part = || {
            chance = (chance ^ (chance >> 15))
                .wrapping_mul(0x2C1B_3C6D)
                .wrapping_add(0x9E37_79B9);
            (chance >> 8) as f32 / 16_777_216.0
        };
        let [small, large] = before.rules.scale;
        let scale = small + (large - small) * part();
        let turn = Quat::from_rotation_y((before.rules.turn * part()).to_radians());
        let mut held = Held {
            dirty: store::is_dirty(&target.file),
            without: before.clone(),
            was: None,
            item: wood.item,
            lift: -before.rules.sink * scale,
            rotation: turn,
            scale,
            at: met.at,
            normal: Vec3::Y,
            pressed: pointer,
            pointer,
            changed: true,
            before,
            target,
        };
        held.stand(&met);
        held.show(tiles);
        self.drag = Some(Drag::Piece(Box::new(held)));
        view.ui.ctx().request_repaint();
    }

    /// Takes a piece that is there into the hand.
    fn take(
        &mut self,
        view: &mut View,
        tiles: &[Tile],
        pointer: Vec2,
        target: Target,
        piece: &ScatterPiece,
        item: usize,
    ) {
        view.doc.seal();
        let Ok(before) = store::with(&target.file, ScatterMap::clone) else {
            return;
        };
        let mut without = before.clone();
        without.take_away(piece.id);
        let place = &piece.transform;
        let under = under(&before, &target, tiles, place.position);
        self.drag = Some(Drag::Piece(Box::new(Held {
            dirty: store::is_dirty(&target.file),
            before,
            without,
            was: Some(piece.id),
            item,
            lift: place.position.y - under,
            rotation: place.rotation,
            scale: place.scale.x,
            at: place.position.with_y(under),
            normal: Vec3::NAN,
            pressed: pointer,
            pointer,
            changed: false,
            target,
        })));
        view.ui.ctx().request_repaint();
    }

    fn carry(&mut self, view: &mut View, tiles: &[Tile], pointer: Vec2, mut held: Box<Held>) {
        let (down, shift) = view.ui.input(|i| (i.pointer.primary_down(), i.modifiers.shift));
        let by = wheel(view.ui);
        let begins = held.changed || pointer.distance(held.pressed) > SHAKE;
        let mut other = false;
        if begins
            && pointer.distance(held.pointer) > 0.01
            && let Some(met) = met(view, tiles, &view.ray(pointer), true)
        {
            held.stand(&met);
            held.pointer = pointer;
            other = true;
        }
        if by != 0.0 && shift {
            held.scale = (held.scale * 1.05f32.powf(by)).clamp(0.05, 50.0);
            other = true;
        } else if by != 0.0 {
            held.rotation *= Quat::from_rotation_y((by * 15.0).to_radians());
            other = true;
        }
        if other {
            held.show(tiles);
        }
        view.ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        show_piece(view, held.at, held.scale, view.theme.accent);
        let note = "the wheel turns it, with Shift it grows";
        placing::note(view, &format!("Drag to its place: {note}"), true);
        tools::readout(view, pointer, &format!("{:.0} %", held.scale * 100.0), None);
        self.drag = Some(Drag::Piece(held));
        if !down {
            self.finish(view);
        }
    }

    /// Ends what the hand does, as one step to undo.
    fn finish(&mut self, view: &mut View) {
        match self.drag.take() {
            Some(Drag::Paint { stroke, target, .. }) => {
                let label = if stroke.erases() { "Thin out" } else { "Paint" };
                let label = format!("{label} {}", view.doc.label(target.id));
                stroke.end(view.doc, &label);
            }
            Some(Drag::Piece(held)) if held.changed => {
                let label = if held.was.is_some() {
                    "Move a Piece"
                } else {
                    "Put a Piece"
                };
                let after = store::with(&held.target.file, ScatterMap::clone);
                if let Ok(after) = after {
                    super::keep(view.doc, &held.target.file, label, None, held.before, after);
                }
            }
            _ => {}
        }
        view.doc.seal();
    }
}

/// Which of the items of its scatter a piece is.
fn item_of(target: &Target, piece: &ScatterPiece) -> usize {
    let of = |map: &ScatterMap| match piece.id.placed() {
        Some(n) => map.placed.iter().find(|p| p.id == n).map(|p| p.item),
        None => map.items.iter().position(|item| item.piece == piece.piece),
    };
    store::with(&target.file, of).ok().flatten().unwrap_or(0)
}

/// How high a piece at that place stands by itself: `y` in the file counts
/// from there.
fn under(map: &ScatterMap, target: &Target, tiles: &[Tile], at: Vec3) -> f32 {
    let by = at - target.at;
    let model = map.model_height_at(vec2(by.x, by.z)).map(|h| h + target.at.y);
    model.or_else(|| ground(tiles, at)).unwrap_or(target.at.y)
}

impl Held {
    /// Has it stand where the pointer is, leaning as the rules say.
    fn stand(&mut self, met: &Met) {
        self.at = met.at;
        let lean = self.without.rules.lean_with_ground.clamp(0.0, 1.0);
        let up = Vec3::Y.lerp(met.normal, lean).normalize_or(Vec3::Y);
        let now = self.rotation * Vec3::Y;
        self.rotation = (Quat::from_rotation_arc(now, up) * self.rotation).normalize();
        self.normal = met.normal;
    }

    fn show(&mut self, tiles: &[Tile]) {
        self.changed = true;
        let mut map = self.without.clone();
        let high = self.at.y + self.lift - under(&map, &self.target, tiles, self.at);
        let place = (self.at - self.target.at).with_y(high);
        map.place(self.item, place, self.rotation, self.scale);
        store::put(&self.target.file, map);
    }
}

fn ring(view: &View, tiles: &[Tile], wood: &Wood, met: &Met, erases: bool) {
    let t = view.theme;
    let color = if erases { t.warn } else { t.accent };
    let top = met.at.y + wood.radius + 1.0;
    let height = |at: Vec3| match met.model {
        Some(id) => model_height(view, id, vec2(at.x, at.z), top).or(Some(met.at.y)),
        None => ground(tiles, at),
    };
    circle(view, &height, met.at, wood.radius, color, 1.8);
    let inner = 1.0 - wood.edge;
    if (0.05..0.97).contains(&inner) {
        circle(
            view,
            &height,
            met.at,
            wood.radius * inner,
            color.gamma_multiply(0.55),
            1.0,
        );
    }
    if let Some(at) = view.project_point(met.at) {
        view.painter().circle_filled(view.on_screen(at), 2.0, color);
    }
}

/// The corners of the box around a piece, which leave the piece to be seen.
fn show_box(view: &View, piece: &ScatterPiece, color: Color32) {
    let Some((low, high)) = piece.bounds else {
        return show_piece(view, piece.transform.position, piece.transform.scale.x, color);
    };
    let middle = (low + high) / 2.0;
    let place = piece.transform.matrix();
    let on = |p: Vec3| Some(view.on_screen(view.project_point(place.transform_point3(p))?));
    let ways = [1.0, -1.0];
    let corners = ways.into_iter().flat_map(|x| ways.map(|y| (x, y)));
    let corners = corners.flat_map(|(x, y)| ways.map(|z| middle + vec3(x, y, z) * (high - low) / 2.0));
    for corner in corners {
        for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
            let arm = corner + (middle - corner) * axis * 0.4;
            if let (Some(a), Some(b)) = (on(corner), on(arm)) {
                for (color, wide) in [(Color32::from_black_alpha(90), 3.2), (color, 1.6)] {
                    view.painter().line_segment([a, b], Line::new(wide, color));
                }
            }
        }
    }
}

/// A small ring where a piece stands.
fn show_piece(view: &View, at: Vec3, scale: f32, color: Color32) {
    circle(view, &|_| Some(at.y), at, 0.6 * scale.abs().max(0.2), color, 2.0);
    if let Some(at) = view.project_point(at) {
        let at = view.on_screen(at);
        view.painter()
            .circle(at, 3.0, color, Line::new(1.0, Color32::from_black_alpha(90)));
    }
}
