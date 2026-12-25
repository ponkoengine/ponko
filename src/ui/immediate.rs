//! Immediate widgets: a panel, a label, a button, a toggle, a slider and a
//! progress bar drawn the frame they are called, for debug overlays and
//! quick tools. They have the names of the retained widgets they look like. Game UI that stays on screen
//! belongs in the retained tree ([`Ui`](super::Ui)).

use glam::Vec2;

use super::UiImmediate;
use crate::camera::Rect;
use crate::gfx::Graphics;
use crate::input::{Input, MouseButton};
use crate::text::TextParams;

/// The immediate widgets for one call site: from
/// [`ctx.immediate_ui()`](crate::ctx::Ctx::immediate_ui). It borrows the
/// widgets' state ([`ctx.ui.immediate`](UiImmediate)), the graphics service
/// to draw and the input service to read the mouse, so its calls take only
/// what to draw. Drop it (end the statement or the block) before using those
/// services again.
///
/// ```
/// # use ponko::prelude::*;
/// # fn tools(ctx: &mut Ctx) {
/// let panel = Rect::new(10.0, 10.0, 220.0, 120.0);
/// let mut ui = ctx.immediate_ui();
/// ui.panel(panel);
/// let mut at = panel.min + 10.0;
/// at.y += ui.label(at, "Simulation").y + 8.0;
/// if ui.button(Rect::new(at.x, at.y, 100.0, 32.0), "Pause") {
///     ctx.time.pause();
/// }
/// # }
/// ```
pub struct UiImmediateFrame<'a> {
    widgets: &'a mut UiImmediate,
    gfx: &'a mut Graphics,
    input: &'a Input,
}

impl std::fmt::Debug for UiImmediateFrame<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiImmediateFrame")
            .field("widgets", &self.widgets)
            .finish_non_exhaustive()
    }
}

