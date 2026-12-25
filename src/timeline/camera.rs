//! The camera of a timeline: laid over the game's own for a frame, as a
//! [shake](crate::camera::CameraShake) is.

use std::sync::Arc;

use glam::Vec2;
use ponko_ecs::{Component, Entity};
use serde::{Deserialize, Serialize};

use super::{Shot, Timeline, TrackKind};
use crate::ctx::Ctx;

/// A place a [timeline](crate::timeline) can put the camera at: it stands
/// where this entity is, and in 3D looks where that looks, along its -Z.
///
/// ```
/// use ponko::hierarchy::EntityName;
/// use ponko::prelude::*;
/// use ponko::timeline::CameraShot;
///
/// # fn f(ctx: &mut Ctx) {
/// ctx.world.spawn((EntityName::new("Close-up"), d2::Transform::at(vec2(320.0, 90.0)), CameraShot::zoomed(3.0)));
/// # }
/// ```
///
/// It does nothing by itself: a [`Shot`] of a timeline names the entity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Component, Serialize, Deserialize)]
#[serde(default)]
pub struct CameraShot {
    /// In 3D: how much it sees from top to bottom, in radians. Without one
    /// as much as the game's camera does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fov: Option<f32>,
    /// In 2D: how large it shows the world. Without one as the game's camera
    /// does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zoom: Option<f32>,
}

impl CameraShot {
    /// One that sees `fov` radians from top to bottom, in 3D.
    #[must_use]
    pub fn wide(fov: f32) -> Self {
        Self {
            fov: Some(fov),
            zoom: None,
        }
    }

    /// One that shows the 2D world `zoom` times as large.
    #[must_use]
    pub fn zoomed(zoom: f32) -> Self {
        Self {
            fov: None,
            zoom: Some(zoom),
        }
    }
}

/// The track of shots that has the camera now.
#[derive(Debug)]
pub(crate) struct ShotNow {
    pub timeline: Arc<Timeline>,
    pub track: usize,
    /// Who the camera stands at in each shot; `None` is the game's camera.
    pub cameras: Arc<[Option<Entity>]>,
    /// Where in the timeline the last tick left it, and how far that tick
    /// went: a frame is drawn on the way.
    pub time: f64,
    pub step: f64,
    /// It goes with the frames, not with the ticks.
    pub real: bool,
}

/// Where a camera is and how much it sees.
#[derive(Debug, Clone, Copy, PartialEq)]
struct View {
    /// The middle of the picture.
    center: Vec2,
    zoom: f32,
    #[cfg(feature = "3d")]
    position: glam::Vec3,
    #[cfg(feature = "3d")]
    rotation: glam::Quat,
    #[cfg(feature = "3d")]
    fov: f32,
}

impl View {
    fn of(ctx: &Ctx) -> Self {
        Self {
            center: ctx.camera.center(),
            zoom: ctx.camera.zoom,
            #[cfg(feature = "3d")]
            position: ctx.scene3d.camera.position,
            #[cfg(feature = "3d")]
            rotation: ctx.scene3d.camera.rotation,
            #[cfg(feature = "3d")]
            fov: ctx.scene3d.camera.fov_y,
        }
    }

    fn put(&self, ctx: &mut Ctx) {
        ctx.camera.zoom = self.zoom;
        ctx.camera.look_at(self.center);
        #[cfg(feature = "3d")]
        {
            let camera = &mut ctx.scene3d.camera;
            (camera.position, camera.rotation, camera.fov_y) = (self.position, self.rotation, self.fov);
        }
    }

    /// `k` of the way to `to`.
    fn towards(self, to: Self, k: f32) -> Self {
        // By as much of what is seen each moment, not by as many steps of
        // the number.
        let zoom = self.zoom * (to.zoom / self.zoom.max(1e-6)).max(1e-6).powf(k);
        Self {
            center: self.center.lerp(to.center, k),
            zoom,
            #[cfg(feature = "3d")]
            position: self.position.lerp(to.position, k),
            #[cfg(feature = "3d")]
            rotation: self.rotation.slerp(to.rotation, k).normalize(),
            #[cfg(feature = "3d")]
            fov: self.fov + (to.fov - self.fov) * k,
        }
    }

