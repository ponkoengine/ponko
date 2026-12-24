//! Numbers: drag to change them (Shift finer, Control in steps), click to
//! type one or a sum, arrow keys to step. With a range, the field is the
//! slider.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, EventFilter, Id, Key, Margin, Modifiers, Rect, Response, Sense,
    Stroke, StrokeKind, TextEdit, Ui, Vec2, pos2,
};
use serde_json::{Value, json};

use super::sums::{self, Op};
use super::{Env, Field, FieldDef};
use crate::json::num;
use crate::many::{Ends, Go, How};
use crate::theme::{self, size, space, theme};

inventory::submit! {
    FieldDef {
        priority: 0,
        fits: |field, value| matches!(field.kind(), "number" | "integer") || (field.kind().is_empty() && value.is_number()),
        own: false,
        show,
    }
}

inventory::submit! {
    FieldDef {
        priority: 10,
        fits: |field, _| field.kind() == "number" && is_angle(field),
        own: false,
        show: angle,
    }
}

/// Whether a field's numbers are radians.
pub fn is_angle(field: &Field) -> bool {
    let name = field.name();
    field.schema["x-ponko-angle"] == true || name == "rotation" || name == "angle" || name.ends_with("_angle")
}

/// What is known about a number.
#[derive(Debug, Clone)]
pub struct Number {
    pub whole: bool,
    /// What it can't leave.
    pub least: f64,
    pub most: f64,
    /// What it usually is within, for a slider.
    pub range: Option<(f64, f64)>,
    pub unit: String,
    /// Saved in radians, shown in degrees.
    pub angle: bool,
    /// A letter before it, as X.
    pub tag: Option<(&'static str, Color32)>,
    /// Where it is in its component, if a change to it can be made to each
    /// of the selected entities by its own number.
    pub path: Option<String>,
    /// The selected entities have different ones.
    pub mixed: bool,
    /// Those they have, if so.
    pub ends: Option<Ends>,
}

impl Default for Number {
    fn default() -> Self {
        Self {
            whole: false,
            least: f64::NEG_INFINITY,
            most: f64::INFINITY,
            range: None,
            unit: String::new(),
            angle: false,
            tag: None,
            path: None,
            mixed: false,
            ends: None,
        }
    }
}

impl Number {
    /// The number described by `schema`; notes it lacks are looked for in
    /// `around`, the list it is in.
    pub fn of(schema: &Value, around: &Value) -> Self {
        let note = |key: &str| {
            if schema[key].is_null() {
                &around[key]
            } else {
                &schema[key]
            }
        };
        let limit = |key: &str| note(key).as_f64();
        let (least, most) = (limit("minimum"), limit("maximum"));
        let range = note("x-ponko-range");
        let whole = schema["type"] == "integer";
        let range = match (range[0].as_f64().or(least), range[1].as_f64().or(most)) {
            (Some(from), Some(to)) if from < to && (!whole || !range.is_null()) => Some((from, to)),
            _ => None,
        };
        Self {
            whole,
            least: least.unwrap_or(f64::NEG_INFINITY),
            most: most.unwrap_or(f64::INFINITY),
            range,
            unit: note("x-ponko-unit").as_str().unwrap_or("").to_string(),
            angle: note("x-ponko-angle") == true,
            ..Self::default()
        }
    }

    /// The number at `path` of the selected entities.
    pub fn at(mut self, env: &Env, path: String) -> Self {
        self.mixed = env.mixed.is(&path);
        self.ends = env.mixed.ends(&path);
        self.path = Some(path);
        self
    }

    /// Notes that each of the selected entities is changed by `op`.
    fn each(&self, env: &mut Env, op: Op, go: Go) {
        if let Some(path) = &self.path {
            let number = self.clone();
            env.how.insert(path.clone(), How::Each { op, number, go });
        }
    }

    pub fn degrees(mut self) -> Self {
        self.angle = true;
        self.unit = "°".into();
        self
    }

    pub fn between(least: f64, most: f64) -> Self {
        Self {
            least,
            most,
            range: Some((least, most)),
            ..Self::default()
        }
    }

