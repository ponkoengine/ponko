//! Draws a chart: its grid, axes, series and tooltip.

use super::chart::{ChartState, Tick, bar_count, plot_y};
use super::{Ui, UiChartKind, UiId};
use crate::camera::Rect;
use crate::color::Color;
use crate::text::TextParams;
use glam::{Vec2, vec2};

impl crate::ctx::Ctx {
    /// A chart's grid, axes, series, legend swatches and tooltip.
    pub(super) fn draw_chart(&mut self, ui: &Ui, id: UiId, content: Rect, z: f32) {
        let Some(state) = ui.chart_state(id) else { return };
        let Some(n) = ui.node(id) else { return };
        let scale = ui.scale();
        let theme = *ui.theme();
        let options = state.options;
        let plot = state.plot;
        let ink = n.paint.color;
        let faint = Color::rgba(ink.r, ink.g, ink.b, ink.a * 0.12);
        let axis = Color::rgba(ink.r, ink.g, ink.b, ink.a * 0.45);
        let rtl = ui.locale.numbers.rtl;
        let color_of = |s: usize| theme.palette[s % theme.palette.len()];
        let mut glyphs = std::mem::take(&mut self.ui_state.chart_glyphs);
        let params = |z: f32| TextParams {
            font: n.paint.font,
            size: state.label_px,
            color: Color::rgba(ink.r, ink.g, ink.b, ink.a * 0.8),
            z,
            halo: false,
            ..Default::default()
        };
        // Pushed in order of depth, back to front (grid, axes, series,
        // legend, dots, labels, tooltip), so the draw list stays in order
        // and needs no sort.
        let shown = plot.size().cmpgt(Vec2::ZERO).all();
        let hair = scale.max(1.0);
        let x_of = |t: &Tick| plot.min.x + ((t.value - state.x.0) / (state.x.1 - state.x.0)) as f32 * plot.size().x;
        if shown {
            if options.grid {
                for t in &state.y_ticks {
                    let y = plot_y(plot, state.y, t.value).round();
                    self.gfx
                        .ui_fill(Rect::new(plot.min.x, y, plot.size().x, hair), faint, z + 0.3);
                }
                if options.axes && options.kind == UiChartKind::Line {
                    for t in &state.x_ticks {
                        let x = x_of(t);
                        self.gfx
                            .ui_fill(Rect::new(x.round(), plot.min.y, hair, plot.size().y), faint, z + 0.3);
                    }
                }
            }
            if options.axes {
                self.gfx.ui_fill(
                    Rect::new(plot.min.x, plot.max.y - hair, plot.size().x, hair),
                    axis,
                    z + 0.35,
                );
                let x = if rtl { plot.max.x - hair } else { plot.min.x };
                self.gfx
                    .ui_fill(Rect::new(x, plot.min.y, hair, plot.size().y), axis, z + 0.35);
            }
            match options.kind {
                UiChartKind::Line => {
                    self.draw_line_areas(state, plot, z, &color_of);
                    self.draw_line_strokes(state, plot, scale, z, &color_of);
                }
                _ => self.draw_bars(state, plot, ui.corners(id).top_left, z, &color_of),
            }
        }
        // The legend: a swatch before each name.
        if options.legend {
            for (s, series) in state.series.iter().enumerate() {
                let Some(r) = series.label.and_then(|l| ui.rect(l)) else {
                    continue;
                };
                let side = (r.size().y * 0.5).min(10.0 * scale);
                let x = if rtl { r.max.x - side } else { r.min.x };
                self.gfx.ui_fill_rounded(
                    Rect::new(x, r.center().y - side * 0.5, side, side),
                    color_of(s),
                    z + 0.5,
                    side * 0.25,
                );
            }
        }
        if shown && options.kind == UiChartKind::Line {
            self.draw_line_points(state, plot, scale, z, &color_of);
        }
        if shown && options.axes {
            // The y axis's numbers.
            for t in &state.y_ticks {
                let y = plot_y(plot, state.y, t.value).round();
                let gap = theme.spacing * 0.5 * scale;
                let x = if rtl {
                    plot.max.x + gap
                } else {
                    plot.min.x - gap - t.width
                };
                glyphs.clear();
                let p = params(z + 0.7);
                self.gfx.lay_out_glyphs(tick_label(state, t), p, &mut glyphs);
                self.gfx
                    .push_glyphs(&glyphs, vec2(x, y - state.label_px * 0.5), p, crate::gfx::TextPart::All);
            }
            // The x axis's numbers, or the categories (as many as fit).
            let y = plot.max.y + theme.spacing * 0.5 * scale;
            if options.kind == UiChartKind::Line {
                for t in &state.x_ticks {
                    let x = x_of(t);
                    // Centred on its tick, kept inside the chart: the
                    // last label moves left rather than being cut.
                    let left = (x - t.width * 0.5).min(content.max.x - t.width).max(content.min.x);
                    glyphs.clear();
                    let p = params(z + 0.7);
                    self.gfx.lay_out_glyphs(tick_label(state, t), p, &mut glyphs);
                    self.gfx
                        .push_glyphs(&glyphs, vec2(left, y), p, crate::gfx::TextPart::All);
                }
            } else {
                let count = bar_count(state);
                let slot = plot.size().x / count.max(1) as f32;
                let mut right_of_last = f32::NEG_INFINITY;
                for (c, name) in state.categories.iter().enumerate().take(count) {
                    glyphs.clear();
                    let p = params(z + 0.7);
                    let size = self.gfx.lay_out_glyphs(name, p, &mut glyphs);
                    let left = plot.min.x + (c as f32 + 0.5) * slot - size.x * 0.5;
                    // A name that would run into the last one shown is left out.
                    if left < right_of_last + 4.0 * scale {
                        continue;
                    }
                    right_of_last = left + size.x;
                    self.gfx
                        .push_glyphs(&glyphs, vec2(left, y), p, crate::gfx::TextPart::All);
                }
            }
        }
        // The tooltip: the value shown, a ring on it, its text in a box.
        if let Some((s, i)) = ui.chart_shown_point(id)
            && !state.tip.is_empty()
        {
            let at = point_of(state, s, i);
            if let Some(at) = at {
                self.gfx.ui_circle(at, 4.5 * scale, ink, z + 2.4);
                self.gfx.ui_circle(at, 3.0 * scale, color_of(s), z + 2.5);
            }
            glyphs.clear();
            let p = TextParams {
                font: n.paint.font,
                size: theme.text_size * scale,
                color: theme.text,
                z: z + 2.8,
                halo: false,
                ..Default::default()
            };
            let size = self.gfx.lay_out_glyphs(&state.tip, p, &mut glyphs);
            let pad = vec2(theme.spacing, theme.spacing * 0.5) * scale;
            let boxed = size + pad * 2.0;
            let anchor = at.unwrap_or(plot.center());
            let mut min = anchor + vec2(8.0 * scale, -boxed.y - 8.0 * scale);
            if min.x + boxed.x > n.rect.max.x {
                min.x = anchor.x - 8.0 * scale - boxed.x;
            }
            min.y = min.y.max(n.rect.min.y);
            let r = Rect { min, max: min + boxed };
            let radius = theme.radius.max(0.0) * scale;
            let mut back = theme.panel;
            back.a = back.a.max(0.95);
            self.gfx.ui_fill_rounded(r, theme.accent, z + 2.6, radius);
            self.gfx
                .ui_fill_rounded(r.expand(-scale), back, z + 2.7, (radius - scale).max(0.0));
            self.gfx.push_glyphs(&glyphs, min + pad, p, crate::gfx::TextPart::All);
        }
        self.ui_state.chart_glyphs = glyphs;
    }