    /// This one, moved to `from` if that is there.
    fn at(mut self, ctx: &Ctx, from: Entity) -> Self {
        let shot = ctx.world.get::<CameraShot>(from).copied().unwrap_or_default();
        #[cfg(feature = "3d")]
        if let Some(at) = ctx.world.get::<crate::d3::Transform>(from) {
            (self.position, self.rotation) = (at.position, at.rotation);
            self.fov = shot.fov.unwrap_or(self.fov).clamp(0.01, 3.1);
            return self;
        }
        if let Some(at) = ctx.world.get::<crate::d2::Transform>(from) {
            self.center = at.position;
            self.zoom = shot.zoom.unwrap_or(self.zoom).max(1e-4);
        }
        self
    }
}

/// The game's own cameras, and where a timeline moved them to.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Laid {
    own: View,
    /// The corner of the 2D camera, which stays if the window changes.
    corner: (Vec2, Vec2),
    now: View,
}

/// Puts the cameras where the timeline that plays wants them.
pub(crate) fn lay_over(ctx: &mut Ctx) {
    let Some(shot) = &ctx.shot else { return };
    let TrackKind::Shots(shots) = &shot.timeline.tracks[shot.track].kind else {
        return;
    };
    let behind = if shot.real || !ctx.draws_between_ticks() {
        0.0
    } else {
        1.0 - f64::from(ctx.time.fixed_alpha())
    };
    let time = shot.timeline.place(shot.time - shot.step * behind);
    let (own, corner) = (View::of(ctx), ctx.camera.position);
    let now = view(ctx, shots, &shot.cameras, own, time);
    if now == own {
        return;
    }
    now.put(ctx);
    ctx.laid = Some(Laid {
        own,
        corner: (corner, ctx.camera.position),
        now: View::of(ctx),
    });
    // What the rigs left out of the picture stood in the way of theirs.
    #[cfg(feature = "3d")]
    {
        ctx.scene3d.around_camera.clear();
        ctx.gfx.files3d.scatters.sight = None;
    }
}

/// What `shots` show at `time`, over the game's `own` view.
fn view(ctx: &Ctx, shots: &[Shot], cameras: &[Option<Entity>], own: View, time: f32) -> View {
    let begun = shots.partition_point(|shot| shot.at <= time);
    // Where a blend begins is where the one before it is by now: back to
    // the last cut.
    let cut = |i: &usize| time >= shots[*i].at + shots[*i].blend;
    let first = (0..begun).rev().find(cut).unwrap_or(0);
    let mut now = own;
    for (shot, camera) in shots[first..begun].iter().zip(&cameras[first..]) {
        let there = camera.map_or(own, |camera| own.at(ctx, camera));
        let k = if shot.blend > 0.0 {
            ((time - shot.at) / shot.blend).clamp(0.0, 1.0)
        } else {
            1.0
        };
        now = if k >= 1.0 {
            there
        } else {
            now.towards(there, shot.ease.at(k))
        };
    }
    now
}

/// Gives the game its cameras back before a new frame, unless somebody has
/// placed them since.
pub(crate) fn take_off(ctx: &mut Ctx) {
    let Some(laid) = ctx.laid.take() else { return };
    let now = View::of(ctx);
    if ctx.camera.position == laid.corner.1 && now.zoom == laid.now.zoom {
        (ctx.camera.position, ctx.camera.zoom) = (laid.corner.0, laid.own.zoom);
    }
    #[cfg(feature = "3d")]
    {
        let camera = &mut ctx.scene3d.camera;
        if camera.position == laid.now.position {
            camera.position = laid.own.position;
        }
        if camera.rotation == laid.now.rotation {
            camera.rotation = laid.own.rotation;
        }
        if camera.fov_y == laid.now.fov {
            camera.fov_y = laid.own.fov;
        }
    }
}
