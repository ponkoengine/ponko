//! The values of a timeline as lines over the time, to be dragged up and
//! down as well as along.

use eframe::egui::{
    Align2, Color32, CursorIcon, PointerButton, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, pos2, vec2,
};
use ponko::prelude::Ease;
use ponko::timeline::{KeyValue, Property};
use serde_json::{Value, json};

use super::file::{self, Pick, Picks};
use super::lanes::{Ask, snapped};
use super::rows::{Kind, Row};
use super::{DRAG, Open};
use crate::editors::track::Track;
use crate::json::num;
use crate::theme::{self, Theme, size, theme};

/// How many tracks are shown at once if none is picked.
const MOST: usize = 12;
const NEAR: f32 = 7.0;

/// What is being dragged: the file as it was, and where it was taken.
#[derive(Debug, Clone)]
enum Drag {
    Key {
        base: Value,
        pick: Pick,
        number: usize,
        grabbed: Pos2,
        picks: Picks,
    },
    Handle {
        base: Value,
        pick: Pick,
        number: usize,
        second: bool,
    },
}

#[derive(Debug, Default)]
pub struct Curves {
    drag: Option<Drag>,
    /// The lowest and the highest value that is shown.
    range: [f32; 2],
}

/// One track that is shown.
struct Line {
    track: usize,
    numbers: usize,
    turns: bool,
}

/// The numbers of a key.
fn numbers(key: &Value) -> Vec<f32> {
    match KeyValue::from(key["is"].clone()) {
        KeyValue::Numbers(numbers) => numbers.numbers().to_vec(),
        KeyValue::Other(_) => Vec::new(),
    }
}

/// The step between two lines of the scale: round, and about `rows` of them.
fn step(range: [f32; 2], rows: f32) -> f32 {
    let wide = ((range[1] - range[0]) / rows).max(1e-6);
    let ten = 10_f32.powf(wide.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0].into_iter().find(|by| by * ten >= wide);
    step.unwrap_or(10.0) * ten
}

fn color(t: &Theme, of: &Line, number: usize) -> Color32 {
    if of.numbers == 1 {
        return t.kind_light;
    }
    match number {
        0..=2 => t.axes[number],
        _ => t.text_dim,
    }
}

impl Curves {
    /// Which tracks are shown: those of the picked keys, or the first ones.
    fn lines(open: &Open, rows: &[Row]) -> Vec<Line> {
        let tracks = file::tracks(&open.json);
        let line = |at: usize| {
            let track = tracks.get(at).filter(|track| track.get("value").is_some())?;
            let count = numbers(file::on(track).first()?).len();
            let turns = file::property(track) == Some(Property::Rotation) && count == 1;
            (count > 0).then_some(Line {
                track: at,
                numbers: count,
                turns,
            })
        };
        let mut picked: Vec<usize> = open.picks.iter().map(|pick| pick.0).collect();
        picked.dedup();
        let picked: Vec<Line> = picked.into_iter().filter_map(line).collect();
        if !picked.is_empty() {
            return picked;
        }
        let shown = rows.iter().filter_map(|row| match row.kind {
            Kind::Track(at) => line(at),
            Kind::Part(_) => None,
        });
        shown.take(MOST).collect()
    }