impl UiImmediateFrame<'_> {
    /// A background panel at `rect` (UI units), in the style's panel color.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn sidebar(ctx: &mut Ctx) {
    /// let panel = Rect::new(10.0, 10.0, 220.0, 300.0);
    /// ctx.immediate_ui().panel(panel);
    /// ctx.immediate_ui().label(panel.min + 10.0, "Colony");
    /// # }
    /// ```
    pub fn panel(&mut self, rect: Rect) {
        let (ui, gfx) = (&mut *self.widgets, &mut *self.gfx);
        let rect = ui.px(rect);
        gfx.ui_fill(rect, ui.style.panel, -1.0);
        ui.this_frame.push(rect);
    }

    /// Text at `pos` (UI units) in the style's text size and color and the
    /// immediate font. Returns the space it took, in UI units.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn stats(ctx: &mut Ctx, ants: usize) {
    /// let mut at = vec2(20.0, 20.0);
    /// at.y += ctx.immediate_ui().label(at, "Ants").y;
    /// ctx.immediate_ui().label(at, &ants.to_string());
    /// # }
    /// ```
    pub fn label(&mut self, pos: Vec2, text: &str) -> Vec2 {
        let (ui, gfx) = (&*self.widgets, &mut *self.gfx);
        let (style, scale) = (ui.style, ui.scale);
        let size = style.text_size * scale;
        gfx.draw_text_ex(
            text,
            pos * scale,
            TextParams {
                font: ui.font,
                size,
                color: style.text,
                z: 1.0,
                halo: !ui.on_panel(pos * scale),
                ..Default::default()
            },
        );
        gfx.measure_text_ex(text, ui.font, size) / scale
    }

    /// A button at `rect` (UI units) with `label` centered on it.
    /// Returns `true` on the frame it's clicked (mouse released over it
    /// after being pressed over it), reading the mouse (window pixels) from
    /// the input service.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn controls(ctx: &mut Ctx) {
    /// if ctx.immediate_ui().button(Rect::new(20.0, 20.0, 100.0, 32.0), "Pause") {
    ///     ctx.time.pause();
    /// }
    /// # }
    /// ```
    pub fn button(&mut self, rect: Rect, label: &str) -> bool {
        let (ui, gfx, input) = (&mut *self.widgets, &mut *self.gfx, self.input);
        let (style, scale) = (ui.style, ui.scale);
        let rect = ui.px(rect);
        let (hovered, held, clicked) = ui.pointer_on(input, rect);
        let fill = if held {
            style.button_pressed
        } else if hovered {
            style.button_hovered
        } else {
            style.button
        };
        let border = ui.border_width.max(0.0) * scale;
        if hovered {
            gfx.ui_fill(rect.expand(scale), style.accent, -0.5);
        }
        if border > 0.0 {
            gfx.ui_fill(rect, style.accent, -0.25);
        }
        gfx.ui_fill(rect.expand(-border), fill, 0.0);
        let text_size = style.text_size * scale;
        let size = gfx.measure_text_ex(label, ui.font, text_size);
        let at = (rect.center() - size / 2.0).round();
        gfx.draw_text_ex(
            label,
            at,
            TextParams {
                font: ui.font,
                size: text_size,
                color: style.text,
                z: 1.0,
                halo: false,
                ..Default::default()
            },
        );
        ui.this_frame.push(rect);
        clicked
    }

    /// A checkbox at `rect` (UI units): a box as tall as `rect`, then
    /// `label`. A click flips `on`; returns `true` on that frame. The
    /// retained tree's [`Ui::toggle`](super::Ui::toggle) has the same name.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn debug(ctx: &mut Ctx, show_paths: &mut bool) {
    /// ctx.immediate_ui().toggle(Rect::new(20.0, 60.0, 160.0, 24.0), "Paths", show_paths);
    /// # }
    /// ```
    pub fn toggle(&mut self, rect: Rect, label: &str, on: &mut bool) -> bool {
        let (ui, gfx, input) = (&mut *self.widgets, &mut *self.gfx, self.input);
        let (style, scale) = (ui.style, ui.scale);
        let rect = ui.px(rect);
        let (hovered, _, clicked) = ui.pointer_on(input, rect);
        if clicked {
            *on = !*on;
        }
        // A box as tall as the row, filled with the accent when on.
        let side = rect.size().y;
        let check = Rect::new(rect.min.x, rect.min.y, side, side);
        gfx.ui_fill(check, style.accent, -0.25);
        let inner = check.expand(-2.0 * scale);
        gfx.ui_fill(inner, if hovered { style.button_hovered } else { style.button }, 0.0);
        if *on {
            gfx.ui_fill(inner.expand(-3.0 * scale), style.accent, 0.25);
        }
        let text_size = style.text_size * scale;
        let size = gfx.measure_text_ex(label, ui.font, text_size);
        let at = Vec2::new(check.max.x + style.padding * scale, rect.center().y - size.y / 2.0).round();
        gfx.draw_text_ex(
            label,
            at,
            TextParams {
                font: ui.font,
                size: text_size,
                color: style.text,
                z: 1.0,
                halo: !ui.on_panel(at),
                ..Default::default()
            },
        );
        ui.this_frame.push(rect);
        clicked
    }

    /// A slider at `rect` (UI units) for `value` from 0 to 1: pressing on
    /// it and dragging sets the value under the mouse. Returns `true` on
    /// the frames it changes. The retained tree's
    /// [`Ui::slider`](super::Ui::slider) has the same name.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn debug(ctx: &mut Ctx, volume: &mut f32) {
    /// if ctx.immediate_ui().slider(Rect::new(20.0, 90.0, 160.0, 16.0), volume) {
    ///     println!("volume {volume:.2}");
    /// }
    /// # }
    /// ```
    pub fn slider(&mut self, rect: Rect, value: &mut f32) -> bool {
        let (ui, gfx, input) = (&mut *self.widgets, &mut *self.gfx, self.input);
        let style = ui.style;
        let rect = ui.px(rect);
        let (hovered, _, _) = ui.pointer_on(input, rect);
        let dragging = input.mouse_down(MouseButton::Left) && rect.contains(ui.press_at);
        let before = *value;
        if dragging {
            *value = ((input.mouse_pos().x - rect.min.x) / rect.size().x.max(1.0)).clamp(0.0, 1.0);
        }
        let shown = value.clamp(0.0, 1.0);
        gfx.ui_fill(
            rect,
            if hovered || dragging {
                style.button_hovered
            } else {
                style.button
            },
            0.0,
        );
        let fill = Rect::new(rect.min.x, rect.min.y, rect.size().x * shown, rect.size().y);
        gfx.ui_fill(fill, style.accent, 0.25);
        ui.this_frame.push(rect);
        *value != before
    }

    /// A progress bar at `rect` (UI units) filled to `value`, from 0 to 1.
    /// The retained tree's [`Ui::progress_bar`](super::Ui::progress_bar)
    /// has the same name.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn loading(ctx: &mut Ctx, done: usize, total: usize) {
    /// ctx.immediate_ui().progress_bar(Rect::new(20.0, 120.0, 200.0, 8.0), done as f32 / total as f32);
    /// # }
    /// ```
    pub fn progress_bar(&mut self, rect: Rect, value: f32) {
        let (ui, gfx) = (&mut *self.widgets, &mut *self.gfx);
        let style = ui.style;
        let rect = ui.px(rect);
        gfx.ui_fill(rect, style.button, 0.0);
        let shown = if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 };
        let fill = Rect::new(rect.min.x, rect.min.y, rect.size().x * shown, rect.size().y);
        gfx.ui_fill(fill, style.accent, 0.25);
        ui.this_frame.push(rect);
    }

    /// Whether `point` (window pixels) is on a widget drawn this frame or
    /// the previous one ([`UiImmediate::covers`]).
    #[must_use]
    pub fn covers(&self, point: Vec2) -> bool {
        self.widgets.covers(point)
    }
}

