//! Curves and gradients: numbers or colours at moments, as particles have
//! over their life. The field shows a small picture; a click opens the
//! large one with its keys, typed values and presets.

use eframe::egui::{
    self, Color32, CornerRadius, Id, Key, Modifiers, Popup, PopupCloseBehavior, Pos2, Rect, Response, RichText, Sense,
    Shape, Stroke, StrokeKind, Ui, Vec2, pos2,
};
use serde_json::{Value, json};

use super::color::{self, Rgba};
use super::number::{self, Number};
use super::{Field, FieldDef};
use crate::json::num;
use crate::schema::is_color;
use crate::theme::{size, space, theme};
use crate::{icons, widgets};

inventory::submit! {
    FieldDef {
        priority: 8,
        fits: |field, _| is_curve(field.schema),
        own: false,
        show: curve,
    }
}

inventory::submit! {
    FieldDef {
        priority: 8,
        fits: |field, _| is_gradient(field.schema),
        own: false,
        show: gradient,
    }
}

fn pair(schema: &Value) -> Option<(&Value, &Value)> {
    let free = schema["type"] == "array" && (schema["maxItems"].is_null() || schema["maxItems"] != schema["minItems"]);
    match schema["items"]["prefixItems"].as_array().filter(|_| free)?.as_slice() {
        [at, value] if at["type"] == "number" => Some((at, value)),
        _ => None,
    }
}

fn is_curve(schema: &Value) -> bool {
    pair(schema).is_some_and(|(_, value)| value["type"] == "number")
}

fn is_gradient(schema: &Value) -> bool {
    pair(schema).is_some_and(|(_, value)| is_color(value))
}

/// Whether a list is a curve or a gradient.
pub fn is_keys(schema: &Value) -> bool {
    is_curve(schema) || is_gradient(schema)
}

const WIDTH: f32 = 300.0;

fn read(value: &Value) -> Vec<(f32, &Value)> {
    let keys = value.as_array().into_iter().flatten();
    keys.filter_map(|k| Some((k.get(0)?.as_f64()? as f32, k.get(1)?)))
        .collect()
}

/// The first and the last moment shown: 0 to 1, and further if keys are.
fn span(times: impl Iterator<Item = f32>) -> (f32, f32) {
    times.fold((0.0, 1.0), |(a, b), t| (a.min(t), b.max(t)))
}

/// Where the keys of an editor are kept while it is used.
#[derive(Clone, Copy, Default)]
struct Hand {
    chosen: usize,
    dragging: bool,
    /// The axes stand still during a drag.
    low: f32,
    high: f32,
}

fn button(ui: &mut Ui, name: &str) -> (Rect, Response) {
    let width = ui.available_width();
    let (rect, response) = super::field_button(ui, width, false);
    let info = egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name);
    response.widget_info(|| info.clone());
    (rect, response)
}

fn popup(response: &Response, add: impl FnOnce(&mut Ui)) {
    Popup::menu(response)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .width(WIDTH)
        .show(|ui| {
            ui.set_width(WIDTH);
            ui.spacing_mut().item_spacing = Vec2::new(space::S, 6.0);
            add(ui);
        });
}

/// Moves key `at` of `keys` to moment `to`, past others if need be; where
/// it is then.
fn put<T>(keys: &mut Vec<(f32, T)>, at: usize, to: f32) -> usize {
    let (_, value) = keys.remove(at);
    let at = keys.partition_point(|k| k.0 < to);
    // No two at one moment.
    let clash = |keys: &Vec<(f32, T)>, t: f32| keys.iter().any(|k| (k.0 - t).abs() < 1e-4);
    let mut to = to;
    while clash(keys, to) {
        to += 0.001;
    }
    let at = at.max(keys.partition_point(|k| k.0 < to));
    keys.insert(at, (to, value));
    at
}

