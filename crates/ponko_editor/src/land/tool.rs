//! The tool that shapes the ground in the view.

use eframe::egui::{Color32, CursorIcon, DragValue, Event, Key, Stroke as Line, Ui, vec2 as size2};
use ponko::prelude::*;

use super::brush::{Ramp, Stamp, Stroke};
use super::field::{self, Field, Met, Tile};
use super::form::Press;
use super::new::SIDES;
use super::stand::Standing;
use super::{Land, Mode, Stopped, TERRAIN};
use crate::editor::Editor;
use crate::theme::space;
use crate::tools::{self, Tool, ToolDef, View};
use crate::{icons, overlay, placing, widgets};

inventory::submit! {
    ToolDef {
        id: TERRAIN,
        name: "Shape the Ground",
        icon: icons::MOUNTAINS,
        key: Key::T,
        order: 22,
        basic: false,
        make: || Box::new(Shape::default()),
    }
}

/// How many lines the ring is made of.
const RING: usize = 72;
/// A press takes effect for at least this long, however short it is.
const CLICK: f32 = 0.05;

enum Drag {
    Brush {
        stroke: Box<Stroke>,
        /// Where the pointer was, and what it met there. It stays that as
        /// long as the hand is still: the hill that grows under it would
        /// come towards the eye and take the brush along.
        pointer: Vec2,
        at: Vec3,
    },
    Ramp {
        stroke: Box<Stroke>,
        from: Vec3,
        to: Vec3,
        pointer: Vec2,
        /// Its first point was clicked, not dragged from.
        clicked: bool,
    },
    Stamp {
        stroke: Box<Stroke>,
        at: Vec3,
        pointer: Vec2,
    },
}

#[derive(Default)]
struct Shape {
    drag: Option<Drag>,
    /// What stands on the ground in the stroke's reach.
    stands: Option<Standing>,
    /// How hard a pen presses, 0 to 1.
    pressure: Option<f32>,
}

impl Tool for Shape {
    fn ui(&mut self, view: &mut View) {
        *view.hover = None;
        if view.active && view.is_solid() {
            super::with(|land| self.run(view, land));
        }
    }

    fn is_busy(&self) -> bool {
        self.drag.is_some()
    }