    /// Each line series' fill under it, one pixel column at a time.
    fn draw_line_areas(&mut self, state: &ChartState, plot: Rect, z: f32, color_of: &dyn Fn(usize) -> Color) {
        if !state.options.fill {
            return;
        }
        let (y0, y1) = state.y;
        // The area's bottom: 0, or the plot's bottom when 0 is below it.
        let base = if y0 < 0.0 && y1 > 0.0 {
            plot_y(plot, state.y, 0.0)
        } else if y1 <= 0.0 {
            plot.min.y
        } else {
            plot.max.y
        };
        for (s, series) in state.series.iter().enumerate() {
            let mut area = color_of(s);
            area.a *= 0.25;
            for (c, &top) in series.tops.iter().enumerate() {
                if !top.is_finite() {
                    continue;
                }
                let y = plot.min.y + top;
                let (a, b) = (y.min(base), y.max(base));
                self.gfx
                    .ui_fill(Rect::new(plot.min.x + c as f32, a, 1.0, b - a), area, z + 0.4);
            }
        }
    }

    /// Each line series' line.
    fn draw_line_strokes(
        &mut self,
        state: &ChartState,
        plot: Rect,
        scale: f32,
        z: f32,
        color_of: &dyn Fn(usize) -> Color,
    ) {
        let width = (state.options.line_width.max(0.0) * scale).max(1.0);
        for (s, series) in state.series.iter().enumerate() {
            let color = color_of(s);
            for pair in series.line.windows(2) {
                let (a, b) = (plot.min + pair[0], plot.min + pair[1]);
                // A column's lowest to highest is a vertical line: one
                // pixel wide, since its neighbours carry the thickness.
                if a.x == b.x {
                    let (top, bottom) = (a.y.min(b.y), a.y.max(b.y));
                    self.gfx.ui_fill(
                        Rect::new(a.x - width * 0.5, top, width, (bottom - top).max(1.0)),
                        color,
                        z + 0.5,
                    );
                } else {
                    self.gfx.ui_line(a, b, width, color, z + 0.5);
                }
            }
            if series.line.len() == 1 {
                self.gfx.ui_circle(plot.min + series.line[0], width, color, z + 0.5);
            }
        }
    }

