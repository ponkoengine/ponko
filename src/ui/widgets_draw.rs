//! Drawing the widget set: the parts each widget adds to its box (a
//! dropdown's arrow, a radio button's circle, a progress bar's fill, a
//! spinner's dots, ...) and what is drawn over the whole tree (the tooltip,
//! a dragged item and where it would land).

use super::retained::{Drag, Ui, UiId, UiWidget};
use super::widget_look::{DISABLED_INK, MARK, MARK_GAP};
use crate::{camera::Rect, color::Color, ctx::Ctx, gfx::TextPart, text::TextParams};
use glam::{Vec2, vec2};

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

    /// A line around node `id` where it is drawn, turned and scaled with it
    /// and with its corners.
    fn draw_outline(&mut self, ui: &Ui, id: UiId, width: f32, color: Color, z: f32) {
        let Some(n) = ui.node(id) else { return };
        let (start, xf) = (self.gfx.ui_list.len(), n.motion.xf);
        self.gfx.ui_ring(n.rect, color, z, ui.corners(id), width);
        if !xf.is_identity() {
            self.gfx
                .ui_list
                .map_from(start, xf.axes.to_cols_array_2d(), xf.shift.into(), 1.0);
        }
    }

    /// What goes over the whole tree at `z`: where the item being dragged
    /// would land, the item carried with the keyboard, the tooltip.
    ///
    /// The tooltip's text is laid out once and kept in `kept` while it, its
    /// font and size, and the draw cache's `epoch` (what every node's drawing
    /// depends on) hold; `None`: laid out each time. One that follows the
    /// pointer places its glyphs again without laying its text out.
    pub(super) fn draw_widget_overlays(&mut self, ui: &Ui, z: f32, kept: &mut OverlayText, epoch: Option<u64>) {
        let scale = ui.scale();
        let theme = *ui.theme();
        let ring = 2.0 * scale;
        if let Some(item) = ui.widgets.carrying {
            let there = ui.is_where_taken(item);
            if there {
                self.draw_outline(ui, item, ring, theme.accent, z);
            }
            if let Some(target) = ui.focus().filter(|&t| (t != item || !there) && ui.is_drop_target(t)) {
                self.draw_outline(ui, target, ring, theme.accent, z);
            }
        }
        if let (Some(item), Some(Drag::Item(..))) = (ui.widgets.dragging, ui.drag)
            && let Some(target) = ui.drop_target_at(item, ui.pointer)
        {
            self.draw_outline(ui, target, ring, theme.accent, z);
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
