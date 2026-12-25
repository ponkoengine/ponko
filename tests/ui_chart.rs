//! Charts, driven headless: their nice ticks and the language's numbers,
//! appending every tick without new nodes, min/max downsampling of more
//! values than pixels, finding the value under the pointer (and with the
//! arrows), right-to-left axes and what assistive technology sees.
use ponko::locale::{StringTable, Strings};
use ponko::prelude::*;
use ponko::ui::{Ui, UiChartKind, UiChartOptions, UiId, UiInput, UiLayout, UiRole, UiTheme};

const VIEW: Vec2 = Vec2::new(640.0, 480.0);

fn screen() -> (Ui, UiId) {
    let mut ui = Ui::default();
    let root = ui.root().layout(UiLayout::fill().padding(10.0)).id();
    ui.push_modeless(root);
    (ui, root)
}

fn idle(ui: &mut Ui) {
    ui.frame(VIEW, &UiInput::default());
    ui.events().for_each(drop);
}

fn hover(ui: &mut Ui, at: Vec2) {
    ui.frame(
        VIEW,
        &UiInput {
            pointer: at,
            ..Default::default()
        },
    );
}

fn ticks(ui: &Ui, chart: UiId) -> Vec<f64> {
    ui.chart_y_ticks(chart).collect()
}

#[test]
fn y_ticks_are_nice_numbers_that_cover_the_values() {
    let (mut ui, root) = screen();
    let chart = ui.line_chart(root).layout(UiLayout::fixed(400.0, 240.0)).id();
    let s = ui.add_series(chart, "Gold");
    ui.set_series(chart, s, &[13.0, 87.0, 42.0]);
    idle(&mut ui);
    let t = ticks(&ui, chart);
    assert!(t.len() >= 3, "{t:?}");
    assert!(t[0] <= 13.0 && *t.last().unwrap() >= 87.0, "{t:?}");
    let step = t[1] - t[0];
    for pair in t.windows(2) {
        assert!((pair[1] - pair[0] - step).abs() < 1e-9, "{t:?}");
    }
    // 1, 2 or 5 times a power of ten.
    let power = 10f64.powf(step.log10().floor());
    let mantissa = (step / power).round();
    assert!([1.0, 2.0, 5.0, 10.0].contains(&mantissa), "step {step}");
    // Small fractions get decimals; a bar chart starts at 0.
    ui.set_series(chart, s, &[0.012, 0.047]);
    idle(&mut ui);
    let labels: Vec<String> = ui.chart_y_labels(chart).map(str::to_string).collect();
    assert!(labels.iter().all(|l| l.starts_with("0.0")), "{labels:?}");
    let bars = ui.bar_chart(root).layout(UiLayout::fixed(200.0, 160.0)).id();
    let b = ui.add_series(bars, "Units");
    ui.set_series(bars, b, &[30.0, 50.0]);
    idle(&mut ui);
    assert_eq!(ticks(&ui, bars).first(), Some(&0.0));
    // Negative values go below 0.
    ui.set_series(bars, b, &[-30.0, 50.0]);
    idle(&mut ui);
    assert!(ticks(&ui, bars)[0] <= -30.0);
    // A fixed range is kept.
    ui.set_chart_options(chart, UiChartOptions::default().with_y_range(Some((0.0, 1.0))));
    ui.set_series(chart, s, &[0.25, 0.5]);
    idle(&mut ui);
    let t = ticks(&ui, chart);
    assert_eq!((t[0], *t.last().unwrap()), (0.0, 1.0));
}

