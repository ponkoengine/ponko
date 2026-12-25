//! Charts: numbers over time (income, population, prices) and side by
//! side (a budget by month), drawn from series the game appends to.
//!
//! A chart is one node. Its series live on it; the game appends a value to
//! a series each tick ([`Ui::push_series`]) and the chart is drawn again
//! from them, with no nodes made or removed. Only the legend's entries are
//! nodes (labels, so they take string table keys and screen readers read
//! them).
//!
//! **How it is drawn.** With the UI's own sprites: a line segment is one
//! quad of the white texture turned along it, a bar a rectangle (round
//! with the theme's radius), a point a disc, the axes' numbers glyphs. So
//! a chart batches with the rest of the UI in the same draw list, draws
//! the same headless and in every backend, and needs no pipeline of its
//! own. What keeps that cheap is drawing no more than the pixels show: a
//! series with more points than its plot has pixel columns is drawn from
//! each column's first, lowest, highest and last value (min/max
//! downsampling), at most four points a column, so 100,000 points cost
//! what 2,000 do. A mesh would save the quads' corners but not that work,
//! and would need a draw path the UI doesn't have.
//!
//! **When it is worked out.** After layout, when the data, the options,
//! the size or the language's number format changed: the range and nice
//! ticks, the axes' labels (formatted as the language writes numbers), the
//! downsampled line in plot pixels. Drawing only reads that. The buffers
//! are kept, so a chart updated every tick allocates nothing once it has
//! reached its size (with [`UiChartOptions::capacity`] set, so its series
//! stop growing).

use super::build::{UiBuilder, UiLayout};
use super::navigation::KeySteps;
use super::retained::{Node, Ui, UiId, UiInput, UiWidget};
use super::still::Sought;
use crate::camera::Rect;
use crate::color::Color;
use crate::text::{Font, TextParams};
use glam::{Vec2, vec2};
use std::collections::VecDeque;
use taffy::prelude::*;

/// What a chart draws its series as ([`UiChartOptions::kind`]).
/// ```
/// use ponko::ui::{UiChartKind, UiChartOptions};
/// assert_eq!(UiChartOptions::default().kind, UiChartKind::Line);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum UiChartKind {
    /// A line through each series' values, left to right in the order they
    /// came.
    #[default]
    Line,
    /// One bar per series in each category, side by side.
    Bar,
    /// One bar per category, its series stacked on each other.
    StackedBar,
}

/// How a chart looks: what it draws and which parts it has.
/// [`UiChartOptions::sparkline`] is a line and nothing else, for a table cell.
/// ```
/// use ponko::ui::UiChartOptions;
/// let area = UiChartOptions::default().with_fill(true).with_capacity(600);
/// assert!(area.fill && area.axes && area.legend);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiChartOptions {
    /// Lines or bars. Default [`UiChartKind::Line`].
    pub kind: UiChartKind,
    /// A line chart fills the area under each line (down to 0, or the
    /// bottom when 0 is below it), see-through. Default false.
    pub fill: bool,
    /// A line chart marks each value with a dot, when they are at least
    /// four pixels apart. Default false.
    pub points: bool,
    /// The axes, with their ticks' numbers (or a bar chart's categories)
    /// and room for them. Default true.
    pub axes: bool,
    /// Lines across at each tick. Default true.
    pub grid: bool,
    /// The series' names above the plot, each by its color. Default true.
    pub legend: bool,
    /// Pointing at the chart (or the arrows while it has the focus) shows
    /// the nearest value. Default true.
    pub tooltip: bool,
    /// The values from the bottom to the top. `None` (the default): from
    /// the data, widened to nice numbers; a bar chart's always includes 0.
    pub y_range: Option<(f64, f64)>,
    /// A line chart's x of each series' first value, and how far apart
    /// values are on x (days, seconds, ticks): the x axis's numbers.
    /// Defaults 0 and 1.
    pub x_start: f64,
    /// See [`x_start`](Self::x_start).
    pub x_step: f64,
    /// The most values a series keeps: appending past it drops the oldest,
    /// moving x on by a step, so the chart scrolls. 0 (the default): all.
    pub capacity: usize,
    /// A line's thickness, in UI units. Default 2.
    pub line_width: f32,
}

impl Default for UiChartOptions {
    fn default() -> Self {
        Self {
            kind: UiChartKind::Line,
            fill: false,
            points: false,
            axes: true,
            grid: true,
            legend: true,
            tooltip: true,
            y_range: None,
            x_start: 0.0,
            x_step: 1.0,
            capacity: 0,
            line_width: 2.0,
        }
    }
}