    pub fn out(&self, saved: f64) -> f64 {
        if self.angle { saved.to_degrees() } else { saved }
    }

    pub fn back(&self, shown: f64) -> f64 {
        if self.angle { shown.to_radians() } else { shown }
    }

    /// The ends of the slider, as shown.
    pub fn slider(&self) -> Option<(f64, f64)> {
        self.range.map(|(from, to)| (self.out(from), self.out(to)))
    }

    /// Why it can't be `shown`, if it can't.
    pub fn refuses(&self, shown: f64) -> Option<String> {
        let (least, most) = (self.out(self.least), self.out(self.most));
        // The limits themselves are fine, also after rounding.
        let near = |a: f64, b: f64| (a - b).abs() <= 1e-6 * b.abs().max(1.0);
        if !(shown as f32).is_finite() {
            Some("Too large".into())
        } else if self.whole && shown.fract() != 0.0 {
            Some("Whole numbers only".into())
        } else if shown < least && !near(shown, least) {
            Some(format!("At least {}", short(least)))
        } else if shown > most && !near(shown, most) {
            Some(format!("At most {}", short(most)))
        } else {
            None
        }
    }

    pub fn within(&self, shown: f64) -> f64 {
        let shown = if self.whole { shown.round() } else { shown };
        shown.clamp(self.out(self.least), self.out(self.most))
    }

    /// The number nearest to `shown` that a hand can mean on a line `width`
    /// points wide.
    pub fn on_line(&self, shown: f64, width: f32) -> f64 {
        let (from, to) = self.slider().unwrap_or((0.0, 1.0));
        self.within(tidy(shown, (to - from) / f64::from(width.max(1.0)) / 4.0))
    }

    /// How much an arrow key changes it.
    fn step(&self, shown: f64) -> f64 {
        if self.whole || self.angle {
            return 1.0;
        }
        let size = match self.slider() {
            Some((from, to)) => (to - from) / 100.0,
            None => shown.abs().max(1.0) / 10.0,
        };
        10f64.powf(size.log10().floor())
    }

    /// What a drag with Control held stops at.
    fn notch(&self, shown: f64) -> f64 {
        if self.angle { 15.0 } else { self.step(shown) * 5.0 }
    }

    /// How much a point of dragging changes it.
    fn per_point(&self, start: f64, width: f32) -> f64 {
        match self.slider() {
            Some((from, to)) => (to - from) / f64::from(width.max(40.0)),
            None if self.angle => 0.5,
            None if self.whole => 0.1 * (start.abs() / 20.0).max(1.0),
            None => start.abs().max(1.0) * 0.01,
        }
    }
}

/// A number as short as it can be read.
pub fn short(x: f64) -> String {
    let digits = match x.abs() {
        0.0..0.001 => 6,
        0.001..100.0 => 3,
        100.0..10_000.0 => 2,
        _ => 1,
    };
    let text = format!("{x:.digits$}");
    let text = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        &text
    };
    if text == "-0" { "0".into() } else { text.into() }
}

/// A number with all its digits, for typing.
fn full(number: &Number, x: f64) -> String {
    if number.angle {
        // Without the noise that radians bring: 45, not 44.999996.
        let text = format!("{x:.4}");
        return text.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    if number.whole {
        return format!("{x:.0}");
    }
    (x as f32).to_string()
}

/// Rounds away the digits a hand on the mouse can't mean.
fn tidy(x: f64, per_point: f64) -> f64 {
    let digits = (-per_point.abs().log10()).ceil().clamp(0.0, 6.0) as i32;
    let by = 10f64.powi(digits);
    (x * by).round() / by
}

fn same(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1e-3)
}

/// What is being typed, or was and is no number.
#[derive(Debug, Clone)]
struct Typing {
    text: String,
    /// The value it belongs to: another one makes it old.
    of: f64,
    /// What was there when it began, as shown.
    base: f64,
    why: Option<String>,
    /// Several that differed when it began: what is typed can be a change to
    /// each.
    many: Option<u64>,
    /// How far the arrow keys took each of them.
    stepped: f64,
}

