//! How a level is looked at: flat from the front, or through a camera in
//! 3D. The cameras are the editor's; the level's own are not touched.

use ponko::d3;
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

/// 2D or 3D.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Flat,
    Solid,
}

/// Where a view looks from.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Camera {
    pub kind: Kind,
    /// 2D: the world point in the middle of the view.
    pub center: Vec2,
    /// 2D: points per world unit.
    pub zoom: f32,
    /// 3D.
    pub position: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    /// 3D: how far in front the point is that the camera turns around.
    pub distance: f32,
    /// 3D: how fast it flies, beside its usual speed.
    pub speed: f32,
    /// 3D: far things look as large as near ones.
    pub parallel: bool,
}

impl Default for Camera {
    fn default() -> Self {
        let mut camera = Self {
            kind: Kind::Flat,
            center: Vec2::ZERO,
            zoom: 1.0,
            position: Vec3::ZERO,
            yaw: 0.6,
            pitch: -0.42,
            distance: 8.0,
            speed: 1.0,
            parallel: false,
        };
        camera.look_at(Vec3::ZERO);
        camera
    }
}

impl Camera {
    pub fn rotation(&self) -> Quat {
        Quat::from_rotation_y(self.yaw) * Quat::from_rotation_x(self.pitch)
    }

    pub fn forward(&self) -> Vec3 {
        self.rotation() * Vec3::NEG_Z
    }

    /// The point the 3D camera turns around.
    pub fn pivot(&self) -> Vec3 {
        self.position + self.forward() * self.distance
    }

    /// Where the 3D world is seen from. Without perspective that is from
    /// very far away, through a lens as long.
    pub fn eye(&self) -> Vec3 {
        if self.parallel {
            self.pivot() - self.forward() * self.distance * FAR
        } else {
            self.position
        }
    }

    /// Moves the 3D camera so that `point` is its pivot.
    pub fn look_at(&mut self, point: Vec3) {
        self.position = point - self.forward() * self.distance;
    }

    /// Turns around the pivot, by points of mouse travel.
    pub fn orbit(&mut self, by: Vec2) {
        let pivot = self.pivot();
        self.turn(by);
        self.look_at(pivot);
    }

    /// Turns the head, by points of mouse travel.
    pub fn turn(&mut self, by: Vec2) {
        const SPEED: f32 = 0.0055;
        self.yaw -= by.x * SPEED;
        self.pitch = (self.pitch - by.y * SPEED).clamp(-1.55, 1.55);
    }

    /// Slides sideways so that what is under the pointer follows it.
    pub fn pan(&mut self, by: Vec2, view_height: f32) {
        match self.kind {
            Kind::Flat => self.center -= by / self.zoom,
            Kind::Solid => {
                let unit = 2.0 * self.distance * (d3_fov() * 0.5).tan() / view_height.max(1.0);
                let rotation = self.rotation();
                self.position += rotation * vec3(-by.x * unit, by.y * unit, 0.0);
            }
        }
    }

    /// Goes closer (`factor` above 1) or further, keeping what is at `at`
    /// (points from the middle of the view) in place in 2D.
    pub fn zoom_by(&mut self, factor: f32, at: Vec2) {
        match self.kind {
            Kind::Flat => {
                let under = self.center + at / self.zoom;
                self.zoom = (self.zoom * factor).clamp(0.02, 64.0);
                self.center = under - at / self.zoom;
            }
            Kind::Solid => {
                let pivot = self.pivot();
                self.distance = (self.distance / factor).clamp(0.05, 20_000.0);
                self.look_at(pivot);
            }
        }
    }

    /// Flies by `step` (right, up, forward).
    pub fn fly(&mut self, step: Vec3) {
        self.position += self.rotation() * vec3(step.x, step.y, -step.z);
    }

    /// 2D: the point of the view (from its corner) of a world point.
    pub fn to_view(self, world: Vec2, view: Vec2) -> Vec2 {
        (world - self.center) * self.zoom + view / 2.0
    }

