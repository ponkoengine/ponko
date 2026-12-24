//! Measures from one point to another: the gap between two platforms, how
//! high a step is. It catches corners and edges, and leaves nothing in the
//! level.

use eframe::egui::{Color32, CursorIcon, Key, PointerButton, Shape, Stroke};
use ponko::prelude::*;

use super::gizmo::Ray;
use super::{Tool, ToolDef, View, handles, pick};
use crate::fields::number::short;
use crate::icons;

inventory::submit! {
    ToolDef {
        id: "ruler",
        name: "Ruler",
        icon: icons::RULER,
        key: Key::M,
        order: 10,
        basic: false,
        make: || Box::new(Ruler::default()),
    }
}

/// How near a corner and an edge catch, in points.
const CORNER: f32 = 10.0;
const EDGE: f32 = 8.0;

#[derive(Default)]
struct Ruler {
    /// What was measured last, and whether it was in 3D.
    line: Option<(Point, Point, bool)>,
    drags: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Point {
    pub at: Vec3,
    /// On a corner or an edge of something.
    pub caught: bool,
}

/// The point the pointer at `at` means; with `from` the other end is there.
fn point(view: &View, at: Vec2, from: Option<Vec3>) -> Option<Point> {
    let solid = view.is_solid();
    // The command key lets go of everything, as with the other tools.
    let free = view.ui.input(|i| i.modifiers.command);
    let ray = view.ray(at);
    let hit = if solid {
        pick::surface(view.doc, view.stage, &ray, |_| true).map(|(at, _)| at)
    } else {
        None
    };
    if !free {
        let caught = pick::corner(view, at, CORNER, |_| true).filter(|at| !is_behind(view, *at, hit));
        let caught = caught.or_else(|| pick::edge(view, at, EDGE, from, |edge| !is_behind(view, edge, hit)));
        if let Some(at) = caught {
            return Some(Point { at, caught: true });
        }
    }
    let at = if solid {
        hit.or_else(|| on_ground(&ray, from))?
    } else {
        let at = view.world_2d(at);
        match view.steps().filter(|steps| steps.length > 0.0 && view.options.snap) {
            Some(steps) => (at / steps.length).round() * steps.length,
            None => at,
        }
        .extend(0.0)
    };
    Some(Point { at, caught: false })
}

/// The same for others that draw from point to point.
pub(super) fn catch(view: &View, at: Vec2, from: Option<Vec3>) -> Option<Point> {
    point(view, at, from)
}

/// Whether something else is in front of point `at`, seen under the pointer.
fn is_behind(view: &View, at: Vec3, hit: Option<Vec3>) -> bool {
    let eye = view.camera.eye();
    hit.is_some_and(|hit| at.distance(eye) > hit.distance(eye) * 1.05 + 0.05)
}

/// Where a ray that meets nothing ends: on the ground, or as far away as
/// `from`.
fn on_ground(ray: &Ray, from: Option<Vec3>) -> Option<Vec3> {
    let to_ground = -ray.from.y / ray.dir.y;
    if to_ground.is_finite() && to_ground > 0.0 && to_ground < 1000.0 {
        return Some(ray.at(to_ground));
    }
    from.map(|from| ray.at((from - ray.from).dot(ray.dir).max(0.0)))
}

/// What is written beside a line that goes `way`.
fn text(way: Vec3, solid: bool) -> String {
    let neat = |length: f32| short((f64::from(length) * 100.0).round() / 100.0);
    let (x, y, z) = (neat(way.x.abs()), neat(way.y.abs()), neat(way.z.abs()));
    let length = neat(way.length());
    if solid {
        let up = way.y.atan2(vec2(way.x, way.z).length()).to_degrees();
        return format!("{length} m   X {x}  Y {y}  Z {z}   {}°", angle(up));
    }
    // As a thing that lies along it would be turned, whichever end is first.
    let way = if way.x < 0.0 { -way } else { way };
    format!(
        "{length} px   X {x}  Y {y}   {}°",
        angle(way.y.atan2(way.x).to_degrees())
    )
}

fn angle(degrees: f32) -> String {
    short((f64::from(degrees) * 10.0).round() / 10.0)
}

impl Ruler {
    fn draw(view: &View, from: Point, to: Point) {
        let solid = view.is_solid();
        let seen = |at: Vec3| view.project_point(at).map(|at| view.on_screen(at));
        // Along the axes, one after the other: the height last.
        let turns = [
            from.at,
            vec3(to.at.x, from.at.y, from.at.z),
            vec3(to.at.x, from.at.y, to.at.z),
            to.at,
        ];
        let painter = view.painter();
        for (ends, axis) in turns.windows(2).zip([0, 2, 1]) {
            if ends[0].distance(ends[1]) < 1e-4 || (axis == 2 && !solid) {
                continue;
            }
            if let (Some(a), Some(b)) = (seen(ends[0]), seen(ends[1])) {
                let line = Stroke::new(1.5, view.theme.axes[axis]);
                painter.extend(Shape::dashed_line(&[a, b], line, 5.0, 4.0));
            }
        }
        if let (Some(a), Some(b)) = (seen(from.at), seen(to.at)) {
            // Dark around it: it lies on things of every colour.
            for line in [
                Stroke::new(4.0, Color32::from_black_alpha(140)),
                Stroke::new(2.0, handles::HOT),
            ] {
                painter.line_segment([a, b], line);
            }
        }
        for end in [from, to] {
            mark(view, end);
        }
        if let Some(at) = view.project_point(to.at) {
            handles::readout(view, at, &text(to.at - from.at, solid), None);
        }
    }
}

fn mark(view: &View, point: Point) {
    if point.caught {
        handles::corner(view, point.at);
    } else if let Some(at) = view.project_point(point.at) {
        let line = Stroke::new(1.0, Color32::BLACK);
        view.painter().circle(view.on_screen(at), 3.5, handles::HOT, line);
    }
}

impl Tool for Ruler {
    fn ui(&mut self, view: &mut View) {
        *view.hover = None;
        let solid = view.is_solid();
        if view.response.drag_started_by(PointerButton::Primary)
            && let Some(from) = view.pressed_at().and_then(|at| point(view, at, None))
        {
            self.line = Some((from, from, solid));
            self.drags = true;
        }
        if self.drags
            && let Some((from, to, _)) = &mut self.line
        {
            if let Some(now) = view.pointer().and_then(|at| point(view, at, Some(from.at))) {
                *to = now;
            }
            self.drags = !view.response.drag_stopped() && view.ui.input(|i| i.pointer.primary_down());
        } else if view.response.clicked() {
            self.line = None;
        }
        match self.line.filter(|(.., of)| *of == solid) {
            Some((from, to, _)) => Self::draw(view, from, to),
            // Beside the pointer: on top of the view are the buttons.
            None => {
                if let Some(at) = view.response.hover_pos().map(|at| view.local(at)) {
                    handles::readout(view, at, "Drag to another point to measure", None);
                }
            }
        }
        if !self.drags && view.response.hovered() {
            view.ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            if let Some(at) = view.pointer().and_then(|at| point(view, at, None))
                && at.caught
            {
                mark(view, at);
            }
        }
    }

    fn is_busy(&self) -> bool {
        self.drags
    }

    fn cancel(&mut self, _view: &mut View) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_says_how_long_it_is_and_how_it_lies() {
        assert_eq!(text(vec3(30.0, -40.0, 0.0), false), "50 px   X 30  Y 40   -53.1°");
        assert_eq!(text(vec3(-30.0, 40.0, 0.0), false), "50 px   X 30  Y 40   -53.1°");
        assert_eq!(text(vec3(0.0, 2.0, 2.0), true), "2.83 m   X 0  Y 2  Z 2   45°");
    }
}
