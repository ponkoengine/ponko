//! Drawing the widget set: the parts each widget adds to its box (a
//! dropdown's arrow, a radio button's circle, a progress bar's fill, a
//! spinner's dots, ...) and what is drawn over the whole tree (the tooltip,
//! a dragged item and where it would land).

use super::retained::{Drag, Ui, UiId, UiPaint, UiWidget};
use super::theme_file::{State, StateStyle};
use crate::{camera::Rect, color::Color, ctx::Ctx, gfx::TextPart, text::TextParams};
use glam::{Vec2, vec2};

/// How opaque the place is that a dragged node was taken from.
pub(super) const LEFT_BEHIND: f32 = 0.35;

impl Ui {
    /// Whether a key-binding field is listening (for the engine's input).
    pub(crate) fn capturing(&self) -> bool {
        self.widgets.capturing.is_some()
    }

    /// The fill node `id` is drawn with in `state`, the chosen tint
    /// included. `None` for an id not in the tree.
    pub(crate) fn fill_in(&self, id: UiId, state: PaintState) -> Option<Color> {
        let n = self.node(id)?;
        let look = self.styles.look(n.look);
        let checked = look.state(State::Checked).fill;
        if let Some(fill) = checked.filter(|_| !matches!(state, PaintState::Disabled | PaintState::Pressed))
            && self.is_checked(n)
        {
            return Some(fill);
        }
        Some(match state {
            PaintState::Disabled => n.paint.disabled,
            PaintState::Pressed => self.widget_fill(id, n.paint.pressed),
            PaintState::Focused if look.state(State::Focused).fill.is_some() => look.state(State::Focused).fill?,
            PaintState::Hovered | PaintState::Focused => self.widget_fill(id, n.paint.hover),
            PaintState::Idle if self.clear_hud_backdrop(n) => Color::TRANSPARENT,
            PaintState::Idle if self.over_a_menu(n) => n.paint.background.with_alpha(1.0),
            PaintState::Idle => self.widget_fill(id, n.paint.background),
        })
    }

    /// The color of node `id`'s text and marks in `state`: fainter while
    /// disabled. `None` for an id not in the tree.
    pub(crate) fn ink_in(&self, id: UiId, state: PaintState) -> Option<Color> {
        let n = self.node(id)?;
        let ink = n.paint.color;
        if let Some(own) = self.state_change(n, state, |s| s.ink) {
            return Some(own);
        }
        Some(match state {
            PaintState::Disabled => ink.with_alpha(ink.a * DISABLED_INK),
            _ => ink,
        })
    }

    /// What the style of node `n` changes in `state`: what is asked for of its
    /// state, else of being ticked or chosen.
    pub(super) fn state_change<T>(
        &self,
        n: &super::retained::Node,
        state: PaintState,
        of: impl Fn(&StateStyle) -> Option<T>,
    ) -> Option<T> {
        let look = self.styles.look(n.look);
        let own = match state {
            PaintState::Idle => None,
            PaintState::Hovered => of(look.state(State::Hover)),
            PaintState::Focused => of(look.state(State::Focused)),
            PaintState::Pressed => of(look.state(State::Pressed)),
            PaintState::Disabled => of(look.state(State::Disabled)),
        };
        own.or_else(|| of(look.state(State::Checked)).filter(|_| self.is_checked(n)))
    }

    /// The edge node `n` is drawn with: how wide and which colour. The one with
    /// the focus has a ring.
    pub(super) fn edge(&self, n: &super::retained::Node) -> (f32, Color) {
        if self.clear_hud_backdrop(n) {
            return (0.0, Color::TRANSPARENT); // no line round the whole window
        }
        let state = self.paint_state(n.id);
        if self.looks_focused(n.id) || self.is_capturing(n.id) {
            let ring = self.styles.look(n.look).state(State::Focused);
            return (
                ring.width.unwrap_or(n.paint.border_width.max(2.0)),
                ring.line.unwrap_or(n.paint.accent),
            );
        }
        let line = self.state_change(n, state, |s| s.line);
        let width = self.state_change(n, state, |s| s.width).unwrap_or(n.paint.border_width);
        (
            if line.is_some() { width.max(1.0) } else { width },
            line.unwrap_or(n.paint.border),
        )
    }

    /// The picture behind node `n`, in the state it is in.
    pub(super) fn backdrop(&self, n: &super::retained::Node) -> Option<super::UiImage> {
        if self.clear_hud_backdrop(n) {
            return None;
        }
        self.state_change(n, self.paint_state(n.id), |s| s.texture)
            .or(n.paint.texture)
    }

    /// What the picture of node `n` is multiplied by: a color that was meant
    /// for it. The theme's text color is not.
    pub(super) fn picture_tint(&self, n: &super::retained::Node) -> Color {
        match n.own_color || self.styles.look(n.look).ink_tints {
            true => n.paint.color,
            false => Color::WHITE,
        }
    }

    /// Where a slider's knob goes from and how far, in window pixels: its
    /// box without room for the knob at both ends.
    pub(super) fn slider_span(&self, id: UiId) -> (f32, f32) {
        let Some(n) = self.node(id) else { return (0.0, 1.0) };
        let edges = self
            .tree
            .layout(n.layout)
            .map_or((0.0, 0.0), |l| (l.padding.left, l.padding.right));
        let start = n.rect.min.x + (edges.0 + SLIDER_END) * self.scale;
        let end = n.rect.max.x - (edges.1 + SLIDER_END) * self.scale;
        (start, (end - start).max(1.0))
    }

