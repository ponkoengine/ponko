//! The 3D view's maths: rays, the move, rotate and scale gizmo with
//! snapping in world or local space, and the fly camera. No egui:
//! `transform_tool.rs` draws and drives it.

use glam::{EulerRot, Quat, Vec2, Vec3};
use ponko::d3::{Camera, Transform};

use crate::document::Id;

/// A ray from `from` along the unit vector `dir`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ray {
    pub from: Vec3,
    pub dir: Vec3,
}

impl Ray {
    pub fn new(from: Vec3, dir: Vec3) -> Self {
        Self {
            from,
            dir: dir.normalize_or(Vec3::NEG_Z),
        }
    }

    /// The camera's ray through window point `screen` (logical pixels).
    pub fn from_screen(camera: &Camera, screen: Vec2) -> Self {
        let (from, dir) = camera.screen_ray(screen);
        Self::new(from, dir)
    }

    pub fn at(&self, t: f32) -> Vec3 {
        self.from + self.dir * t
    }
}

/// How far along `ray` it enters the sphere; `0` when it starts inside,
/// `None` when it misses or the sphere is behind it.
pub fn ray_sphere(ray: &Ray, center: Vec3, radius: f32) -> Option<f32> {
    let to = center - ray.from;
    let along = to.dot(ray.dir);
    let d2 = to.length_squared() - along * along;
    let r2 = radius * radius;
    if d2 > r2 {
        return None;
    }
    let half = (r2 - d2).sqrt();
    let (near, far) = (along - half, along + half);
    if far < 0.0 { None } else { Some(near.max(0.0)) }
}

/// Where `ray` meets the level plane `y = height`; when it points away from
/// it (or along it), the point `fallback` units along the ray.
pub fn ground_point(ray: &Ray, height: f32, fallback: f32) -> Vec3 {
    if ray.dir.y.abs() > 1e-5 {
        let t = (height - ray.from.y) / ray.dir.y;
        if t > 0.0 {
            return ray.at(t);
        }
    }
    ray.at(fallback)
}

/// Window point (logical pixels) of world point `p`; `None` behind the camera.
pub fn world_to_screen(camera: &Camera, p: Vec3) -> Option<Vec2> {
    let clip = camera.view_proj() * glam::Vec4::new(p.x, p.y, p.z, 1.0);
    if clip.w <= 1e-5 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    // In the camera's part of the window (the editor gives it the part its
    // panels leave free).
    let rect = camera.screen_rect();
    let size = rect.size();
    Some(rect.min + Vec2::new((ndc.x + 1.0) * 0.5 * size.x, (1.0 - ndc.y) * 0.5 * size.y))
}

/// World units one window pixel spans at `p`'s depth.
pub fn pixel_size(camera: &Camera, p: Vec3) -> f32 {
    let depth = (p - camera.position).dot(camera.forward()).max(camera.near);
    2.0 * depth * (camera.fov_y * 0.5).tan() / camera.viewport().y.max(1.0)
}

pub use super::gizmo2d::{Mode, Snap, Space, snap};

/// The part of the gizmo being dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handle {
    /// Along (or, rotating, about) axis 0, 1 or 2.
    Axis(usize),
    /// In the plane of the two axes other than this one.
    Plane(usize),
    /// The center: move in the view plane, or scale evenly.
    Center,
}

/// The gizmo's three axes for `rotation` (the primary selection's) in `space`.
pub fn axes(space: Space, rotation: Quat) -> [Vec3; 3] {
    match space {
        Space::World => [Vec3::X, Vec3::Y, Vec3::Z],
        Space::Local => [rotation * Vec3::X, rotation * Vec3::Y, rotation * Vec3::Z],
    }
}

/// How far along the line through `origin` in direction `axis` (a unit
/// vector) its point closest to `ray` is; `None` when they're parallel.
pub fn closest_on_axis(ray: &Ray, origin: Vec3, axis: Vec3) -> Option<f32> {
    let w = origin - ray.from;
    let b = axis.dot(ray.dir);
    let denom = 1.0 - b * b;
    if denom < 1e-6 {
        return None;
    }
    Some((b * w.dot(ray.dir) - w.dot(axis)) / denom)
}