    fn cancel(&mut self, view: &mut View) {
        match self.drag.take() {
            Some(Drag::Brush { stroke, .. } | Drag::Ramp { stroke, .. } | Drag::Stamp { stroke, .. }) => {
                stroke.cancel();
            }
            None => {}
        }
        if let Some(stands) = self.stands.take() {
            stands.cancel(view.doc);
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
        matches!(self.drag, Some(Drag::Ramp { .. } | Drag::Stamp { .. }))
    }

    fn has_bar(&self) -> bool {
        true
    }

    fn bar(&mut self, ui: &mut Ui, editor: &mut Editor) {
        super::with(|land| {
            for (i, (mode, icon, name)) in Mode::ALL.into_iter().enumerate() {
                let hint = format!("{name}   {}", i + 1);
                if widgets::icon_button(ui, icon, land.mode == mode, &hint).clicked() {
                    land.mode = mode;
                }
            }
            overlay::line(ui);
            let amount = |ui: &mut Ui, field: DragValue, wide: f32, hint: &str| {
                ui.add_sized(size2(wide, space::ROW), field).on_hover_text(hint)
            };
            if land.mode == Mode::Ramp {
                let speed = f64::from(land.width) * 0.01;
                let field = DragValue::new(&mut land.width).prefix("Width ").suffix(" m");
                let field = field.speed(speed).range(0.5..=200.0).max_decimals(1);
                amount(
                    ui,
                    field,
                    92.0,
                    "How wide the ramp is   the wheel while it is drawn, or [ and ]",
                );
            } else {
                let brush = &mut land.brush;
                let speed = f64::from(brush.radius) * 0.01;
                let field = DragValue::new(&mut brush.radius).prefix("Size ").suffix(" m");
                let field = field.speed(speed).range(0.5..=500.0).max_decimals(1);
                amount(ui, field, 84.0, "How far the brush reaches from its middle   [ and ]");
                if !matches!(land.mode, Mode::Stamp | Mode::Holes) {
                    let hint = "How fast it works   Shift with [ and ]";
                    percent(ui, &mut brush.strength, "Strength ", 98.0, hint);
                }
            }
            if land.mode == Mode::Stamp {
                let hint = "How high the highest of it gets";
                let field = DragValue::new(&mut land.height).prefix("Height ").suffix(" m");
                let field = field.speed(0.1).range(0.1..=1000.0).max_decimals(1);
                amount(ui, field, 98.0, hint);
                let field = DragValue::new(&mut land.turn).prefix("Turn ").suffix("°");
                let field = field.speed(0.5).max_decimals(0);
                amount(
                    ui,
                    field,
                    74.0,
                    "How far it is turned   the wheel while it is pressed in",
                );
                land.turn = land.turn.rem_euclid(360.0);
            }
            let fades = land.mode != Mode::Stamp || land.press == Press::Picture;
            if fades && land.mode != Mode::Holes {
                let hint = "How much of it fades out to the side";
                percent(ui, &mut land.brush.edge, "Edge ", 78.0, hint);
            }
            if land.mode == Mode::Flatten {
                let hint = "The height it goes to. A right click on the ground takes the one there";
                let mut typed = land.level.unwrap_or(0.0);
                if overlay::word_button(ui, "Height", land.level.is_some())
                    .on_hover_text("On: always the same height. Off: the one where the stroke begins")
                    .clicked()
                {
                    land.level = if land.level.is_some() {
                        None
                    } else {
                        Some(land.over.unwrap_or(0.0))
                    };
                }
                if land.level.is_some() {
                    let field = DragValue::new(&mut typed).suffix(" m").speed(0.05).max_decimals(2);
                    amount(ui, field, 72.0, hint);
                    land.level = Some(typed);
                }
            }
            if !matches!(land.mode, Mode::Paint | Mode::Holes) {
                let hint = "What stands on the ground goes up and down with it";
                if widgets::icon_button(ui, icons::TREE, land.carries, hint).clicked() {
                    land.carries = !land.carries;
                }
            }
            if let Some(stopped) = land.stopped.clone() {
                overlay::line(ui);
                let text = if stopped.top {
                    "Let it go higher"
                } else {
                    "Let it go deeper"
                };
                let hint = "The terrain ends there. This gives it half as much room again; the ground stays as it is";
                if overlay::word_button(ui, text, true).on_hover_text(hint).clicked() {
                    land.stopped = None;
                    if let Some(level) = editor.level_mut() {
                        let _ = super::more_room(&mut level.doc, &stopped.file, stopped.top);
                    }
                }
            }
        });
    }
}

pub fn percent(ui: &mut Ui, value: &mut f32, name: &str, wide: f32, hint: &str) {
    let mut part = *value * 100.0;
    let field = DragValue::new(&mut part).prefix(name).suffix(" %");
    let field = field.speed(0.5).range(0.0..=100.0).max_decimals(0);
    if ui
        .add_sized(size2(wide, space::ROW), field)
        .on_hover_text(hint)
        .changed()
    {
        *value = part / 100.0;
    }
}

fn keys(view: &View, land: &mut Land) {
    view.ui.input(|i| {
        if !view.keys || i.modifiers.command || i.modifiers.alt || i.pointer.secondary_down() {
            return;
        }
        let digits = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
        ];
        for (key, (mode, ..)) in digits.into_iter().zip(Mode::ALL) {
            if i.key_pressed(key) {
                land.mode = mode;
            }
        }
        let less = i.key_pressed(Key::OpenBracket) || i.key_pressed(Key::OpenCurlyBracket);
        let more = i.key_pressed(Key::CloseBracket) || i.key_pressed(Key::CloseCurlyBracket);
        let by = f32::from(u8::from(more)) - f32::from(u8::from(less));
        if by == 0.0 {
            return;
        }
        if i.modifiers.shift {
            land.brush.strength = ((land.brush.strength * 20.0).round() / 20.0 + by * 0.05).clamp(0.05, 1.0);
        } else if land.mode == Mode::Ramp {
            land.width = plain(land.width * 1.15f32.powf(by)).clamp(0.5, 200.0);
        } else {
            land.brush.radius = plain(land.brush.radius * 1.15f32.powf(by)).clamp(0.5, 500.0);
        }
    });
}