#[derive(Debug, Clone, Copy)]
struct Drag {
    start: f64,
    moved: f64,
    /// Escape was pressed: the rest of it counts for nothing.
    over: bool,
    /// Several that differed when it began: each is changed as much.
    many: Option<u64>,
}

/// A number no other drag or typing has.
pub fn serial() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// A number field `width` wide; whether `value` changed.
pub fn edit(ui: &mut Ui, salt: usize, width: f32, number: &Number, env: &mut Env, value: &mut f64) -> bool {
    let id = ui.scope_id().with(("number", salt));
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, space::ROW), Sense::hover());
    let shown = number.out(*value);
    let editing = ui.is_enabled()
        && ui.memory_mut(|m| {
            m.interested_in_focus(id, ui.layer_id());
            m.has_focus(id)
        });
    let typing = ui.data(|d| d.get_temp::<Typing>(id));
    let typing = typing.filter(|t| {
        let many = t.many.is_some() && (editing || same(t.base, shown));
        many || same(t.of, *value)
    });
    let tag = if number.tag.is_some() { 16.0 } else { 0.0 };
    let inside = Rect::from_min_max(pos2(rect.left() + tag, rect.top()), rect.max);
    let mut to = None;
    let response = if editing {
        let handle = Rect::from_min_max(rect.min, pos2(inside.left(), rect.bottom()));
        frame(ui, rect, number, None, Edge::Focus);
        let response = type_in(ui, id, inside, number, env, *value, typing, &mut to);
        if tag > 0.0 {
            let handle = ui.interact(handle, id.with("tag"), Sense::DRAG);
            drag(ui, id, &handle, number, rect.width(), shown, env, &mut to);
        }
        response
    } else {
        let refused = typing.filter(|t| t.why.is_some());
        if refused.is_none() {
            ui.data_mut(|d| d.remove::<Typing>(id));
        }
        let mut response = ui.interact(rect, id, Sense::click_and_drag());
        if ui.is_enabled() {
            response = response.on_hover_cursor(CursorIcon::ResizeHorizontal);
        }
        let edge = match (&refused, response.hovered() || response.dragged()) {
            (Some(_), _) => Edge::Wrong,
            (None, true) => Edge::Hover,
            (None, false) => Edge::Plain,
        };
        frame(ui, rect, number, (!number.mixed).then_some(shown), edge);
        if paint(ui, inside, number, shown, refused.as_ref()) {
            response = response.on_hover_text(format!("{}{}", full(number, shown), number.unit));
        }
        if response.clicked() {
            ui.memory_mut(|m| m.request_focus(id));
        }
        drag(ui, id, &response, number, rect.width(), shown, env, &mut to);
        if let Some(why) = refused.and_then(|t| t.why) {
            let hint = if env.many > 1 {
                why
            } else {
                format!("{why}. Before that it was {}.", short(shown))
            };
            response = response.on_hover_text(hint);
        }
        response
    };
    let info = egui::WidgetInfo::drag_value(ui.is_enabled(), shown);
    response.widget_info(|| info.clone());
    let each = number.path.as_ref().is_some_and(|path| env.how.contains_key(path));
    let Some(to) = to.map(|to| number.back(to)).filter(|to| each || !same(*to, *value)) else {
        return false;
    };
    *value = to;
    true
}