fn removed(ui: &Ui, response: &Response) -> bool {
    let focus = response.has_focus();
    focus
        && ui.input_mut(|i| {
            i.consume_key(Modifiers::NONE, Key::Delete) || i.consume_key(Modifiers::NONE, Key::Backspace)
        })
}

// Curves -----------------------------------------------------------------

type Curve = Vec<(f32, f32)>;

fn read_curve(value: &Value) -> Curve {
    read(value)
        .into_iter()
        .filter_map(|(t, x)| Some((t, x.as_f64()? as f32)))
        .collect()
}

fn write_curve(keys: &Curve) -> Value {
    Value::Array(keys.iter().map(|(t, x)| json!([num(*t), num(*x)])).collect())
}

/// The corners of the line, from the left edge to the right one.
fn line_of(keys: &Curve, (from, to): (f32, f32)) -> Curve {
    // Without keys nothing changes over time: 1 all along.
    let first = keys.first().map_or(1.0, |k| k.1);
    let last = keys.last().map_or(1.0, |k| k.1);
    let mut line = vec![(from, first)];
    line.extend(keys);
    line.push((to, last));
    line
}

fn low_high(keys: &Curve) -> (f32, f32) {
    let values = || keys.iter().map(|k| k.1);
    let low = values().fold(0.0, f32::min);
    let high = values().fold(
        if keys.iter().any(|k| k.1 > 0.0) || keys.is_empty() {
            0.0
        } else {
            1.0
        },
        f32::max,
    );
    let high = if keys.is_empty() { 1.0 } else { high };
    (low, if high - low < 1e-6 { low + 1.0 } else { high })
}

fn draw_line(ui: &Ui, rect: Rect, keys: &Curve, low: f32, high: f32, color: Color32) {
    let times = span(keys.iter().map(|k| k.0));
    let at = |(t, x): (f32, f32)| {
        pos2(
            rect.left() + (t - times.0) / (times.1 - times.0) * rect.width(),
            rect.bottom() - (x - low) / (high - low) * rect.height(),
        )
    };
    let line: Vec<Pos2> = line_of(keys, times).into_iter().map(at).collect();
    // What is under it, for the shape to be seen at a glance.
    let floor = at((0.0, 0f32.clamp(low, high))).y;
    let mut mesh = egui::Mesh::default();
    for (i, p) in line.iter().enumerate() {
        mesh.colored_vertex(*p, color.gamma_multiply(0.16));
        mesh.colored_vertex(pos2(p.x, floor), color.gamma_multiply(0.16));
        if i > 0 {
            let first = (i as u32 - 1) * 2;
            mesh.add_triangle(first, first + 1, first + 2);
            mesh.add_triangle(first + 1, first + 3, first + 2);
        }
    }
    ui.painter().add(Shape::mesh(mesh));
    ui.painter().add(Shape::line(line, Stroke::new(1.5, color)));
}

fn curve(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let t = theme(ui);
    let mut keys = read_curve(value);
    let (rect, response) = button(ui, "Curve");
    let (low, high) = low_high(&keys);
    if field.mixed() {
        color::dash(ui, rect, Stroke::NONE);
    } else {
        draw_line(ui, rect.shrink2(Vec2::new(6.0, 5.0)), &keys, low, high, t.accent);
    }
    let mut changed = false;
    popup(&response, |ui| changed = curve_editor(ui, field, &mut keys));
    if changed {
        *value = write_curve(&keys);
    }
    if !Popup::is_any_open(ui.ctx()) {
        response.on_hover_text("Click to change the curve");
    }
    changed
}

