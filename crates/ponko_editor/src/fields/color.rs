//! Colours: a swatch that opens a picker, and the hex code. The picker has
//! the colours used last, a pipette for anything in the window, and a
//! brightness above 1 for what glows.

use std::sync::Arc;

use eframe::egui::{
    self, Align2, Color32, ColorImage, Context, CornerRadius, CursorIcon, Id, Key, Mesh, Modifiers, Order, Popup,
    PopupCloseBehavior, Pos2, Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, TextEdit, Ui, Vec2, pos2,
};
use serde_json::{Value, json};

use super::number::{self, Number};
use super::{DIFFER, Env, FieldDef};
use crate::icons;
use crate::json::num;
use crate::schema::is_color;
use crate::theme::{self, size, space, theme};
use crate::widgets;

inventory::submit! {
    FieldDef {
        priority: 10,
        fits: |field, _| is_color(field.schema),
        own: false,
        show: |ui, field, value| {
            let mixed = field.mixed();
            show(ui, field.env, value, mixed)
        },
    }
}

// As text, `#rrggbb`: the settings of files.
inventory::submit! {
    FieldDef {
        priority: 10,
        fits: |field, value| field.schema["format"] == "color" && value.is_string(),
        own: false,
        show: |ui, field, value| {
            let mixed = field.mixed();
            let before = value.as_str().and_then(parse).unwrap_or([1.0; 4]);
            let mut color = Value::Null;
            write(&mut color, before);
            field.env.dull = true;
            let changed = show(ui, field.env, &mut color, mixed);
            field.env.dull = false;
            if changed {
                *value = hex(read(&color)).into();
            }
            changed
        },
    }
}

/// Red, green, blue and alpha; 1 is as bright as a screen gets.
pub type Rgba = [f32; 4];

/// How many of the last colours are kept.
const RECENT: usize = 20;
const WIDTH: f32 = 236.0;

/// The colour of a file, as its four parts or as text (`"#ffe9a8"`).
pub fn read(value: &Value) -> Rgba {
    if let Some(color) = value.as_str().and_then(parse) {
        return color;
    }
    ["r", "g", "b", "a"].map(|c| value[c].as_f64().unwrap_or(1.0) as f32)
}

pub fn write(value: &mut Value, color: Rgba) {
    let [r, g, b, a] = color.map(|c| num((c * 10_000.0).round() / 10_000.0));
    *value = json!({ "r": r, "g": g, "b": b, "a": a });
}

/// The colour without its brightness above 1, and that.
fn split([r, g, b, a]: Rgba) -> (Rgba, f32) {
    let most = r.max(g).max(b).max(1.0);
    ([r / most, g / most, b / most, a], most)
}

/// A colour as the picker moves it.
#[derive(Clone, Copy)]
struct Taken {
    hsv: [f32; 3],
    /// The colour without its brightness.
    base: Rgba,
    brightness: f32,
}

/// Takes `color` apart. Grey has no hue, black no saturation, and nothing
/// darker than white says how much brighter than that it was: what the
/// picker showed before stays for as long as it makes the same colour.
fn take_apart(color: Rgba, before: Option<([f32; 3], f32)>) -> Taken {
    let same = |(hsv, brightness): &([f32; 3], f32)| {
        let made = from_hsv(*hsv);
        made.iter().zip(color).all(|(a, b)| (a - b / brightness).abs() < 0.003)
    };
    if let Some((hsv, brightness)) = before.filter(same) {
        let [r, g, b, a] = color;
        let base = [r / brightness, g / brightness, b / brightness, a];
        return Taken { hsv, base, brightness };
    }
    let (base, brightness) = split(color);
    let hsv = to_hsv([base[0], base[1], base[2]]);
    Taken { hsv, base, brightness }
}

fn bytes(color: Rgba) -> [u8; 4] {
    split(color).0.map(|c| (c * 255.0).round().clamp(0.0, 255.0) as u8)
}