    /// Draws the lines into `rect` and does what the mouse asks for.
    #[allow(clippy::too_many_arguments)]
    pub fn ui(
        &mut self,
        ui: &Ui,
        open: &mut Open,
        rows: &[Row],
        track: Track,
        rect: Rect,
        snaps: bool,
        asks: &mut Vec<Ask>,
    ) -> Response {
        let t = theme(ui);
        let response = ui.interact(rect, ui.scope_id().with("curves"), Sense::click_and_drag());
        let lines = Self::lines(open, rows);
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        if lines.is_empty() {
            let text = "Nothing here is a number. Values with keys are shown as lines.";
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                text,
                theme::regular(size::BODY),
                t.text_faint,
            );
            return response;
        }
        // As high as they go, but still while one is being dragged.
        let points = lines_to_draw(open, &lines, track, rect);
        if self.drag.is_none() {
            let all = points.iter().flat_map(|(_, _, points)| points.iter().map(|p| p.1));
            let (low, high) = all.fold((f32::MAX, f32::MIN), |(low, high), v| (low.min(v), high.max(v)));
            let room = ((high - low) * 0.14).max(if high - low < 1e-4 {
                high.abs().max(1.0) * 0.5
            } else {
                0.0
            });
            self.range = [low - room, high + room];
        }
        let [low, high] = self.range;
        let y = |v: f32| rect.bottom() - (v - low) / (high - low) * rect.height();
        let value = |y: f32| low + (rect.bottom() - y) / rect.height() * (high - low);
        let turns = lines.iter().all(|line| line.turns);
        let shown = |v: f32| if turns { v.to_degrees() } else { v };
        let each = step([shown(low), shown(high)], (rect.height() / 34.0).max(1.0));
        let mut n = (shown(low) / each).ceil() as i64;
        while n as f32 * each <= shown(high) {
            let at = n as f32 * each;
            let line = y(if turns { at.to_radians() } else { at });
            let strong = if n == 0 { 1.0 } else { 0.5 };
            painter.hline(rect.x_range(), line, Stroke::new(1.0, t.line.gamma_multiply(strong)));
            let text = format!(
                "{}{}",
                crate::fields::number::short((f64::from(at) * 1e4).round() / 1e4),
                if turns { "°" } else { "" }
            );
            let corner = pos2(rect.left() + 4.0, line - 1.0);
            painter.text(corner, Align2::LEFT_BOTTOM, text, theme::regular(10.0), t.text_faint);
            n += 1;
        }
        for (line, number, points) in &points {
            let points: Vec<Pos2> = points.iter().map(|(x, v)| pos2(*x, y(*v))).collect();
            painter.add(Shape::line(points, Stroke::new(1.6, color(&t, line, *number))));
        }