/// # Tool windows
impl crate::ctx::Ctx {
    /// The immediate widgets (panel, label, button, toggle, slider, progress
    /// bar) for debug overlays and
    /// quick tools, drawn the frame they are called. Their look is
    /// [`ctx.ui.immediate`](crate::ui::UiImmediate) (style, font, border);
    /// game UI that stays on screen belongs in the retained tree
    /// ([`ctx.ui`](crate::ui::Ui)).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn controls(ctx: &mut Ctx) {
    /// if ctx.immediate_ui().button(Rect::new(20.0, 20.0, 100.0, 32.0), "Pause") {
    ///     ctx.time.pause();
    /// }
    /// # }
    /// ```
    pub fn immediate_ui(&mut self) -> UiImmediateFrame<'_> {
        UiImmediateFrame {
            widgets: &mut self.ui.immediate,
            gfx: &mut self.gfx,
            input: &self.input,
        }
    }
}

#[cfg(test)]
mod tests {
    #[allow(unused_imports)]
    use crate::input::Input;
    use crate::prelude::*;
    #[allow(unused_imports)]
    use crate::ui::{Ui, UiStyle};

    #[test]
    fn the_pointer_follows_the_mouse_between_systems() {
        fn first(ctx: &mut Ctx) {
            ctx.immediate_ui().panel(Rect::new(100.0, 100.0, 50.0, 50.0));
            assert!(!ctx.ui.wants_pointer(), "the mouse is at (0, 0)");
            ctx.input.set_mouse_pos(vec2(120.0, 120.0));
            assert!(
                !ctx.ui.wants_pointer(),
                "the pointer is the mouse as the system found it"
            );
        }
        fn second(ctx: &mut Ctx) {
            assert!(ctx.ui.wants_pointer(), "the next system sees where the mouse went");
        }
        Game::new("t", 800, 600)
            .sim_system(first)
            .sim_system(second)
            .run_headless(1);
    }

    use crate::ui::UiTheme;

    /// A frame of the mouse at `at` (window pixels), then a click on it.
    fn click(ctx: &mut Ctx, at: Vec2, rect: Rect) -> bool {
        ctx.input.set_mouse_pos(at);
        ctx.input.set_mouse_button(MouseButton::Left, true);
        ctx.immediate_ui().button(rect, "Go");
        ctx.input.end_frame();
        ctx.input.set_mouse_button(MouseButton::Left, false);
        let clicked = ctx.immediate_ui().button(rect, "Go");
        ctx.input.end_frame();
        clicked
    }