    /// The dragged node, and how far the pointer took it, when it is drawn
    /// there with everything in it: one with a picture or with children. Of
    /// a plain one, such as a row of a list, its text is.
    pub(super) fn dragged_whole(&self) -> Option<(UiId, Vec2)> {
        let (Some(item), Some(Drag::Item(_, start))) = (self.widgets.dragging, self.drag) else {
            return None;
        };
        let n = self.node(item).filter(|_| self.is_where_taken(item))?;
        (n.paint.texture.is_some() || !n.children.is_empty()).then(|| (item, self.pointer - start))
    }

    /// The state node `id` is drawn in now.
    pub(super) fn paint_state(&self, id: UiId) -> PaintState {
        let Some(n) = self.node(id) else {
            return PaintState::Idle;
        };
        let state = if let Some(posed) = self.posed_as(id) {
            return posed;
        } else if !n.enabled {
            PaintState::Disabled
        } else if let Some(landing) = self.landing_state(id) {
            // A panel too: it is a place to be used now.
            return landing;
        } else if self.pressed == Some(id) {
            PaintState::Pressed
        } else if self.hovered == Some(id) {
            PaintState::Hovered
        } else if self.focus == Some(id) {
            PaintState::Focused
        } else {
            return PaintState::Idle;
        };
        if self.shows_state(n, state) {
            state
        } else {
            PaintState::Idle
        }
    }

    /// Whether node `n` looks different in `state`: a control does. A panel,
    /// a label or a picture does when the game gave it a color for the state
    /// (one that is neither the theme's nor the default) or tints its
    /// texture by it.
    fn shows_state(&self, n: &super::retained::Node, state: PaintState) -> bool {
        let look = self.styles.look(n.look);
        let theme = &self.styles.themes[usize::from(self.styles.which(n.look).theme)].tokens;
        let (own, theme, plain, style) = match state {
            PaintState::Idle | PaintState::Disabled => return true,
            PaintState::Pressed => (
                n.paint.pressed,
                theme.pressed,
                UiPaint::default().pressed,
                State::Pressed,
            ),
            PaintState::Hovered => (n.paint.hover, theme.hover, UiPaint::default().hover, State::Hover),
            PaintState::Focused => (n.paint.hover, theme.hover, UiPaint::default().hover, State::Focused),
        };
        is_control(n.widget)
            || n.texture_state_tint
            || (own != theme && own != plain)
            || *look.state(style) != StateStyle::default()
    }

    /// The fill a node is drawn with, given the one its state picked: a
    /// chosen list item or dropdown option is tinted with the accent, a
    /// chosen tab is drawn as if hovered.
    pub(super) fn widget_fill(&self, id: UiId, fill: Color) -> Color {
        let Some(n) = self.node(id) else { return fill };
        let chosen = match n.widget {
            UiWidget::ListItem | UiWidget::MenuItem => self.access_state(id).selected,
            UiWidget::Tab => {
                return if n.value >= 0.5 && n.enabled {
                    n.paint.hover
                } else {
                    fill
                };
            }
            // A picked-up window's title bar.
            UiWidget::WindowBar => self.window_picked_up(id),
            _ => false,
        };
        if !chosen || !n.enabled {
            return fill;
        }
        // The accent over the fill, a third of the way.
        let theme = &self.styles.themes[usize::from(self.styles.which(n.look).theme)].tokens;
        let (a, t) = (theme.accent, 0.35);
        if fill.a < 0.01 {
            Color::rgba(a.r, a.g, a.b, t)
        } else {
            let mix = |f: f32, a: f32| f + (a - f) * t;
            Color::rgba(mix(fill.r, a.r), mix(fill.g, a.g), mix(fill.b, a.b), fill.a)
        }
    }

    /// The corners a node is drawn with, in window pixels: its own, else the
    /// theme's.
    pub(super) fn corners(&self, id: UiId) -> crate::ui::UiCorners {
        let Some(n) = self.node(id) else {
            return crate::ui::UiCorners::default();
        };
        let theme = if round(n.widget) { self.theme.radius } else { 0.0 };
        n.paint.radius.unwrap_or(theme.into()).map(|r| r.max(0.0) * self.scale)
    }
}

/// Whether `widget` has the theme's corners.
pub(super) fn round(widget: UiWidget) -> bool {
    !matches!(
        widget,
        UiWidget::Label | UiWidget::Image | UiWidget::Splitter | UiWidget::Tabs | UiWidget::Split
    )
}

/// The least space a control keeps between its left and right edges and what
/// it draws, as a share of the theme's spacing.
pub(super) const FRAMED_SIDE: f32 = 0.75;

/// Whether `widget` frames its text in a box (a control): its text is
/// centred on its height and kept three quarters of the theme's spacing
/// from its sides.
pub(super) fn framed(widget: UiWidget) -> bool {
    use UiWidget::*;
    matches!(
        widget,
        Button | TextInput | Toggle | Dropdown | Radio | NumberField | KeyBinding | Tab | ListItem | MenuItem
    )
}

impl Ui {
    /// Whether `n` is a cell of a grid: a list with several columns.
    pub(super) fn is_grid_cell(&self, n: &super::retained::Node) -> bool {
        let list = n.extra.as_ref().and_then(|e| self.extra(e.owner?));
        n.widget == UiWidget::ListItem && list.is_some_and(|e| e.list.columns > 1)
    }
}

/// How much of its text's color a disabled control keeps.
const DISABLED_INK: f32 = 0.55;

/// Room for a slider's knob at each end, in UI units.
const SLIDER_END: f32 = 12.0;

/// The side of a toggle's box and a radio button's circle, and the space
/// between it and the text, in UI units.
const MARK: f32 = 20.0;
const MARK_GAP: f32 = 8.0;