        // The keys, and what is under the pointer.
        let pointer = ui
            .input(|i| i.pointer.latest_pos())
            .filter(|_| response.contains_pointer() || self.drag.is_some());
        let mut under: Option<(f32, Pick, usize)> = None;
        for line in &lines {
            for (i, key) in file::on(&file::tracks(&open.json)[line.track]).iter().enumerate() {
                for (number, v) in numbers(key).into_iter().enumerate() {
                    let at = pos2(track.x(file::at(key)), y(v));
                    if let Some(off) = pointer.map(|p| p.distance(at)).filter(|off| *off <= NEAR)
                        && under.is_none_or(|(best, ..)| off < best)
                    {
                        under = Some((off, (line.track, i), number));
                    }
                    let picked = open.picks.contains(&(line.track, i));
                    let fill = if picked { t.accent } else { color(&t, line, number) };
                    painter.circle(at, if picked { 4.5 } else { 3.5 }, fill, Stroke::new(1.0, t.field));
                }
            }
        }
        let handle = self.handles(ui, open, &lines, track, &y, pointer);
        if under.is_some() || handle.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let more = ui.input(|i| i.modifiers.shift || i.modifiers.command);
        if ui.input(|i| i.pointer.primary_pressed()) && response.contains_pointer() {
            let base = open.json.clone();
            if let (Some((pick, number, second)), true) = (handle, under.is_none() || handle.is_some()) {
                self.drag = Some(Drag::Handle {
                    base,
                    pick,
                    number,
                    second,
                });
            } else if let (Some((_, pick, number)), Some(grabbed)) = (under, pointer) {
                if more {
                    open.picks.insert(pick);
                } else if !open.picks.contains(&pick) {
                    open.picks = [pick].into();
                }
                self.drag = Some(Drag::Key {
                    base,
                    pick,
                    number,
                    grabbed,
                    picks: open.picks.clone(),
                });
            }
        }
        if let (Some(drag), Some(at)) = (&self.drag, pointer) {
            let edit = match drag {
                Drag::Key {
                    base,
                    pick,
                    number,
                    grabbed,
                    picks,
                } => (at.distance(*grabbed) > 3.0 || ui.input(|i| i.pointer.delta() != egui_zero())).then(|| {
                    let mut to = at;
                    if ui.input(|i| i.modifiers.shift) {
                        // Only along, or only up and down.
                        let way = at - *grabbed;
                        if way.x.abs() > way.y.abs() {
                            to.y = grabbed.y
                        } else {
                            to.x = grabbed.x
                        }
                    }
                    let was = file::get(base, *pick).map_or(0.0, file::at);
                    let time = was + track.time(to.x) - track.time(grabbed.x);
                    let time = if (to.x - grabbed.x).abs() < 4.0 {
                        was
                    } else {
                        snapped(ui, snaps, track, open, picks, time)
                    };
                    let by = value(to.y) - value(grabbed.y);
                    let mut json = base.clone();
                    raise(&mut json, picks, pick.0, *number, by, (high - low) / rect.height());
                    let picks = file::shift(&mut json, picks, time - was);
                    ("Move Keys", json, picks)
                }),
                Drag::Handle {
                    base,
                    pick,
                    number,
                    second,
                } => {
                    let mut json = base.clone();
                    bend(&mut json, *pick, *number, *second, [track.time(at.x), value(at.y)])
                        .then(|| ("Change the Curve", json, open.picks.clone()))
                }
            };
            if let Some((label, json, picks)) = edit {
                asks.push(Ask::Edit {
                    label,
                    joins: Some(DRAG),
                    json,
                    picks,
                });
            }
        }
        if self.drag.is_some() && !ui.input(|i| i.pointer.any_down()) {
            self.drag = None;
        }
        if response.clicked() && under.is_none() && handle.is_none() {
            open.picks.clear();
            if let Some(at) = pointer {
                open.playing = false;
                open.go_to(snapped(ui, snaps, track, open, &Picks::new(), track.time(at.x)));
            }
        }
        if response.double_clicked_by(PointerButton::Primary)
            && let Some(at) = pointer
        {
            // On the line that is nearest there.
            let near = points.iter().filter_map(|(line, _, points)| {
                let nearest = points
                    .iter()
                    .min_by(|a, b| (a.0 - at.x).abs().total_cmp(&(b.0 - at.x).abs()))?;
                Some((line.track, (y(nearest.1) - at.y).abs()))
            });
            if let Some((track_, off)) = near.min_by(|a, b| a.1.total_cmp(&b.1))
                && off < 14.0
            {
                asks.push(Ask::Add {
                    track: track_,
                    time: track.time(at.x),
                });
            }
        }
        response
    }

    /// The handles of the picked keys that have a curve of their own; the
    /// one that is under the pointer.
    fn handles(
        &self,
        ui: &Ui,
        open: &Open,
        lines: &[Line],
        track: Track,
        y: &dyn Fn(f32) -> f32,
        pointer: Option<Pos2>,
    ) -> Option<(Pick, usize, bool)> {
        let t = theme(ui);
        let mut under = None;
        for &pick in &open.picks {
            let Some(line) = lines.iter().find(|line| line.track == pick.0) else {
                continue;
            };
            let Some((ends, ease)) = way(&open.json, pick) else {
                continue;
            };
            let Some(handles) = ease.handles() else { continue };
            for number in 0..line.numbers {
                let (Some(from), Some(to)) = (ends[0].1.get(number), ends[1].1.get(number)) else {
                    continue;
                };
                if (to - from).abs() < 1e-6 {
                    continue;
                }
                let at = |x: f32, v: f32| {
                    let time = ends[0].0 + (ends[1].0 - ends[0].0) * x;
                    pos2(track.x(time), y(from + (to - from) * v))
                };
                for (second, handle) in [(false, at(handles.x1, handles.y1)), (true, at(handles.x2, handles.y2))] {
                    let end = if second { at(1.0, 1.0) } else { at(0.0, 0.0) };
                    let hot = pointer.is_some_and(|p| p.distance(handle) <= NEAR);
                    ui.painter().line_segment([end, handle], Stroke::new(1.0, t.text_dim));
                    let square = Rect::from_center_size(handle, vec2(7.0, 7.0));
                    ui.painter()
                        .rect_filled(square, 1.0, if hot { t.text } else { t.text_dim });
                    if hot {
                        under = Some((pick, number, second));
                    }
                }
            }
        }
        under
    }
}

fn egui_zero() -> eframe::egui::Vec2 {
    eframe::egui::Vec2::ZERO
}

/// A line, which of its track's numbers it shows, and its points.
type Drawn<'l> = (&'l Line, usize, Vec<(f32, f32)>);