    #[test]
    fn the_screens_scale_sizes_the_widgets_like_the_retained_tree() {
        let mut ctx = Ctx::new(1.0 / 60.0, vec2(800.0, 600.0));
        ctx.set_headless(true);
        let one = ctx.immediate_ui().label(vec2(0.0, 0.0), "Simulation");
        ctx.ui.set_scale(2.0);
        assert_eq!(ctx.ui.immediate.scale(), 2.0);
        let two = ctx.immediate_ui().label(vec2(0.0, 0.0), "Simulation");
        // The size is in UI units, so it doesn't depend on the scale.
        assert!((one - two).abs().max_element() < 1.0, "{one} at 1x, {two} at 2x");
        // The panel at (10, 10) in UI units is at (20, 20) in window pixels.
        ctx.immediate_ui().panel(Rect::new(10.0, 10.0, 100.0, 50.0));
        assert!(!ctx.ui.immediate.covers(vec2(15.0, 15.0)));
        assert!(ctx.ui.immediate.covers(vec2(25.0, 25.0)));
        assert!(ctx.ui.immediate.covers(vec2(219.0, 119.0)));
        assert!(!ctx.ui.immediate.covers(vec2(221.0, 121.0)));
    }

    #[test]
    fn the_default_scale_leaves_the_widgets_where_they_were() {
        let mut ctx = Ctx::new(1.0 / 60.0, vec2(800.0, 600.0));
        ctx.set_headless(true);
        assert_eq!(ctx.ui.immediate.scale(), 1.0);
        ctx.immediate_ui().panel(Rect::new(10.0, 10.0, 100.0, 50.0));
        assert!(ctx.ui.immediate.covers(vec2(10.5, 10.5)));
        assert!(!ctx.ui.immediate.covers(vec2(9.5, 9.5)));
        assert!(ctx.ui.immediate.covers(vec2(109.5, 59.5)));
        assert!(!ctx.ui.immediate.covers(vec2(110.5, 60.5)));
        assert_eq!(ctx.ui.immediate.font, Font::DEFAULT);
        assert_eq!(ctx.ui.immediate.border_width, 0.0);
    }

    #[test]
    fn a_button_is_clicked_where_it_is_drawn_at_any_scale() {
        for scale in [1.0, 2.0] {
            let mut ctx = Ctx::new(1.0 / 60.0, vec2(800.0, 600.0));
            ctx.set_headless(true);
            ctx.ui.set_scale(scale);
            let rect = Rect::new(20.0, 20.0, 100.0, 32.0);
            // Its middle, in window pixels.
            let middle = rect.center() * scale;
            assert!(click(&mut ctx, middle, rect), "the middle at {scale}x");
            // The place the button would be at 1x, when it isn't there.
            if scale > 1.0 {
                let mut ctx = Ctx::new(1.0 / 60.0, vec2(800.0, 600.0));
                ctx.set_headless(true);
                ctx.ui.set_scale(scale);
                let outside = vec2(30.0, 30.0);
                assert!(!click(&mut ctx, outside, rect), "unscaled place at {scale}x");
            }
        }
    }

    #[test]
    fn the_theme_font_and_border_reach_the_immediate_widgets() {
        let mut ctx = Ctx::new(1.0 / 60.0, vec2(800.0, 600.0));
        ctx.set_headless(true);
        let mono = ctx
            .gfx
            .text
            .add_font(epaint_default_fonts::HACK_REGULAR)
            .expect("a font");
        let plain = ctx.immediate_ui().label(vec2(0.0, 0.0), "Simulation");
        ctx.ui.set_theme(UiTheme {
            font: mono,
            border_width: 2.0,
            ..Default::default()
        });
        assert_eq!(ctx.ui.immediate.font, mono);
        assert_eq!(ctx.ui.immediate.border_width, 2.0);
        let themed = ctx.immediate_ui().label(vec2(0.0, 0.0), "Simulation");
        assert_eq!(themed, ctx.gfx.measure_text_ex("Simulation", mono, 16.0));
        assert_ne!(plain.x, themed.x, "the monospace font is wider");
        // Back to the default theme: the font and the border follow it.
        ctx.ui.set_theme(UiTheme::default());
        assert_eq!(ctx.ui.immediate.font, Font::DEFAULT);
        assert_eq!(ctx.ui.immediate.border_width, 0.0);
    }