/// What a widget takes besides its text when its layout doesn't say, in UI
/// units.
#[derive(Clone, Copy, Default)]
pub(super) struct Natural {
    /// The least size of its box.
    pub least: Vec2,
    /// The width of its box around its text: its own sides and what it
    /// draws beside it.
    pub beside: f32,
    /// Its width doesn't follow its text.
    pub fixed: bool,
}

/// The [`Natural`] size of `widget`, for controls `height` high in a theme
/// with this `spacing`.
pub(super) fn natural_size(widget: UiWidget, [height, spacing]: [f32; 2]) -> Natural {
    let sides = 2.0 * FRAMED_SIDE * spacing;
    let (width, beside) = match widget {
        UiWidget::Button => (0.0, 3.2 * spacing),
        UiWidget::TextInput => (200.0, sides),
        UiWidget::Slider => (180.0, 0.0),
        UiWidget::Toggle | UiWidget::Radio => (0.0, sides + MARK + MARK_GAP),
        UiWidget::Dropdown => (140.0, sides + 16.0),
        UiWidget::NumberField | UiWidget::KeyBinding => (120.0, sides),
        UiWidget::Tab => (0.0, 0.0),
        UiWidget::Progress => {
            return Natural {
                least: vec2(180.0, height * 0.5),
                ..Default::default()
            };
        }
        _ => return Natural::default(),
    };
    Natural {
        least: vec2(width, height),
        beside,
        fixed: widget == UiWidget::TextInput,
    }
}

/// The sides that are plain lengths; the others count as zero.
pub(super) fn lengths(sides: taffy::Rect<taffy::LengthPercentage>) -> taffy::Rect<f32> {
    use taffy::style::ExpandedLengthPercentage::Length;
    sides.map(|side| match side.expand() {
        Length(v) => v,
        _ => 0.0,
    })
}

/// Whether a widget is there to be used, so it shows that the pointer is on
/// it, that it is held and that it has the focus.
pub(super) fn is_control(widget: UiWidget) -> bool {
    use UiWidget::*;
    match widget {
        Button | TextInput | Toggle | Slider | Dropdown | Tab | Radio | NumberField | ListItem | MenuItem
        | Splitter | KeyBinding | WindowBar | ColorArea | ColorSlider => true,
        Panel | Label | Image | Scroll | Tabs | RadioGroup | Progress | Spinner | List | Menu | Split | Window
        | ColorPicker | Table | Chart => false,
    }
}

/// The states a node is drawn in, each with its own fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaintState {
    Idle,
    Hovered,
    Focused,
    Pressed,
    Disabled,
}

/// An outline `width` thick just inside `rect`.
pub(super) fn outline(gfx: &mut crate::gfx::Graphics, rect: Rect, width: f32, color: Color, z: f32) {
    let (min, max, w) = (rect.min, rect.max, width);
    gfx.ui_fill(Rect::new(min.x, min.y, rect.size().x, w), color, z);
    gfx.ui_fill(Rect::new(min.x, max.y - w, rect.size().x, w), color, z);
    gfx.ui_fill(Rect::new(min.x, min.y, w, rect.size().y), color, z);
    gfx.ui_fill(Rect::new(max.x - w, min.y, w, rect.size().y), color, z);
}