fn curve_editor(ui: &mut Ui, field: &mut Field, keys: &mut Curve) -> bool {
    let t = theme(ui);
    let id = ui.scope_id().with("hand");
    let mut hand = ui.data(|d| d.get_temp::<Hand>(id)).unwrap_or_default();
    let mut changed = false;
    if !hand.dragging {
        (hand.low, hand.high) = low_high(keys);
        hand.high += (hand.high - hand.low) * 0.15;
    }
    let times = span(keys.iter().map(|k| k.0));
    let (rect, response) = ui.allocate_exact_size(Vec2::new(WIDTH, 160.0), Sense::click_and_drag());
    let round = CornerRadius::same(space::ROUND);
    let line = if response.has_focus() { t.accent } else { t.line };
    ui.painter()
        .rect(rect, round, t.field, Stroke::new(1.0, line), StrokeKind::Inside);
    let plot = rect.shrink2(Vec2::new(8.0, 8.0));
    for i in 0..=4 {
        let part = i as f32 / 4.0;
        let faint = Stroke::new(1.0, t.line);
        ui.painter()
            .vline(plot.left() + plot.width() * part, plot.y_range(), faint);
        ui.painter()
            .hline(plot.x_range(), plot.top() + plot.height() * part, faint);
    }
    let (low, high) = (hand.low, hand.high);
    let at = |t: f32, x: f32| {
        pos2(
            plot.left() + (t - times.0) / (times.1 - times.0) * plot.width(),
            plot.bottom() - (x - low) / (high - low) * plot.height(),
        )
    };
    let from = |p: Pos2| {
        let t = times.0 + ((p.x - plot.left()) / plot.width()).clamp(0.0, 1.0) * (times.1 - times.0);
        let x = low + (plot.bottom() - p.y) / plot.height() * (high - low);
        ((t * 1000.0).round() / 1000.0, (x * 1000.0).round() / 1000.0)
    };
    let near = |keys: &Curve, p: Pos2| {
        let far = |i: usize| at(keys[i].0, keys[i].1).distance(p);
        (0..keys.len())
            .filter(|&i| far(i) < 10.0)
            .min_by(|a, b| far(*a).total_cmp(&far(*b)))
    };
    let pointer = response.interact_pointer_pos();
    if response.is_pointer_button_down_on()
        && ui.input(|i| i.pointer.any_pressed())
        && let Some(p) = pointer
    {
        response.request_focus();
        if let Some(i) = near(keys, p) {
            hand.chosen = i;
            hand.dragging = true;
        } else if plot.expand(8.0).contains(p) {
            let (t, x) = from(p);
            keys.push((f32::MAX, x));
            hand.chosen = put(keys, keys.len() - 1, t);
            hand.dragging = true;
            changed = true;
        }
    } else if hand.dragging
        && response.dragged()
        && let Some(p) = pointer
        && hand.chosen < keys.len()
    {
        let (t, x) = from(p);
        // Below nothing only if it already goes there.
        keys[hand.chosen].1 = if low >= 0.0 { x.max(0.0) } else { x };
        hand.chosen = put(keys, hand.chosen, t);
        changed = true;
    }
    if !ui.input(|i| i.pointer.primary_down()) {
        hand.dragging = false;
    }
    if (response.double_clicked() || removed(ui, &response)) && hand.chosen < keys.len() {
        keys.remove(hand.chosen);
        hand.chosen = hand.chosen.min(keys.len().saturating_sub(1));
        changed = true;
    }
    draw_line(ui, plot, keys, low, high, t.accent);
    for (i, k) in keys.iter().enumerate() {
        let fill = if i == hand.chosen { t.accent } else { t.panel };
        ui.painter().circle(at(k.0, k.1), 4.5, fill, Stroke::new(1.5, t.accent));
    }
    response.on_hover_cursor(egui::CursorIcon::Crosshair);
    changed |= typed(ui, field, keys, &mut hand, |ui, field, x, width| {
        let schema = pair(field.schema).map_or(&Value::Null, |(_, value)| value);
        let mut wide = f64::from(*x);
        let changed = number::edit(ui, 1, width, &Number::of(schema, field.schema), field.env, &mut wide);
        *x = wide as f32;
        changed
    });
    // The presets keep how high it goes.
    let high = keys.iter().map(|k| k.1).fold(0.0, f32::max);
    let high = if high > 0.0 { high } else { 1.0 };
    let shapes: [(&str, &[(f32, f32)]); 7] = [
        ("Always the same", &[(0.0, 1.0)]),
        ("Grows", &[(0.0, 0.0), (1.0, 1.0)]),
        ("Shrinks", &[(0.0, 1.0), (1.0, 0.0)]),
        (
            "Comes and goes",
            &[(0.0, 0.0), (0.25, 0.7), (0.5, 1.0), (0.75, 0.7), (1.0, 0.0)],
        ),
        (
            "Begins slowly",
            &[(0.0, 0.0), (0.25, 0.06), (0.5, 0.25), (0.75, 0.56), (1.0, 1.0)],
        ),
        (
            "Ends slowly",
            &[(0.0, 0.0), (0.25, 0.44), (0.5, 0.75), (0.75, 0.94), (1.0, 1.0)],
        ),
        (
            "Appears, stays, fades",
            &[(0.0, 0.0), (0.15, 1.0), (0.7, 1.0), (1.0, 0.0)],
        ),
    ];
    ui.horizontal(|ui| {
        let each = (WIDTH - space::S * 6.0) / 7.0;
        for (name, shape) in shapes {
            let (rect, response) = super::field_button(ui, each, false);
            let shape: Curve = shape.to_vec();
            draw_line(ui, rect.shrink2(Vec2::new(5.0, 6.0)), &shape, 0.0, 1.0, t.text_dim);
            if response.on_hover_text(name).clicked() {
                *keys = shape.into_iter().map(|(t, x)| (t, x * high)).collect();
                hand.chosen = 0;
                changed = true;
            }
        }
    });
    hint(ui, "Click to add a key, double-click to take one out");
    ui.data_mut(|d| d.insert_temp(id, hand));
    changed
}

