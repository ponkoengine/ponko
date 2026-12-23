//! [`Rect`], [`camera_controls`] for the 2D camera ([`d2::Camera`](crate::d2::Camera)),
//! several cameras in one window ([`Viewport`], [`RenderLayers`],
//! [`d2::View`](crate::d2::View) and `d3::View`), and what every camera rig shares: [`CameraShake`] and the smoothing
//! helpers [`smooth_damp`], [`damp`] and [`damp_angle`].
//!
//! See [Cameras and viewports](https://ponko.dev/guide/viewports.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `viewports.md`. Game: none. Tests:
//! `tests/viewports.rs`, `views_render_test.rs`, `views2d_render_test.rs`. Platforms: Linux, macOS
//! and Windows, headless (the workspace tests in the list of checks). Graphics: offscreen render
//! tests, required on Windows (DirectX 12 on the WARP software adapter) and run on Linux and macOS
//! only where a GPU is found. Missing: a reference game that uses it.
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

use glam::Vec2;

mod damp;
pub(crate) mod feed;
pub(crate) mod follow2d;
pub(crate) mod map;
#[cfg(feature = "3d")]
pub(crate) mod rigs3d;
#[cfg(feature = "3d")]
mod screen3d;
mod shake;
pub(crate) mod views;
#[cfg(feature = "3d")]
pub(crate) mod views3d;

pub use damp::{damp, damp_angle, smooth_damp};
pub use feed::CameraTarget;
pub use shake::CameraShake;
pub use views::{RenderLayers, Viewport};

/// An axis-aligned rectangle: `min` is the top-left corner, `max` the
/// bottom-right (y grows downward, like window pixels).
///
/// ```
/// # use ponko::prelude::*;
/// let r = Rect::new(10.0, 20.0, 100.0, 50.0); // x, y, width, height
/// assert_eq!(r.size(), vec2(100.0, 50.0));
/// assert!(r.contains(vec2(50.0, 40.0)));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[repr(C)] // shared with C/C++ (`PonkoRect`)
pub struct Rect {
    /// Top-left corner (smallest x and y).
    pub min: Vec2,
    /// Bottom-right corner (largest x and y).
    pub max: Vec2,
}

impl Rect {
    /// A rectangle from its top-left corner and its size. Use the same
    /// units for all four values, such as logical pixels for a UI element
    /// or world units for a region in the scene.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let button = Rect::new(20.0, 20.0, 120.0, 32.0);
    /// assert_eq!(button.max, vec2(140.0, 52.0));
    /// ```
    #[must_use]
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            min: Vec2::new(x, y),
            max: Vec2::new(x + width, y + height),
        }
    }

    /// Width and height.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// assert_eq!(Rect::new(0.0, 0.0, 4.0, 3.0).size(), vec2(4.0, 3.0));
    /// ```
    #[must_use]
    pub fn size(&self) -> Vec2 {
        self.max - self.min
    }

    /// The middle point.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// assert_eq!(Rect::new(0.0, 0.0, 4.0, 2.0).center(), vec2(2.0, 1.0));
    /// ```
    #[must_use]
    pub fn center(&self) -> Vec2 {
        (self.min + self.max) * 0.5
    }

    /// `true` if `point` is inside (edges included).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &Ctx, button: Rect) {
    /// let hovered = button.contains(ctx.input.mouse_pos());
    /// # }
    /// ```
    #[must_use]
    pub fn contains(&self, point: Vec2) -> bool {
        point.cmpge(self.min).all() && point.cmple(self.max).all()
    }

    /// The same rectangle grown by `by` on every side (shrunk if negative).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let inner = Rect::new(0.0, 0.0, 100.0, 100.0).expand(-8.0);
    /// assert_eq!(inner.min, vec2(8.0, 8.0));
    /// ```
    #[must_use]
    pub fn expand(&self, by: f32) -> Self {
        Self {
            min: self.min - by,
            max: self.max + by,
        }
    }
}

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