impl Ctx {
    /// What node `id`'s widget draws inside its `content` box, under its
    /// text; `text` is narrowed to leave room for it.
    pub(super) fn draw_widget_parts(&mut self, ui: &Ui, id: UiId, content: Rect, text: &mut Rect, ink: Color, z: f32) {
        let Some(n) = ui.node(id) else { return };
        match n.widget {
            UiWidget::Window => return self.draw_window_parts(ui, id, z),
            UiWidget::ColorArea | UiWidget::ColorSlider => return self.draw_color_parts(ui, id, content, z),
            _ => {}
        }
        let scale = ui.scale();
        let faint = |c: Color, share: f32| c.with_alpha(c.a * share);
        let accent = faint(n.paint.accent, if ui.looks_enabled(n) { 1.0 } else { DISABLED_INK });
        let gfx = &mut self.gfx;
        // The box of a toggle and the circle of a radio button, centred on
        // the row.
        let side = content.size().y.min(MARK * scale);
        let mark = Rect::new(content.min.x, content.center().y - side * 0.5, side, side);
        let line = (1.5 * scale).max(1.0);
        match n.widget {
            UiWidget::Dropdown => {
                // A downward arrow at the right end.
                let (w, h) = (10.0 * scale, 6.0 * scale);
                let right = content.max.x;
                let top = content.center().y - h * 0.5;
                for row in 0..3 {
                    let width = w * (3 - row) as f32 / 3.0;
                    gfx.ui_fill(
                        Rect::new(
                            right - w * 0.5 - width * 0.5,
                            top + row as f32 * h / 3.0,
                            width,
                            h / 3.0,
                        ),
                        ink,
                        z + 0.4,
                    );
                }
                text.max.x -= w + 6.0 * scale;
            }
            UiWidget::Toggle => {
                let radius = ui.theme().radius.clamp(0.0, MARK * 0.25) * scale;
                if n.value > 0.5 {
                    gfx.ui_fill_rounded(mark, accent, z + 0.4, radius);
                    // The tick.
                    let on = crate::color::contrast_of(n.paint.accent);
                    let on = faint(on, if ui.looks_enabled(n) { 1.0 } else { DISABLED_INK });
                    let at = |x: f32, y: f32| mark.min + vec2(x, y) * side;
                    let (a, b, c) = (at(0.26, 0.53), at(0.43, 0.70), at(0.75, 0.32));
                    let thick = side * 0.12;
                    gfx.ui_line(a, b, thick, on, z + 0.5);
                    gfx.ui_line(b, c, thick, on, z + 0.5);
                    for end in [a, b, c] {
                        gfx.ui_circle(end, thick * 0.5, on, z + 0.5);
                    }
                } else {
                    gfx.ui_fill_rounded(mark, faint(ink, 0.08), z + 0.4, radius);
                    gfx.ui_ring(mark, faint(ink, 0.5), z + 0.45, radius, line);
                }
                text.min.x += side + MARK_GAP * scale;
            }
            UiWidget::Slider => {
                let (start, length) = ui.slider_span(id);
                let (y, thick) = (content.center().y, 6.0 * scale);
                let at = start + n.value * length;
                let track = |from: f32, to: f32| Rect::new(from, y - thick * 0.5, to - from, thick);
                let end = start + length;
                gfx.ui_fill_rounded(track(start, end), faint(ink, 0.2), z + 0.4, thick * 0.5);
                gfx.ui_fill_rounded(track(start, at.max(start + thick)), accent, z + 0.45, thick * 0.5);
                gfx.ui_circle(
                    vec2(at, y),
                    (8.0 * scale).min(content.size().y * 0.5),
                    ink.with_alpha(1.0),
                    z + 0.5,
                );
            }
            UiWidget::Radio => {
                let on = n.value >= 0.5;
                let color = if on { accent } else { faint(ink, 0.5) };
                gfx.ui_ring(mark, color, z + 0.4, side * 0.5, if on { line * 1.5 } else { line });
                if on {
                    gfx.ui_circle(mark.center(), side * 0.25, accent, z + 0.5);
                }
                text.min.x += side + MARK_GAP * scale;
            }
            UiWidget::Progress => {
                let fill = Rect::new(
                    content.min.x,
                    content.min.y,
                    content.size().x * n.value,
                    content.size().y,
                );
                let radius = ui.corners(id).map(|r| r.min(fill.size().x * 0.5));
                gfx.ui_fill_rounded(fill, accent, z + 0.4, radius);
            }
            UiWidget::Spinner => {
                // Eight dots round a circle; the bright one goes round
                // 1.25 times a second.
                let center = content.center();
                let r = content.size().min_element() * 0.5;
                let dot = r * 0.2;
                let head = (ui.widgets.time * 10.0).rem_euclid(8.0);
                for i in 0..8 {
                    let angle = i as f32 * std::f32::consts::TAU / 8.0 - std::f32::consts::FRAC_PI_2;
                    let at = center + Vec2::new(angle.cos(), angle.sin()) * (r - dot);
                    let behind = (head - i as f32).rem_euclid(8.0) / 8.0;
                    let alpha = 1.0 - behind * 0.8;
                    gfx.ui_circle(
                        at,
                        dot,
                        Color::rgba(accent.r, accent.g, accent.b, accent.a * alpha),
                        z + 0.4,
                    );
                }
            }
            UiWidget::NumberField => {
                // `-` and `+` in the quarters a click steps with; the
                // number between them.
                let quarter = n.rect.size().x * 0.25;
                text.min.x = text.min.x.max(n.rect.min.x + quarter);
                text.max.x = text.max.x.min(n.rect.max.x - quarter);
                let (bar, thick) = ((8.0 * scale).min(quarter * 0.6), (2.0 * scale).max(1.0));
                let y = content.center().y;
                for (x, plus) in [
                    (n.rect.min.x + quarter * 0.5, false),
                    (n.rect.max.x - quarter * 0.5, true),
                ] {
                    gfx.ui_fill(Rect::new(x - bar * 0.5, y - thick * 0.5, bar, thick), ink, z + 0.4);
                    if plus {
                        gfx.ui_fill(Rect::new(x - thick * 0.5, y - bar * 0.5, thick, bar), ink, z + 0.4);
                    }
                }
            }
            UiWidget::Tab if n.value >= 0.5 => {
                let h = 3.0 * scale;
                gfx.ui_fill(
                    Rect::new(n.rect.min.x, n.rect.max.y - h, n.rect.size().x, h),
                    accent,
                    z + 0.4,
                );
            }
            UiWidget::Splitter => {
                // A grip of three dots across the middle.
                let c = n.rect.center();
                let along = if n.rect.size().x < n.rect.size().y {
                    Vec2::new(0.0, 6.0 * scale)
                } else {
                    Vec2::new(6.0 * scale, 0.0)
                };
                for k in [-1.0, 0.0, 1.0] {
                    gfx.ui_circle(c + along * k, 1.5 * scale, accent, z + 0.4);
                }
            }
            UiWidget::Chart => self.draw_chart(ui, id, content, z),
            UiWidget::Button => self.draw_column_header(ui, id, content, text, z),
            _ => {}
        }
    }

