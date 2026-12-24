//! Several cameras in one window: [`Viewport`] (the part of the window a
//! camera draws into), [`RenderLayers`] (what it draws) and the 2D view
//! list's entry, [`d2::View`](crate::d2::View). The 3D one is
//! `d3::View` (feature `3d`).

use glam::Vec2;

use crate::color::Color;

/// One more 2D camera, drawing the world into its part of the window: an
/// entry of [`Ctx::views2d`](crate::ctx::Ctx::views2d). Split screen, a
/// minimap, a picture in picture.
///
/// The main camera ([`Ctx::camera`](crate::ctx::Ctx::camera)) draws first,
/// into its own [`rect`](crate::d2::Camera::rect); then each view, in the
/// list's order, on top. Each draws the world's sprites (this frame's draw
/// calls and [`Sprite`](crate::d2::Sprite)s) through its camera, clipped to
/// its rectangle, and only those on its camera's
/// [`layers`](crate::d2::Camera::layers). Screen-space drawing (text, UI)
/// is drawn once, over the whole window, after every view: a HUD per view
/// goes where its camera's
/// [`screen_rect`](crate::d2::Camera::screen_rect) is.
///
/// Cost: one more pass over the frame's world sprite batches per view (the
/// sprites are uploaded once, tiles for each view that sees them), and a
/// rectangle fill when it clears.
///
/// ```
/// # use ponko::prelude::*;
/// use ponko::camera::Viewport;
/// Game::new("Duel", 800, 400).run_headless_with(1, |ctx| {
///     ctx.camera.rect = Viewport::split(2, 0);
///     let mut second = ctx.camera;
///     second.rect = Viewport::split(2, 1);
///     ctx.views2d.push(d2::View::new(second));
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View2D {
    /// What it shows, where in the window ([`rect`](crate::d2::Camera::rect))
    /// and which [`layers`](crate::d2::Camera::layers). The engine keeps its
    /// size in pixels up to date.
    pub camera: crate::camera2d::Camera2D,
    /// Fills its rectangle with this color before drawing. `None` (the
    /// default) draws over whatever is there: the 3D frame, or the views
    /// before it.
    pub clear: Option<Color>,
}

impl View2D {
    /// A view through `camera`, into the camera's
    /// [`rect`](crate::d2::Camera::rect), not cleared.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let mut map = ctx.camera;
    /// map.rect = ponko::camera::Viewport::new(0.75, 0.0, 0.25, 0.25);
    /// map.zoom = 0.1;
    /// ctx.views2d.push(d2::View::new(map).with_clear(Color::BLACK));
    /// # }
    /// ```
    #[must_use]
    pub fn new(camera: crate::camera2d::Camera2D) -> Self {
        Self { camera, clear: None }
    }

    /// The same view, filling its rectangle with `color` first.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let view = d2::View::new(ctx.camera).with_clear(Color::hex(0x102030));
    /// assert_eq!(view.clear, Some(Color::hex(0x102030)));
    /// # }
    /// ```
    #[must_use]
    pub fn with_clear(mut self, color: Color) -> Self {
        self.clear = Some(color);
        self
    }

    /// The 2D camera that draws the window at `screen` (logical pixels, as
    /// [`mouse_pos`](crate::input::Input::mouse_pos)), for picking: the
    /// last of `views` whose rectangle holds it (they draw on top), else
    /// `main`, also outside every rectangle. Its
    /// [`screen_to_world`](crate::d2::Camera::screen_to_world) takes window
    /// coordinates. [`Ctx::mouse_world`](crate::ctx::Ctx::mouse_world) uses
    /// it for the mouse; the 3D one is `ctx.scene3d.camera_at`.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx) {
    /// if ctx.input.mouse_pressed(MouseButton::Left) {
    ///     let click = ctx.input.mouse_pos();
    ///     let camera = d2::View::camera_at(&ctx.camera, &ctx.views2d, click);
    ///     println!("clicked the world at {}", camera.screen_to_world(click));
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn camera_at<'a>(
        main: &'a crate::camera2d::Camera2D,
        views: &'a [View2D],
        screen: Vec2,
    ) -> &'a crate::camera2d::Camera2D {
        views
            .iter()
            .rev()
            .map(|v| &v.camera)
            .find(|c| c.screen_rect().contains(screen))
            .unwrap_or(main)
    }
}

#[cfg(test)]
mod tests {
    use super::super::Viewport;
    use super::*;

    #[test]
    fn split_screens_tile_the_window_without_gaps() {
        for players in 1..=4 {
            let area: f32 = (0..players)
                .map(|i| {
                    let v = Viewport::split(players, i);
                    v.width * v.height
                })
                .sum();
            let free = if players == 3 { 0.25 } else { 0.0 };
            assert!((area + free - 1.0).abs() < 1e-6, "{players} players cover {area}");
        }
        assert_eq!(Viewport::split(3, 9), Viewport::split(3, 2), "past the last player");
        assert_eq!(Viewport::split(0, 0), Viewport::FULL);
    }

    #[test]
    fn physical_rectangles_stay_inside_the_window_and_are_never_empty() {
        assert_eq!(Viewport::FULL.physical([640, 480]), [0, 0, 640, 480]);
        assert_eq!(Viewport::split(2, 1).physical([641, 480]), [321, 0, 320, 480]);
        assert_eq!(Viewport::new(0.5, 0.5, 2.0, 2.0).physical([100, 100]), [50, 50, 50, 50]);
        assert_eq!(Viewport::new(1.0, 1.0, 0.0, 0.0).physical([100, 100]), [99, 99, 1, 1]);
        assert_eq!(
            Viewport::new(f32::NAN, 0.0, 1.0, 1.0).physical([10, 10]),
            [0, 0, 10, 10]
        );
        assert_eq!(
            Viewport::new(0.5, 0.0, f32::INFINITY, 1.0).physical([10, 10]),
            [5, 0, 5, 10]
        );
        assert!(Viewport::FULL.is_full());
        assert!(!Viewport::split(2, 0).is_full());
    }

    #[test]
    fn neighbouring_viewports_share_no_point() {
        let window = Vec2::new(800.0, 600.0);
        let edge = Vec2::new(400.0, 300.0);
        assert!(!Viewport::split(2, 0).contains(window, edge));
        assert!(Viewport::split(2, 1).contains(window, edge));
    }
}
