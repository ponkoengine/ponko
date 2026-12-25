//! The state and the look of the immediate widgets.

use glam::Vec2;

use crate::color::Color;
use crate::input::{Input, MouseButton};
use crate::rect::Rect;
use crate::text::Font;

/// Colors and sizes of the immediate widgets:
/// [`ctx.ui.immediate.style`](UiImmediate::style). The screen's [`UiTheme`](super::UiTheme)
/// sets them together with the retained tree ([`Ui::set_theme`](super::Ui::set_theme)), and its
/// [`Ui::set_scale`](super::Ui::set_scale) scales them.
///
/// ```
/// # use ponko::prelude::*;
/// # fn setup(ctx: &mut Ctx) {
/// ctx.ui.immediate.style.accent = Color::hex(0x2e8b57);
/// ctx.ui.immediate.style.text_size = 18.0;
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiStyle {
    /// A panel's background.
    pub panel: Color,
    /// A button's background.
    pub button: Color,
    /// A button's background while the mouse is over it.
    pub button_hovered: Color,
    /// A button's background while held down.
    pub button_pressed: Color,
    /// Used for highlights, such as a button's outline while hovered.
    pub accent: Color,
    /// Text color.
    pub text: Color,
    /// Text size in UI units: pixels at the default [`Ui::set_scale`](super::Ui::set_scale), and
    /// scaled with it.
    pub text_size: f32,
    /// Space between a panel's edge and its contents, in UI units (scaled
    /// like the text size).
    pub padding: f32,
}

impl Default for UiStyle {
    fn default() -> Self {
        Self {
            panel: Color::rgba(0.08, 0.09, 0.12, 0.85),
            button: Color::rgba(0.20, 0.22, 0.28, 1.0),
            button_hovered: Color::rgba(0.27, 0.30, 0.38, 1.0),
            button_pressed: Color::rgba(0.15, 0.16, 0.21, 1.0),
            accent: Color::hex(0xf28c28),
            text: Color::rgba(0.93, 0.93, 0.95, 1.0),
            text_size: 16.0,
            padding: 10.0,
        }
    }
}

/// The state and look of the immediate widgets: `ctx.ui.immediate`. Draw
/// them through `ctx.immediate_ui()`.
///
/// Each call draws one widget this frame, on top of the world, in
/// [`style`](Self::style). Positions and sizes are in UI units, the units of
/// the retained tree's layout: window pixels at the default scale, and
/// multiplied by the screen's [`Ui::set_scale`](super::Ui::set_scale) like
/// the retained tree is, so a debug overlay is as large as the menu next to
/// it. The look follows the screen's [`UiTheme`](super::UiTheme)
/// ([`Ui::set_theme`](super::Ui::set_theme)). Nothing is kept between frames but the
/// rectangles drawn, so [`Ui::wants_pointer`](super::Ui::wants_pointer)
/// knows the mouse is over them.
///
/// ```
/// # use ponko::prelude::*;
/// # fn tools(ctx: &mut Ctx) {
/// let panel = Rect::new(10.0, 10.0, 220.0, 120.0);
/// ctx.immediate_ui().panel(panel);
/// let mut at = panel.min + 10.0;
/// at.y += ctx.immediate_ui().label(at, "Simulation").y + 8.0;
/// if ctx.immediate_ui().button(Rect::new(at.x, at.y, 100.0, 32.0), "Pause") {
///     ctx.time.pause();
/// }
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct UiImmediate {
    /// Colors and sizes of the widgets.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) {
    /// ctx.ui.immediate.style.text_size = 20.0;
    /// # }
    /// ```
    pub style: UiStyle,
    /// The font of labels and buttons. The screen's theme font by default
    /// ([`Ui::set_theme`](super::Ui::set_theme)); setting it here keeps it
    /// through a later theme change.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) {
    /// let font = ctx.gfx.load_font("mono.ttf");
    /// ctx.ui.immediate.font = font;
    /// # }
    /// ```
    pub font: Font,
    /// Thickness of a button's border in UI units, drawn in the accent
    /// color. The screen's theme [`border_width`](super::UiTheme::border_width)
    /// when it sets one; 0 (no border, only the outline of a hovered
    /// button) otherwise.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) {
    /// ctx.ui.immediate.border_width = 2.0;
    /// # }
    /// ```
    pub border_width: f32,
    /// The screen's UI scale ([`Ui::set_scale`](super::Ui::set_scale)).
    #[doc(hidden)]
    pub scale: f32,
    /// Every rectangle drawn this frame and the previous one, in window
    /// pixels, so `covers` can answer before this frame's widgets are drawn.
    #[doc(hidden)]
    pub this_frame: Vec<Rect>,
    last_frame: Vec<Rect>,
    /// Where the left mouse button last went down, for button clicks.
    #[doc(hidden)]
    pub press_at: Vec2,
}

impl Default for UiImmediate {
    fn default() -> Self {
        Self {
            style: UiStyle::default(),
            font: Font::DEFAULT,
            border_width: 0.0,
            scale: 1.0,
            this_frame: Vec::new(),
            last_frame: Vec::new(),
            press_at: Vec2::splat(f32::NAN),
        }
    }
}

impl UiImmediate {
    /// The scale the widgets are drawn at: the screen's
    /// [`Ui::set_scale`](super::Ui::set_scale), 1 by default. Multiply a
    /// size in UI units by it for window pixels.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// assert_eq!(ui.immediate.scale(), 1.0);
    /// ui.set_scale(2.0);
    /// assert_eq!(ui.immediate.scale(), 2.0);
    /// ```
    #[must_use]
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// `rect` (UI units) in window pixels.
    #[doc(hidden)]
    pub fn px(&self, rect: Rect) -> Rect {
        Rect {
            min: rect.min * self.scale,
            max: rect.max * self.scale,
        }
    }

    /// Engine side: a new frame; last frame's rectangles still count.
    #[doc(hidden)]
    pub fn begin_frame(&mut self) {
        std::mem::swap(&mut self.this_frame, &mut self.last_frame);
        self.this_frame.clear();
    }

    /// Whether `point` (window pixels, such as the mouse) is on a widget
    /// drawn this frame or the previous one.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 320, 240).run_headless_with(0, |ctx| {
    ///     let panel = Rect::new(10.0, 10.0, 100.0, 50.0);
    ///     assert!(!ctx.ui.immediate.covers(vec2(20.0, 20.0)));
    ///     ctx.immediate_ui().panel(panel);
    ///     assert!(ctx.ui.immediate.covers(vec2(20.0, 20.0)));
    /// });
    /// ```
    #[must_use]
    pub fn covers(&self, point: Vec2) -> bool {
        self.this_frame
            .iter()
            .chain(&self.last_frame)
            .any(|r| r.contains(point))
    }

    /// Whether `point` (window pixels) is on something filled this frame.
    #[doc(hidden)]
    pub fn on_panel(&self, point: Vec2) -> bool {
        self.this_frame.iter().any(|r| r.contains(point))
    }

    /// The mouse on `rect` (window pixels): hovered, held, clicked.
    #[doc(hidden)]
    pub fn pointer_on(&mut self, input: &Input, rect: Rect) -> (bool, bool, bool) {
        let mouse = input.mouse_pos();
        if input.mouse_pressed(MouseButton::Left) {
            self.press_at = mouse;
        }
        let hovered = rect.contains(mouse);
        let held = hovered && input.mouse_down(MouseButton::Left);
        let clicked = hovered && input.mouse_released(MouseButton::Left) && rect.contains(self.press_at);
        (hovered, held, clicked)
    }
}