/// Where `ray` meets the plane through `origin` with `normal`.
pub fn on_plane(ray: &Ray, origin: Vec3, normal: Vec3) -> Option<Vec3> {
    let facing = normal.dot(ray.dir);
    if facing.abs() < 1e-6 {
        return None;
    }
    let t = normal.dot(origin - ray.from) / facing;
    (t >= 0.0).then(|| ray.at(t))
}

/// `starts` moved by `delta`. Snapped in world space, the first entity
/// lands on the grid along the moved axes (`moved`, world axis indices)
/// and the others move with it; in local space, the move along each of
/// `axes` is a whole number of steps.
pub fn translate(
    starts: &[(Id, Transform)],
    delta: Vec3,
    space: Space,
    axes: [Vec3; 3],
    moved: [bool; 3],
    snapping: Snap,
) -> Vec<(Id, Transform)> {
    let mut delta = delta;
    if snapping.on
        && let Some((_, first)) = starts.first()
    {
        delta = match space {
            Space::World => {
                let mut to = first.position + delta;
                for i in 0..3 {
                    if moved[i] {
                        to[i] = snap(to[i], snapping.step);
                    }
                }
                to - first.position
            }
            Space::Local => (0..3).map(|i| axes[i] * snap(delta.dot(axes[i]), snapping.step)).sum(),
        };
    }
    starts
        .iter()
        .map(|&(e, t)| {
            (
                e,
                Transform {
                    position: t.position + delta,
                    ..t
                },
            )
        })
        .collect()
}

/// `starts` turned by `angle` radians about `axis` through `pivot`
/// (snapped to whole angle steps).
pub fn rotate(
    starts: &[(Id, Transform)],
    pivot: Vec3,
    axis: Vec3,
    angle: f32,
    snapping: Snap,
) -> Vec<(Id, Transform)> {
    let angle = if snapping.on {
        snap(angle, snapping.angle)
    } else {
        angle
    };
    let q = Quat::from_axis_angle(axis.normalize_or(Vec3::Y), angle);
    starts
        .iter()
        .map(|&(e, t)| {
            (
                e,
                Transform {
                    position: pivot + q * (t.position - pivot),
                    rotation: (q * t.rotation).normalize(),
                    scale: t.scale,
                },
            )
        })
        .collect()
}

/// `starts` with their own scale multiplied by `factors` (per local axis;
/// each snapped to whole steps from 1). Positions stay.
pub fn scale(starts: &[(Id, Transform)], factors: Vec3, snapping: Snap) -> Vec<(Id, Transform)> {
    let factors = if snapping.on {
        factors.map(|f| 1.0 + snap(f - 1.0, snapping.scale))
    } else {
        factors
    };
    let factors = factors.map(|f| if f.abs() < 1e-3 { 1e-3f32.copysign(f) } else { f });
    starts
        .iter()
        .map(|&(e, t)| {
            (
                e,
                Transform {
                    scale: t.scale * factors,
                    ..t
                },
            )
        })
        .collect()
}

/// Where a drag grabbed the gizmo.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Grab {
    /// At this distance along the axis.
    Along(f32),
    /// At this point of the handle's plane.
    Plane(Vec3),
    /// At this direction from the pivot, in the turning plane.
    Turn(Vec3),
}

/// A gizmo drag in progress: the entities and where they started, and
/// where the mouse grabbed which handle.
#[derive(Debug, Clone)]
pub struct Drag {
    pub mode: Mode,
    pub handle: Handle,
    pub space: Space,
    pub pivot: Vec3,
    pub axes: [Vec3; 3],
    /// The view direction at the start, the plane of the center handle.
    view: Vec3,
    grab: Grab,
    pub starts: Vec<(Id, Transform)>,
}