/// A length without more than two digits that count: 14, not 13.992.
pub fn plain(v: f32) -> f32 {
    let step = 10f32.powf(v.max(0.01).log10().floor() - 1.0);
    (v / step).round() * step
}

/// How far the wheel went, in notches.
pub fn wheel(ui: &Ui) -> f32 {
    ui.input(|i| {
        let by = |event: &Event| match event {
            Event::MouseWheel { unit, delta, .. } => Some(match unit {
                eframe::egui::MouseWheelUnit::Point => delta.y / 20.0,
                _ => delta.y,
            }),
            _ => None,
        };
        i.events.iter().filter_map(by).sum::<f32>().clamp(-4.0, 4.0)
    })
}

impl Shape {
    fn run(&mut self, view: &mut View, land: &mut Land) {
        keys(view, land);
        self.feel(view.ui);
        land.over = None;
        let tiles = field::tiles(view.doc, view.stage, view.locked);
        if tiles.is_empty() {
            let any = view.doc.ids().iter().any(|&id| super::is_land(view.doc, id));
            let text = if any {
                "The terrain is locked, or its file can't be read"
            } else {
                "There is no ground here yet: the Terrain panel makes one"
            };
            placing::note(view, text, !any);
            return;
        }
        let Some(pointer) = view.pointer() else {
            // The hand left the window, and may have let go out there.
            let down = view.ui.input(|i| i.pointer.primary_down());
            match self.drag.take() {
                Some(Drag::Brush { stroke, .. } | Drag::Stamp { stroke, .. }) if !down => {
                    self.finish(view, land, *stroke);
                }
                still => self.drag = still,
            }
            return;
        };
        view.ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        if let Some(drag) = self.drag.take() {
            self.drag = self.go_on(view, land, drag, pointer);
            view.ui.ctx().request_repaint();
            return;
        }
        if !view.response.contains_pointer() {
            return;
        }
        if beside(view, &tiles, land, pointer) {
            return;
        }
        let Some(met) = field::met(&tiles, &view.ray(pointer)) else {
            return;
        };
        land.over = Some(met.at.y);
        if view.response.secondary_clicked() {
            pick(land, &tiles, &met);
        }
        let Some(field) = Field::around(&tiles, met.tile) else {
            return;
        };
        let (shift, command, pressed) = view.ui.input(|i| {
            let held = i.modifiers;
            (held.shift, held.command, i.pointer.primary_pressed())
        });
        let rough = land.mode == Mode::Rough;
        let mode = if command || rough && shift {
            Mode::Smooth
        } else {
            land.mode
        };
        let back = shift && matches!(mode, Mode::Raise | Mode::Paint | Mode::Stamp | Mode::Holes);
        let bare = field.tiles[0].side == 0;
        if mode == Mode::Paint && bare {
            placing::note(
                view,
                "This ground has no layers to paint yet: add one in the Terrain panel",
                true,
            );
            return;
        }
        if pressed && view.response.is_pointer_button_down_on() {
            land.last = Some(met.tile);
            land.stopped = None;
            let level = land.level.filter(|_| mode == Mode::Flatten).unwrap_or(met.at.y);
            view.doc.seal();
            let carries = land.carries && !matches!(mode, Mode::Paint | Mode::Holes);
            self.stands = carries.then(|| Standing::new(view.doc));
            let mut stroke = Box::new(Stroke::new(field, mode, back, level));
            self.drag = Some(if mode == Mode::Ramp {
                Drag::Ramp {
                    stroke,
                    from: met.at,
                    to: met.at,
                    pointer,
                    clicked: false,
                }
            } else if mode == Mode::Stamp {
                let pointer = Vec2::NAN;
                Drag::Stamp {
                    stroke,
                    at: met.at,
                    pointer,
                }
            } else {
                stroke.go(&self.pressed(land), met.at, CLICK);
                Drag::Brush {
                    stroke,
                    pointer,
                    at: met.at,
                }
            });
            view.ui.ctx().request_repaint();
            return;
        }
        ring(view, &field, land, mode, back, met.at);
    }