#[expect(clippy::too_many_arguments, reason = "the two halves of one widget")]
fn type_in(
    ui: &mut Ui,
    id: Id,
    rect: Rect,
    number: &Number,
    env: &mut Env,
    value: f64,
    typing: Option<Typing>,
    to: &mut Option<f64>,
) -> Response {
    let shown = number.out(value);
    let new = typing.is_none();
    let differ = number.mixed && number.path.is_some();
    let mut typing = typing.unwrap_or_else(|| Typing {
        text: if number.mixed {
            String::new()
        } else {
            full(number, shown)
        },
        of: value,
        base: shown,
        why: None,
        many: differ.then(serial),
        stepped: 0.0,
    });
    let go = typing.many.map(|id| Go { id, stops: false });
    let refused = env
        .refused
        .as_ref()
        .filter(|(path, _)| number.path.as_ref() == Some(path));
    if let Some((_, why)) = refused {
        typing.why = Some(why.clone());
    }
    let (steps, big, escape) = ui.input_mut(|i| {
        let mut count = |modifiers, key| i.count_and_consume_key(modifiers, key) as f64;
        let steps = count(Modifiers::NONE, Key::ArrowUp) - count(Modifiers::NONE, Key::ArrowDown);
        let big = count(Modifiers::SHIFT, Key::ArrowUp) - count(Modifiers::SHIFT, Key::ArrowDown);
        (steps, big, i.consume_key(Modifiers::NONE, Key::Escape))
    });
    let mut select = new;
    if steps + big != 0.0
        && let Some(go) = go
    {
        let step = number.step(typing.base);
        typing.stepped = tidy(typing.stepped + (steps + big * 10.0) * step, step);
        typing.text = format!(
            "{}{}",
            if typing.stepped < 0.0 { "" } else { "+" },
            short(typing.stepped)
        );
        typing.why = None;
        let op = Op::Add(typing.stepped);
        number.each(env, op, Go { stops: true, ..go });
        let next = number.within(op.of(typing.base));
        typing.of = number.back(next);
        *to = Some(next);
        select = true;
    } else if steps + big != 0.0 {
        let step = number.step(shown);
        let next = number.within(tidy(shown + (steps + big * 10.0) * step, step));
        typing.text = full(number, next);
        typing.why = None;
        typing.of = number.back(next);
        *to = Some(next);
        select = true;
    }
    let t = theme(ui);
    let color = if typing.why.is_some() { t.error } else { t.text };
    let left = if number.tag.is_some() { 5 } else { 8 };
    let edit = TextEdit::singleline(&mut typing.text)
        .id(id)
        .hint_text(if typing.many.is_some() { super::DIFFER } else { "" })
        .frame(egui::Frame::new().inner_margin(Margin {
            left,
            right: 4,
            top: 0,
            bottom: 0,
        }))
        .text_color(color)
        .font(theme::regular(size::BODY))
        .align(Align2::LEFT_CENTER)
        .min_size(rect.size())
        .desired_width(rect.width())
        .clip_text(true)
        .event_filter(EventFilter {
            horizontal_arrows: true,
            vertical_arrows: true,
            escape: true,
            tab: false,
        });
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    let response = child.add(edit);
    // A word of it would be the digits alone, without the minus.
    if select || response.double_clicked() {
        let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        let all = egui::text::CCursorRange::select_all_str(&typing.text);
        state.cursor.set_char_range(Some(all));
        state.store(ui.ctx(), id);
    }
    if escape {
        ui.data_mut(|d| d.remove::<Typing>(id));
        ui.memory_mut(|m| m.surrender_focus(id));
        env.cancel |= !same(typing.base, shown) || (typing.many.is_some() && !typing.text.is_empty());
        *to = None;
        return response;
    }
    if response.changed() {
        let typed = sums::read(&typing.text, &number.unit, typing.many.is_some()).and_then(|op| {
            let next = op.of(typing.base);
            match go {
                // Each is asked for its own number.
                Some(_) if !matches!(op, Op::To(_)) => Ok((op, next)),
                _ => number.refuses(next).map_or(Ok((op, next)), Err),
            }
        });
        match typed {
            Ok((op, next)) => {
                typing.why = None;
                typing.of = number.back(next);
                *to = Some(next);
                if let Some(go) = go {
                    number.each(env, op, go);
                }
            }
            Err(why) => typing.why = Some(why),
        }
    }
    if let Some(why) = &typing.why {
        egui::Tooltip::for_widget(&response).show(|ui| ui.colored_label(t.error, why.as_str()));
    } else if typing.many.is_some() {
        egui::Tooltip::for_widget(&response).show(|ui| {
            ui.label("A number is for all of them.");
            ui.label("+1, -1, *2 and /2 change each one's own.");
        });
    }
    ui.data_mut(|d| d.insert_temp(id, typing));
    response
}