impl Drag {
    /// Starts dragging `handle` of the gizmo at the middle of `starts`
    /// (world transforms, the primary selection first) with the mouse on
    /// `ray`. `None` when the ray can't grab it (along an axis seen end on).
    pub fn begin(
        mode: Mode,
        handle: Handle,
        space: Space,
        starts: Vec<(Id, Transform)>,
        view: Vec3,
        ray: &Ray,
    ) -> Option<Self> {
        let first = starts.first()?.1;
        let pivot = starts.iter().map(|(_, t)| t.position).sum::<Vec3>() / starts.len() as f32;
        let axes = match mode {
            Mode::Scale => axes(Space::Local, first.rotation),
            _ => axes(space, first.rotation),
        };
        let view = view.normalize_or(Vec3::NEG_Z);
        let grab = match (mode, handle) {
            (Mode::Rotate, Handle::Axis(i)) => Grab::Turn(on_plane(ray, pivot, axes[i])? - pivot),
            (Mode::Rotate, _) => Grab::Turn(on_plane(ray, pivot, view)? - pivot),
            (_, Handle::Axis(i)) => Grab::Along(closest_on_axis(ray, pivot, axes[i])?),
            (_, Handle::Plane(n)) => Grab::Plane(on_plane(ray, pivot, axes[n])?),
            (_, Handle::Center) => Grab::Plane(on_plane(ray, pivot, view)?),
        };
        Some(Self {
            mode,
            handle,
            space,
            pivot,
            axes,
            view,
            grab,
            starts,
        })
    }

    /// The entities' transforms with the mouse now on `ray`; `None` when
    /// the ray doesn't reach the handle's line or plane (keep the last).
    pub fn update(&self, ray: &Ray, snapping: Snap) -> Option<Vec<(Id, Transform)>> {
        Some(match (self.mode, self.grab) {
            (Mode::Translate, Grab::Along(s0)) => {
                let Handle::Axis(i) = self.handle else { return None };
                let s = closest_on_axis(ray, self.pivot, self.axes[i])?;
                let mut moved = [false; 3];
                moved[i] = true;
                translate(
                    &self.starts,
                    self.axes[i] * (s - s0),
                    self.space,
                    self.axes,
                    moved,
                    snapping,
                )
            }
            (Mode::Translate, Grab::Plane(p0)) => {
                let (normal, moved) = match self.handle {
                    Handle::Plane(n) => {
                        let mut moved = [true; 3];
                        moved[n] = false;
                        (self.axes[n], moved)
                    }
                    _ => (self.view, [true; 3]),
                };
                let p = on_plane(ray, self.pivot, normal)?;
                translate(&self.starts, p - p0, self.space, self.axes, moved, snapping)
            }
            (Mode::Rotate, Grab::Turn(v0)) => {
                let axis = match self.handle {
                    Handle::Axis(i) => self.axes[i],
                    _ => self.view,
                };
                let v = on_plane(ray, self.pivot, axis)? - self.pivot;
                let angle = axis.dot(v0.cross(v)).atan2(v0.dot(v));
                rotate(&self.starts, self.pivot, axis, angle, snapping)
            }
            (Mode::Scale, Grab::Along(s0)) => {
                let Handle::Axis(i) = self.handle else { return None };
                let s = closest_on_axis(ray, self.pivot, self.axes[i])?;
                let mut factors = Vec3::ONE;
                factors[i] = if s0.abs() < 1e-6 { 1.0 } else { s / s0 };
                scale(&self.starts, factors, snapping)
            }
            (Mode::Scale, Grab::Plane(p0)) => {
                let normal = match self.handle {
                    Handle::Plane(n) => self.axes[n],
                    _ => self.view,
                };
                let p = on_plane(ray, self.pivot, normal)?;
                let (d0, d) = ((p0 - self.pivot).length(), (p - self.pivot).length());
                let f = if d0 < 1e-6 { 1.0 } else { d / d0 };
                let factors = match self.handle {
                    Handle::Plane(n) => {
                        let mut v = Vec3::splat(f);
                        v[n] = 1.0;
                        v
                    }
                    _ => Vec3::splat(f),
                };
                scale(&self.starts, factors, snapping)
            }
            _ => return None,
        })
    }
}

/// The gizmo's size on screen, in pixels from its center to an axis tip.
pub const GIZMO_PIXELS: f32 = 90.0;
/// How close (pixels) the mouse must be to a handle to grab it.
pub const GRAB_PIXELS: f32 = 8.0;
/// Points per rotation ring.
const RING_POINTS: usize = 48;

/// Where the gizmo's parts are on screen.
#[derive(Debug, Clone, Default)]
pub struct Layout {
    pub center: Vec2,
    /// Each axis' tip; `None` when behind the camera.
    pub tips: [Option<Vec2>; 3],
    /// The middle of each plane handle (the plane of the other two axes).
    pub planes: [Option<Vec2>; 3],
    /// Each axis' rotation ring, as points (rotating only).
    pub rings: [Vec<Vec2>; 3],
}