/// The lines of the tracks: by the places of their points and their values.
fn lines_to_draw<'l>(open: &Open, lines: &'l [Line], track: Track, rect: Rect) -> Vec<Drawn<'l>> {
    let mut out = Vec::new();
    for line in lines {
        let Some(of) = open.timeline.tracks.get(line.track) else {
            continue;
        };
        let mut points = vec![Vec::new(); line.numbers];
        // Every few points, and exactly at the keys, where it may bend.
        let steps = (rect.width() / 3.0).ceil() as usize;
        let mut xs: Vec<f32> = (0..=steps)
            .map(|i| rect.left() + rect.width() * i as f32 / steps as f32)
            .collect();
        for key in file::on(&file::tracks(&open.json)[line.track]) {
            let x = track.x(file::at(key));
            xs.extend([x - 0.01, x].into_iter().filter(|x| rect.x_range().contains(*x)));
        }
        xs.sort_by(f32::total_cmp);
        for x in xs {
            if let Some(KeyValue::Numbers(now)) = of.value_at(track.time(x).max(0.0)) {
                for (to, v) in points.iter_mut().zip(now.numbers()) {
                    to.push((x, *v));
                }
            }
        }
        out.extend(
            points
                .into_iter()
                .enumerate()
                .map(|(number, points)| (line, number, points)),
        );
    }
    out
}

/// The place and the values at both ends.
type Ends = [(f32, Vec<f32>); 2];

/// The two ends of the way that begins at key `pick`, and how it goes there;
/// `None` for one without handles.
fn way(json: &Value, (track, index): Pick) -> Option<(Ends, Ease)> {
    let keys = file::on(file::tracks(json).get(track)?);
    let (from, to) = (keys.get(index)?, keys.get(index + 1)?);
    // A smooth one follows its neighbours, not handles.
    let ease = from
        .get("curve")
        .filter(|curve| *curve != "smooth" && *curve != "hold")?;
    let ease = serde_json::from_value(ease.clone()).ok()?;
    Some(([(file::at(from), numbers(from)), (file::at(to), numbers(to))], ease))
}

/// Puts one handle of the way after `pick` at a time and a value; whether it
/// could.
fn bend(json: &mut Value, pick: Pick, number: usize, second: bool, [time, value]: [f32; 2]) -> bool {
    let Some(([from, to], ease)) = way(json, pick) else {
        return false;
    };
    let Some(handles) = ease.handles() else { return false };
    let (Some(a), Some(b)) = (from.1.get(number), to.1.get(number)) else {
        return false;
    };
    if (b - a).abs() < 1e-6 || to.0 - from.0 < 1e-6 {
        return false;
    }
    let x = ((time - from.0) / (to.0 - from.0)).clamp(0.0, 1.0);
    let y = ((value - a) / (b - a)).clamp(-4.0, 5.0);
    let mut four = [handles.x1, handles.y1, handles.x2, handles.y2];
    let at = if second { 2 } else { 0 };
    (four[at], four[at + 1]) = (x, y);
    let four = four.map(|v| (f64::from(v) * 100.0).round() / 100.0);
    file::set_curve(json, &[pick].into(), Some(&json!(four)));
    true
}

/// Adds `by` to one number of the picked keys of a track, rounded to what a
/// point on the screen is.
fn raise(json: &mut Value, picks: &Picks, track: usize, number: usize, by: f32, point: f32) {
    let ten = 10_f32.powf(point.max(1e-6).log10().floor());
    for pick in picks.iter().filter(|pick| pick.0 == track) {
        let Some(key) = file::get(json, *pick) else { continue };
        let mut now = numbers(key);
        if let Some(one) = now.get_mut(number) {
            *one = ((*one + by) / ten).round() * ten;
            let new = match now[..] {
                [one] => num(one),
                _ => crate::json::nums(&now),
            };
            json["tracks"][pick.0]["keys"][pick.1]["is"] = new;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_raised_and_the_way_after_it_bent() {
        let mut json = json!({ "format": "ponko-timeline", "seconds": 2, "tracks": [
            { "value": "position", "keys": [{ "at": 0, "is": [0, 10], "curve": "linear" }, { "at": 2, "is": [4, 20] }] }
        ] });
        raise(&mut json, &[(0, 1)].into(), 0, 1, 5.04, 0.1);
        assert!(!crate::fields::differs(
            &json["tracks"][0]["keys"][1]["is"],
            &json!([4, 25])
        ));
        // A handle at a quarter of the time and half the way.
        assert!(bend(&mut json, (0, 0), 1, false, [0.5, 17.5]));
        let curve = json["tracks"][0]["keys"][0]["curve"].as_array().unwrap().clone();
        assert_eq!(&curve[..2], [json!(0.25), json!(0.5)]);
        // The last key has no way after it, and what stays the same no handle.
        assert!(!bend(&mut json, (0, 1), 1, false, [0.5, 17.5]));
        assert_eq!(step([0.0, 100.0], 5.0), 20.0);
        assert_eq!(step([0.0, 0.7], 3.0), 0.5);
    }
}