    #[test]
    fn the_toggle_slider_and_progress_bar_answer_the_mouse_like_the_button() {
        let mut ctx = Ctx::new(1.0 / 60.0, vec2(800.0, 600.0));
        ctx.set_headless(true);
        let row = Rect::new(20.0, 20.0, 160.0, 24.0);
        let mut on = false;
        // Pressed and released on it: flipped once.
        ctx.input.set_mouse_pos(vec2(30.0, 30.0));
        ctx.input.set_mouse_button(MouseButton::Left, true);
        assert!(!ctx.immediate_ui().toggle(row, "Paths", &mut on));
        ctx.input.end_frame();
        ctx.input.set_mouse_button(MouseButton::Left, false);
        assert!(ctx.immediate_ui().toggle(row, "Paths", &mut on));
        assert!(on);
        ctx.input.end_frame();
        // A slider follows the mouse while held from a press on it.
        let bar = Rect::new(20.0, 100.0, 200.0, 16.0);
        let mut value = 0.0;
        ctx.input.set_mouse_pos(vec2(70.0, 108.0));
        ctx.input.set_mouse_button(MouseButton::Left, true);
        assert!(ctx.immediate_ui().slider(bar, &mut value));
        assert!((value - 0.25).abs() < 1e-4, "{value}");
        ctx.input.end_frame();
        // Dragged past the end, it stops at 1; still, it reports no change.
        ctx.input.set_mouse_pos(vec2(400.0, 300.0));
        assert!(ctx.immediate_ui().slider(bar, &mut value));
        assert_eq!(value, 1.0);
        assert!(!ctx.immediate_ui().slider(bar, &mut value));
        ctx.input.end_frame();
        ctx.input.set_mouse_button(MouseButton::Left, false);
        ctx.input.end_frame();
        // A press elsewhere doesn't move it.
        ctx.input.set_mouse_pos(vec2(500.0, 500.0));
        ctx.input.set_mouse_button(MouseButton::Left, true);
        assert!(!ctx.immediate_ui().slider(bar, &mut value));
        ctx.input.end_frame();
        ctx.input.set_mouse_pos(vec2(30.0, 108.0));
        assert!(!ctx.immediate_ui().slider(bar, &mut value));
        // The progress bar draws and covers its rectangle.
        let draws = ctx.gfx.ui_list.len();
        ctx.immediate_ui().progress_bar(Rect::new(20.0, 200.0, 200.0, 8.0), 0.5);
        assert_eq!(ctx.gfx.ui_list.len(), draws + 2, "the track and the fill");
        assert!(ctx.ui.immediate.covers(vec2(25.0, 204.0)));
    }

    #[test]
    fn a_font_set_by_hand_stays_through_a_theme_change() {
        let mut ctx = Ctx::new(1.0 / 60.0, vec2(800.0, 600.0));
        let mine = ctx
            .gfx
            .text
            .add_font(epaint_default_fonts::HACK_REGULAR)
            .expect("a font");
        let theirs = ctx
            .gfx
            .text
            .add_font(epaint_default_fonts::HACK_REGULAR)
            .expect("a font");
        ctx.ui.immediate.font = mine;
        ctx.ui.immediate.border_width = 3.0;
        ctx.ui.set_theme(UiTheme {
            font: theirs,
            border_width: 1.0,
            ..Default::default()
        });
        assert_eq!(ctx.ui.immediate.font, mine);
        assert_eq!(ctx.ui.immediate.border_width, 3.0);
        assert_eq!(ctx.ui.theme().font, theirs);
    }
}