/// Lays the gizmo for `mode` out on screen around `pivot` with `axes`;
/// `None` when the pivot is behind the camera.
pub fn layout(camera: &Camera, mode: Mode, pivot: Vec3, axes: [Vec3; 3]) -> Option<Layout> {
    let center = world_to_screen(camera, pivot)?;
    let length = GIZMO_PIXELS * pixel_size(camera, pivot);
    let mut out = Layout {
        center,
        ..Layout::default()
    };
    for i in 0..3 {
        out.tips[i] = world_to_screen(camera, pivot + axes[i] * length);
        let (a, b) = (axes[(i + 1) % 3], axes[(i + 2) % 3]);
        out.planes[i] = world_to_screen(camera, pivot + (a + b) * length * 0.3);
        if mode == Mode::Rotate {
            out.rings[i] = (0..=RING_POINTS)
                .filter_map(|k| {
                    let t = k as f32 / RING_POINTS as f32 * std::f32::consts::TAU;
                    world_to_screen(camera, pivot + (a * t.cos() + b * t.sin()) * length)
                })
                .collect();
        }
    }
    Some(out)
}

/// Distance from `p` to the segment `a`–`b`.
pub fn to_segment(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let t = if ab.length_squared() < 1e-6 {
        0.0
    } else {
        ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0)
    };
    p.distance(a + ab * t)
}

/// The handle under window point `mouse`, if any: the center first, then
/// the plane handles, then the nearest axis (or ring).
pub fn hit(layout: &Layout, mode: Mode, mouse: Vec2) -> Option<Handle> {
    if mode == Mode::Rotate {
        let mut best: Option<(f32, usize)> = None;
        for (i, ring) in layout.rings.iter().enumerate() {
            for pair in ring.windows(2) {
                let d = to_segment(mouse, pair[0], pair[1]);
                if d <= GRAB_PIXELS && best.is_none_or(|(b, _)| d < b) {
                    best = Some((d, i));
                }
            }
        }
        return best.map(|(_, i)| Handle::Axis(i));
    }
    if mouse.distance(layout.center) <= GRAB_PIXELS {
        return Some(Handle::Center);
    }
    for (n, at) in layout.planes.iter().enumerate() {
        if at.is_some_and(|at| mouse.distance(at) <= GRAB_PIXELS) {
            return Some(Handle::Plane(n));
        }
    }
    let mut best: Option<(f32, usize)> = None;
    for (i, tip) in layout.tips.iter().enumerate() {
        let Some(tip) = *tip else { continue };
        let d = to_segment(mouse, layout.center, tip);
        if d <= GRAB_PIXELS && best.is_none_or(|(b, _)| d < b) {
            best = Some((d, i));
        }
    }
    best.map(|(_, i)| Handle::Axis(i))
}

/// Radians the fly camera turns per pixel the mouse moves.
pub const LOOK_SPEED: f32 = 0.004;

/// Flies `camera`: turns it by `look` (mouse pixels: right turns right,
/// down looks down; it never rolls or turns past straight up or down),
/// then moves it by `step` along its own right, up and forward.
pub fn fly(camera: &mut Camera, look: Vec2, step: Vec3) {
    let (yaw, pitch, _) = camera.rotation.to_euler(EulerRot::YXZ);
    let yaw = yaw - look.x * LOOK_SPEED;
    let limit = 89f32.to_radians();
    let pitch = (pitch - look.y * LOOK_SPEED).clamp(-limit, limit);
    camera.rotation = Quat::from_euler(EulerRot::YXZ, yaw, pitch, 0.0);
    camera.position += camera.rotation * Vec3::new(step.x, step.y, -step.z);
}

/// Moves `camera` back along its view so the sphere (`center`, `radius`)
/// fills about the middle of the view, keeping where it looks.
pub fn focus(camera: &mut Camera, center: Vec3, radius: f32) {
    let radius = radius.max(0.25);
    let distance = radius / (camera.fov_y * 0.5).sin() * 1.2;
    camera.position = center - camera.forward() * distance;
}