pub fn color32(color: Rgba) -> Color32 {
    let [r, g, b, a] = bytes(color);
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

fn opaque([r, g, b, _]: Rgba) -> Color32 {
    color32([r, g, b, 1.0])
}

pub fn hex(color: Rgba) -> String {
    match bytes(color) {
        [r, g, b, 255] => format!("#{r:02x}{g:02x}{b:02x}"),
        [r, g, b, a] => format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
    }
}

pub fn parse(text: &str) -> Option<Rgba> {
    let digits = text.trim().trim_start_matches('#');
    if !digits.is_ascii() {
        return None;
    }
    let one = |i: usize| u8::from_str_radix(digits.get(i..=i)?, 16).ok().map(|d| d * 17);
    let two = |i: usize| u8::from_str_radix(digits.get(i..i + 2)?, 16).ok();
    let bytes = match digits.len() {
        3 => [one(0)?, one(1)?, one(2)?, 255],
        6 => [two(0)?, two(2)?, two(4)?, 255],
        8 => [two(0)?, two(2)?, two(4)?, two(6)?],
        _ => return None,
    };
    Some(bytes.map(|b| f32::from(b) / 255.0))
}

/// Hue, saturation and value, each 0 to 1.
fn to_hsv([r, g, b]: [f32; 3]) -> [f32; 3] {
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let span = most - least;
    let hue = if span <= 0.0 {
        0.0
    } else if most == r {
        ((g - b) / span).rem_euclid(6.0)
    } else if most == g {
        (b - r) / span + 2.0
    } else {
        (r - g) / span + 4.0
    };
    [hue / 6.0, if most <= 0.0 { 0.0 } else { span / most }, most]
}

fn from_hsv([h, s, v]: [f32; 3]) -> [f32; 3] {
    [5.0, 3.0, 1.0].map(|n: f32| {
        let k = (n + h * 6.0).rem_euclid(6.0);
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    })
}

/// Light and dark squares, for what can be seen through.
pub fn checkers(ui: &Ui, rect: Rect) {
    let t = theme(ui);
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.rect_filled(rect, 0.0, t.text_faint);
    let side = 5.0;
    let (columns, lines) = (
        (rect.width() / side).ceil() as usize,
        (rect.height() / side).ceil() as usize,
    );
    for x in 0..columns {
        for y in (x % 2..lines).step_by(2) {
            let at = rect.min + Vec2::new(x as f32, y as f32) * side;
            painter.rect_filled(Rect::from_min_size(at, Vec2::splat(side)), 0.0, t.text_dim);
        }
    }
}

/// In place of values that aren't the same.
pub fn dash(ui: &Ui, rect: Rect, line: Stroke) {
    let t = theme(ui);
    let round = CornerRadius::same(space::ROUND - 1);
    ui.painter().rect(rect, round, t.field, line, StrokeKind::Inside);
    let font = theme::regular(size::BODY);
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, DIFFER, font, t.text_dim);
}

/// A colour as a tile: opaque on the left, as it is on the right.
fn swatch(ui: &Ui, rect: Rect, color: Rgba, line: Stroke) {
    if color[3] < 1.0 {
        checkers(ui, rect);
        ui.painter().rect_filled(rect, 0.0, color32(color));
        let left = Rect::from_min_max(rect.min, pos2(rect.center().x, rect.bottom()));
        ui.painter().rect_filled(left, 0.0, opaque(color));
    } else {
        ui.painter().rect_filled(rect, 0.0, opaque(color));
    }
    ui.painter().rect_stroke(
        rect.expand(1.0),
        CornerRadius::same(space::ROUND - 1),
        line,
        StrokeKind::Middle,
    );
}