    /// What goes over the whole tree at `z`: the item being dragged (and
    /// where it would land), the item carried with the keyboard, the tooltip.
    ///
    /// Their text is laid out once and kept in `kept` while it, its font and
    /// size, and the draw cache's `epoch` (what every node's drawing depends
    /// on) hold; `None`: laid out each time. A tooltip following the
    /// pointer, or an item dragged, places its glyphs again without laying
    /// its text out.
    pub(super) fn draw_widget_overlays(&mut self, ui: &Ui, z: f32, kept: &mut OverlayText, epoch: Option<u64>) {
        let scale = ui.scale();
        let theme = *ui.theme();
        let ring = 2.0 * scale;
        if let Some(item) = ui.widgets.carrying {
            let there = ui.is_where_taken(item);
            if let Some(r) = ui.rect(item).filter(|_| there) {
                outline(&mut self.gfx, r, ring, theme.accent, z);
            }
            if let Some(target) = ui.focus().filter(|&t| (t != item || !there) && ui.is_drop_target(t))
                && let Some(r) = ui.rect(target)
            {
                outline(&mut self.gfx, r, ring, theme.accent, z);
            }
        }
        if let Some(item) = ui.widgets.dragging
            && let Some(target) = ui.drop_target_at(item, ui.pointer)
            && let Some(r) = ui.rect(target)
        {
            outline(&mut self.gfx, r, ring, theme.accent, z);
        }
        if let (Some(item), Some(Drag::Item(_, start))) = (ui.widgets.dragging, ui.drag)
            && let Some(n) = ui.node(item)
            && ui.dragged_whole().is_none()
        {
            let pointer = ui.pointer;
            // The item follows the pointer, a little see-through.
            let offset = pointer - start;
            let ghost = Rect {
                min: n.rect.min + offset,
                max: n.rect.max + offset,
            };
            let mut fill = n.paint.background;
            if fill.a < 0.1 {
                fill = theme.control;
            }
            fill.a *= 0.8;
            self.gfx.ui_fill_rounded(ghost, fill, z + 0.1, ui.corners(item));
            let params = TextParams {
                font: n.paint.font,
                size: n.paint.font_size * scale,
                color: n.paint.color,
                z: z + 0.3,
                italic: false,
                halo: false,
                ..Default::default()
            };
            // Its text in the middle, as on the item.
            let drag = kept.slot(epoch, |k| &mut k.drag);
            let size = drag.lay_out(&mut self.gfx, epoch, &n.text, params);
            self.gfx
                .push_glyphs(&drag.quads, ghost.center() - size * 0.5, params, TextPart::All);
        }
        if let Some((id, rect)) = ui.shown_tooltip()
            && let Some(text) = ui.tooltip(id)
        {
            let mut back = theme.panel;
            back.a = back.a.max(0.95);
            let radius = theme.radius.max(0.0) * scale;
            self.gfx
                .ui_fill_rounded(rect, theme.border.with_alpha(1.0), z + 1.0, radius);
            self.gfx
                .ui_fill_rounded(rect.expand(-scale), back, z + 1.1, (radius - scale).max(0.0));
            let params = TextParams {
                font: theme.font,
                size: theme.text_size * scale,
                color: theme.text,
                z: z + 1.2,
                italic: false,
                halo: false,
                ..Default::default()
            };
            let tooltip = kept.slot(epoch, |k| &mut k.tooltip);
            tooltip.lay_out(&mut self.gfx, epoch, text, params);
            self.gfx.push_glyphs(
                &tooltip.quads,
                rect.min + vec2(theme.spacing, theme.spacing * 0.5) * scale,
                params,
                TextPart::All,
            );
        }
    }
}

/// The text the overlays drew last, laid out ([`Ctx::draw_widget_overlays`]).
#[derive(Default)]
pub(super) struct OverlayText {
    tooltip: KeptText,
    drag: KeptText,
    /// Text laid out with nothing kept, leaving the others as they were.
    scratch: KeptText,
}

impl OverlayText {
    /// Where to lay text out: `which` while drawings are kept in an
    /// `epoch`, else the scratch slot.
    fn slot(&mut self, epoch: Option<u64>, which: impl FnOnce(&mut Self) -> &mut KeptText) -> &mut KeptText {
        if epoch.is_some() {
            which(self)
        } else {
            &mut self.scratch
        }
    }
}

/// One string laid out, and what it was laid out from.
#[derive(Default)]
struct KeptText {
    /// The draw cache's epoch it was laid out in; 0: never.
    epoch: u64,
    text: String,
    font: crate::text::Font,
    size: f32,
    measured: Vec2,
    quads: Vec<crate::gfx::GlyphQuad>,
}