    /// Hears how hard a pen presses.
    fn feel(&mut self, ui: &Ui) {
        ui.input(|i| {
            for event in &i.events {
                match event {
                    Event::Touch { force, phase, .. } => {
                        let on = !matches!(phase, eframe::egui::TouchPhase::End | eframe::egui::TouchPhase::Cancel);
                        self.pressure = force.filter(|_| on);
                    }
                    Event::PointerButton { pressed: false, .. } => self.pressure = None,
                    _ => {}
                }
            }
        });
    }

    fn pressed(&self, land: &Land) -> super::Brush {
        let mut brush = land.brush.clone();
        brush.strength *= self.pressure.unwrap_or(1.0).clamp(0.05, 1.0);
        brush
    }

    fn go_on(&mut self, view: &mut View, land: &mut Land, drag: Drag, pointer: Vec2) -> Option<Drag> {
        let (down, pressed, seconds) = view.ui.input(|i| {
            (
                i.pointer.primary_down(),
                i.pointer.primary_pressed(),
                i.unstable_dt.min(0.1),
            )
        });
        match drag {
            Drag::Brush {
                mut stroke,
                pointer: was,
                mut at,
            } => {
                let mut on = true;
                if pointer.distance(was) > 0.01 {
                    let met = field::met(&stroke.field.tiles, &view.ray(pointer));
                    on = met.is_some();
                    at = met.map_or(at, |met| met.at);
                } else if let Some(height) = stroke.field.height(at) {
                    at.y = height;
                }
                if !down {
                    self.finish(view, land, *stroke);
                    return None;
                }
                if on {
                    stroke.go(&self.pressed(land), at, seconds);
                    if let Some(stands) = &mut self.stands {
                        stands.follow(view, &mut stroke, at, land.brush.radius * 1.2);
                    }
                    let height = stroke.field.height(at);
                    land.over = height;
                    ring(view, &stroke.field, land, stroke.mode, stroke.back, at);
                    if let Some(height) = height.filter(|_| !matches!(stroke.mode, Mode::Paint | Mode::Holes)) {
                        tools::readout(view, pointer, &format!("{height:.1} m"), end_of(&stroke));
                    }
                }
                Some(Drag::Brush { stroke, pointer, at })
            }
            Drag::Stamp {
                mut stroke,
                mut at,
                pointer: was,
            } => {
                let by = wheel(view.ui) * 7.5;
                if by != 0.0 {
                    land.turn = (land.turn + by).rem_euclid(360.0);
                }
                let picture = land.picture.as_ref().map(|(_, picture)| picture.clone());
                if land.press == Press::Picture && picture.is_none() {
                    placing::note(view, "Choose a picture of heights in the Terrain panel first", false);
                    return down.then_some(Drag::Stamp {
                        stroke,
                        at,
                        pointer: was,
                    });
                }
                // A new place is on the ground as it was: the stamp is there.
                let moved = was.is_nan() || pointer.distance(was) > 0.01;
                if moved
                    && !was.is_nan()
                    && let Some(met) = field::met(&stroke.field.tiles, &view.ray(pointer))
                {
                    at = met.at.with_y(stroke.height_before(met.at).unwrap_or(met.at.y));
                }
                if moved || by != 0.0 {
                    let stamp = Stamp {
                        press: land.press,
                        picture: picture.as_deref(),
                        at,
                        turn: land.turn,
                        height: land.height,
                    };
                    stroke.stamp(&land.brush, &stamp);
                    if let Some(stands) = &mut self.stands {
                        stands.follow(view, &mut stroke, at, land.brush.radius);
                    }
                }
                if !down {
                    self.finish(view, land, *stroke);
                    return None;
                }
                ring(view, &stroke.field, land, stroke.mode, stroke.back, at);
                let text = format!("{:.1} m, {:.0}°", land.height, land.turn);
                tools::readout(view, pointer, &text, end_of(&stroke));
                Some(Drag::Stamp { stroke, at, pointer })
            }
            Drag::Ramp {
                mut stroke,
                from,
                mut to,
                pointer: was,
                clicked,
            } => {
                let by = wheel(view.ui);
                if by != 0.0 {
                    land.width = (land.width * 1.1f32.powf(by)).clamp(0.5, 200.0);
                }
                if pointer.distance(was) > 0.01
                    && let Some(met) = field::met(&stroke.field.tiles, &view.ray(pointer))
                {
                    // On the ground as it was: the ramp lies there now.
                    to = met.at.with_y(stroke.height_before(met.at).unwrap_or(met.at.y));
                }
                let ramp = Ramp {
                    from,
                    to,
                    width: land.width,
                };
                let far = (to - from).with_y(0.0).length();
                let is_one = far > stroke.field.spacing;
                if is_one {
                    stroke.ramp(&land.brush, &ramp);
                    if let Some(stands) = &mut self.stands {
                        stands.follow(view, &mut stroke, (from + to) / 2.0, far / 2.0 + land.width * 1.4);
                    }
                }
                let ends = if clicked { pressed } else { !down && is_one };
                if ends && is_one {
                    self.finish(view, land, *stroke);
                    return None;
                }
                show_ramp(view, &stroke.field, &ramp);
                if is_one {
                    let rise = to.y - from.y;
                    let text = format!("{far:.1} m, {rise:+.1} m   {:.0}°", rise.atan2(far).to_degrees().abs());
                    tools::readout(view, pointer, &text, end_of(&stroke));
                } else {
                    placing::note(
                        view,
                        "Drag or click to where the ramp ends. The wheel sets how wide it is",
                        true,
                    );
                }
                Some(Drag::Ramp {
                    stroke,
                    from,
                    to,
                    pointer,
                    clicked: clicked || !down,
                })
            }
        }
    }