fn show(ui: &mut Ui, env: &mut Env, value: &mut Value, mixed: bool) -> bool {
    let t = theme(ui);
    let mut color = read(value);
    let mut changed = false;
    ui.spacing_mut().item_spacing.x = space::S;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(40.0, space::ROW), Sense::click());
    let info = egui::WidgetInfo::labeled(egui::Role::ColorWell, ui.is_enabled(), hex(color));
    response.widget_info(|| info.clone());
    let hot = response.hovered() || response.has_focus();
    let line = Stroke::new(1.0, if hot { t.accent } else { t.active });
    if mixed {
        dash(ui, rect.shrink(1.0), line);
    } else {
        swatch(ui, rect.shrink(2.0), color, line);
    }

    let kept = response.id.with("open");
    let was_open = ui.data(|d| d.get_temp::<bool>(kept)).unwrap_or(false);
    let mut pipette = false;
    let shown = Popup::menu(&response)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .width(WIDTH)
        .show(|ui| {
            ui.set_width(WIDTH);
            changed |= editor(ui, env, &mut color, Some(&mut pipette));
            if pipette {
                ui.close();
            }
        });
    let open = shown.is_some();
    if was_open && !open && !pipette {
        remember(env, color);
    }
    ui.data_mut(|d| d.insert_temp(kept, open));
    if pipette {
        look(ui.ctx(), response.id);
    }
    if let Some(picked) = pick(ui.ctx(), response.id) {
        color = [picked[0], picked[1], picked[2], color[3]];
        changed = true;
        remember(env, color);
    }

    let brightness = split(color).1;
    let glow = if brightness > 1.0 && !mixed { 44.0 } else { 0.0 };
    let width = ui.available_width() - glow;
    if let Some(typed) = hex_box(ui, env, color, width, mixed) {
        // The brightness isn't part of the code: it stays.
        let [r, g, b, a] = typed;
        color = [r * brightness, g * brightness, b * brightness, a];
        changed = true;
    }
    if glow > 0.0 {
        let text = format!("×{}", number::short(f64::from(brightness)));
        ui.add_sized(
            Vec2::new(glow - space::S, space::ROW),
            egui::Label::new(RichText::new(text).size(size::SMALL).color(t.text_dim)),
        )
        .on_hover_text("Brighter than the screen's white: it glows with bloom");
    }
    if changed {
        write(value, color);
    }
    changed
}

fn remember(env: &mut Env, color: Rgba) {
    let recent = &mut env.kept.colors;
    if recent.first().is_some_and(|c| bytes(*c) == bytes(color)) {
        return;
    }
    recent.retain(|c| bytes(*c) != bytes(color));
    recent.insert(0, color);
    recent.truncate(RECENT);
}

/// The hex code; returns another one that was typed.
fn hex_box(ui: &mut Ui, env: &mut Env, color: Rgba, width: f32, mixed: bool) -> Option<Rgba> {
    let t = theme(ui);
    // The text being typed is kept until it is a colour.
    let id = ui.scope_id().with("hex");
    let kept = ui.data(|d| d.get_temp::<String>(id));
    let mut text = kept.unwrap_or_else(|| if mixed { String::new() } else { hex(color) });
    let wrong = parse(&text).is_none() && !text.is_empty();
    let edit = TextEdit::singleline(&mut text)
        .font(theme::mono(12.0))
        .hint_text(if mixed { DIFFER } else { "" })
        .text_color(if wrong { t.error } else { t.text })
        .min_size(Vec2::new(0.0, space::ROW))
        .desired_width(width)
        .margin(egui::Margin::symmetric(8, 0))
        .event_filter(super::text::KEYS)
        .align(Align2::LEFT_CENTER);
    let edit = ui.add(edit);
    if edit.gained_focus() {
        let mut state = TextEdit::load_state(ui.ctx(), edit.id).unwrap_or_default();
        let all = egui::text::CCursorRange::select_all_str(&text);
        state.cursor.set_char_range(Some(all));
        state.store(ui.ctx(), edit.id);
    }
    if super::text::escaped(ui, &edit) {
        ui.data_mut(|d| d.remove::<String>(id));
        env.cancel = true;
        return None;
    }
    let typed = parse(&text).filter(|_| edit.changed());
    if edit.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, text));
    } else {
        ui.data_mut(|d| d.remove::<String>(id));
    }
    if wrong && edit.has_focus() {
        egui::Tooltip::for_widget(&edit).show(|ui| ui.colored_label(t.error, "A code such as #f80 or #ff8800"));
    }
    typed
}

