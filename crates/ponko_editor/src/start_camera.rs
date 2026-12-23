//! Where the camera of the game starts, as the level's look says it: shown
//! in the view, taken from it, and looked through.

use eframe::egui::{Align2, Color32, Rect, Stroke, StrokeKind};
use ponko::prelude::*;
use serde_json::{Value, json};

use crate::json::nums;
use crate::mood::LOOK;
use crate::theme::{self, size};
use crate::tools::View;
use crate::view::{self, Camera, Kind};
use crate::{icons, marks};

fn point<const N: usize>(value: &Value) -> Option<[f32; N]> {
    let list = value.as_array().filter(|list| list.len() == N)?;
    let mut out = [0.0; N];
    for (to, from) in out.iter_mut().zip(list) {
        *to = from.as_f64()? as f32;
    }
    Some(out)
}

/// The corners of what a 2D game shows first of its level, in a window of
/// this size.
pub fn frame(look: &Value, window: Vec2) -> (Vec2, Vec2) {
    let camera = &look["camera_2d"];
    let zoom = camera["zoom"].as_f64().map_or(1.0, |z| z as f32).max(0.01);
    let half = window / 2.0 / zoom;
    let center = point(&camera["center"]).map_or(window / 2.0, Vec2::from);
    (center - half, center + half)
}

/// What the look has to say for the game to start with what `view` shows.
pub fn taken(view: &Camera) -> Value {
    let round = |v: Vec3| nums(&v.to_array().map(|x| (x * 100.0).round() / 100.0));
    match view.kind {
        Kind::Flat => json!({ "center": nums(&view.center.round().to_array()) }),
        Kind::Solid => json!({ "position": round(view.position), "look_at": round(view.pivot()) }),
    }
}

/// Puts the editor's camera where the game's starts, if the look says where.
pub fn go_there(view: &mut Camera, look: &Value) {
    match view.kind {
        Kind::Flat => {
            if let Some(center) = point(&look["camera_2d"]["center"]) {
                view.center = Vec2::from(center);
            }
        }
        Kind::Solid => {
            let Some(at) = point(&look["camera"]["position"]).map(Vec3::from) else {
                return;
            };
            view.position = at;
            if let Some(to) = point(&look["camera"]["look_at"]).map(Vec3::from) {
                let way = (to - at).normalize_or(Vec3::NEG_Z);
                view.pitch = way.y.clamp(-1.0, 1.0).asin().clamp(-1.55, 1.55);
                view.yaw = (-way.x).atan2(-way.z);
                view.distance = (to - at).length().max(0.05);
            }
        }
    }
}

/// Shows it in the level.
pub fn draw(view: &View, window: Option<[f32; 2]>) {
    if view.doc.resources().get(LOOK).is_none() {
        return;
    }
    let look = &view.stage.mood().whole;
    if view.is_solid() {
        solid(view, look, window.unwrap_or([16.0, 9.0]));
    } else {
        edges(view, look);
    }
}

/// A camera with the four edges of what it sees.
fn solid(view: &View, look: &Value, window: [f32; 2]) {
    let camera = &look["camera"];
    let Some(at) = point(&camera["position"]).map(Vec3::from) else {
        return;
    };
    let to = point(&camera["look_at"]).map_or(at + Vec3::NEG_Z, Vec3::from);
    let way = (to - at).normalize_or(Vec3::NEG_Z);
    let right = way.cross(Vec3::Y).normalize_or(Vec3::X);
    let up = right.cross(way);
    let angle = camera["view"].as_f64().map_or(60.0, |v| v as f32).clamp(1.0, 170.0);
    // As large as a thing of the level, or smaller if it is close.
    let away = (at - view.camera.eye()).length();
    let far = (away * 0.12).clamp(0.05, 1.2);
    let high = (angle.to_radians() / 2.0).tan() * far;
    let wide = high * window[0] / window[1].max(1.0);
    let color = view.theme.kind_3d;
    let line = Stroke::new(1.5, color);
    let painter = view.painter();
    let place = |p: Vec3| view::project(&view.lens, p).map(|p| view.on_screen(p));
    let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
    let corners = corners.map(|(x, y)| place(at + way * far + right * wide * x + up * high * y));
    // From where it stands there is nothing to see of it.
    let Some(middle) = place(at).filter(|_| away > 0.2) else {
        return;
    };
    for (i, corner) in corners.iter().enumerate() {
        let Some(a) = *corner else { continue };
        painter.line_segment([a, middle], line);
        if let Some(b) = corners[(i + 1) % 4] {
            painter.line_segment([a, b], line);
        }
    }
    let back = view.theme.panel.gamma_multiply(0.85);
    painter.circle(middle, marks::RADIUS, back, Stroke::new(1.5, view.theme.line));
    let font = theme::regular(size::BODY);
    painter.text(middle, Align2::CENTER_CENTER, icons::VIDEO_CAMERA, font, color);
    if view.options.names {
        let under = view.local(middle) + vec2(0.0, marks::RADIUS + 3.0);
        marks::name(view, under, "Camera at start", view.theme.text_dim);
    }
}

/// The frame a 2D camera never shows past.
fn edges(view: &View, look: &Value) {
    let bounds = &look["camera_2d"]["bounds"];
    let (Some(min), Some(max)) = (point(&bounds["min"]), point(&bounds["max"])) else {
        return;
    };
    let corner = |at: [f32; 2]| view.on_screen(view.camera.to_view(Vec2::from(at), view.size()));
    let rect = Rect::from_two_pos(corner(min), corner(max));
    let color: Color32 = view.theme.warn;
    let painter = view.painter();
    let line = Stroke::new(1.5, color.gamma_multiply(0.8));
    painter.rect_stroke(rect, 0.0, line, StrokeKind::Outside);
    if rect.width() > 120.0 {
        let font = theme::regular(size::SMALL);
        let at = rect.left_bottom() + eframe::egui::vec2(0.0, 4.0);
        painter.text(at, Align2::LEFT_TOP, "Edges for the camera", font, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_camera_starts_where_the_view_was() {
        let new = || Camera {
            kind: Kind::Solid,
            ..Camera::default()
        };
        let (mut view, mut other) = (new(), new());
        view.yaw = 2.0;
        view.look_at(vec3(3.0, 1.0, -2.0));
        go_there(&mut other, &json!({ "camera": taken(&view) }));
        assert!((other.position - view.position).length() < 0.02);
        assert!((other.forward() - view.forward()).length() < 0.01);
    }

    #[test]
    fn a_2d_game_starts_at_the_corner_unless_told() {
        let window = vec2(800.0, 600.0);
        assert_eq!(frame(&Value::Null, window), (Vec2::ZERO, window));
        let look = json!({ "camera_2d": { "center": [100, 50], "zoom": 2 } });
        assert_eq!(frame(&look, window), (vec2(-100.0, -100.0), vec2(300.0, 200.0)));
    }
}