macro_rules! with_field {
    ($($(#[$doc:meta])* $field:ident: $ty:ty => $name:ident;)*) => {$(
        $(#[$doc])*
        #[must_use]
        pub fn $name(mut self, $field: $ty) -> Self {
            self.$field = $field;
            self
        }
    )*};
}

impl UiChartOptions {
    /// A bar chart's: bars side by side, no tooltip changes.
    /// ```
    /// use ponko::ui::{UiChartKind, UiChartOptions};
    /// assert_eq!(UiChartOptions::bars().kind, UiChartKind::Bar);
    /// ```
    #[must_use]
    pub fn bars() -> Self {
        Self {
            kind: UiChartKind::Bar,
            ..Self::default()
        }
    }
    /// A sparkline's: a line and nothing else, small enough for a table
    /// cell.
    /// ```
    /// let spark = ponko::ui::UiChartOptions::sparkline();
    /// assert!(!spark.axes && !spark.legend && !spark.grid && !spark.tooltip);
    /// ```
    #[must_use]
    pub fn sparkline() -> Self {
        Self {
            axes: false,
            grid: false,
            legend: false,
            tooltip: false,
            line_width: 1.5,
            ..Self::default()
        }
    }
    with_field! {
        /// Sets [`kind`](Self::kind).
        /// ```
        /// use ponko::ui::{UiChartKind, UiChartOptions};
        /// assert_eq!(UiChartOptions::bars().with_kind(UiChartKind::StackedBar).kind, UiChartKind::StackedBar);
        /// ```
        kind: UiChartKind => with_kind;
        /// Sets [`fill`](Self::fill).
        /// ```
        /// assert!(ponko::ui::UiChartOptions::default().with_fill(true).fill);
        /// ```
        fill: bool => with_fill;
        /// Sets [`points`](Self::points).
        /// ```
        /// assert!(ponko::ui::UiChartOptions::default().with_points(true).points);
        /// ```
        points: bool => with_points;
        /// Sets [`axes`](Self::axes).
        /// ```
        /// assert!(!ponko::ui::UiChartOptions::default().with_axes(false).axes);
        /// ```
        axes: bool => with_axes;
        /// Sets [`grid`](Self::grid).
        /// ```
        /// assert!(!ponko::ui::UiChartOptions::default().with_grid(false).grid);
        /// ```
        grid: bool => with_grid;
        /// Sets [`legend`](Self::legend).
        /// ```
        /// assert!(!ponko::ui::UiChartOptions::default().with_legend(false).legend);
        /// ```
        legend: bool => with_legend;
        /// Sets [`tooltip`](Self::tooltip).
        /// ```
        /// assert!(!ponko::ui::UiChartOptions::default().with_tooltip(false).tooltip);
        /// ```
        tooltip: bool => with_tooltip;
        /// Sets [`y_range`](Self::y_range).
        /// ```
        /// assert_eq!(ponko::ui::UiChartOptions::default().with_y_range(Some((0.0, 1.0))).y_range, Some((0.0, 1.0)));
        /// ```
        y_range: Option<(f64, f64)> => with_y_range;
        /// Sets [`x_start`](Self::x_start).
        /// ```
        /// assert_eq!(ponko::ui::UiChartOptions::default().with_x_start(1990.0).x_start, 1990.0);
        /// ```
        x_start: f64 => with_x_start;
        /// Sets [`x_step`](Self::x_step).
        /// ```
        /// assert_eq!(ponko::ui::UiChartOptions::default().with_x_step(0.5).x_step, 0.5);
        /// ```
        x_step: f64 => with_x_step;
        /// Sets [`capacity`](Self::capacity).
        /// ```
        /// assert_eq!(ponko::ui::UiChartOptions::default().with_capacity(600).capacity, 600);
        /// ```
        capacity: usize => with_capacity;
        /// Sets [`line_width`](Self::line_width).
        /// ```
        /// assert_eq!(ponko::ui::UiChartOptions::default().with_line_width(3.0).line_width, 3.0);
        /// ```
        line_width: f32 => with_line_width;
    }
}

/// One series: its values, and its legend entry.
#[derive(Debug, Default)]
struct Series {
    values: VecDeque<f64>,
    /// How many values were dropped from its front ([`UiChartOptions::capacity`]):
    /// its first value's x is `x_start + dropped * x_step`.
    dropped: u64,
    /// Its legend entry, a label.
    label: Option<UiId>,
    /// Its line in plot pixels (from the plot's top left), at most four
    /// points a pixel column.
    line: Vec<Vec2>,
    /// Its line's top in each pixel column, for the area under it.
    tops: Vec<f32>,
}

/// What a chart keeps on its node.
#[derive(Debug, Default)]
pub(crate) struct ChartState {
    options: UiChartOptions,
    series: Vec<Series>,
    /// A bar chart's categories.
    categories: Vec<String>,
    /// The legend: a row of labels above the plot.
    legend: Option<UiId>,
    /// Something it is drawn from changed since it was last worked out.
    dirty: bool,
    /// Counts the changes to what it draws ([`Ui::drawn_content`]).
    revision: u64,
    /// What it was worked out for: its rectangle, scale and fonts.
    fitted: Option<(Rect, f32, u64)>,
    /// The plot's rectangle, window pixels.
    plot: Rect,
    /// The values at the plot's bottom and top, and x at its left and right.
    y: (f64, f64),
    x: (f64, f64),
    /// The ticks: a value and its label in `text`, by byte range.
    y_ticks: Vec<Tick>,
    x_ticks: Vec<Tick>,
    text: String,
    /// Scratch for writing a number.
    plain: String,
    /// The labels' text size in window pixels and the y labels' widest.
    label_px: f32,
    /// The point shown with its value: pointed at, or chosen with the
    /// arrows (series, index in it).
    hover: Option<(usize, usize)>,
    inspect: Option<(usize, usize)>,
    /// The shown point's tooltip text.
    tip: String,
}

/// One tick of an axis.
#[derive(Debug, Clone, Copy)]
struct Tick {
    value: f64,
    /// Its label in [`ChartState::text`].
    label: (u32, u32),
    /// Its label's width, window pixels.
    width: f32,
}

/// The nice ticks covering `lo..=hi` with about `count` of them: steps of
/// 1, 2 or 5 times a power of ten. Returns the first tick, the step and
/// how many decimals the step needs. Ticks are `first + i * step` up to the
/// first at or past `hi`.
pub(super) fn nice_ticks(lo: f64, hi: f64, count: usize) -> (f64, f64, usize) {
    let (lo, hi) = if lo.is_finite() && hi.is_finite() {
        (lo.min(hi), lo.max(hi))
    } else {
        (0.0, 1.0)
    };
    let span = if hi - lo > f64::EPSILON * hi.abs().max(1.0) {
        hi - lo
    } else {
        // One value: a range around it.
        lo.abs().max(1.0)
    };
    let rough = span / count.max(1) as f64;
    let power = 10f64.powf(rough.log10().floor());
    let fraction = rough / power;
    let nice = if fraction <= 1.0 {
        1.0
    } else if fraction <= 2.0 {
        2.0
    } else if fraction <= 5.0 {
        5.0
    } else {
        10.0
    };
    let step = nice * power;
    let first = if hi - lo > f64::EPSILON * hi.abs().max(1.0) {
        (lo / step).floor() * step
    } else {
        ((lo - span * 0.5) / step).floor() * step
    };
    let decimals = (-step.log10().floor()).max(0.0) as usize;
    (first, step, decimals.min(12))
}

/// The point of `line` (x increasing) at column `x`, by its segments.
fn top_at(line: &[Vec2], x: f32, from: &mut usize) -> Option<f32> {
    while *from + 1 < line.len() && line[*from + 1].x < x {
        *from += 1;
    }
    let a = *line.get(*from)?;
    let Some(&b) = line.get(*from + 1) else {
        return ((a.x - x).abs() < 1.0).then_some(a.y);
    };
    if x < a.x {
        return None;
    }
    if b.x <= a.x {
        return Some(a.y.min(b.y));
    }
    let t = ((x - a.x) / (b.x - a.x)).clamp(0.0, 1.0);
    Some(a.y + (b.y - a.y) * t)
}

/// A pixel column filling: its index, its first y, its lowest and highest
/// (each with the index it came at), its last, and how many values.
type Column = (i64, f32, (usize, f32), (usize, f32), f32, usize);

/// Fills `line` with `values` drawn in a plot `size` pixels: their x from
/// `x_of(i)` in pixels, y from `y_of(v)`. More values than pixel columns
/// are drawn from each column's first, lowest, highest and last (min/max
/// downsampling): at most four points a column, in the order they came.
pub(super) fn downsample(
    values: impl Iterator<Item = f64>,
    width: f32,
    x_of: impl Fn(usize) -> f32,
    y_of: impl Fn(f64) -> f32,
    line: &mut Vec<Vec2>,
) {
    line.clear();
    // The column filling now: its x, first, lowest, highest (with the
    // order the extremes came in) and last.
    let mut column: Option<Column> = None;
    let flush = |line: &mut Vec<Vec2>, c: Column| {
        let (col, first, low, high, last, count) = c;
        let x = col as f32 + 0.5;
        line.push(vec2(x, first));
        if count > 1 {
            let (a, b) = if low.0 <= high.0 {
                (low.1, high.1)
            } else {
                (high.1, low.1)
            };
            for y in [a, b, last] {
                if line.last().is_none_or(|p| p.y != y) {
                    line.push(vec2(x, y));
                }
            }
        }
    };
    let columns = width.ceil().max(1.0) as i64;
    let mut count = 0usize;
    for (i, v) in values.enumerate() {
        count = i + 1;
        if !v.is_finite() {
            continue;
        }
        let (x, y) = (x_of(i), y_of(v));
        let col = (x.floor() as i64).clamp(0, columns - 1);
        match &mut column {
            Some(c) if c.0 == col => {
                // Screen y grows down: the lowest value has the largest y.
                if y > c.2.1 {
                    c.2 = (i, y);
                }
                if y < c.3.1 {
                    c.3 = (i, y);
                }
                c.4 = y;
                c.5 += 1;
            }
            _ => {
                if let Some(c) = column.take() {
                    flush(line, c);
                }
                column = Some((col, y, (i, y), (i, y), y, 1));
            }
        }
    }
    if let Some(c) = column {
        flush(line, c);
    }
    // As few values as columns: draw each where it is.
    if count as f32 <= width && line.len() == count {
        for (i, p) in line.iter_mut().enumerate() {
            p.x = x_of(i);
        }
    }
}

impl UiBuilder<'_> {
    /// A chart's options ([`Ui::set_chart_options`]).
    /// ```
    /// use ponko::ui::{Ui, UiChartOptions};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let chart = ui.line_chart(root).chart_options(UiChartOptions::default().with_fill(true)).id();
    /// assert!(ui.chart_options(chart).unwrap().fill);
    /// ```
    pub fn chart_options(self, options: UiChartOptions) -> Self {
        self.ui.set_chart_options(self.id, options);
        self
    }
}

impl Ui {
    fn chart_state(&self, chart: UiId) -> Option<&ChartState> {
        self.extra(chart)?.chart.as_deref()
    }
    fn chart_state_mut(&mut self, chart: UiId) -> Option<&mut ChartState> {
        if self.widget(chart) != Some(UiWidget::Chart) {
            return None;
        }
        let state = self.extra_mut(chart)?.chart.get_or_insert_with(Default::default);
        state.dirty = true;
        Some(state)
    }

    fn add_chart(&mut self, parent: UiId, options: UiChartOptions) -> UiBuilder<'_> {
        let builder = self.build(parent, UiWidget::Chart);
        let (ui, chart) = (builder.ui, builder.id);
        let legend = ui.add_bare(chart, UiLayout::auto());
        // A row of names along the top, whichever way the chart lays out
        // its children.
        let gap = ui.theme().spacing * 1.5;
        ui.restyle_data(legend, |s| {
            s.flex_direction = FlexDirection::Row;
            s.flex_wrap = FlexWrap::Wrap;
            s.gap = Size::length(gap);
            s.size.width = percent(1.0);
            s.flex_shrink = 0.0;
            s.align_self = Some(AlignSelf::FLEX_START);
        });
        ui.set_pointer_events(legend, false);
        if let Some(state) = ui.chart_state_mut(chart) {
            state.legend = Some(legend);
        }
        ui.set_chart_options(chart, options);
        UiBuilder { ui, id: chart }
    }

    /// Add a line chart: one line per series ([`Ui::add_series`]), left to
    /// right in the order values came ([`Ui::push_series`]), over axes with
    /// nice ticks numbered as the language writes numbers, under a legend.
    /// Pointing at it shows the nearest value. Give it a size with
    /// [`UiBuilder::layout`].
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiChartOptions, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let income = ui
    ///     .line_chart(root)
    ///     .chart_options(UiChartOptions::default().with_capacity(365))
    ///     .layout(UiLayout::fixed(300.0, 160.0))
    ///     .id();
    /// let gold = ui.add_series(income, "Gold");
    /// for day in 0..400 {
    ///     ui.push_series(income, gold, (day as f64 * 0.1).sin() * 100.0);
    /// }
    /// assert_eq!(ui.series_len(income, gold), Some(365)); // the oldest 35 dropped
    /// ```
    pub fn line_chart(&mut self, parent: UiId) -> UiBuilder<'_> {
        self.add_chart(parent, UiChartOptions::default())
    }

    /// Add a bar chart: for each category ([`Ui::set_chart_categories`]),
    /// one bar per series side by side, or stacked with
    /// [`UiChartKind::StackedBar`]. A series' value `i` is its bar in
    /// category `i` ([`Ui::set_series`]).
    /// ```
    /// use ponko::ui::{Ui, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let budget = ui.bar_chart(root).layout(UiLayout::fixed(300.0, 160.0)).id();
    /// ui.set_chart_categories(budget, ["Q1", "Q2", "Q3", "Q4"]);
    /// let spent = ui.add_series(budget, "Spent");
    /// ui.set_series(budget, spent, &[120.0, 80.0, 95.0, 140.0]);
    /// ```
    pub fn bar_chart(&mut self, parent: UiId) -> UiBuilder<'_> {
        self.add_chart(parent, UiChartOptions::bars())
    }

    /// Add a sparkline: a line chart with no axes, grid, legend or
    /// tooltip, to show a trend in a table cell or next to a number.
    /// ```
    /// use ponko::ui::{Ui, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let trend = ui.sparkline(root).layout(UiLayout::fixed(60.0, 16.0)).id();
    /// let price = ui.add_series(trend, "Price");
    /// ui.set_series(trend, price, &[3.0, 4.0, 3.5, 5.0]);
    /// ```
    pub fn sparkline(&mut self, parent: UiId) -> UiBuilder<'_> {
        self.add_chart(parent, UiChartOptions::sparkline())
    }

    /// Set a chart's options.
    /// ```
    /// use ponko::ui::{Ui, UiChartKind, UiChartOptions};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let chart = ui.bar_chart(root).id();
    /// ui.set_chart_options(chart, UiChartOptions::bars().with_kind(UiChartKind::StackedBar));
    /// assert_eq!(ui.chart_options(chart).unwrap().kind, UiChartKind::StackedBar);
    /// ```
    pub fn set_chart_options(&mut self, chart: UiId, options: UiChartOptions) {
        let Some(state) = self.chart_state_mut(chart) else {
            return;
        };
        state.options = options;
        let capacity = options.capacity;
        for s in &mut state.series {
            trim(s, capacity);
        }
        let legend = state.legend;
        if let Some(legend) = legend {
            let show = options.legend;
            self.restyle_data(legend, |s| {
                s.display = if show { Display::Flex } else { Display::None };
            });
        }
    }

    /// A chart's options.
    /// ```
    /// use ponko::ui::{Ui, UiChartOptions};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let chart = ui.sparkline(root).id();
    /// assert_eq!(ui.chart_options(chart), Some(UiChartOptions::sparkline()));
    /// ```
    pub fn chart_options(&self, chart: UiId) -> Option<UiChartOptions> {
        Some(self.chart_state(chart)?.options)
    }

    /// Add a series named `name` to a chart; returns its index, counted
    /// from 0. It takes the theme's next palette color
    /// ([`UiTheme::palette`](super::UiTheme::palette)), and its name shows
    /// in the legend: [`Ui::series_label`] gives that label, to give it a
    /// string table key.
    /// ```
    /// use ponko::ui::Ui;
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let chart = ui.line_chart(root).id();
    /// assert_eq!(ui.add_series(chart, "Income"), 0);
    /// assert_eq!(ui.add_series(chart, "Costs"), 1);
    /// ```
    pub fn add_series(&mut self, chart: UiId, name: impl AsRef<str>) -> usize {
        let Some(legend) = self.chart_state(chart).and_then(|s| s.legend) else {
            return usize::MAX;
        };
        let label = self.add_child(legend, UiWidget::Label, UiLayout::auto());
        self.set_text(label, name.as_ref());
        // Room for the color swatch at either end (a right-to-left
        // language puts it at the right).
        let swatch = 14.0;
        self.restyle_data(label, |s| {
            s.padding.left = length(swatch);
            s.padding.right = length(swatch);
        });
        if let Some(p) = self.paint_mut(label) {
            p.font_size *= 0.85;
        }
        let Some(state) = self.chart_state_mut(chart) else {
            return usize::MAX;
        };
        state.series.push(Series {
            label: Some(label),
            ..Default::default()
        });
        state.series.len() - 1
    }

    /// The legend label of a chart's series `series`.
    /// ```
    /// use ponko::ui::Ui;
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let chart = ui.line_chart(root).id();
    /// let gold = ui.add_series(chart, "Gold");
    /// let label = ui.series_label(chart, gold).unwrap();
    /// assert_eq!(ui.text(label), Some("Gold"));
    /// ```
    pub fn series_label(&self, chart: UiId, series: usize) -> Option<UiId> {
        self.chart_state(chart)?.series.get(series)?.label
    }

    /// Append `value` to a chart's series: the next point of a line, the
    /// next category's bar. Past [`UiChartOptions::capacity`] the oldest is
    /// dropped. Cheap enough for every tick: the chart is worked out again
    /// once, after the next layout, and makes no nodes.
    /// ```
    /// use ponko::ui::Ui;
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let chart = ui.line_chart(root).id();
    /// let gold = ui.add_series(chart, "Gold");
    /// ui.push_series(chart, gold, 10.0);
    /// ui.push_series(chart, gold, 12.5);
    /// assert_eq!(ui.series_value(chart, gold, 1), Some(12.5));
    /// ```
    pub fn push_series(&mut self, chart: UiId, series: usize, value: f64) {
        let Some(state) = self.chart_state_mut(chart) else {
            return;
        };
        let capacity = state.options.capacity;
        let Some(s) = state.series.get_mut(series) else { return };
        if capacity > 0 && s.values.capacity() < capacity {
            s.values.reserve_exact(capacity - s.values.len());
        }
        s.values.push_back(value);
        trim(s, capacity);
    }

    /// Replace a chart's series' values.
    /// ```
    /// use ponko::ui::Ui;
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let chart = ui.bar_chart(root).id();
    /// let units = ui.add_series(chart, "Units");
    /// ui.set_series(chart, units, &[3.0, 5.0, 2.0]);
    /// assert_eq!(ui.series_len(chart, units), Some(3));
    /// ```
    pub fn set_series(&mut self, chart: UiId, series: usize, values: &[f64]) {
        let Some(state) = self.chart_state_mut(chart) else {
            return;
        };
        let capacity = state.options.capacity;
        let Some(s) = state.series.get_mut(series) else { return };
        s.values.clear();
        s.dropped = 0;
        s.values.extend(values.iter().copied());
        trim(s, capacity);
    }

    /// How many values a chart's series holds.
    /// ```
    /// use ponko::ui::Ui;
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let chart = ui.line_chart(root).id();
    /// let gold = ui.add_series(chart, "Gold");
    /// assert_eq!(ui.series_len(chart, gold), Some(0));
    /// ```
    pub fn series_len(&self, chart: UiId, series: usize) -> Option<usize> {
        Some(self.chart_state(chart)?.series.get(series)?.values.len())
    }

    /// Value `index` of a chart's series, counted from the oldest it keeps.
    /// ```
    /// use ponko::ui::Ui;
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let chart = ui.line_chart(root).id();
    /// let gold = ui.add_series(chart, "Gold");
    /// ui.set_series(chart, gold, &[1.0, 2.0]);
    /// assert_eq!(ui.series_value(chart, gold, 0), Some(1.0));
    /// assert_eq!(ui.series_value(chart, gold, 2), None);
    /// ```
    pub fn series_value(&self, chart: UiId, series: usize, index: usize) -> Option<f64> {
        self.chart_state(chart)?.series.get(series)?.values.get(index).copied()
    }

    /// Set a bar chart's categories, named along its x axis.
    /// ```
    /// use ponko::ui::Ui;
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let chart = ui.bar_chart(root).id();
    /// ui.set_chart_categories(chart, ["Jan", "Feb"]);
    /// assert_eq!(ui.chart_categories(chart).map(|c| c.len()), Some(2));
    /// ```
    pub fn set_chart_categories<S: AsRef<str>>(&mut self, chart: UiId, categories: impl IntoIterator<Item = S>) {
        let Some(state) = self.chart_state_mut(chart) else {
            return;
        };
        state.categories.clear();
        state
            .categories
            .extend(categories.into_iter().map(|c| c.as_ref().to_string()));
    }

    /// A bar chart's categories.
    /// ```
    /// use ponko::ui::Ui;
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let chart = ui.bar_chart(root).id();
    /// assert_eq!(ui.chart_categories(chart), Some(&[][..]));
    /// ```
    pub fn chart_categories(&self, chart: UiId) -> Option<&[String]> {
        Some(&self.chart_state(chart)?.categories)
    }

    /// The values of a chart's y axis ticks, bottom to top, as of its last
    /// layout: nice numbers (1, 2 or 5 times a power of ten apart) that
    /// cover its values.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let chart = ui.line_chart(root).layout(UiLayout::fixed(300.0, 200.0)).id();
    /// let s = ui.add_series(chart, "Gold");
    /// ui.set_series(chart, s, &[3.0, 97.0]);
    /// ui.push_modeless(root);
    /// ui.layout(vec2(400.0, 300.0));
    /// let ticks: Vec<f64> = ui.chart_y_ticks(chart).collect();
    /// assert_eq!(ticks.first(), Some(&0.0));
    /// assert_eq!(ticks.last(), Some(&100.0));
    /// ```
    pub fn chart_y_ticks(&self, chart: UiId) -> impl Iterator<Item = f64> + '_ {
        self.chart_state(chart)
            .map_or(&[][..], |s| s.y_ticks.as_slice())
            .iter()
            .map(|t| t.value)
    }

    /// The labels of a chart's y axis ticks, bottom to top, written as the
    /// language writes numbers ([`Ui::localize`]).
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::locale::{StringTable, Strings};
    /// use ponko::ui::{Ui, UiLayout};
    /// let mut strings = Strings::default();
    /// strings.insert(StringTable::from_json(r#"{"language": "de", "decimal": ",", "group": "."}"#).unwrap());
    /// let mut ui = Ui::default();
    /// ui.localize(&strings);
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let chart = ui.line_chart(root).layout(UiLayout::fixed(300.0, 200.0)).id();
    /// let s = ui.add_series(chart, "Gold");
    /// ui.set_series(chart, s, &[0.0, 30_000.0]);
    /// ui.push_modeless(root);
    /// ui.layout(vec2(400.0, 300.0));
    /// assert_eq!(ui.chart_y_labels(chart).last(), Some("30.000"));
    /// ```
    pub fn chart_y_labels(&self, chart: UiId) -> impl Iterator<Item = &str> + '_ {
        let state = self.chart_state(chart);
        state
            .map_or(&[][..], |s| s.y_ticks.as_slice())
            .iter()
            .map(move |t| state.map_or("", |s| &s.text[t.label.0 as usize..t.label.1 as usize]))
    }

    /// The values of a line chart's x axis ticks, left to right, as of its
    /// last layout.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiChartOptions, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let options = UiChartOptions::default().with_x_start(2000.0);
    /// let chart = ui.line_chart(root).chart_options(options).layout(UiLayout::fixed(300.0, 200.0)).id();
    /// let s = ui.add_series(chart, "Gold");
    /// ui.set_series(chart, s, &[1.0; 21]);
    /// ui.push_modeless(root);
    /// ui.layout(vec2(400.0, 300.0));
    /// assert!(ui.chart_x_ticks(chart).all(|x| (2000.0..=2020.0).contains(&x)));
    /// ```
    pub fn chart_x_ticks(&self, chart: UiId) -> impl Iterator<Item = f64> + '_ {
        self.chart_state(chart)
            .map_or(&[][..], |s| s.x_ticks.as_slice())
            .iter()
            .map(|t| t.value)
    }

    /// The chart's plot, inside its axes and under its legend, in window
    /// pixels, as of its last layout.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let chart = ui.sparkline(root).layout(UiLayout::fixed(60.0, 16.0)).id();
    /// ui.push_modeless(root);
    /// ui.layout(vec2(400.0, 300.0));
    /// assert_eq!(ui.chart_plot(chart), ui.rect(chart)); // a sparkline is all plot
    /// ```
    pub fn chart_plot(&self, chart: UiId) -> Option<Rect> {
        Some(self.chart_state(chart)?.plot)
    }

    /// The value nearest `point` (window pixels) in a chart, as of its
    /// last layout: its series and its index in it (a bar chart's
    /// category). A line chart's nearest is the value at the x nearest the
    /// point, of the series whose line passes nearest it there; a bar
    /// chart's is the bar under the point (the category's nearest).
    /// `None` outside the plot.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let chart = ui.sparkline(root).layout(UiLayout::fixed(100.0, 20.0)).id();
    /// let s = ui.add_series(chart, "Gold");
    /// ui.set_series(chart, s, &[1.0, 2.0, 3.0]);
    /// ui.push_modeless(root);
    /// ui.layout(vec2(400.0, 300.0));
    /// let plot = ui.chart_plot(chart).unwrap();
    /// assert_eq!(ui.chart_point_at(chart, plot.max - vec2(1.0, 10.0)), Some((s, 2)));
    /// assert_eq!(ui.chart_point_at(chart, vec2(399.0, 299.0)), None);
    /// ```
    pub fn chart_point_at(&self, chart: UiId, point: Vec2) -> Option<(usize, usize)> {
        let state = self.chart_state(chart)?;
        let plot = state.plot;
        if !plot.contains(point) || plot.size().cmple(Vec2::ZERO).any() {
            return None;
        }
        let y_px = |v: f64| plot_y(plot, state.y, v);
        match state.options.kind {
            UiChartKind::Line => {
                let (x0, x1) = state.x;
                let step = state.options.x_step;
                let x_at = |px: f32| x0 + (x1 - x0) * f64::from((px - plot.min.x) / plot.size().x);
                // The values in the pointer's pixel column (more than one
                // when there are more values than pixels), and the nearest
                // on x when there are fewer.
                let (near, from, to) = (x_at(point.x), x_at(point.x - 0.5), x_at(point.x + 0.5));
                let mut best: Option<(f32, usize, usize)> = None;
                for (i, s) in state.series.iter().enumerate() {
                    if s.values.is_empty() || step == 0.0 || !step.is_finite() {
                        continue;
                    }
                    let last = s.values.len() - 1;
                    let index = |x: f64| {
                        let k = (x - state.options.x_start) / step - s.dropped as f64;
                        (k.max(0.0) as usize).min(last)
                    };
                    let nearest = index(near + step * 0.5);
                    let (a, b) = (index(from.min(to) + step * 0.999), index(from.max(to)));
                    let column = if a <= b {
                        a..=b.min(a + 100_000)
                    } else {
                        nearest..=nearest
                    };
                    for k in column.chain(nearest..=nearest) {
                        let v = s.values[k];
                        if !v.is_finite() {
                            continue;
                        }
                        let d = (y_px(v) - point.y).abs();
                        if best.is_none_or(|b| d < b.0) {
                            best = Some((d, i, k));
                        }
                    }
                }
                best.map(|(_, s, i)| (s, i))
            }
            UiChartKind::Bar | UiChartKind::StackedBar => {
                let count = bar_count(state);
                if count == 0 {
                    return None;
                }
                let slot = plot.size().x / count as f32;
                let category = (((point.x - plot.min.x) / slot) as usize).min(count - 1);
                let series = state.series.len();
                if series == 0 {
                    return None;
                }
                if state.options.kind == UiChartKind::Bar {
                    let inner = slot * 0.8;
                    let within = point.x - plot.min.x - category as f32 * slot - slot * 0.1;
                    let s = ((within / (inner / series as f32)).max(0.0) as usize).min(series - 1);
                    return Some((s, category));
                }
                // Stacked: the segment under the point, else the nearest.
                let mut up = 0.0;
                let mut down = 0.0;
                let mut best: Option<(f32, usize)> = None;
                for (i, s) in state.series.iter().enumerate() {
                    let v = s.values.get(category).copied().filter(|v| v.is_finite()).unwrap_or(0.0);
                    let (from, to) = if v >= 0.0 {
                        up += v;
                        (up - v, up)
                    } else {
                        down += v;
                        (down - v, down)
                    };
                    let (a, b) = (y_px(from), y_px(to));
                    let (top, bottom) = (a.min(b), a.max(b));
                    let d = if point.y < top {
                        top - point.y
                    } else if point.y > bottom {
                        point.y - bottom
                    } else {
                        0.0
                    };
                    if best.is_none_or(|b| d < b.0) {
                        best = Some((d, i));
                    }
                }
                best.map(|(_, s)| (s, category))
            }
        }
    }

    /// The value a chart shows with its tooltip: pointed at, or chosen with
    /// the arrows while it has the focus (series, index).
    /// ```
    /// use ponko::ui::Ui;
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let chart = ui.line_chart(root).id();
    /// assert_eq!(ui.chart_shown_point(chart), None);
    /// ```
    pub fn chart_shown_point(&self, chart: UiId) -> Option<(usize, usize)> {
        let state = self.chart_state(chart)?;
        state
            .hover
            .or(state.inspect.filter(|_| self.focus() == Some(chart)))
            .filter(|_| state.options.tooltip)
    }

    // ---- frame and layout ---------------------------------------------------

    /// The language's number format or direction changed: charts write
    /// their labels again.
    pub(super) fn numbers_changed(&mut self) {
        self.file_numbers_changed();
        self.mirror_all();
        for n in self.nodes.iter_mut() {
            if let Some(c) = n.extra.as_deref_mut().and_then(|e| e.chart.as_deref_mut()) {
                c.dirty = true;
            }
        }
    }

    /// What node `n` draws besides its text and paint, as a number that
    /// changes when that does: a chart's revision, a column header's
    /// arrow.
    pub(super) fn drawn_content(&self, n: &Node) -> u64 {
        match n.widget {
            UiWidget::Chart => n
                .extra
                .as_deref()
                .and_then(|e| e.chart.as_deref())
                .map_or(0, |c| c.revision),
            UiWidget::Button => self.header_content(n.id).unwrap_or(0),
            _ => 0,
        }
    }

    /// Whether a chart takes the focus: one with a tooltip, whose values
    /// the arrows step through.
    pub(super) fn chart_takes_focus(&self, n: &Node) -> bool {
        n.widget == UiWidget::Chart
            && n.extra
                .as_deref()
                .and_then(|e| e.chart.as_deref())
                .is_some_and(|c| c.options.tooltip)
    }

    /// The arrows on a focused chart: left and right step through the
    /// values, up and down through the series. True if they did.
    pub(super) fn chart_direction(&mut self, chart: UiId, steps: KeySteps) -> bool {
        let direction = steps.direction;
        let Some(state) = self.extra_mut(chart).and_then(|e| e.chart.as_deref_mut()) else {
            return false;
        };
        let len = |s: usize, state: &ChartState| state.series.get(s).map_or(0, |s| s.values.len());
        let series = state.series.len();
        if series == 0 {
            return false;
        }
        let (mut s, mut i) = state.inspect.unwrap_or((0, len(0, state).saturating_sub(1)));
        if state.inspect.is_some() {
            if direction.x > 0.0 {
                i += 1;
                if i >= len(s, state) {
                    // A held key stops at the end; the next press leaves.
                    return steps.repeated;
                }
            } else if direction.x < 0.0 {
                if i == 0 {
                    return steps.repeated;
                }
                i -= 1;
            }
            if direction.y > 0.0 && s + 1 < series {
                s += 1;
            } else if direction.y < 0.0 && s > 0 {
                s -= 1;
            } else if direction.x == 0.0 {
                return false;
            }
        }
        let n = len(s, state);
        if n == 0 {
            return false;
        }
        let point = Some((s, i.min(n - 1)));
        if state.inspect != point {
            state.inspect = point;
            state.dirty = true;
        }
        true
    }

    /// The end of each frame: tables take their choices and events, and the
    /// value under the pointer shows on its chart.
    pub(super) fn frame_data_widgets(&mut self, input: &UiInput) {
        self.frame_tables(input);
        let hovered = self.hovered;
        for i in 0..self.nodes.sought(Sought::Charts).len() {
            let chart = self.nodes.sought(Sought::Charts)[i];
            let over = hovered.is_some_and(|mut h| {
                loop {
                    if h == chart {
                        return true;
                    }
                    match self.parent(h) {
                        Some(p) => h = p,
                        None => return false,
                    }
                }
            });
            let point = if over && self.chart_state(chart).is_some_and(|s| s.options.tooltip) {
                self.chart_point_at(chart, input.pointer)
            } else {
                None
            };
            let focused = self.focus() == Some(chart);
            let same = |s: &ChartState| s.hover == point && (focused || s.inspect.is_none()) && !s.dirty;
            if self.chart_state(chart).is_none_or(same) {
                continue;
            }
            let Some(state) = self.extra_mut(chart).and_then(|e| e.chart.as_deref_mut()) else {
                continue;
            };
            if state.hover != point {
                state.hover = point;
                state.dirty = true;
            }
            if !focused && state.inspect.is_some() {
                state.inspect = None;
                state.dirty = true;
            }
            if state.dirty && state.fitted.is_some() {
                // Only the tooltip changed: written again, not refitted.
                self.sync_chart(chart, true);
            }
        }
    }

    /// After layout: each chart whose data, options or rectangle changed
    /// works out its ticks, labels and lines again.
    pub(super) fn sync_charts(&mut self) {
        for i in 0..self.nodes.sought(Sought::Charts).len() {
            let chart = self.nodes.sought(Sought::Charts)[i];
            self.sync_chart(chart, false);
        }
    }

    fn sync_chart(&mut self, chart: UiId, tip_only: bool) {
        let scale = self.scale();
        let k = self.text_pixels();
        let external = self.external_fonts;
        let fonts = self.measure.revision();
        let theme = *self.theme();
        let Some(n) = self.node(chart) else { return };
        let (rect, paint) = (n.rect, n.paint);
        let edges = self.tree.layout(n.layout).map_or([0.0; 4], |l| {
            [
                l.padding.left + l.border.left,
                l.padding.right + l.border.right,
                l.padding.top + l.border.top,
                l.padding.bottom + l.border.bottom,
            ]
        });
        let Some(state) = self.chart_state(chart) else { return };
        let legend = state.legend.filter(|_| state.options.legend);
        let fit = (rect, scale, fonts);
        if !state.dirty && state.fitted == Some(fit) && !tip_only {
            return;
        }
        let legend_bottom = legend.and_then(|l| self.rect(l)).map(|r| r.max.y);
        let rtl = self.locale.numbers.rtl;
        let font = if external { paint.font } else { Font::DEFAULT };
        let px = theme.text_size * 0.8 * k;
        // Take the state out to borrow the UI's measure beside it.
        let Some(mut state) = self.extra_mut(chart).and_then(|e| e.chart.take()) else {
            return;
        };
        if !tip_only || state.fitted != Some(fit) {
            fit_chart(
                &mut state,
                FitIn {
                    rect,
                    edges,
                    scale,
                    k,
                    px,
                    font,
                    rtl,
                    legend_bottom,
                    spacing: theme.spacing,
                    numbers: &self.locale.numbers,
                },
                &mut self.measure,
            );
            state.fitted = Some(fit);
        }
        // The tooltip's text: the series' name (its legend label's, in the
        // language shown) and the value.
        state.tip.clear();
        let shown = state
            .hover
            .or(state.inspect.filter(|_| self.focus == Some(chart)))
            .filter(|_| state.options.tooltip);
        if let Some((s, i)) = shown
            && let Some(series) = state.series.get(s)
            && let Some(&v) = series.values.get(i)
        {
            if let Some(name) = series.label.and_then(|l| self.node(l)).map(|n| n.text.as_str()) {
                state.tip.push_str(name);
                state.tip.push_str(": ");
            }
            let decimals = state.y_ticks.len().checked_sub(1).map_or(2, |_| {
                let (_, _, d) = nice_ticks(state.y.0, state.y.1, 5);
                d + 1
            });
            let ChartState { tip, plain, .. } = &mut *state;
            self.locale.numbers.write(tip, plain, v, decimals.min(6));
        }
        state.dirty = false;
        state.revision += 1;
        if let Some(e) = self.extra_mut(chart) {
            e.chart = Some(state);
        }
    }
}