fn hint(ui: &mut Ui, text: &str) {
    let t = theme(ui);
    ui.label(RichText::new(text).size(size::SMALL).color(t.text_faint));
}

/// The chosen key as numbers, and the buttons for it.
fn typed<T: Clone>(
    ui: &mut Ui,
    field: &mut Field,
    keys: &mut Vec<(f32, T)>,
    hand: &mut Hand,
    value: impl FnOnce(&mut Ui, &mut Field, &mut T, f32) -> bool,
) -> bool {
    let t = theme(ui);
    let mut changed = false;
    if hand.chosen >= keys.len() {
        return false;
    }
    let count = keys.len();
    ui.horizontal(|ui| {
        let chosen = hand.chosen;
        if widgets::icon_button(ui, icons::CARET_LEFT, false, "The key before").clicked() {
            hand.chosen = (chosen + count - 1) % count;
        }
        if widgets::icon_button(ui, icons::CARET_RIGHT, false, "The next key").clicked() {
            hand.chosen = (chosen + 1) % count;
        }
        let small = |text: &str| RichText::new(text).size(size::SMALL).color(t.text_dim);
        ui.label(small("At"));
        let mut at = f64::from(keys[chosen].0);
        if number::edit(ui, 0, 70.0, &Number::default(), field.env, &mut at) {
            hand.chosen = put(keys, chosen, at as f32);
            changed = true;
        }
        let width = ui.available_width() - 30.0;
        if let Some(key) = keys.get_mut(hand.chosen.min(count - 1)) {
            changed |= value(ui, field, &mut key.1, width);
        }
        if widgets::icon_button(ui, icons::TRASH, false, "Take this key out").clicked() {
            keys.remove(hand.chosen.min(count - 1));
            hand.chosen = 0;
            changed = true;
        }
    });
    changed
}

// Gradients --------------------------------------------------------------

type Gradient = Vec<(f32, Rgba)>;

fn read_gradient(value: &Value) -> Gradient {
    read(value).into_iter().map(|(t, c)| (t, color::read(c))).collect()
}

