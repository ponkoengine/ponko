//! What is on the tracks, over the time: keys, sounds and the like, to be
//! picked, moved, copied and stretched.

use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, DragAndDrop, PointerButton, Pos2, Rect, Response, Shape, Stroke,
    StrokeKind, Ui, pos2, vec2,
};
use serde_json::{Value, json};

use super::file::{self, Pick, Picks};
use super::rows::{Kind, Row};
use super::waves::Waves;
use super::{DRAG, Open};
use crate::editor::Editor;
use crate::editors::track::Track;
use crate::panels::files::DraggedFile;
use crate::project::AssetKind;
use crate::theme::{self, Theme, size, theme};

pub const ROW: f32 = 22.0;
/// How near the pointer has to be, in points.
const NEAR: f32 = 6.0;

/// What is being done with the mouse.
#[derive(Debug, Clone)]
pub enum Drag {
    /// Keys and cues go along; the file and the picks as they were, and the
    /// time of the one that was taken.
    Move {
        base: Value,
        picks: Picks,
        at: f32,
        grabbed: f32,
        copies: bool,
    },
    /// One end of what is picked, and where the other is.
    Stretch {
        base: Value,
        picks: Picks,
        about: f32,
        from: f32,
    },
    /// The end of one that says how long it is, by this field.
    Long {
        base: Value,
        pick: Pick,
        field: &'static str,
    },
    /// A frame around what is to be picked: a time and a row, and what was
    /// picked before.
    Frame {
        time: f32,
        row: f32,
        before: Picks,
    },
    /// The end of the timeline.
    End {
        base: Value,
    },
    Cursor,
}

/// What a change made here is to do.
pub enum Ask {
    Edit {
        label: &'static str,
        joins: Option<u64>,
        json: Value,
        picks: Picks,
    },
    /// Add something on a track of this row at a time.
    Add { track: usize, time: f32 },
    /// A sound or an animation was dropped.
    Drop { file: String, part: String, time: f32 },
}

pub struct Lanes<'l> {
    pub track: Track,
    pub rows: &'l [Row],
    /// The top of the first row, and what of them is seen.
    pub top: f32,
    pub clip: Rect,
    pub snaps: bool,
}

/// `time` at something it is meant to be at, unless that is far off: the
/// cursor, the ends, a key that isn't `moved` along, or a round time.
pub fn snapped(ui: &Ui, snaps: bool, track: Track, open: &Open, moved: &Picks, time: f32) -> f32 {
    if ui.input(|i| i.modifiers.command) == snaps {
        return (time / 0.001).round() * 0.001;
    }
    let each = track.step(8.0);
    let mut near = vec![open.time, 0.0, file::seconds(&open.json)];
    for (t, one) in file::tracks(&open.json).iter().enumerate() {
        let cues = file::on(one).iter().enumerate();
        near.extend(
            cues.filter(|(i, _)| !moved.contains(&(t, *i)))
                .map(|(_, cue)| file::at(cue)),
        );
    }
    let off = |to: &f32| (track.x(*to) - track.x(time)).abs();
    let best = near.into_iter().min_by(|a, b| off(a).total_cmp(&off(b)));
    best.filter(|to| off(to) <= NEAR)
        .unwrap_or_else(|| (time / each).round() * each)
}

/// How long what begins at `index` of `track` takes, if that is known.
pub fn length(editor: &Editor, waves: &mut Waves, track: &Value, index: usize) -> Option<f32> {
    let cue = file::on(track).get(index)?;
    match file::list_of(track) {
        "sounds" => {
            let wave = waves.get(&editor.ctx, editor.project.as_ref(), cue["file"].as_str()?)?;
            (wave.seconds > 0.0).then_some(wave.seconds)
        }
        "captions" => cue["seconds"].as_f64().map(|s| s as f32),
        "clips" | "shots" => {
            // Until the next one.
            let next = file::on(track).get(index + 1).map(file::at);
            Some(next? - file::at(cue))
        }
        _ => None,
    }
}