/// Keeps at most `capacity` values (0: all), dropping the oldest.
fn trim(s: &mut Series, capacity: usize) {
    if capacity == 0 {
        return;
    }
    while s.values.len() > capacity {
        s.values.pop_front();
        s.dropped += 1;
    }
}

/// How many bars a bar chart has across: its categories, or its longest
/// series.
fn bar_count(state: &ChartState) -> usize {
    state
        .series
        .iter()
        .map(|s| s.values.len())
        .max()
        .unwrap_or(0)
        .max(state.categories.len())
}

/// Where value `v` is on a plot whose bottom and top are `y`.
fn plot_y(plot: Rect, (lo, hi): (f64, f64), v: f64) -> f32 {
    let t = if hi > lo { (v - lo) / (hi - lo) } else { 0.5 };
    plot.max.y - (t as f32) * plot.size().y
}

/// What a chart is fitted to.
/// `first`, `first + step` and so on up to `last`: at most 64, also when `step`
/// is too small to change numbers this large.
fn ticks_up_to(first: f64, step: f64, last: f64) -> impl Iterator<Item = f64> {
    (0..64)
        .map(move |i| first + step * f64::from(i))
        .take_while(move |v| *v <= last + step * 1e-9)
}

struct FitIn<'a> {
    rect: Rect,
    /// Padding and border, left right top bottom, in UI units.
    edges: [f32; 4],
    scale: f32,
    /// Physical pixels per UI unit (text is measured in them).
    k: f32,
    /// The labels' text size, physical pixels.
    px: f32,
    font: Font,
    rtl: bool,
    legend_bottom: Option<f32>,
    spacing: f32,
    numbers: &'a crate::locale::NumberStyle,
}