#[expect(clippy::too_many_arguments, reason = "the two halves of one widget")]
fn drag(
    ui: &Ui,
    id: Id,
    response: &Response,
    number: &Number,
    width: f32,
    shown: f64,
    env: &mut Env,
    to: &mut Option<f64>,
) {
    let id = id.with("drag");
    if response.drag_started() {
        let drag = Drag {
            start: shown,
            moved: 0.0,
            over: false,
            many: (number.mixed && number.path.is_some()).then(serial),
        };
        ui.data_mut(|d| d.insert_temp(id, drag));
        ui.data_mut(|d| d.remove::<Typing>(response.id));
    }
    if !response.dragged() {
        return;
    }
    let Some(mut drag) = ui.data(|d| d.get_temp::<Drag>(id)).filter(|d| !d.over) else {
        return;
    };
    ui.set_cursor_icon(CursorIcon::ResizeHorizontal);
    let (keys, escape) = ui.input(|i| (i.modifiers, i.key_pressed(Key::Escape)));
    if escape {
        drag.over = true;
        env.cancel = true;
        ui.data_mut(|d| d.insert_temp(id, drag));
        return;
    }
    let per_point = number.per_point(drag.start, width) * if keys.shift { 0.1 } else { 1.0 };
    drag.moved += f64::from(response.drag_delta().x) * per_point;
    let mut next = drag.start + drag.moved;
    next = if keys.ctrl || keys.command {
        let notch = number.notch(drag.start);
        (next / notch).round() * notch
    } else {
        tidy(next, per_point)
    };
    if let Some((from, till)) = number.slider()
        && (from..=till).contains(&drag.start)
        && drag.many.is_none()
    {
        next = next.clamp(from, till);
    }
    let by = next - drag.start;
    let next = number.within(next);
    ui.data_mut(|d| d.insert_temp(id, drag));
    if response.drag_delta().x == 0.0 {
        return;
    }
    if let Some(id) = drag.many {
        // Also when the one that is shown stopped at its end: others go on.
        number.each(env, Op::Add(by), Go { id, stops: true });
        *to = Some(next);
    } else if !same(next, shown) {
        *to = Some(next);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Edge {
    Plain,
    Hover,
    Focus,
    Wrong,
}

fn frame(ui: &Ui, rect: Rect, number: &Number, slider: Option<f64>, edge: Edge) {
    let t = theme(ui);
    let round = CornerRadius::same(space::ROUND);
    let painter = ui.painter();
    painter.rect_filled(rect, round, t.field);
    if let (Some(shown), Some((from, to))) = (slider, number.slider()) {
        let part = ((shown - from) / (to - from)).clamp(0.0, 1.0) as f32;
        let x = rect.left() + rect.width() * part;
        let bar = Rect::from_min_max(rect.min, pos2(x, rect.bottom()));
        // Clipped, so its corners are those of the field.
        painter
            .with_clip_rect(bar.intersect(ui.clip_rect()))
            .rect_filled(rect, round, t.active);
        let end = Rect::from_min_max(
            pos2((x - 2.0).max(rect.left()), rect.top()),
            pos2(x.max(rect.left() + 2.0), rect.bottom()),
        );
        painter
            .with_clip_rect(end.intersect(ui.clip_rect()))
            .rect_filled(rect, round, t.text_faint);
    }
    if let Some((letter, color)) = number.tag {
        let tag = Rect::from_min_size(rect.min, Vec2::new(16.0, rect.height()));
        let left = CornerRadius { ne: 0, se: 0, ..round };
        painter.rect_filled(tag, left, color.gamma_multiply(0.22));
        painter.text(
            tag.center(),
            Align2::CENTER_CENTER,
            letter,
            theme::medium(size::SMALL - 1.0),
            color,
        );
    }
    let line = match edge {
        Edge::Plain => Stroke::new(1.0, t.line),
        Edge::Hover => Stroke::new(1.0, t.active),
        Edge::Focus => Stroke::new(1.0, t.accent),
        Edge::Wrong => Stroke::new(1.0, t.error),
    };
    painter.rect_stroke(rect, round, line, StrokeKind::Inside);
}

/// Draws the number; whether it is shown shorter than it is for want of
/// room.
fn paint(ui: &Ui, rect: Rect, number: &Number, shown: f64, refused: Option<&Typing>) -> bool {
    let t = theme(ui);
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let left = rect.left() + if number.tag.is_some() { 5.0 } else { 8.0 };
    let room = rect.right() - 3.0 - left;
    let line = |text: String, font: egui::FontId, color| painter.layout_no_wrap(text, font, color);
    // The engine's way to say that a number names nothing.
    let nothing = number.whole && shown == f64::from(u32::MAX);
    let whole = if nothing { "None".into() } else { short(shown) };
    let (text, color) = match refused {
        Some(typing) => (typing.text.clone(), t.error),
        None if number.mixed => (super::DIFFER.into(), t.text_dim),
        None if ui.is_enabled() && !nothing => {
            // Grey where somebody else says it.
            (whole.clone(), ui.visuals().override_text_color.unwrap_or(t.text))
        }
        None => (whole.clone(), t.text_dim),
    };
    let mut galley = line(text, theme::regular(size::BODY), color);
    let plain = refused.is_none() && !number.mixed;
    let cut = plain && galley.size().x > room;
    if cut {
        // Smaller letters, and only then fewer digits after the point: -4
        // for -3.5 is another number.
        let places = whole.split_once('.').map_or(0, |(_, places)| places.len());
        let fewer = (0..places).rev().map(|n| format!("{shown:.n$}"));
        let tries = std::iter::once(whole).chain(fewer);
        for text in tries {
            galley = line(text, theme::regular(size::SMALL), color);
            if galley.size().x <= room {
                break;
            }
        }
    }
    let middle = |galley: &egui::Galley| rect.center().y - galley.size().y / 2.0;
    let (at, right) = (pos2(left, middle(&galley)), left + galley.size().x);
    painter.galley(at, galley, color);
    if refused.is_none()
        && let Some(Ends { least, most }) = number.ends
    {
        // Which ones they have, where there is room.
        let small = theme::regular(size::SMALL);
        let (least, most) = (number.out(least), number.out(most));
        let ends = line(
            if number.unit.is_empty() || number.unit == "°" {
                format!("{} … {}{}", short(least), short(most), number.unit)
            } else {
                format!("{} … {} {}", short(least), short(most), number.unit)
            },
            small,
            t.text_faint,
        );
        if right + 8.0 + ends.size().x <= rect.right() - 3.0 {
            painter.galley(pos2(right + 8.0, middle(&ends)), ends, t.text_faint);
        }
    }
    if plain && !number.unit.is_empty() {
        let degrees = number.unit == "°";
        let small = theme::regular(if degrees { size::BODY } else { size::SMALL });
        let unit = line(number.unit.clone(), small, t.text_faint);
        let at = pos2(right + if degrees { 0.0 } else { 3.0 }, middle(&unit));
        if at.x + unit.size().x <= rect.right() - 1.0 {
            painter.galley(at, unit, t.text_faint);
        }
    }
    cut
}

fn show(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let mut number = Number::of(field.schema, &Value::Null).at(field.env, field.path.clone());
    number.whole |= field.kind().is_empty() && !value.is_f64();
    let mut x = value.as_f64().unwrap_or(0.0);
    let width = ui.available_width();
    let changed = edit(ui, 0, width, &number, field.env, &mut x);
    if changed {
        *value = saved(&number, x);
    }
    changed
}

/// A number as it is written: whole ones without a point.
pub fn saved(number: &Number, x: f64) -> Value {
    if !number.whole {
        num(x as f32)
    } else if x >= 0.0 {
        json!(x.round() as u64)
    } else {
        json!(x.round() as i64)
    }
}

/// Degrees, and a dial to turn.
fn angle(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let number = Number::of(field.schema, &Value::Null)
        .degrees()
        .at(field.env, field.path.clone());
    let mut x = value.as_f64().unwrap_or(0.0);
    ui.spacing_mut().item_spacing.x = space::S;
    let width = ui.available_width() - space::ROW - space::S;
    let mut changed = edit(ui, 0, width, &number, field.env, &mut x);
    changed |= dial(ui, &number, field.env, &mut x);
    if changed {
        *value = num(x as f32);
    }
    changed
}

fn dial(ui: &mut Ui, number: &Number, env: &mut Env, x: &mut f64) -> bool {
    let t = theme(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(space::ROW), Sense::DRAG);
    let center = rect.center();
    let (id, began) = (response.id.with("turn"), response.id.with("began"));
    let mut changed = false;
    // How far around the middle the pointer went since the last frame, so
    // that more than one turn counts too.
    let at = |p: egui::Pos2| f64::from((p - center).angle());
    if response.drag_started()
        && let Some(p) = response.interact_pointer_pos()
    {
        ui.data_mut(|d| d.insert_temp(id, (at(p), *x)));
        ui.data_mut(|d| d.insert_temp(began, (*x, number.mixed.then(serial))));
    }
    if response.dragged()
        && let Some(p) = response.interact_pointer_pos()
        && let Some((last, sum)) = ui.data(|d| d.get_temp::<(f64, f64)>(id))
    {
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            ui.data_mut(|d| d.remove::<(f64, f64)>(id));
            env.cancel = true;
            return false;
        }
        let now = at(p);
        let by = (now - last + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
        let sum = sum + by;
        ui.data_mut(|d| d.insert_temp(id, (now, sum)));
        let step = if ui.input(|i| i.modifiers.shift) { 0.1 } else { 1.0 };
        let step = if ui.input(|i| i.modifiers.command) { 15.0 } else { step };
        let degrees = number.within((sum.to_degrees() / step).round() * step);
        let to = degrees.to_radians();
        changed = !same(to, *x);
        if changed && let Some((from, Some(id))) = ui.data(|d| d.get_temp::<(f64, Option<u64>)>(began)) {
            let by = degrees - from.to_degrees();
            number.each(env, Op::Add(by), Go { id, stops: true });
        }
        if changed {
            *x = to;
        }
    }
    let hot = response.hovered() || response.dragged();
    let line = Stroke::new(1.0, if hot { t.text_dim } else { t.text_faint });
    ui.painter().circle(center, 8.5, t.field, line);
    let hand = Vec2::angled(*x as f32) * 8.0;
    let color = if hot { t.accent } else { t.text_dim };
    if !number.mixed {
        ui.painter()
            .line_segment([center, center + hand], Stroke::new(1.5, color));
    }
    response.on_hover_text("Turn it").on_hover_cursor(CursorIcon::Grab);
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_short_but_not_wrong() {
        assert_eq!(short(4.5), "4.5");
        assert_eq!(short(0.1 + 0.2), "0.3");
        assert_eq!(short(-0.0), "0");
        assert_eq!(short(1200.0), "1200");
        assert_eq!(short(0.0004), "0.0004");
    }

    #[test]
    fn a_number_keeps_to_what_its_type_allows() {
        let count = Number::of(&json!({ "type": "integer", "minimum": 0 }), &Value::Null);
        assert!(count.refuses(1.5).is_some() && count.refuses(-1.0).is_some());
        assert_eq!(count.within(-3.4), 0.0);
        assert_eq!(saved(&count, 3.0), json!(3));
        assert!(count.range.is_none(), "no slider up to the end of the world");
        let speed = json!({ "type": "number", "x-ponko-range": [0.0, 10.0], "minimum": 0.0 });
        let speed = Number::of(&speed, &Value::Null);
        assert_eq!(speed.range, Some((0.0, 10.0)));
        assert!(speed.refuses(12.0).is_none(), "a range is a hint");
    }
}