    /// 2D: the world point at a point of the view.
    pub fn to_world(self, point: Vec2, view: Vec2) -> Vec2 {
        (point - view / 2.0) / self.zoom + self.center
    }

    /// 2D: shows the rectangle between two corners.
    pub fn frame_flat(&mut self, min: Vec2, max: Vec2, view: Vec2) {
        let size = (max - min).max(Vec2::splat(1.0));
        // Buttons float over the top of the view, in two rows if it is narrow.
        let (top, side) = (if view.x < 700.0 { 110.0 } else { 76.0 }, 36.0);
        let room = (view - vec2(side * 2.0, top + side)).max(Vec2::splat(40.0));
        self.zoom = (room / size).min_element().clamp(0.02, 8.0);
        self.center = (min + max) / 2.0 - vec2(0.0, (top - side) / 2.0 / self.zoom);
    }

    /// 2D: shows the rectangle between two corners, or if that is much longer
    /// than the view, its left or lower end, where most levels begin.
    /// `window` is the size of the game's: no less of the world is seen.
    pub fn frame_start(&mut self, min: Vec2, max: Vec2, view: Vec2, window: Vec2) {
        let size = (max - min).max(Vec2::splat(1.0));
        let shape = size / view.max(Vec2::ONE);
        let (long, short) = (shape.max_element(), shape.min_element());
        let (mut from, mut to) = (min, max);
        if long > short * 1.5 {
            // As much of it as fills the view from side to side.
            let part = (view * short).max(window).min(size);
            if shape.x > shape.y {
                to.x = min.x + part.x;
            } else {
                from.y = max.y - part.y;
            }
        }
        self.frame_flat(from, to, view);
    }

    /// 2D: shows the game's window as large as in the game, or smaller if
    /// there is no room for that.
    pub fn frame_window(&mut self, window: Vec2, view: Vec2) {
        self.frame_flat(Vec2::ZERO, window, view);
        self.zoom = self.zoom.min(1.0);
    }

    /// 3D: shows the sphere.
    pub fn frame_solid(&mut self, center: Vec3, radius: f32) {
        self.distance = (radius.max(0.25) / (d3_fov() * 0.5).sin() * 1.15).max(0.5);
        self.look_at(center);
    }

    /// Shows the box between two corners; in 2D its depth doesn't count.
    pub fn frame(&mut self, min: Vec3, max: Vec3, view: Vec2) {
        match self.kind {
            Kind::Flat => self.frame_flat(min.truncate(), max.truncate(), view),
            Kind::Solid => self.frame_solid((min + max) / 2.0, (max - min).length() / 2.0),
        }
    }

    /// Whether some of the box between two corners can be seen, unless
    /// something stands before it.
    pub fn sees(&self, min: Vec3, max: Vec3, view: Vec2) -> bool {
        match self.kind {
            Kind::Flat => {
                let half = view / 2.0 / self.zoom;
                let (low, high) = (self.center - half, self.center + half);
                min.x < high.x && max.x > low.x && min.y < high.y && max.y > low.y
            }
            Kind::Solid => {
                let to = self.rotation().inverse() * ((min + max) / 2.0 - self.position);
                let reach = (max - min).length() / 2.0;
                let deep = -to.z;
                let depth = if self.parallel { self.distance } else { deep.max(0.0) };
                let half = depth * (d3_fov() * 0.5).tan();
                let wide = half * view.x / view.y.max(1.0);
                (deep > 0.0 || self.parallel) && to.x.abs() < wide + reach * 0.5 && to.y.abs() < half + reach * 0.5
            }
        }
    }

    /// Gives the engine's cameras this one's place.
    pub fn apply(&self, ctx: &mut Ctx) {
        let view = ctx.window_size();
        ctx.camera.zoom = self.zoom;
        ctx.camera.position = self.center - view / 2.0 / self.zoom;
        let camera = &mut ctx.scene3d.camera;
        camera.position = self.eye();
        camera.rotation = self.rotation();
        camera.fov_y = d3_fov();
        camera.near = (self.distance * 0.01).clamp(0.01, 1.0);
        camera.far = (self.distance * 100.0).max(1000.0);
        if self.parallel {
            camera.fov_y = 2.0 * ((d3_fov() * 0.5).tan() / FAR).atan();
            // What is behind the camera's usual place is seen, too.
            camera.near = self.distance * FAR * 0.2;
            camera.far += self.distance * FAR;
        }
    }
}