impl KeptText {
    /// `text` laid out in `params`' font and size, in `quads`: kept from
    /// the last time while nothing it depends on changed in `epoch`
    /// (`None`: laid out again). Returns its size, in window pixels.
    fn lay_out(&mut self, gfx: &mut crate::gfx::Graphics, epoch: Option<u64>, text: &str, params: TextParams) -> Vec2 {
        let TextParams { font, size, .. } = params;
        let kept = epoch == Some(self.epoch) && self.font == font && self.size == size && self.text == text;
        if !kept {
            self.quads.clear();
            self.measured = gfx.lay_out_glyphs(text, params, &mut self.quads);
            self.epoch = epoch.unwrap_or(0);
            (self.font, self.size) = (font, size);
            self.text.clear();
            self.text.push_str(text);
        }
        self.measured
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{UiAxis, UiLayout, UiTheme};

    /// WCAG's minimum contrast for body text.
    const TEXT_CONTRAST: f32 = 4.5;

    fn linear(c: f32) -> f32 {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }

    /// WCAG relative luminance of an sRGB color.
    fn luminance(c: Color) -> f32 {
        0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
    }

    /// WCAG contrast ratio, 1 to 21.
    fn contrast(a: Color, b: Color) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// `top` over an opaque `under`, as blending draws it.
    fn over(top: Color, under: Color) -> Color {
        let mix = |t: f32, u: f32| t * top.a + u * (1.0 - top.a);
        Color::rgba(mix(top.r, under.r), mix(top.g, under.g), mix(top.b, under.b), 1.0)
    }

    /// What is drawn under node `id`: its ancestors' fills, root first, on
    /// the theme's panel color.
    fn backdrop(ui: &Ui, id: UiId) -> Color {
        let mut chain = Vec::new();
        let mut at = ui.parent(id);
        while let Some(a) = at {
            chain.push(a);
            at = ui.parent(a);
        }
        chain.iter().rev().fold(ui.theme().panel, |under, &a| {
            over(ui.fill_in(a, PaintState::Idle).unwrap(), under)
        })
    }

    /// Every widget with text, a chosen tab, list item and option among
    /// them; `menu` opens a context menu, otherwise the dropdown is open.
    fn sheet(theme: UiTheme, menu: bool) -> Ui {
        let mut ui = Ui::default();
        ui.set_theme(theme);
        let root = ui.root().layout(UiLayout::fill().padding(10.0).gap(6.0)).id();
        ui.push_modeless(root);
        let row = ui.panel(root).layout(UiLayout::row(32.0).gap(6.0)).id();
        let dropdown = ui
            .dropdown(row, ["Low", "High"])
            .layout(UiLayout::fixed(120.0, 32.0))
            .id();
        ui.number_field(row, 5.0).layout(UiLayout::fixed(90.0, 32.0));
        ui.key_binding(row, None).layout(UiLayout::fixed(120.0, 32.0));
        ui.button(row, "OK").layout(UiLayout::fixed(60.0, 32.0));
        ui.text_input(root).text("Name").layout(UiLayout::fixed(160.0, 32.0));
        let music = ui
            .toggle(root, "Music")
            .context_menu(["Mute", "Solo"])
            .layout(UiLayout::fixed(120.0, 28.0))
            .id();
        let group = ui.radio_group(root).id();
        ui.radio(group, "Off").layout(UiLayout::fixed(90.0, 28.0));
        ui.radio(group, "On").layout(UiLayout::fixed(90.0, 28.0));
        ui.set_selected(group, Some(1));
        let tabs = ui.tabs(root).layout(UiLayout::row(60.0)).id();
        for title in ["One", "Two"] {
            let page = ui.tab(tabs, title).id();
            ui.label(page, "Page");
        }
        ui.set_selected(tabs, Some(1));
        let list = ui.list(root, 24.0).layout(UiLayout::fixed(160.0, 72.0)).id();
        ui.set_items(list, ["A", "B", "C"]);
        ui.set_selected(list, Some(1));
        ui.split(root, UiAxis::Horizontal).layout(UiLayout::row(30.0));
        ui.label(root, "A label");
        ui.layout(vec2(640.0, 480.0));
        if menu {
            ui.open_context_menu(music);
        } else {
            ui.set_focus(dropdown);
            ui.frame(
                vec2(640.0, 480.0),
                &crate::ui::UiInput {
                    confirm: true,
                    ..Default::default()
                },
            );
            assert_eq!(ui.popup_owner(), Some(dropdown));
        }
        ui.layout(vec2(640.0, 480.0));
        ui
    }

    #[test]
    fn a_panel_lights_up_while_an_item_would_land_on_it() {
        use crate::ui::UiInput;
        let mut ui = Ui::default();
        ui.set_theme(UiTheme {
            transition: crate::ui::UiTransition::NONE,
            ..UiTheme::dark()
        });
        let root = ui.root().layout(UiLayout::fill().gap(8.0)).id();
        let gem = ui
            .button(root, "Gem")
            .layout(UiLayout::fixed(64.0, 40.0))
            .draggable()
            .id();
        let chest = ui.panel(root).layout(UiLayout::fixed(114.0, 72.0)).drop_target().id();
        // What is in the chest doesn't hide it.
        let inside = ui.button(chest, "Key").layout(UiLayout::fixed(60.0, 30.0)).id();
        let plain = ui.panel(root).layout(UiLayout::fixed(114.0, 72.0)).id();
        ui.push_modeless(root);
        let size = vec2(640.0, 480.0);
        let at = |pointer: Vec2, held: bool| UiInput {
            pointer,
            held,
            ..Default::default()
        };
        ui.frame(size, &at(Vec2::ZERO, false));
        let [from, to, over_plain] = [gem, inside, plain].map(|id| ui.rect(id).unwrap().center());
        let hover = ui.paint(chest).unwrap().hover;
        let lit = |ui: &Ui, id| ui.shown_fill(id) == Some(hover);

        ui.frame(size, &at(ui.rect(chest).unwrap().max - Vec2::splat(4.0), false));
        assert!(!lit(&ui, chest), "nothing is dragged");
        ui.frame(
            size,
            &UiInput {
                pressed: true,
                ..at(from, true)
            },
        );
        ui.frame(size, &at(to, true));
        assert_eq!(ui.dragging(), Some(gem));
        assert!(lit(&ui, chest), "the gem would land in the chest");
        ui.frame(size, &at(over_plain, true));
        assert!(!lit(&ui, chest) && !lit(&ui, plain), "it would land nowhere");
        ui.frame(
            size,
            &UiInput {
                released: true,
                ..at(over_plain, false)
            },
        );

        // Carried with the keys: where the focus is.
        ui.set_focus(gem);
        let confirm = UiInput {
            confirm: true,
            ..at(Vec2::ZERO, false)
        };
        ui.frame(size, &confirm);
        assert_eq!(ui.dragging(), Some(gem), "carried");
        assert!(!lit(&ui, chest));
        ui.set_focus(chest);
        assert!(lit(&ui, chest));
    }

    #[test]
    fn only_what_can_be_used_lights_up_under_the_pointer() {
        use crate::ui::UiInput;
        for theme in [UiTheme::default(), UiTheme::dark(), UiTheme::light()] {
            // Where a state ends, not the way there.
            let theme = UiTheme {
                transition: crate::ui::UiTransition::NONE,
                ..theme
            };
            let mut ui = sheet(theme, false);
            let plain: Vec<_> = ui.visible.clone();
            let mut seen = [0; 2];
            for id in plain {
                let widget = ui.node(id).unwrap().widget;
                let idle = ui.fill_in(id, PaintState::Idle);
                let (hover, pressed) = (ui.paint(id).unwrap().hover, ui.paint(id).unwrap().pressed);
                (ui.hovered, ui.pressed, ui.focus) = (Some(id), None, None);
                let hovered = ui.shown_fill(id);
                ui.pressed = Some(id);
                let held = ui.shown_fill(id);
                if is_control(widget) {
                    assert_eq!(hovered, Some(ui.widget_fill(id, hover)), "{widget:?}");
                    assert_eq!(held, Some(ui.widget_fill(id, pressed)), "{widget:?}");
                } else {
                    assert_eq!((hovered, held), (idle, idle), "{widget:?}");
                }
                seen[usize::from(is_control(widget))] += 1;
            }
            assert!(seen[0] > 3 && seen[1] > 5, "{seen:?}");
        }
        // A card: its own colors show, with the theme it has now.
        let mut ui = Ui::default();
        ui.set_theme(UiTheme {
            transition: crate::ui::UiTransition::NONE,
            ..UiTheme::light()
        });
        let root = ui.root().id();
        let card = ui.panel(root).id();
        let own = crate::ui::UiPaint {
            hover: Color::RED,
            pressed: Color::GREEN,
            ..ui.paint(card).unwrap()
        };
        ui.set_paint(card, own);
        let label = ui.label(root, "Your name").paint(crate::ui::UiPaint::default()).id();
        ui.push_modeless(root);
        ui.frame(vec2(640.0, 480.0), &UiInput::default());
        (ui.hovered, ui.pressed, ui.focus) = (Some(card), None, None);
        assert_eq!(ui.shown_fill(card), Some(Color::RED));
        ui.pressed = Some(card);
        assert_eq!(ui.shown_fill(card), Some(Color::GREEN));
        // The default paint under another theme gives it no colors of its own.
        ui.hovered = Some(label);
        assert_eq!(ui.shown_fill(label), ui.fill_in(label, PaintState::Idle));
    }

    #[test]
    fn control_text_has_body_text_contrast_on_its_own_fill_in_every_state() {
        let themes = [
            ("default", UiTheme::default()),
            ("dark", UiTheme::dark()),
            ("light", UiTheme::light()),
        ];
        let states = [
            PaintState::Idle,
            PaintState::Hovered,
            PaintState::Focused,
            PaintState::Pressed,
            PaintState::Disabled,
        ];
        let mut failures = Vec::new();
        let mut checked = 0;
        for (name, theme) in themes {
            for menu in [false, true] {
                let ui = sheet(theme, menu);
                for &id in &ui.visible {
                    let n = ui.node(id).unwrap();
                    let shows_text = !n.text.is_empty() || framed(n.widget);
                    if !shows_text {
                        continue;
                    }
                    let under = backdrop(&ui, id);
                    // Only controls are hovered, pressed and focused.
                    let some = if framed(n.widget) { &states[..] } else { &states[..1] };
                    for &state in some {
                        let fill = over(ui.fill_in(id, state).unwrap(), under);
                        let ratio = contrast(n.paint.color, fill);
                        checked += 1;
                        if ratio < TEXT_CONTRAST {
                            failures.push(format!("{name}: {:?} {:?} {:?}: {ratio:.2}", n.widget, n.text, state));
                        }
                    }
                }
            }
        }
        assert!(checked > 200, "{checked} pairs checked");
        assert!(failures.is_empty(), "below {TEXT_CONTRAST}:1:\n{}", failures.join("\n"));
    }

    /// A state transition mixes two fills that each keep the text's
    /// contrast; the mixes on the way keep it too, and the ends are
    /// exactly the states' fills.
    #[test]
    fn control_text_keeps_its_contrast_through_state_transitions() {
        use crate::ui::{UiInput, UiTransition};
        let themes = [
            ("default", UiTheme::default()),
            ("dark", UiTheme::dark()),
            ("light", UiTheme::light()),
        ];
        let states = [
            PaintState::Idle,
            PaintState::Hovered,
            PaintState::Focused,
            PaintState::Pressed,
            PaintState::Disabled,
        ];
        let mix = |a: Color, b: Color, k: f32| {
            let m = |x: f32, y: f32| x + (y - x) * k;
            Color::rgba(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b), m(a.a, b.a))
        };
        let mut failures = Vec::new();
        let mut checked = 0;
        for (name, theme) in themes {
            let ui = sheet(theme, false);
            for &id in &ui.visible {
                let n = ui.node(id).unwrap();
                if !framed(n.widget) {
                    continue;
                }
                let under = backdrop(&ui, id);
                for &a in &states {
                    for &b in &states {
                        for k in [0.25, 0.5, 0.75] {
                            let fill = mix(ui.fill_in(id, a).unwrap(), ui.fill_in(id, b).unwrap(), k);
                            let ratio = contrast(n.paint.color, over(fill, under));
                            checked += 1;
                            if ratio < TEXT_CONTRAST {
                                failures.push(format!("{name}: {:?} {a:?}->{b:?} at {k}: {ratio:.2}", n.widget));
                            }
                        }
                    }
                }
            }
            // The ends: a transition settles on the state's own fill.
            let mut ui = sheet(
                UiTheme {
                    transition: UiTransition::new(0.2),
                    ..theme
                },
                false,
            );
            ui.frame(
                glam::vec2(640.0, 480.0),
                &UiInput {
                    dt: 1.0,
                    ..Default::default()
                },
            );
            for &id in &ui.visible {
                assert_eq!(ui.shown_fill(id), ui.fill_in(id, ui.paint_state(id)), "{name}");
            }
        }
        assert!(checked > 1000, "{checked} mixes checked");
        assert!(failures.is_empty(), "below {TEXT_CONTRAST}:1:\n{}", failures.join("\n"));
    }