fn write_gradient(keys: &Gradient) -> Value {
    let key = |(t, c): &(f32, Rgba)| {
        let mut color = Value::Null;
        color::write(&mut color, *c);
        json!([num(*t), color])
    };
    Value::Array(keys.iter().map(key).collect())
}

/// The colour at moment `t`.
fn sample(keys: &Gradient, t: f32) -> Rgba {
    let i = keys.partition_point(|k| k.0 <= t);
    match (i.checked_sub(1).and_then(|i| keys.get(i)), keys.get(i)) {
        (Some(a), Some(b)) => {
            let part = (t - a.0) / (b.0 - a.0);
            std::array::from_fn(|i| a.1[i] + (b.1[i] - a.1[i]) * part)
        }
        (Some(only), None) | (None, Some(only)) => only.1,
        (None, None) => [1.0; 4],
    }
}

fn bar(ui: &Ui, rect: Rect, keys: &Gradient) {
    let times = span(keys.iter().map(|k| k.0));
    color::checkers(ui, rect);
    let at = |t: f32| (t - times.0) / (times.1 - times.0);
    let mut stops = vec![(0.0, color::color32(sample(keys, times.0)))];
    stops.extend(keys.iter().map(|k| (at(k.0), color::color32(k.1))));
    stops.push((1.0, color::color32(sample(keys, times.1))));
    color::strip(ui, rect, &stops);
}

fn gradient(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let mut keys = read_gradient(value);
    let (rect, response) = button(ui, "Gradient");
    if field.mixed() {
        color::dash(ui, rect, Stroke::NONE);
    } else {
        bar(ui, rect.shrink(3.0), &keys);
    }
    let mut changed = false;
    popup(&response, |ui| changed = gradient_editor(ui, field, &mut keys));
    if changed {
        *value = write_gradient(&keys);
    }
    if !Popup::is_any_open(ui.ctx()) {
        response.on_hover_text("Click to change the colours");
    }
    changed
}

