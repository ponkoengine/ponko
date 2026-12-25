//! [`Rect`], [`camera_controls`] for the 2D camera ([`d2::Camera`](crate::d2::Camera)),
//! several cameras in one window ([`Viewport`], [`RenderLayers`],
//! [`d2::View`](crate::d2::View) and `d3::View`), and what every camera rig shares: [`CameraShake`] and the smoothing
//! helpers [`smooth_damp`], [`damp`] and [`damp_angle`].
//!
//! ```
//! use ponko::prelude::*;
//!
//! fn follow(ctx: &mut Ctx) {
//!     // Half of the way each 0.1 seconds, at every frame rate.
//!     let hero = vec2(400.0, 300.0);
//!     let dt = ctx.time.dt();
//!     ctx.camera.position = ponko::camera::damp(ctx.camera.position, hero, 7.0, dt);
//! }
//!
//! let game = Game::new("Colony", 1280, 720)
//!     .system(ponko::camera::camera_controls); // or: drag to pan, wheel to zoom
//! ```
//!
//! See [Cameras and viewports](https://ponko.dev/guide/viewports.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
//!
//! The rigs themselves are in the dimension modules: 2D
//! [`d2::FollowCamera`](crate::d2::FollowCamera),
//! [`d2::MapCamera`](crate::d2::MapCamera) and
//! [`d2::PixelPerfect`](crate::d2::PixelPerfect); 3D (feature `3d`)
//! `d3::OrbitCamera`, `d3::MapCamera`, `d3::FirstPersonCamera` and
//! `d3::ThirdPersonCamera`.
//! Each is a plain struct you keep (as a resource, say) and update once a
//! frame; each moves the camera the same way at every frame rate.

#![deny(missing_docs)]

pub(crate) mod area2d;
mod damp;
pub(crate) mod feed;
pub(crate) mod follow2d;
pub(crate) mod map;
#[cfg(feature = "3d")]
pub(crate) mod rigs3d;
pub(crate) mod shake;
pub(crate) mod views;
#[cfg(feature = "3d")]
pub(crate) use ponko_render::camera::views3d;

pub use crate::render::viewport::{RenderLayers, Viewport};
pub use damp::{damp, damp_angle, smooth_damp};
pub use feed::CameraTarget;
pub use ponko_base::rect::Rect;
pub use shake::CameraShake;

/// A ready-made system for looking around big worlds: drag with the right
/// or middle mouse button to pan, scroll to zoom toward the mouse.
///
/// ```no_run
/// use ponko::prelude::*;
///
/// Game::new("Colony", 1280, 720)
///     .system(ponko::camera::camera_controls)
///     .run();
/// ```
pub fn camera_controls(ctx: &mut crate::ctx::Ctx) {
    use crate::input::MouseButton;
    if ctx.input.mouse_down(MouseButton::Right) || ctx.input.mouse_down(MouseButton::Middle) {
        let delta = ctx.input.mouse_delta();
        ctx.camera.position -= delta / ctx.camera.zoom;
    }
    let wheel = ctx.input.mouse_wheel().y;
    if wheel != 0.0 && !ctx.ui.wheel_consumed() {
        let mouse = ctx.input.mouse_pos();
        ctx.camera.zoom_at(mouse, 1.15f32.powf(wheel));
    }
}