/// What is written on a cue.
fn words(track: &Value, cue: &Value) -> String {
    let text = |field: &str| cue[field].as_str().unwrap_or("").to_string();
    let stem = |name: String| {
        let name = name.rsplit('/').next().unwrap_or("").to_string();
        name.rsplit_once('.').map_or(name.clone(), |(stem, _)| stem.to_string())
    };
    let (words, missing) = match file::list_of(track) {
        "sounds" => (stem(text("file")), "choose a sound"),
        "clips" => (text("clip"), "choose a clip"),
        "shots" => (
            cue["from"]
                .as_str()
                .unwrap_or("the game's camera")
                .trim_start_matches('/')
                .to_string(),
            "",
        ),
        "events" => (text("name"), "name it"),
        "captions" => (text("text"), "write something"),
        _ => (stem(text("play")), "choose one"),
    };
    if words.is_empty() { missing.to_string() } else { words }
}

fn color_of(t: &Theme, list: &str) -> Color32 {
    match list {
        "sounds" => t.kind_3d,
        "clips" => t.kind_2d,
        "shots" => t.kind_light,
        "events" => t.accent,
        "captions" => t.ok,
        _ => t.kind_group,
    }
}

impl Lanes<'_> {
    fn row_at(&self, y: f32) -> Option<usize> {
        let row = ((y - self.top) / ROW).floor();
        (row >= 0.0 && (row as usize) < self.rows.len()).then_some(row as usize)
    }

    fn middle(&self, row: usize) -> f32 {
        self.top + (row as f32 + 0.5) * ROW
    }

    /// What is under `at`: all keys of a part at that time, on its row.
    fn under(&self, editor: &Editor, waves: &mut Waves, json: &Value, at: Pos2) -> Option<Vec<Pick>> {
        let row = &self.rows[self.row_at(at.y)?];
        let near = |time: f32| (self.track.x(time) - at.x).abs();
        match &row.kind {
            Kind::Track(t) => {
                let track = &file::tracks(json)[*t];
                let cues = file::on(track);
                let key = |i: &usize| near(file::at(&cues[*i])) <= NEAR;
                let nearest = (0..cues.len()).filter(key);
                let nearest = nearest.min_by(|a, b| near(file::at(&cues[*a])).total_cmp(&near(file::at(&cues[*b]))));
                if let Some(i) = nearest {
                    return Some(vec![(*t, i)]);
                }
                if track.get("value").is_some() {
                    return None;
                }
                let on = |i: &usize| self.bar(editor, waves, track, *i).x_range().contains(at.x);
                (0..cues.len()).rev().find(on).map(|i| vec![(*t, i)])
            }
            Kind::Part(tracks) => {
                let all = tracks.iter().flat_map(|t| {
                    let cues = file::on(&file::tracks(json)[*t]).iter().enumerate();
                    cues.map(move |(i, cue)| ((*t, i), file::at(cue)))
                });
                let all: Vec<(Pick, f32)> = all.filter(|(_, time)| near(*time) <= NEAR).collect();
                let time = all.iter().min_by(|a, b| near(a.1).total_cmp(&near(b.1)))?.1;
                let same = all.into_iter().filter(|(_, at)| (at - time).abs() < file::SAME);
                Some(same.map(|(pick, _)| pick).collect())
            }
        }
    }

    /// Where a cue is drawn, on the row of any track.
    fn bar(&self, editor: &Editor, waves: &mut Waves, track: &Value, index: usize) -> Rect {
        let cue = &file::on(track)[index];
        let from = self.track.x(file::at(cue));
        let long = length(editor, waves, track, index);
        let to = match (long, file::list_of(track)) {
            (Some(long), _) => self.track.x(file::at(cue) + long),
            (None, "clips" | "shots") => self.track.rect.right() + 20.0,
            // As wide as its name.
            _ => from + 26.0 + 6.4 * words(track, cue).chars().count().min(24) as f32,
        };
        Rect::from_x_y_ranges(from..=to.max(from + 8.0), 0.0..=ROW)
    }

    fn snapped(&self, ui: &Ui, open: &Open, moved: &Picks, time: f32) -> f32 {
        snapped(ui, self.snaps, self.track, open, moved, time)
    }

    /// Draws them all.
    pub fn draw(&self, ui: &Ui, editor: &Editor, waves: &mut Waves, open: &Open, drag: Option<&Drag>) {
        let t = theme(ui);
        let painter = ui.painter().with_clip_rect(self.clip);
        let first = ((self.clip.top() - self.top) / ROW).floor().max(0.0) as usize;
        let last = ((self.clip.bottom() - self.top) / ROW).ceil().max(0.0) as usize;
        let hovered = ui
            .input(|i| i.pointer.hover_pos())
            .filter(|at| self.clip.contains(*at) && drag.is_none());
        let hovered = hovered
            .and_then(|at| self.under(editor, waves, &open.json, at))
            .unwrap_or_default();
        for (n, row) in self.rows.iter().enumerate().take(last).skip(first) {
            let y = self.middle(n);
            let lane = Rect::from_x_y_ranges(self.track.rect.x_range(), y - ROW / 2.0..=y + ROW / 2.0);
            painter.hline(
                lane.x_range(),
                lane.bottom(),
                Stroke::new(1.0, t.line.gamma_multiply(0.6)),
            );
            let faint = row.who.is_none();
            match &row.kind {
                Kind::Part(tracks) => {
                    painter.rect_filled(lane, 0.0, t.raised.gamma_multiply(0.45));
                    if row.open && tracks.len() == 1 {
                        continue;
                    }
                    let mut times: Vec<(f32, bool)> = Vec::new();
                    for track in tracks {
                        for (i, cue) in file::on(&file::tracks(&open.json)[*track]).iter().enumerate() {
                            times.push((file::at(cue), open.picks.contains(&(*track, i))));
                        }
                    }
                    times.sort_by(|a, b| a.0.total_cmp(&b.0));
                    times.dedup_by(|a, b| {
                        let same = (a.0 - b.0).abs() < file::SAME;
                        b.1 |= same && a.1;
                        same
                    });
                    for (time, picked) in times {
                        let color = if picked { t.accent } else { t.text_faint };
                        diamond(&painter, pos2(self.track.x(time), y), 3.5, color, Color32::TRANSPARENT);
                    }
                }
                Kind::Track(at) => {
                    let track = &file::tracks(&open.json)[*at];
                    let faint = faint || file::is_muted(track);
                    let picked = |i: usize| open.picks.contains(&(*at, i));
                    let hot = |i: usize| hovered.contains(&(*at, i));
                    if track.get("value").is_some() {
                        self.keys(&painter, &t, track, y, faint, &picked, &hot);
                    } else {
                        for i in 0..file::on(track).len() {
                            let bar = self.bar(editor, waves, track, i).translate(vec2(0.0, lane.top()));
                            if bar.right() > lane.left() && bar.left() < lane.right() {
                                self.cue(&painter, &t, editor, waves, (track, i), bar, [faint, picked(i), hot(i)]);
                            }
                        }
                    }
                }
            }
        }
        if let Some(Drag::Frame { time, row, .. }) = drag
            && let Some(at) = ui.input(|i| i.pointer.latest_pos())
        {
            let from = pos2(self.track.x(*time), self.top + row * ROW);
            let frame = Rect::from_two_pos(from, at);
            painter.rect(
                frame,
                0.0,
                t.accent.gamma_multiply(0.12),
                Stroke::new(1.0, t.accent),
                StrokeKind::Inside,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn keys(
        &self,
        painter: &egui::Painter,
        t: &Theme,
        track: &Value,
        y: f32,
        faint: bool,
        picked: &dyn Fn(usize) -> bool,
        hot: &dyn Fn(usize) -> bool,
    ) {
        let keys = file::on(track);
        let dim = if faint {
            t.text_faint.gamma_multiply(0.5)
        } else {
            t.text_dim
        };
        for pair in keys.windows(2) {
            let ends = [self.track.x(file::at(&pair[0])), self.track.x(file::at(&pair[1]))];
            if ends[1] < self.clip.left() || ends[0] > self.clip.right() {
                continue;
            }
            // Where something moves there is a line; a hold has none.
            if pair[0]["is"] != pair[1]["is"] && pair[0]["curve"] != "hold" {
                let line = Stroke::new(1.5, dim.gamma_multiply(0.45));
                painter.hline(ends[0]..=ends[1], y, line);
            }
        }
        for (i, key) in keys.iter().enumerate() {
            let x = self.track.x(file::at(key));
            if x < self.clip.left() - 8.0 || x > self.clip.right() + 8.0 {
                continue;
            }
            let color = if picked(i) {
                t.accent
            } else if hot(i) {
                t.text
            } else {
                dim
            };
            let size = if hot(i) { 6.0 } else { 5.0 };
            let edge = if picked(i) { t.text } else { t.panel };
            let at = pos2(x, y);
            match &key["curve"] {
                Value::Null => diamond(painter, at, size, color, edge),
                curve if curve == "hold" => {
                    let square = Rect::from_center_size(at, vec2(size * 1.6, size * 1.6));
                    painter.rect(square, 1.0, color, Stroke::new(1.0, edge), StrokeKind::Outside);
                }
                _ => drop(painter.circle(at, size * 0.9, color, Stroke::new(1.0, edge))),
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn cue(
        &self,
        painter: &egui::Painter,
        t: &Theme,
        editor: &Editor,
        waves: &mut Waves,
        (track, index): (&Value, usize),
        bar: Rect,
        [faint, picked, hot]: [bool; 3],
    ) {
        let cue = &file::on(track)[index];
        let list = file::list_of(track);
        let color = color_of(t, list);
        let color = if faint { color.gamma_multiply(0.35) } else { color };
        let body = bar.shrink2(vec2(0.0, 2.5));
        let fill = color.gamma_multiply(if hot || picked { 0.42 } else { 0.26 });
        painter.rect_filled(body, CornerRadius::same(3), fill);
        let inside = painter.with_clip_rect(body.intersect(painter.clip_rect()));
        if list == "sounds"
            && let Some(wave) = cue["file"]
                .as_str()
                .and_then(|name| waves.get(&editor.ctx, editor.project.as_ref(), name))
        {
            let from = file::at(cue);
            let mut x = body.left().max(inside.clip_rect().left());
            while x < body.right().min(inside.clip_rect().right()) {
                let peak = wave.peak(self.track.time(x) - from, self.track.time(x + 2.0) - from);
                let half = (peak * body.height() * 0.46).max(0.4);
                inside.vline(
                    x,
                    body.center().y - half..=body.center().y + half,
                    Stroke::new(1.0, color.gamma_multiply(0.7)),
                );
                x += 2.0;
            }
        }
        if list == "shots" {
            // On its way there.
            let blend = cue["blend"].as_f64().unwrap_or(0.0) as f32;
            let to = self.track.x(file::at(cue) + blend).min(body.right());
            if to > body.left() {
                let way = Shape::convex_polygon(
                    vec![body.left_bottom(), pos2(to, body.top()), pos2(to, body.bottom())],
                    color.gamma_multiply(0.45),
                    Stroke::NONE,
                );
                inside.add(way);
            }
        }
        painter.rect_filled(
            Rect::from_min_size(body.min, vec2(2.5, body.height())),
            CornerRadius::same(1),
            color,
        );
        if picked {
            painter.rect_stroke(
                body,
                CornerRadius::same(3),
                Stroke::new(1.5, t.accent),
                StrokeKind::Inside,
            );
        }
        // The name stays in sight while its start isn't.
        let left = body.left().max(self.clip.left()) + 7.0;
        let ink = if faint { t.text_faint } else { t.text };
        let text = painter.layout_no_wrap(words(track, cue), theme::regular(size::SMALL), ink);
        inside.galley(pos2(left, body.center().y - text.size().y / 2.0), text, ink);
    }

    /// Everything the mouse does with them; `response` is of all lanes.
    #[allow(clippy::too_many_arguments)]
    pub fn mouse(
        &self,
        ui: &Ui,
        editor: &Editor,
        waves: &mut Waves,
        open: &mut Open,
        drag: &mut Option<Drag>,
        response: &Response,
        asks: &mut Vec<Ask>,
    ) {
        self.dropped(ui, response, asks, editor);
        let Some(at) = ui.input(|i| i.pointer.latest_pos()) else {
            return;
        };
        let (modifiers, pressed) = ui.input(|i| (i.modifiers, i.pointer.press_origin()));
        let more = modifiers.shift || modifiers.command;
        if response.contains_pointer() && drag.is_none() {
            if self.long_end(open, at).is_some() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            } else if self.under(editor, waves, &open.json, at).is_some() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
        }
        // A press picks at once, so that a drag moves what it began on.
        let pressed_now = ui.input(|i| i.pointer.any_pressed()) && response.contains_pointer();
        if pressed_now && let Some(hit) = self.under(editor, waves, &open.json, at) {
            let all = hit.iter().all(|pick| open.picks.contains(pick));
            if more && ui.input(|i| i.pointer.primary_pressed()) {
                for pick in hit {
                    if all {
                        open.picks.remove(&pick);
                    } else {
                        open.picks.insert(pick);
                    }
                }
            } else if !all {
                open.picks = hit.into_iter().collect();
            }
        }
        if response.clicked() && !more {
            match self.under(editor, waves, &open.json, at) {
                Some(hit) => open.picks = hit.into_iter().collect(),
                None => {
                    open.picks.clear();
                    let time = self.snapped(ui, open, &Picks::new(), self.track.time(at.x));
                    open.playing = false;
                    open.go_to(time);
                }
            }
        }
        if response.double_clicked()
            && self.under(editor, waves, &open.json, at).is_none()
            && let Some(Kind::Track(track)) = self.row_at(at.y).map(|row| &self.rows[row].kind)
        {
            let time = self.snapped(ui, open, &Picks::new(), self.track.time(at.x));
            asks.push(Ask::Add { track: *track, time });
        }
        if response.drag_started_by(PointerButton::Primary)
            && let Some(from) = pressed
        {
            *drag = Some(self.begin(editor, waves, open, from, more, modifiers.alt));
        }
        self.go_on(ui, open, drag, asks);
    }

    /// The end of a caption or of a blend that is at `at`.
    fn long_end(&self, open: &Open, at: Pos2) -> Option<(Pick, &'static str)> {
        let Kind::Track(t) = &self.rows[self.row_at(at.y)?].kind else {
            return None;
        };
        let track = &file::tracks(&open.json)[*t];
        let field = match file::list_of(track) {
            "captions" => "seconds",
            "shots" => "blend",
            _ => return None,
        };
        let cues = file::on(track).iter().enumerate();
        let mut ends = cues.map(|(i, cue)| {
            (
                i,
                self.track.x(file::at(cue) + cue[field].as_f64().unwrap_or(0.0) as f32),
            )
        });
        let (i, end) = ends.find(|(_, x)| (x - at.x).abs() < 5.0)?;
        // Where it begins it is moved, not made longer.
        let begins = self.track.x(file::at(&file::on(track)[i]));
        let short = (end - begins).abs() < 1.0;
        (at.x - begins > if short { 3.0 } else { NEAR }).then_some(((*t, i), field))
    }

    fn begin(&self, editor: &Editor, waves: &mut Waves, open: &mut Open, from: Pos2, more: bool, copies: bool) -> Drag {
        let base = open.json.clone();
        if let Some((pick, field)) = self.long_end(open, from) {
            open.picks = [pick].into();
            return Drag::Long { base, pick, field };
        }
        if let Some(hit) = self.under(editor, waves, &open.json, from) {
            let at = hit
                .first()
                .and_then(|pick| file::get(&open.json, *pick))
                .map_or(0.0, file::at);
            return Drag::Move {
                base,
                picks: open.picks.clone(),
                at,
                grabbed: self.track.time(from.x),
                copies,
            };
        }
        let before = if more { open.picks.clone() } else { Picks::new() };
        Drag::Frame {
            time: self.track.time(from.x),
            row: (from.y - self.top) / ROW,
            before,
        }
    }

    /// Does what the drag asks for, until the button is let go.
    pub fn go_on(&self, ui: &Ui, open: &mut Open, drag: &mut Option<Drag>, asks: &mut Vec<Ask>) {
        let (Some(now), Some(at)) = (&mut *drag, ui.input(|i| i.pointer.latest_pos())) else {
            return;
        };
        let time = self.track.time(at.x);
        let mut change = |label: &'static str, json: Value, picks: Picks| {
            asks.push(Ask::Edit {
                label,
                joins: Some(DRAG),
                json,
                picks,
            });
        };
        match now {
            Drag::Move {
                base,
                picks,
                at,
                grabbed,
                copies,
            } => {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                let to = self.snapped(ui, open, &open.picks.clone(), *at + time - *grabbed);
                let mut json = base.clone();
                let picks = if *copies {
                    let copied = file::copied(base, picks);
                    let first = file::span(base, picks).map_or(0.0, |span| span[0]);
                    file::paste(&mut json, &copied, (first + to - *at).max(0.0), None)
                } else {
                    file::shift(&mut json, picks, to - *at)
                };
                change(if *copies { "Copy Keys" } else { "Move Keys" }, json, picks);
            }
            Drag::Stretch {
                base,
                picks,
                about,
                from,
            } => {
                let to = self.snapped(ui, open, &open.picks.clone(), time);
                let by = ((to - *about) / (*from - *about)).max(0.01);
                let mut json = base.clone();
                let picks = file::stretch(&mut json, picks, *about, by);
                change("Stretch Keys", json, picks);
            }
            Drag::Long { base, pick, field } => {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                let begins = file::get(base, *pick).map_or(0.0, file::at);
                let to = self.snapped(ui, open, &[*pick].into(), time);
                let mut json = base.clone();
                let list = file::list_of(&file::tracks(base)[pick.0]);
                json["tracks"][pick.0][list][pick.1][*field] = crate::json::num(file::round(to - begins));
                change("Change How Long", json, [*pick].into());
            }
            Drag::Frame {
                time: from,
                row,
                before,
            } => {
                let times = [from.min(time), from.max(time)];
                let rows = [row.min((at.y - self.top) / ROW), row.max((at.y - self.top) / ROW)];
                let mut picks = before.clone();
                for (n, row) in self.rows.iter().enumerate() {
                    let middle = n as f32 + 0.5;
                    let Kind::Track(t) = row.kind else { continue };
                    if middle < rows[0] || middle > rows[1] {
                        continue;
                    }
                    let cues = file::on(&file::tracks(&open.json)[t]).iter().enumerate();
                    picks.extend(
                        cues.filter(|(_, cue)| (times[0]..=times[1]).contains(&file::at(cue)))
                            .map(|(i, _)| (t, i)),
                    );
                }
                open.picks = picks;
            }
            Drag::End { base } => {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                let mut json = base.clone();
                file::set_length(&mut json, self.snapped(ui, open, &Picks::new(), time).max(0.01));
                let picks = open
                    .picks
                    .iter()
                    .copied()
                    .filter(|pick| file::get(&json, *pick).is_some());
                change("Change the Length", json.clone(), picks.collect());
            }
            Drag::Cursor => {
                open.playing = false;
                let time = self.snapped_cursor(ui, open, time);
                open.go_to(time);
            }
        }
        if !ui.input(|i| i.pointer.any_down()) {
            *drag = None;
        }
    }

    /// The cursor sticks to keys, not to itself.
    fn snapped_cursor(&self, ui: &Ui, open: &Open, time: f32) -> f32 {
        if ui.input(|i| i.modifiers.command) == self.snaps {
            return time;
        }
        let times = file::tracks(&open.json)
            .iter()
            .flat_map(|track| file::on(track).iter().map(file::at));
        let off = |to: &f32| (self.track.x(*to) - self.track.x(time)).abs();
        let near = times
            .chain([0.0, file::seconds(&open.json)])
            .min_by(|a, b| off(a).total_cmp(&off(b)));
        let each = self.track.step(8.0);
        near.filter(|to| off(to) <= NEAR * 0.8)
            .unwrap_or_else(|| (time / each).round() * each)
    }

    /// Files dragged onto the lanes.
    fn dropped(&self, ui: &Ui, response: &Response, asks: &mut Vec<Ask>, editor: &Editor) {
        let Some(files) = DragAndDrop::payload::<DraggedFile>(ui.ctx()) else {
            return;
        };
        let kind = editor.project.as_ref().map(|project| project.kind(&files.0));
        if !matches!(kind, Some(AssetKind::Sound | AssetKind::Timeline)) || !response.contains_pointer() {
            return;
        }
        let Some(at) = ui.input(|i| i.pointer.latest_pos()) else {
            return;
        };
        let t = theme(ui);
        let row = self.row_at(at.y);
        let y = row.map_or(at.y, |row| self.middle(row));
        let painter = ui.painter().with_clip_rect(self.clip);
        painter.vline(at.x, self.clip.y_range(), Stroke::new(1.0, t.accent));
        painter.circle_filled(pos2(at.x, y), 4.0, t.accent);
        if ui.input(|i| i.pointer.any_released()) {
            DragAndDrop::clear_payload(ui.ctx());
            asks.push(Ask::Drop {
                file: files.0.clone(),
                part: row.map(|row| self.rows[row].part.clone()).unwrap_or_default(),
                time: self.track.time(at.x).max(0.0),
            });
        }
    }
}

fn diamond(painter: &egui::Painter, at: Pos2, size: f32, color: Color32, edge: Color32) {
    let points = vec![
        at - vec2(0.0, size),
        at + vec2(size, 0.0),
        at + vec2(0.0, size),
        at - vec2(size, 0.0),
    ];
    painter.add(Shape::convex_polygon(points, color, Stroke::new(1.0, edge)));
}

/// What a dropped file is as a cue, and in which list.
pub fn cue_of(kind: AssetKind, name: &str) -> (&'static str, Value) {
    match kind {
        AssetKind::Sound => ("sounds", json!({ "file": name })),
        _ => ("timelines", json!({ "play": name })),
    }
}