    #[test]
    fn contrast_matches_the_wcag_examples() {
        assert!((contrast(Color::WHITE, Color::BLACK) - 21.0).abs() < 0.01);
        assert!((contrast(Color::WHITE, Color::WHITE) - 1.0).abs() < 1e-6);
        // #767676 on white is the classic 4.54:1.
        let grey = Color::rgb(118.0 / 255.0, 118.0 / 255.0, 118.0 / 255.0);
        assert!((contrast(grey, Color::WHITE) - 4.54).abs() < 0.01);
    }

    /// The fill root `id` is drawn with after a frame in an 800x600 window.
    fn drawn_fill(ui: &mut Ui, id: UiId) -> Color {
        ui.frame(glam::vec2(800.0, 600.0), &crate::ui::UiInput::default());
        ui.shown_fill(id).expect("a live node")
    }

    /// The guide's HUD: a full-window root with a label, nothing painted.
    fn guide_hud(ui: &mut Ui) -> UiId {
        let corner = ui.root().layout(UiLayout::fill().padding(16.0)).id();
        ui.label(corner, "Coins: 0");
        corner
    }

    #[test]
    fn a_full_window_hud_root_with_no_background_set_draws_none() {
        let mut ui = Ui::default();
        let hud = guide_hud(&mut ui);
        let panel = ui.theme().panel;
        assert_eq!(drawn_fill(&mut ui, hud), panel, "not shown yet: the theme's panel");
        ui.show_hud(hud);
        assert_eq!(drawn_fill(&mut ui, hud).a, 0.0, "a HUD over the game is see-through");
        // Its paint is untouched: hiding it, or reading it, gives what it had.
        assert_eq!(ui.paint(hud).unwrap().background, panel);
        ui.hide_hud(hud);
        ui.push_modeless(hud);
        // (A screen's root may take the focus, and the hover color with it.)
        assert!(
            drawn_fill(&mut ui, hud).a > 0.8,
            "pushed as a screen it is a panel again"
        );
    }