fn gradient_editor(ui: &mut Ui, field: &mut Field, keys: &mut Gradient) -> bool {
    let t = theme(ui);
    let id: Id = ui.scope_id().with("hand");
    let mut hand = ui.data(|d| d.get_temp::<Hand>(id)).unwrap_or_default();
    let mut changed = false;
    let times = span(keys.iter().map(|k| k.0));
    let (rect, response) = ui.allocate_exact_size(Vec2::new(WIDTH, 46.0), Sense::click_and_drag());
    let strip = Rect::from_min_max(
        rect.min + Vec2::new(6.0, 0.0),
        pos2(rect.right() - 6.0, rect.top() + 28.0),
    );
    bar(ui, strip, keys);
    let line = Stroke::new(1.0, if response.has_focus() { t.accent } else { t.line });
    ui.painter().rect_stroke(strip, 0.0, line, StrokeKind::Outside);
    let x_of = |at: f32| strip.left() + (at - times.0) / (times.1 - times.0) * strip.width();
    let t_of = |x: f32| {
        let part = ((x - strip.left()) / strip.width()).clamp(0.0, 1.0);
        ((times.0 + part * (times.1 - times.0)) * 1000.0).round() / 1000.0
    };
    let pointer = response.interact_pointer_pos();
    if response.is_pointer_button_down_on()
        && ui.input(|i| i.pointer.any_pressed())
        && let Some(p) = pointer
    {
        response.request_focus();
        let far = |i: usize| (x_of(keys[i].0) - p.x).abs();
        let near = (0..keys.len())
            .filter(|&i| far(i) < 8.0)
            .min_by(|a, b| far(*a).total_cmp(&far(*b)));
        hand.dragging = true;
        if let Some(i) = near {
            hand.chosen = i;
        } else {
            let at = t_of(p.x);
            keys.push((f32::MAX, sample(keys, at)));
            hand.chosen = put(keys, keys.len() - 1, at);
            changed = true;
        }
    } else if hand.dragging
        && response.dragged()
        && let Some(p) = pointer
        && hand.chosen < keys.len()
    {
        hand.chosen = put(keys, hand.chosen, t_of(p.x));
        changed = true;
    }
    if !ui.input(|i| i.pointer.primary_down()) {
        hand.dragging = false;
    }
    if (response.double_clicked() || removed(ui, &response)) && hand.chosen < keys.len() {
        keys.remove(hand.chosen);
        hand.chosen = hand.chosen.min(keys.len().saturating_sub(1));
        changed = true;
    }
    for (i, k) in keys.iter().enumerate() {
        let x = x_of(k.0);
        let on = i == hand.chosen;
        let line = Stroke::new(if on { 2.0 } else { 1.0 }, if on { t.accent } else { t.text_dim });
        let [r, g, b, _] = k.1;
        let tip = pos2(x, strip.bottom() + 1.0);
        let points = [(0.0, 0.0), (6.0, 6.0), (6.0, 16.0), (-6.0, 16.0), (-6.0, 6.0)];
        let points = points.map(|(x, y)| tip + Vec2::new(x, y)).to_vec();
        ui.painter()
            .add(Shape::convex_polygon(points, color::color32([r, g, b, 1.0]), line));
    }
    changed |= typed(ui, field, keys, &mut hand, |ui, _, color, width| {
        let text = RichText::new(color::hex(*color))
            .font(crate::theme::mono(12.0))
            .color(t.text_dim);
        ui.add_sized(Vec2::new(width, space::ROW), egui::Label::new(text));
        false
    });
    if let Some(key) = keys.get_mut(hand.chosen) {
        // Another key has another hue, also if it is grey.
        ui.push_id(hand.chosen, |ui| {
            changed |= color::editor(ui, field.env, &mut key.1, None)
        });
    }
    ui.horizontal(|ui| {
        if widgets::small_button(ui, "Turn Around").clicked() {
            for key in keys.iter_mut() {
                key.0 = times.0 + times.1 - key.0;
            }
            keys.reverse();
            changed = true;
        }
        if widgets::small_button(ui, "Fade Out").clicked() {
            let end = sample(keys, times.1);
            keys.retain(|k| k.0 < times.1);
            if keys.is_empty() {
                keys.push((times.0, [end[0], end[1], end[2], 1.0]));
            }
            keys.push((times.1, [end[0], end[1], end[2], 0.0]));
            changed = true;
        }
    });
    hint(ui, "Click the bar to add a colour, double-click one to take it out");
    ui.data_mut(|d| d.insert_temp(id, hand));
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_stay_in_order_however_they_are_moved() {
        let mut keys = vec![(0.0, 'a'), (0.5, 'b'), (1.0, 'c')];
        assert_eq!(put(&mut keys, 0, 0.7), 1);
        assert_eq!(keys.iter().map(|k| k.1).collect::<String>(), "bac");
        let at = put(&mut keys, 0, 0.7);
        assert!(keys.windows(2).all(|w| w[0].0 < w[1].0), "never two at once: {keys:?}");
        assert_eq!(keys[at].1, 'b');
    }

    #[test]
    fn a_gradient_is_mixed_between_its_keys() {
        let keys = vec![(0.0, [0.0, 0.0, 0.0, 1.0]), (1.0, [1.0, 0.0, 0.0, 0.0])];
        assert_eq!(sample(&keys, 0.5), [0.5, 0.0, 0.0, 0.5]);
        assert_eq!(sample(&keys, 9.0), [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(sample(&Vec::new(), 0.5), [1.0; 4]);
        let schema =
            json!({ "type": "array", "items": { "prefixItems": [{ "type": "number" }, { "type": "number" }] } });
        assert!(is_curve(&schema) && !is_gradient(&schema));
    }
}