#[test]
fn axis_numbers_are_written_as_the_language_writes_them() {
    let (mut ui, root) = screen();
    let chart = ui.line_chart(root).layout(UiLayout::fixed(400.0, 240.0)).id();
    let s = ui.add_series(chart, "Gold");
    ui.set_series(chart, s, &[0.0, 1_500_000.0]);
    idle(&mut ui);
    assert_eq!(ui.chart_y_labels(chart).last(), Some("1500000"));
    let mut strings = Strings::default();
    strings.insert(StringTable::from_json(r#"{"language": "de", "decimal": ",", "group": "."}"#).unwrap());
    ui.localize(&strings);
    idle(&mut ui);
    assert_eq!(ui.chart_y_labels(chart).last(), Some("1.500.000"));
    ui.set_series(chart, s, &[0.5, 2.5]);
    idle(&mut ui);
    assert!(
        ui.chart_y_labels(chart).any(|l| l == "1,5"),
        "{:?}",
        ui.chart_y_labels(chart).collect::<Vec<_>>()
    );
}

#[test]
fn appending_every_tick_scrolls_without_new_nodes() {
    let (mut ui, root) = screen();
    let options = UiChartOptions::default().with_capacity(100).with_x_start(0.0);
    let chart = ui
        .line_chart(root)
        .chart_options(options)
        .layout(UiLayout::fixed(400.0, 240.0))
        .id();
    let a = ui.add_series(chart, "Income");
    let b = ui.add_series(chart, "Costs");
    idle(&mut ui);
    let nodes = ui.accessibility_tree().nodes().len();
    for tick in 0..250 {
        ui.push_series(chart, a, tick as f64);
        ui.push_series(chart, b, (tick / 2) as f64);
        idle(&mut ui);
    }
    assert_eq!(ui.accessibility_tree().nodes().len(), nodes);
    assert_eq!(ui.series_len(chart, a), Some(100));
    assert_eq!(ui.series_value(chart, a, 0), Some(150.0));
    // The x axis moved on with the dropped values: its ticks are in 150..=249.
    let x: Vec<f64> = ui.chart_x_ticks(chart).collect();
    assert!(x.iter().all(|x| (150.0..=249.0).contains(x)), "{x:?}");
    assert!(!x.is_empty());
}

#[test]
fn more_values_than_pixels_find_each_columns_extremes() {
    let (mut ui, root) = screen();
    let chart = ui
        .line_chart(root)
        .chart_options(UiChartOptions::sparkline().with_tooltip(true))
        .layout(UiLayout::fixed(200.0, 100.0))
        .id();
    let s = ui.add_series(chart, "Load");
    // 100,000 values of 0 with one spike of 1 at 70,000.
    let mut values = vec![0.0; 100_000];
    values[70_000] = 1.0;
    ui.set_series(chart, s, &values);
    idle(&mut ui);
    let plot = ui.chart_plot(chart).unwrap();
    // The spike's column (70% across) reaches the top.
    let x = plot.min.x + plot.size().x * 0.7;
    let top = vec2(x, plot.min.y + 2.0);
    assert_eq!(ui.chart_point_at(chart, top), Some((s, 70_000)));
}

#[test]
fn the_pointer_finds_the_nearest_value_and_shows_it() {
    let (mut ui, root) = screen();
    let chart = ui.line_chart(root).layout(UiLayout::fixed(400.0, 240.0)).id();
    let high = ui.add_series(chart, "High");
    let low = ui.add_series(chart, "Low");
    ui.set_series(chart, high, &[90.0, 95.0, 100.0, 95.0, 90.0]);
    ui.set_series(chart, low, &[10.0, 5.0, 0.0, 5.0, 10.0]);
    idle(&mut ui);
    let plot = ui.chart_plot(chart).unwrap();
    // Near the top of the middle: the high series' third value.
    let at = vec2(plot.center().x + 3.0, plot.min.y + 10.0);
    assert_eq!(ui.chart_point_at(chart, at), Some((high, 2)));
    let at = vec2(plot.min.x + plot.size().x * 0.25 + 2.0, plot.max.y - 10.0);
    assert_eq!(ui.chart_point_at(chart, at), Some((low, 1)));
    // Outside the plot: nothing.
    assert_eq!(ui.chart_point_at(chart, plot.min - vec2(5.0, 5.0)), None);
    // Pointing at it shows it.
    hover(&mut ui, at);
    assert_eq!(ui.chart_shown_point(chart), Some((low, 1)));
    hover(&mut ui, vec2(630.0, 470.0));
    assert_eq!(ui.chart_shown_point(chart), None);
}

#[test]
fn bars_are_found_by_category_and_series() {
    let (mut ui, root) = screen();
    let chart = ui.bar_chart(root).layout(UiLayout::fixed(400.0, 240.0)).id();
    ui.set_chart_categories(chart, ["Q1", "Q2", "Q3", "Q4"]);
    let a = ui.add_series(chart, "North");
    let b = ui.add_series(chart, "South");
    ui.set_series(chart, a, &[10.0, 20.0, 30.0, 40.0]);
    ui.set_series(chart, b, &[40.0, 30.0, 20.0, 10.0]);
    idle(&mut ui);
    let plot = ui.chart_plot(chart).unwrap();
    let slot = plot.size().x / 4.0;
    // Q3's second bar: right of the slot's middle.
    let at = vec2(plot.min.x + slot * 2.0 + slot * 0.7, plot.max.y - 4.0);
    assert_eq!(ui.chart_point_at(chart, at), Some((b, 2)));
    let at = vec2(plot.min.x + slot * 0.3, plot.max.y - 4.0);
    assert_eq!(ui.chart_point_at(chart, at), Some((a, 0)));
    // Stacked: the segment under the point.
    ui.set_chart_options(chart, UiChartOptions::bars().with_kind(UiChartKind::StackedBar));
    idle(&mut ui);
    let plot = ui.chart_plot(chart).unwrap();
    let ticks = ticks(&ui, chart);
    let top = *ticks.last().unwrap();
    // Q1 is 10 of North under 40 of South: 45 is South's.
    let y = plot.max.y - (45.0 / top) as f32 * plot.size().y;
    assert_eq!(ui.chart_point_at(chart, vec2(plot.min.x + slot * 0.5, y)), Some((b, 0)));
    let y = plot.max.y - (5.0 / top) as f32 * plot.size().y;
    assert_eq!(ui.chart_point_at(chart, vec2(plot.min.x + slot * 0.5, y)), Some((a, 0)));
}

#[test]
fn the_arrows_step_through_a_focused_charts_values() {
    let (mut ui, root) = screen();
    let chart = ui.line_chart(root).layout(UiLayout::fixed(400.0, 240.0)).id();
    let a = ui.add_series(chart, "Income");
    let b = ui.add_series(chart, "Costs");
    ui.set_series(chart, a, &[1.0, 2.0, 3.0]);
    ui.set_series(chart, b, &[3.0, 2.0, 1.0]);
    idle(&mut ui);
    assert!(ui.set_focus(chart));
    let arrow = |x: f32, y: f32| UiInput {
        direction: vec2(x, y),
        ..Default::default()
    };
    // The first arrow shows the newest value of the first series.
    ui.frame(VIEW, &arrow(-1.0, 0.0));
    assert_eq!(ui.chart_shown_point(chart), Some((a, 2)));
    ui.frame(VIEW, &arrow(-1.0, 0.0));
    assert_eq!(ui.chart_shown_point(chart), Some((a, 1)));
    // Down: the next series, the same value.
    ui.frame(VIEW, &arrow(0.0, 1.0));
    assert_eq!(ui.chart_shown_point(chart), Some((b, 1)));
    // Past the newest value: a held key stops, the next press leaves.
    let below = ui.button(root, "Below").id();
    idle(&mut ui);
    ui.set_focus(chart);
    ui.frame(VIEW, &arrow(1.0, 0.0));
    assert_eq!(ui.chart_shown_point(chart), Some((b, 2)));
    idle(&mut ui);
    ui.frame(VIEW, &arrow(1.0, 0.0));
    assert_eq!(ui.focus(), Some(below));
    // A sparkline has no tooltip and takes no focus.
    let spark = ui.sparkline(root).layout(UiLayout::fixed(60.0, 16.0)).id();
    idle(&mut ui);
    assert!(!ui.set_focus(spark));
}

#[test]
fn a_right_to_left_language_puts_the_numbers_at_the_right() {
    let (mut ui, root) = screen();
    let chart = ui.line_chart(root).layout(UiLayout::fixed(400.0, 240.0)).id();
    let s = ui.add_series(chart, "Gold");
    ui.set_series(chart, s, &[1.0, 2.0]);
    idle(&mut ui);
    let rect = ui.rect(chart).unwrap();
    let ltr = ui.chart_plot(chart).unwrap();
    assert!(ltr.min.x > rect.min.x + 4.0);
    let mut strings = Strings::default();
    strings.insert(StringTable::from_json(r#"{"language": "he", "direction": "rtl"}"#).unwrap());
    ui.localize(&strings);
    idle(&mut ui);
    // The whole screen is mirrored, so the chart is at another place.
    let rect = ui.rect(chart).unwrap();
    let rtl = ui.chart_plot(chart).unwrap();
    assert_eq!(rtl.min.x, rect.min.x);
    assert!(rtl.max.x < rect.max.x - 4.0);
}

#[test]
fn series_take_the_themes_palette_and_name_the_legend() {
    let (mut ui, root) = screen();
    ui.set_theme(UiTheme::light());
    let chart = ui
        .line_chart(root)
        .layout(UiLayout::fixed(400.0, 240.0))
        .accessible_name("Income")
        .id();
    let s = ui.add_series(chart, "Gold");
    idle(&mut ui);
    let tree = ui.accessibility_tree();
    let node = tree.get(chart).unwrap();
    assert_eq!((node.role, node.name.as_str()), (UiRole::Chart, "Income"));
    let label = ui.series_label(chart, s).unwrap();
    assert_eq!(tree.get(label).unwrap().name, "Gold");
    // The palette's colors are told apart.
    let p = UiTheme::dark().palette;
    for i in 0..p.len() {
        for j in i + 1..p.len() {
            assert_ne!(p[i], p[j]);
        }
    }
    // The legend's entry takes a string table key like any label.
    let mut strings = Strings::default();
    strings.insert(StringTable::from_json(r#"{"language": "fr", "strings": {"gold": "Or"}}"#).unwrap());
    ui.set_text_key(label, "gold", &[]);
    ui.localize(&strings);
    assert_eq!(ui.text(label), Some("Or"));
}