    #[test]
    fn a_hud_root_given_a_background_keeps_it_even_the_themes_own_color() {
        let mut ui = Ui::default();
        let panel = ui.theme().panel;
        let built = ui.root().layout(UiLayout::fill()).background(panel).id();
        let painted = ui.root().layout(UiLayout::fill()).id();
        ui.set_paint(painted, crate::ui::UiPaint::default());
        let tinted = ui
            .root()
            .layout(UiLayout::fill())
            .background(Color::rgba(0.0, 0.0, 0.0, 0.4))
            .id();
        let tweened = ui.root().layout(UiLayout::fill()).id();
        for id in [built, painted, tinted, tweened] {
            ui.show_hud(id);
        }
        ui.animate(tweened, crate::ui::UiTween::background(Color::RED).seconds(0.0));
        assert_eq!(drawn_fill(&mut ui, built), panel);
        assert_eq!(ui.shown_fill(painted), Some(crate::ui::UiPaint::default().background));
        assert_eq!(ui.shown_fill(tinted), Some(Color::rgba(0.0, 0.0, 0.0, 0.4)));
        assert_eq!(ui.shown_fill(tweened), Some(Color::RED));
    }

    #[test]
    fn screens_and_hud_roots_smaller_than_the_window_keep_the_themes_panel() {
        let mut ui = Ui::default();
        let panel = ui.theme().panel;
        let menu = guide_hud(&mut ui);
        ui.push_modeless(menu);
        let pause = guide_hud(&mut ui);
        ui.push_modal(pause);
        let corner = ui.root().layout(UiLayout::fixed(240.0, 160.0)).id();
        ui.show_hud(corner);
        let bar = ui.root().layout(UiLayout::row(40.0)).id();
        ui.show_hud(bar);
        let textured = guide_hud(&mut ui);
        let image = crate::ui::UiPaint {
            texture: Some(crate::texture::Texture::new(1, 4, 4)),
            ..Default::default()
        };
        ui.node_mut(textured).unwrap().paint = image;
        ui.show_hud(textured);
        drawn_fill(&mut ui, menu);
        for (name, id) in [("menu", menu), ("pause", pause)] {
            assert_eq!(ui.shown_fill(id), ui.fill_in(id, ui.paint_state(id)), "{name}");
            assert!(ui.shown_fill(id).unwrap().a > 0.8, "{name} covers what is below");
        }
        assert_eq!(
            ui.shown_fill(pause).unwrap().a,
            1.0,
            "a menu over a menu lets none of its words through"
        );
        for (name, id) in [("corner", corner), ("bar", bar)] {
            assert_eq!(ui.shown_fill(id), Some(panel), "{name}");
        }
        assert_eq!(
            ui.shown_fill(textured),
            Some(image.background),
            "a backdrop image keeps its fill"
        );
    }

    #[test]
    fn a_root_shown_as_a_hud_later_clears_at_once_with_no_fade() {
        let mut ui = Ui::default();
        ui.set_theme(UiTheme {
            transition: crate::ui::UiTransition::new(0.5),
            ..Default::default()
        });
        let panel = ui.theme().panel;
        let hud = guide_hud(&mut ui);
        assert_eq!(drawn_fill(&mut ui, hud), panel);
        ui.show_hud(hud);
        assert_eq!(drawn_fill(&mut ui, hud).a, 0.0, "the first frame shown is see-through");
        ui.hide_hud(hud);
        assert_eq!(drawn_fill(&mut ui, hud), panel, "hidden, it is a panel at once");
    }
}