/// How many times further away the camera without perspective is.
const FAR: f32 = 60.0;

/// The 3D camera's field of view, up and down.
fn d3_fov() -> f32 {
    // The engine's default, which the views keep.
    60f32.to_radians()
}

/// How far from its middle a 3D camera sees at a distance of 1.
pub fn half_view() -> f32 {
    (d3_fov() * 0.5).tan()
}

/// The point of the view of a point in the 3D world; `None` behind the
/// camera.
pub fn project(camera: &d3::Camera, point: Vec3) -> Option<Vec2> {
    let clip = camera.view_proj() * point.extend(1.0);
    if clip.w <= 1e-5 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    let view = camera.viewport();
    Some(vec2((ndc.x + 1.0) * 0.5 * view.x, (1.0 - ndc.y) * 0.5 * view.y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zooming_keeps_the_point_under_the_mouse() {
        let mut camera = Camera::default();
        let view = vec2(800.0, 600.0);
        let mouse = vec2(650.0, 90.0);
        let before = camera.to_world(mouse, view);
        camera.zoom_by(2.5, mouse - view / 2.0);
        assert!((camera.to_world(mouse, view) - before).length() < 1e-3);
        assert!((camera.to_view(before, view) - mouse).length() < 1e-2);
    }

    #[test]
    fn what_is_framed_is_seen_and_what_is_behind_is_not() {
        let view = vec2(800.0, 600.0);
        for kind in [Kind::Flat, Kind::Solid] {
            for parallel in [false, true] {
                let mut camera = Camera {
                    kind,
                    parallel,
                    ..Camera::default()
                };
                let (min, max) = (vec3(300.0, 400.0, 0.0), vec3(310.0, 420.0, 0.0));
                assert!(!camera.sees(min, max, view), "{kind:?} {parallel}");
                camera.frame(min, max, view);
                assert!(camera.sees(min, max, view), "{kind:?} {parallel}");
            }
        }
        let mut camera = Camera {
            kind: Kind::Solid,
            ..Camera::default()
        };
        camera.frame(Vec3::splat(-1.0), Vec3::splat(1.0), view);
        camera.yaw += std::f32::consts::PI;
        assert!(!camera.sees(Vec3::splat(-1.0), Vec3::splat(1.0), view), "it is behind");
    }

    #[test]
    fn a_long_level_starts_at_its_end_and_fills_the_view() {
        let (view, window) = (vec2(900.0, 600.0), vec2(320.0, 180.0));
        let mut camera = Camera::default();
        camera.frame_start(Vec2::ZERO, vec2(2176.0, 320.0), view, window);
        let seen = view / camera.zoom;
        assert!(seen.x < 800.0 && seen.y > 320.0, "{seen}");
        assert!(camera.center.x < 400.0, "the left end: {}", camera.center);
        camera.frame_start(Vec2::ZERO, vec2(300.0, 3000.0), view, window);
        assert!(camera.center.y > 2700.0, "the lower end: {}", camera.center);
        // One that fits is seen whole.
        let (min, max) = (Vec2::ZERO, vec2(640.0, 416.0));
        camera.frame_start(min, max, view, window);
        let corners = [min, max].map(|at| camera.to_view(at, view));
        assert!(corners[0].min_element() >= 0.0 && (view - corners[1]).min_element() >= 0.0);
    }

    #[test]
    fn orbiting_keeps_the_pivot_and_turning_keeps_the_place() {
        let mut camera = Camera::default();
        let pivot = camera.pivot();
        camera.orbit(vec2(120.0, -40.0));
        assert!((camera.pivot() - pivot).length() < 1e-3);
        let place = camera.position;
        camera.turn(vec2(50.0, 10.0));
        assert_eq!(camera.position, place);
    }
}