    fn finish(&mut self, view: &mut View, land: &mut Land, stroke: Stroke) {
        let main = &stroke.field.tiles[0];
        land.stopped = stroke.limit.map(|top| Stopped {
            file: main.file.clone(),
            top,
        });
        let stands = self.stands.take();
        let joins = stands.and_then(|mut stands| stands.end(view.doc, &stroke));
        stroke.end(view.doc, joins);
        view.doc.seal();
    }
}

/// What to say where the terrain can't go on.
fn end_of(stroke: &Stroke) -> Option<&'static str> {
    stroke.limit.map(|top| {
        if top {
            "as high as this terrain goes"
        } else {
            "as deep as this terrain goes"
        }
    })
}

/// A plus at each side of the ground where none goes on: a click makes more
/// there. Whether the pointer is on one.
fn beside(view: &View, tiles: &[Tile], land: &mut Land, pointer: Vec2) -> bool {
    let mut on = false;
    let t = view.theme;
    let pressed = view.ui.input(|i| i.pointer.primary_pressed()) && view.response.is_pointer_button_down_on();
    for tile in tiles {
        for side in SIDES {
            let next = tile.corner + side * tile.size;
            let near = |other: &Tile| (other.corner - next).with_y(0.0).length() < tile.size * 0.5;
            if tiles.iter().any(near) {
                continue;
            }
            let half = tile.size / 2.0;
            let edge = tile.corner + vec3(half, 0.0, half) + side * half * 0.999;
            let by = edge - tile.corner;
            let height = super::store::with(&tile.file, |map| map.closed_height_at(by.x, by.z));
            let Ok(Some(height)) = height else { continue };
            let at = edge.with_y(tile.corner.y + height) + side * tile.size * 0.03;
            let Some(at) = view.project_point(at) else { continue };
            let far = at.distance(pointer);
            let over = far < 13.0;
            // Out of the way until the hand comes near the edge.
            let shown = (1.0 - (far - 40.0) / 160.0).clamp(0.3, 1.0);
            let middle = view.on_screen(at);
            let fill = if over { t.accent } else { t.panel.gamma_multiply(shown) };
            let ink = if over { t.panel } else { t.text.gamma_multiply(shown) };
            view.painter()
                .circle(middle, 11.0, fill, Line::new(1.0, t.line.gamma_multiply(shown)));
            for arm in [size2(5.0, 0.0), size2(0.0, 5.0)] {
                view.painter()
                    .line_segment([middle - arm, middle + arm], Line::new(1.6, ink));
            }
            if over {
                on = true;
                view.ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                tools::readout(view, pointer, "More ground on this side", None);
                if pressed {
                    land.wanted = Some((tile.id, side));
                }
            }
        }
    }
    on
}