/// Works out a chart's range, ticks, labels, plot and lines for `at`.
fn fit_chart(state: &mut ChartState, at: FitIn<'_>, measure: &mut crate::text::Text) {
    let FitIn {
        rect,
        edges,
        scale,
        k,
        px,
        font,
        rtl,
        legend_bottom,
        spacing,
        numbers,
    } = at;
    let options = state.options;
    let mut content = Rect {
        min: rect.min + vec2(edges[0], edges[2]) * scale,
        max: rect.max - vec2(edges[1], edges[3]) * scale,
    };
    if let Some(bottom) = legend_bottom {
        content.min.y = (bottom + spacing * 0.5 * scale).min(content.max.y);
    }
    state.label_px = px / k * scale;
    // The y range: given, or the data's widened to nice ticks.
    let line = options.kind == UiChartKind::Line;
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    if options.kind == UiChartKind::StackedBar {
        for c in 0..bar_count(state) {
            let (mut up, mut down) = (0.0f64, 0.0f64);
            for s in &state.series {
                match s.values.get(c).copied().filter(|v| v.is_finite()) {
                    Some(v) if v >= 0.0 => up += v,
                    Some(v) => down += v,
                    None => {}
                }
            }
            (lo, hi) = (lo.min(down), hi.max(up));
        }
    } else {
        for s in &state.series {
            for &v in s.values.iter().filter(|v| v.is_finite()) {
                (lo, hi) = (lo.min(v), hi.max(v));
            }
        }
    }
    if !line {
        (lo, hi) = (lo.min(0.0), hi.max(0.0));
    }
    if lo > hi {
        (lo, hi) = (0.0, 1.0);
    }
    let rows = ((content.size().y / scale) / 36.0).clamp(2.0, 8.0) as usize;
    let (first, step, decimals) = nice_ticks(lo, hi, rows);
    state.text.clear();
    state.y_ticks.clear();
    let mut label = |state: &mut ChartState, value: f64, decimals: usize| -> Tick {
        let start = state.text.len() as u32;
        let ChartState { text, plain, .. } = state;
        numbers.write(text, plain, value, decimals);
        let end = state.text.len() as u32;
        let width = measure
            .layout(&state.text[start as usize..end as usize], font, px, false)
            .x
            / k
            * scale;
        Tick {
            value,
            label: (start, end),
            width,
        }
    };
    match options.y_range {
        Some((a, b)) if a.is_finite() && b.is_finite() && a != b => {
            state.y = (a.min(b), a.max(b));
            let (first, step, decimals) = nice_ticks(state.y.0, state.y.1, rows);
            for v in ticks_up_to(first, step, state.y.1) {
                if v >= state.y.0 - step * 1e-9 {
                    let t = label(state, v, decimals);
                    state.y_ticks.push(t);
                }
            }
        }
        _ => {
            let mut v = first;
            let mut top = first;
            while state.y_ticks.len() < 64 {
                let t = label(state, v, decimals);
                state.y_ticks.push(t);
                top = v;
                if v >= hi - step * 1e-9 {
                    break;
                }
                v = first + step * state.y_ticks.len() as f64;
            }
            state.y = (first, top.max(first + step));
        }
    }
    // Room for the y labels beside the plot and the x labels under it.
    let line_h = state.label_px;
    let gap = spacing * 0.5 * scale;
    let mut plot = content;
    if options.axes {
        let widest = state.y_ticks.iter().map(|t| t.width).fold(0.0, f32::max);
        if rtl {
            plot.max.x -= widest + gap;
        } else {
            plot.min.x += widest + gap;
        }
        plot.max.y -= line_h + gap;
        // Half a label above the top tick, so its label isn't cut.
        plot.min.y += line_h * 0.5;
    }
    plot.max = plot.max.max(plot.min);
    state.plot = plot;
    // The x range and its ticks.
    state.x_ticks.clear();
    if line {
        let (step_x, start) = (options.x_step, options.x_start);
        let (mut x0, mut x1) = (f64::INFINITY, f64::NEG_INFINITY);
        for s in state.series.iter().filter(|s| !s.values.is_empty()) {
            x0 = x0.min(start + s.dropped as f64 * step_x);
            x1 = x1.max(start + (s.dropped + s.values.len() as u64 - 1) as f64 * step_x);
        }
        if x0 > x1 {
            (x0, x1) = (start, start + step_x);
        }
        if x0 == x1 {
            x1 = x0 + step_x.abs().max(f64::EPSILON);
        }
        state.x = (x0.min(x1), x0.max(x1));
        if options.axes {
            let columns = ((plot.size().x / scale) / 90.0).clamp(2.0, 10.0) as usize;
            let (first, step, decimals) = nice_ticks(state.x.0, state.x.1, columns);
            for v in ticks_up_to(first, step, state.x.1) {
                if v >= state.x.0 - step * 1e-9 {
                    let t = label(state, v, decimals);
                    state.x_ticks.push(t);
                }
            }
        }
    } else {
        state.x = (0.0, bar_count(state) as f64);
    }
    // Each series' line in plot pixels.
    if line {
        let (w, (x0, x1)) = (plot.size().x, state.x);
        let (y0, y1) = state.y;
        let h = plot.size().y;
        for s in &mut state.series {
            let first = options.x_start + s.dropped as f64 * options.x_step;
            let x_of = |i: usize| {
                let x = first + i as f64 * options.x_step;
                (((x - x0) / (x1 - x0)) as f32 * w).clamp(0.0, w)
            };
            let y_of = |v: f64| {
                let t = if y1 > y0 { (v - y0) / (y1 - y0) } else { 0.5 };
                h - (t as f32).clamp(-0.01, 1.01) * h
            };
            downsample(s.values.iter().copied(), w, x_of, y_of, &mut s.line);
            s.tops.clear();
            if options.fill {
                let mut from = 0;
                for c in 0..w.ceil().max(0.0) as usize {
                    let top = top_at(&s.line, c as f32 + 0.5, &mut from).unwrap_or(f32::NAN);
                    s.tops.push(top);
                }
            }
        }
    }
}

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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nice_ticks_are_one_two_or_five_times_a_power_of_ten() {
        assert_eq!(nice_ticks(0.0, 97.0, 5), (0.0, 20.0, 0));
        assert_eq!(nice_ticks(3.0, 97.0, 10), (0.0, 10.0, 0));
        assert_eq!(nice_ticks(-0.3, 0.7, 5), (-0.4, 0.2, 1));
        let (first, step, decimals) = nice_ticks(1234.0, 1236.5, 5);
        assert_eq!((first, step, decimals), (1234.0, 0.5, 1));
        // One value: a range around it, not a zero step.
        let (_, step, _) = nice_ticks(5.0, 5.0, 4);
        assert!(step > 0.0);
        // Nothing finite: 0 to 1.
        assert_eq!(nice_ticks(f64::NAN, 1.0, 5), (0.0, 0.2, 1));
    }

    #[test]
    fn more_values_than_columns_keep_each_columns_extremes_in_order() {
        // 1000 values over 10 columns: each column's first, lowest, highest
        // and last.
        let values: Vec<f64> = (0..1000)
            .map(|i| if i % 100 == 37 { 50.0 } else { (i % 7) as f64 })
            .collect();
        let mut line = Vec::new();
        downsample(
            values.iter().copied(),
            10.0,
            |i| i as f32 / 100.0,
            |v| 100.0 - v as f32,
            &mut line,
        );
        assert!(line.len() <= 40, "{} points for 10 columns", line.len());
        for c in 0..10 {
            let column: Vec<f32> = line.iter().filter(|p| p.x == c as f32 + 0.5).map(|p| p.y).collect();
            // The spike (50, drawn at 50) and the lowest (0, at 100).
            assert!(column.contains(&50.0), "column {c}: {column:?}");
            assert!(column.contains(&100.0), "column {c}: {column:?}");
        }
        // Few values: each where it is.
        downsample(
            [1.0, 2.0, 3.0].into_iter(),
            100.0,
            |i| i as f32 * 50.0,
            |v| v as f32,
            &mut line,
        );
        assert_eq!(line, vec![vec2(0.0, 1.0), vec2(50.0, 2.0), vec2(100.0, 3.0)]);
    }

    #[test]
    fn a_line_has_a_top_in_every_column_it_spans() {
        let line = [vec2(0.0, 10.0), vec2(10.0, 0.0)];
        let mut from = 0;
        assert_eq!(top_at(&line, 5.0, &mut from), Some(5.0));
        assert_eq!(top_at(&line, 10.0, &mut from), Some(0.0));
        let mut from = 0;
        assert_eq!(top_at(&line, -1.0, &mut from), None);
    }
}