/// The whole picker, as large as `ui` is wide; whether `color` changed. A
/// click on the pipette sets `pipette`.
pub fn editor(ui: &mut Ui, env: &mut Env, color: &mut Rgba, pipette: Option<&mut bool>) -> bool {
    let t = theme(ui);
    ui.spacing_mut().item_spacing = Vec2::new(space::S, 6.0);
    let width = ui.available_width();
    let before = *color;
    let dull = env.dull;
    let id = ui.scope_id().with("hsv");
    let Taken {
        mut hsv,
        mut base,
        mut brightness,
    } = take_apart(*color, ui.data(|d| d.get_temp(id)));
    let mut picked = false;

    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 132.0), Sense::click_and_drag());
    let pure = from_hsv([hsv[0], 1.0, 1.0]);
    field_of(ui, rect, opaque([pure[0], pure[1], pure[2], 1.0]));
    if let Some(at) = pointed(&response) {
        hsv[1] = ((at.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        hsv[2] = 1.0 - ((at.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
        picked = true;
    }
    picked |= by_keys(ui, &response, |x, y| {
        hsv[1] = (hsv[1] + x).clamp(0.0, 1.0);
        hsv[2] = (hsv[2] + y).clamp(0.0, 1.0);
    });
    let at = rect.min + Vec2::new(hsv[1] * rect.width(), (1.0 - hsv[2]) * rect.height());
    let [r, g, b] = from_hsv(hsv);
    knob(ui, at, opaque([r, g, b, 1.0]), response.has_focus());

    let hue = |x: f32| {
        let [r, g, b] = from_hsv([x, 1.0, 1.0]);
        opaque([r, g, b, 1.0])
    };
    picked |= slider(ui, width, 24, &hue, &mut hsv[0]);
    if picked {
        let [r, g, b] = from_hsv(hsv);
        base = [r, g, b, base[3]];
    }
    let solid = base;
    let through = |x: f32| color32([solid[0], solid[1], solid[2], x]);
    slider(ui, width, 1, &through, &mut base[3]);

    ui.horizontal(|ui| {
        let each = (width - 3.0 * space::S) / 4.0;
        for (i, letter) in ["R", "G", "B", "A"].into_iter().enumerate() {
            let number = Number {
                whole: true,
                tag: Some((letter, t.axes.get(i).copied().unwrap_or(t.text_dim))),
                range: None,
                ..Number::between(0.0, 255.0)
            };
            let mut byte = f64::from((base[i] * 255.0).round());
            if number::edit(ui, i, each, &number, env, &mut byte) {
                base[i] = byte as f32 / 255.0;
            }
        }
    });
    ui.horizontal(|ui| {
        let button = if pipette.is_some() { 26.0 + space::S } else { 0.0 };
        if let Some(typed) = hex_box(ui, env, base, width - button, false) {
            base = typed;
        }
        if let Some(pipette) = pipette {
            *pipette = widgets::icon_button(ui, icons::EYEDROPPER, false, "Take a colour from the window").clicked();
        }
    });
    let bright = |ui: &mut Ui| {
        ui.add_sized(
            Vec2::new(72.0, space::ROW),
            egui::Label::new(RichText::new("Brightness").size(size::SMALL).color(t.text_dim)).halign(egui::Align::Min),
        )
        .on_hover_text("Above 1 it is brighter than the screen's white, and glows with bloom");
        let number = Number {
            range: Some((1.0, 10.0)),
            least: 1.0,
            ..Number::default()
        };
        let mut x = f64::from(brightness);
        let width = ui.available_width();
        if number::edit(ui, 10, width, &number, env, &mut x) {
            brightness = x as f32;
        }
    };
    if !dull {
        ui.horizontal(bright);
    }
    if !env.kept.colors.is_empty() {
        ui.label(RichText::new("Used last").size(size::SMALL).color(t.text_faint));
        ui.spacing_mut().item_spacing = Vec2::splat(4.0);
        ui.horizontal_wrapped(|ui| {
            for recent in &env.kept.colors {
                let (rect, response) = ui.allocate_exact_size(Vec2::splat(19.6), Sense::click());
                let hot = response.hovered() || response.has_focus();
                let line = Stroke::new(1.0, if hot { t.accent } else { t.active });
                swatch(ui, rect.shrink(1.5), *recent, line);
                if response.on_hover_text(hex(*recent)).clicked() {
                    (base, brightness) = split(*recent);
                }
            }
        });
    }
    ui.data_mut(|d| d.insert_temp(id, (hsv, brightness)));
    let [r, g, b, a] = base;
    *color = [r * brightness, g * brightness, b * brightness, a];
    let changed = color.iter().zip(before).any(|(a, b)| (a - b).abs() > 1e-5);
    if !changed {
        *color = before;
    }
    changed
}

fn pointed(response: &Response) -> Option<Pos2> {
    let down = response.is_pointer_button_down_on() || response.dragged();
    response.interact_pointer_pos().filter(|_| down)
}

/// Lets the arrow keys move something that has the focus.
pub fn by_keys(ui: &Ui, response: &Response, mut go: impl FnMut(f32, f32)) -> bool {
    if !response.has_focus() {
        return false;
    }
    let keys = egui::EventFilter {
        horizontal_arrows: true,
        vertical_arrows: true,
        ..egui::EventFilter::default()
    };
    ui.memory_mut(|m| m.set_focus_lock_filter(response.id, keys));
    let (x, y) = ui.input_mut(|i| {
        let mut count = |key| i.count_and_consume_key(Modifiers::NONE, key) as f32;
        (
            count(Key::ArrowRight) - count(Key::ArrowLeft),
            count(Key::ArrowUp) - count(Key::ArrowDown),
        )
    });
    if x != 0.0 || y != 0.0 {
        go(x * 0.02, y * 0.02);
        return true;
    }
    false
}

/// White to `pure` from left to right, and to black at the bottom.
fn field_of(ui: &Ui, rect: Rect, pure: Color32) {
    let mut mesh = Mesh::default();
    let clear = Color32::TRANSPARENT;
    for (left, right, bottom_left, bottom_right) in [
        (Color32::WHITE, pure, Color32::WHITE, pure),
        (clear, clear, Color32::BLACK, Color32::BLACK),
    ] {
        let first = mesh.vertices.len() as u32;
        mesh.colored_vertex(rect.left_top(), left);
        mesh.colored_vertex(rect.right_top(), right);
        mesh.colored_vertex(rect.left_bottom(), bottom_left);
        mesh.colored_vertex(rect.right_bottom(), bottom_right);
        mesh.add_triangle(first, first + 1, first + 2);
        mesh.add_triangle(first + 1, first + 3, first + 2);
    }
    ui.painter().add(Shape::mesh(mesh));
}

/// A strip that changes colour from left to right.
pub fn strip(ui: &Ui, rect: Rect, stops: &[(f32, Color32)]) {
    let mut mesh = Mesh::default();
    for (at, color) in stops {
        let x = rect.left() + rect.width() * at;
        mesh.colored_vertex(pos2(x, rect.top()), *color);
        mesh.colored_vertex(pos2(x, rect.bottom()), *color);
    }
    for i in 0..stops.len().saturating_sub(1) as u32 {
        mesh.add_triangle(i * 2, i * 2 + 1, i * 2 + 2);
        mesh.add_triangle(i * 2 + 1, i * 2 + 3, i * 2 + 2);
    }
    ui.painter().add(Shape::mesh(mesh));
}

fn knob(ui: &Ui, at: Pos2, color: Color32, focus: bool) {
    let t = theme(ui);
    let ring = if focus { t.accent } else { Color32::WHITE };
    ui.painter().circle(at, 6.5, color, Stroke::new(2.0, ring));
    ui.painter()
        .circle_stroke(at, 8.0, Stroke::new(1.0, Color32::from_black_alpha(140)));
}

fn slider(ui: &mut Ui, width: f32, parts: usize, color: &dyn Fn(f32) -> Color32, x: &mut f32) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 14.0), Sense::click_and_drag());
    if parts == 1 {
        checkers(ui, rect);
    }
    let stops: Vec<(f32, Color32)> = (0..=parts)
        .map(|i| i as f32 / parts as f32)
        .map(|at| (at, color(at)))
        .collect();
    strip(ui, rect, &stops);
    let mut changed = false;
    if let Some(at) = pointed(&response) {
        *x = ((at.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        changed = true;
    }
    changed |= by_keys(ui, &response, |by, _| *x = (*x + by).clamp(0.0, 1.0));
    let at = pos2(rect.left() + *x * rect.width(), rect.center().y);
    let [r, g, b, _] = color(*x).to_srgba_unmultiplied();
    knob(ui, at, Color32::from_rgb(r, g, b), response.has_focus());
    changed
}

// The pipette: a picture of the window is taken, and the next click takes
// the colour under it.

#[derive(Clone)]
struct Pipette {
    of: Id,
    picture: Option<Arc<ColorImage>>,
}

fn pipette() -> Id {
    Id::unique("pipette")
}

fn look(ctx: &Context, of: Id) {
    ctx.data_mut(|d| d.insert_temp(pipette(), Pipette { of, picture: None }));
    let to = ctx.clone();
    ctx.request_screenshot(move |picture| {
        let picture = Some(picture);
        to.data_mut(|d| d.insert_temp(pipette(), Pipette { of, picture }));
        to.request_repaint();
    });
}

/// Shows the pipette over the window if it is used for `of`; the colour
/// that was clicked.
fn pick(ctx: &Context, of: Id) -> Option<[f32; 3]> {
    let now = ctx.data(|d| d.get_temp::<Pipette>(pipette())).filter(|p| p.of == of)?;
    let picture = now.picture?;
    let end = || ctx.data_mut(|d| d.remove::<Pipette>(pipette()));
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        end();
        return None;
    }
    let t = theme::of(ctx);
    let window = ctx.content_rect();
    let area = egui::Area::new(of.with("pipette"))
        .order(Order::Tooltip)
        .fixed_pos(window.min);
    let picked = area
        .show(ctx, |ui| {
            let response = ui.allocate_response(window.size(), Sense::click());
            let at = ui.input(|i| i.pointer.latest_pos())?;
            let scale = ctx.pixels_per_point();
            let pixel = |at: Pos2| {
                let (x, y) = ((at.x * scale) as usize, (at.y * scale) as usize);
                let [width, height] = picture.size;
                (x < width && y < height).then(|| picture.pixels[y * width + x])
            };
            let color = pixel(at)?;
            // The pixels around it, large enough to aim at one.
            let (cells, side) = (9, 9.0);
            let glass = Vec2::splat(cells as f32 * side);
            let mut corner = at + Vec2::splat(18.0);
            if corner.x + glass.x > window.right() {
                corner.x = at.x - 18.0 - glass.x;
            }
            if corner.y + glass.y + 24.0 > window.bottom() {
                corner.y = at.y - 42.0 - glass.y;
            }
            for x in 0..cells {
                for y in 0..cells {
                    let by = Vec2::new((x - cells / 2) as f32, (y - cells / 2) as f32);
                    let color = pixel(at + by / scale).unwrap_or(t.base);
                    let cell = corner + Vec2::new(x as f32, y as f32) * side;
                    ui.painter()
                        .rect_filled(Rect::from_min_size(cell, Vec2::splat(side)), 0.0, color);
                }
            }
            let frame = Rect::from_min_size(corner, glass);
            let middle = Rect::from_center_size(frame.center(), Vec2::splat(side));
            let line = Stroke::new(1.0, t.accent);
            ui.painter().rect_stroke(middle, 0.0, line, StrokeKind::Outside);
            ui.painter()
                .rect_stroke(frame, 2.0, Stroke::new(2.0, t.raised), StrokeKind::Outside);
            let [r, g, b, _] = color.to_array().map(|c| f32::from(c) / 255.0);
            let label = Rect::from_min_size(frame.left_bottom() + Vec2::new(0.0, 2.0), Vec2::new(glass.x, 20.0));
            ui.painter().rect_filled(label, 2.0, t.raised);
            let code = hex([r, g, b, 1.0]);
            ui.painter()
                .text(label.center(), Align2::CENTER_CENTER, code, theme::mono(11.0), t.text);
            response
                .on_hover_cursor(CursorIcon::Crosshair)
                .clicked()
                .then_some([r, g, b])
        })
        .inner;
    if picked.is_some() {
        end();
    }
    ctx.request_repaint();
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_read_as_they_are_written() {
        assert_eq!(parse("#ff8800").map(hex).as_deref(), Some("#ff8800"));
        assert_eq!(parse("f80").map(hex).as_deref(), Some("#ff8800"));
        assert_eq!(parse("01020304").map(hex).as_deref(), Some("#01020304"));
        assert_eq!(parse("#ff88"), None);
        assert_eq!(parse("héllo!"), None);
        assert_eq!(hex(read(&json!("#ffe9a8"))), "#ffe9a8");
        assert_eq!(hex(read(&json!({ "r": 1.0, "g": 0.0, "b": 0.0, "a": 1.0 }))), "#ff0000");
    }

    #[test]
    fn a_colour_comes_back_from_its_hue() {
        for color in [
            [1.0, 0.5, 0.0],
            [0.2, 0.9, 0.4],
            [0.1, 0.2, 0.8],
            [0.5, 0.5, 0.5],
            [0.0; 3],
        ] {
            let again = from_hsv(to_hsv(color));
            assert!(
                again.iter().zip(color).all(|(a, b)| (a - b).abs() < 1e-4),
                "{color:?} {again:?}"
            );
        }
    }

    #[test]
    fn what_a_drag_passes_through_does_not_change_the_rest() {
        let start = [3.0, 1.5, 0.0, 0.5];
        for (part, end) in [(1, 0.0), (2, 0.0), (2, 0.3)] {
            let mut taken = take_apart(start, None);
            let first = taken.hsv[part];
            for to in [0.5, end, 0.5, first] {
                taken.hsv[part] = to;
                let [r, g, b] = from_hsv(taken.hsv).map(|c| c * taken.brightness);
                // As it is saved and read again.
                let mut value = Value::Null;
                write(&mut value, [r, g, b, start[3]]);
                taken = take_apart(read(&value), Some((taken.hsv, taken.brightness)));
            }
            let [r, g, b, a] = taken.base;
            let now = [r * taken.brightness, g * taken.brightness, b * taken.brightness, a];
            assert!(now.iter().zip(start).all(|(a, b)| (a - b).abs() < 1e-3), "{now:?}");
        }
    }

    #[test]
    fn brightness_is_apart_from_the_colour() {
        let (base, brightness) = split([4.0, 2.0, 0.0, 0.5]);
        assert_eq!((base, brightness), ([1.0, 0.5, 0.0, 0.5], 4.0));
        assert_eq!(split([0.5, 0.2, 0.0, 1.0]).1, 1.0);
    }
}