    /// Each line series' dots, when asked for and the values are far
    /// enough apart to see them.
    fn draw_line_points(
        &mut self,
        state: &ChartState,
        plot: Rect,
        scale: f32,
        z: f32,
        color_of: &dyn Fn(usize) -> Color,
    ) {
        if !state.options.points {
            return;
        }
        let width = (state.options.line_width.max(0.0) * scale).max(1.0);
        for (s, series) in state.series.iter().enumerate() {
            let spaced = series.values.len() > 1
                && series.line.len() == series.values.len()
                && plot.size().x / (series.values.len() - 1) as f32 >= 4.0 * scale;
            if spaced {
                for p in &series.line {
                    self.gfx.ui_circle(plot.min + *p, width * 1.5, color_of(s), z + 0.6);
                }
            }
        }
    }

    fn draw_bars(&mut self, state: &ChartState, plot: Rect, radius: f32, z: f32, color_of: &dyn Fn(usize) -> Color) {
        let count = bar_count(state);
        let series = state.series.len();
        if count == 0 || series == 0 {
            return;
        }
        let slot = plot.size().x / count as f32;
        let stacked = state.options.kind == UiChartKind::StackedBar;
        for c in 0..count {
            let (mut up, mut down) = (0.0f64, 0.0f64);
            for (s, data) in state.series.iter().enumerate() {
                let Some(v) = data.values.get(c).copied().filter(|v| v.is_finite()) else {
                    continue;
                };
                let (from, to, left, w) = if stacked {
                    let (from, to) = if v >= 0.0 {
                        up += v;
                        (up - v, up)
                    } else {
                        down += v;
                        (down - v, down)
                    };
                    (from, to, plot.min.x + c as f32 * slot + slot * 0.2, slot * 0.6)
                } else {
                    let w = slot * 0.8 / series as f32;
                    (0.0, v, plot.min.x + c as f32 * slot + slot * 0.1 + s as f32 * w, w)
                };
                let (a, b) = (plot_y(plot, state.y, from), plot_y(plot, state.y, to));
                let (top, bottom) = (a.min(b), a.max(b));
                let r = Rect::new(left + 0.5, top, (w - 1.0).max(1.0), (bottom - top).max(0.0));
                let round = if stacked { 0.0 } else { radius.min(r.size().x * 0.5) };
                self.gfx.ui_fill_rounded(r, color_of(s), z + 0.5, round);
            }
        }
    }
}

/// Tick `t`'s label.
fn tick_label<'a>(state: &'a ChartState, t: &Tick) -> &'a str {
    &state.text[t.label.0 as usize..t.label.1 as usize]
}

/// Where value `index` of series `series` is drawn, window pixels.
fn point_of(state: &ChartState, series: usize, index: usize) -> Option<Vec2> {
    let plot = state.plot;
    let s = state.series.get(series)?;
    let v = *s.values.get(index)?;
    match state.options.kind {
        UiChartKind::Line => {
            let x = state.options.x_start + (s.dropped + index as u64) as f64 * state.options.x_step;
            let t = ((x - state.x.0) / (state.x.1 - state.x.0)) as f32;
            Some(vec2(plot.min.x + t * plot.size().x, plot_y(plot, state.y, v)))
        }
        UiChartKind::Bar => {
            let count = bar_count(state).max(1);
            let slot = plot.size().x / count as f32;
            let w = slot * 0.8 / state.series.len().max(1) as f32;
            let x = plot.min.x + index as f32 * slot + slot * 0.1 + (series as f32 + 0.5) * w;
            Some(vec2(x, plot_y(plot, state.y, v)))
        }
        UiChartKind::StackedBar => {
            let count = bar_count(state).max(1);
            let slot = plot.size().x / count as f32;
            let mut sum = 0.0;
            for d in state.series.iter().take(series + 1) {
                let v = d.values.get(index).copied().filter(|v| v.is_finite()).unwrap_or(0.0);
                if (v >= 0.0) == (s.values[index] >= 0.0) {
                    sum += v;
                }
            }
            Some(vec2(
                plot.min.x + (index as f32 + 0.5) * slot,
                plot_y(plot, state.y, sum),
            ))
        }
        _ => None,
    }
}