/// Takes the height, or the layer, that is under the pointer.
fn pick(land: &mut Land, tiles: &[Tile], met: &Met) {
    if land.mode != Mode::Paint {
        land.level = Some((met.at.y * 100.0).round() / 100.0);
        land.mode = Mode::Flatten;
        return;
    }
    let Some(tile) = tiles.iter().find(|tile| tile.id == met.tile) else {
        return;
    };
    let by = (met.at - tile.corner) / tile.size;
    let most = super::store::with(&tile.file, |map| {
        let last = map.weight_side().checked_sub(1)?;
        let at = |v: f32| ((v * last as f32).round() as usize).min(last);
        let weights = map.weights_at(at(by.x), at(by.z));
        (0..map.layers().len()).max_by_key(|&i| (weights[i], usize::MAX - i))
    });
    if let Ok(Some(layer)) = most {
        land.brush.layer = layer;
    }
}

/// The brush, lying on the ground: how far it reaches, and from where it
/// fades out.
fn ring(view: &View, field: &Field, land: &Land, mode: Mode, back: bool, at: Vec3) {
    let t = view.theme;
    let color = if back { t.warn } else { t.accent };
    if mode == Mode::Ramp {
        circle(view, &|p| field.height(p), at, land.width / 2.0, color, 1.8);
        return;
    }
    circle(view, &|p| field.height(p), at, land.brush.radius, color, 1.8);
    if mode == Mode::Stamp {
        // Which way it is turned.
        let to = Vec2::from_angle(land.turn.to_radians()) * land.brush.radius;
        let on = |part: f32| {
            let there = at + vec3(to.x, 0.0, to.y) * part;
            Some(view.on_screen(view.project_point(there.with_y(field.height(there)?))?))
        };
        if let (Some(a), Some(b)) = (on(0.82), on(1.0)) {
            view.painter().line_segment([a, b], Line::new(3.0, color));
        }
    }
    if matches!(mode, Mode::Holes | Mode::Stamp) {
        return;
    }
    let inner = land.brush.radius * (1.0 - land.brush.edge);
    if inner > land.brush.radius * 0.05 && inner < land.brush.radius * 0.97 {
        circle(view, &|p| field.height(p), at, inner, color.gamma_multiply(0.55), 1.0);
    }
    if let Some(at) = view.project_point(at) {
        view.painter().circle_filled(view.on_screen(at), 2.0, color);
    }
}

/// A ring of `radius` around `at`, as high as `height` says everywhere.
pub fn circle(view: &View, height: &dyn Fn(Vec3) -> Option<f32>, at: Vec3, radius: f32, color: Color32, wide: f32) {
    let point = |i: usize| {
        let turn = Vec2::from_angle(i as f32 / RING as f32 * std::f32::consts::TAU) * radius;
        let there = at + vec3(turn.x, 0.0, turn.y);
        let there = there.with_y(height(there)?);
        Some(view.on_screen(view.project_point(there)?))
    };
    let points: Vec<_> = (0..=RING).map(point).collect();
    let painter = view.painter();
    // Dark under it, to be seen on bright ground too.
    for (color, wide) in [(Color32::from_black_alpha(90), wide + 1.6), (color, wide)] {
        for pair in points.windows(2) {
            if let [Some(a), Some(b)] = pair {
                painter.line_segment([*a, *b], Line::new(wide, color));
            }
        }
    }
}

fn show_ramp(view: &View, field: &Field, ramp: &Ramp) {
    let color = view.theme.accent;
    let along = (ramp.to - ramp.from).with_y(0.0);
    let side = along.normalize_or_zero().cross(Vec3::Y) * ramp.width / 2.0;
    let on = |p: Vec3| Some(view.on_screen(view.project_point(p)?));
    for by in [side, -side] {
        if let (Some(a), Some(b)) = (on(ramp.from + by), on(ramp.to + by)) {
            view.painter().line_segment([a, b], Line::new(1.8, color));
        }
    }
    for end in [ramp.from, ramp.to] {
        circle(
            view,
            &|p| field.height(p),
            end,
            ramp.width / 2.0,
            color.gamma_multiply(0.6),
            1.0,
        );
        if let Some(at) = on(end) {
            view.painter().circle_filled(at, 4.0, color);
        }
    }
}
