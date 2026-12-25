//! Time from left to right: a ruler, what can be dragged along it, and
//! looking at a part of it larger.

use eframe::egui::{self, Align2, Color32, CursorIcon, PointerButton, Pos2, Rect, Response, Sense, Stroke, Ui, vec2};

use crate::theme::{self, theme};

/// How high the ruler is.
pub const RULER: f32 = 18.0;

/// The part of the time that is shown.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Part {
    pub from: f32,
    /// All of it, until it is looked at from nearer.
    pub to: Option<f32>,
}

/// The time over `rect`.
#[derive(Debug, Clone, Copy)]
pub struct Track {
    pub rect: Rect,
    from: f32,
    to: f32,
}

impl Part {
    /// The track of `whole` seconds over `rect`. The wheel looks nearer,
    /// where the pointer is; the other button moves it.
    pub fn track(&mut self, ui: &Ui, response: &Response, rect: Rect, whole: f32) -> Track {
        self.track_by(ui, response, rect, whole, true)
    }

    /// The same; without `wheel` that is for something else, unless Ctrl or
    /// Cmd is held.
    pub fn track_by(&mut self, ui: &Ui, response: &Response, rect: Rect, whole: f32, wheel: bool) -> Track {
        let whole = whole.max(1e-3);
        let mut to = self.to.unwrap_or(whole).min(whole);
        self.from = self.from.clamp(0.0, (to - 1e-3).max(0.0));
        if response.contains_pointer() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta()));
            let now = Track {
                rect,
                from: self.from,
                to,
            };
            let by = pinch * if wheel { (scroll.y * 0.006).exp() } else { 1.0 };
            if (by - 1.0).abs() > 1e-4
                && let Some(at) = ui.input(|i| i.pointer.hover_pos())
            {
                let at = now.time(at.x);
                let long = ((to - self.from) / by).clamp((whole * 0.002).max(0.01).min(whole), whole);
                let share = (at - self.from) / (to - self.from);
                self.from = (at - share * long).clamp(0.0, whole - long);
                to = self.from + long;
            }
            let aside = if response.dragged_by(PointerButton::Primary) {
                0.0
            } else {
                response.drag_delta().x
            };
            let moved = (scroll.x + aside) * (to - self.from) / rect.width();
            let moved = moved.clamp(to - whole, self.from);
            self.from -= moved;
            to -= moved;
        }
        self.to = (self.from > 0.0 || to < whole).then_some(to);
        Track {
            rect,
            from: self.from,
            to,
        }
    }
}

impl Track {
    pub fn x(self, time: f32) -> f32 {
        egui::remap(time, self.from..=self.to, self.rect.x_range())
    }

    pub fn time(self, x: f32) -> f32 {
        egui::remap(x, self.rect.x_range(), self.from..=self.to)
    }

    /// The shortest round time that is at least `points` wide.
    pub fn step(self, points: f32) -> f32 {
        let wide = (self.to - self.from) / self.rect.width() * points;
        for ten in [1.0, 10.0, 100.0, 1e3, 1e4, 1e5] {
            for step in [0.001, 0.002, 0.005] {
                if step * ten >= wide {
                    return step * ten;
                }
            }
        }
        1e3
    }

    /// The seconds of it, over the top of the rectangle.
    pub fn ruler(self, ui: &Ui) {
        let t = theme(ui);
        let each = self.step(64.0);
        let painter = ui.painter().with_clip_rect(self.rect);
        let mut n = (self.from / each).floor() as i64;
        while (n as f32) * each <= self.to {
            let time = n as f32 * each;
            let x = self.x(time);
            painter.vline(
                x,
                self.rect.top() + RULER - 5.0..=self.rect.top() + RULER,
                Stroke::new(1.0, t.text_faint),
            );
            painter.vline(
                x,
                self.rect.top() + RULER..=self.rect.bottom(),
                Stroke::new(1.0, t.line),
            );
            let at = Pos2::new(x + 4.0, self.rect.top() + 2.0);
            painter.text(
                at,
                Align2::LEFT_TOP,
                clock(time, each),
                theme::regular(10.0),
                t.text_faint,
            );
            n += 1;
        }
    }

    /// A line at `time` that can be dragged, with a grip on its top or its
    /// bottom. The new time; the response says when it changed.
    pub fn handle(self, ui: &Ui, name: &str, time: f32, color: Color32, top: bool, left: bool) -> (Response, f32) {
        let x = self.x(time);
        let y = if top {
            self.rect.top() + RULER
        } else {
            self.rect.bottom() - 14.0
        };
        let grip = if left {
            Rect::from_min_size(Pos2::new(x - 11.0, y), vec2(11.0, 14.0))
        } else {
            Rect::from_min_size(Pos2::new(x, y), vec2(11.0, 14.0))
        };
        let id = ui.scope_id().with(name);
        let mut response = ui.interact(grip.expand2(vec2(2.0, 3.0)).intersect(self.rect), id, Sense::drag());
        let info = egui::WidgetInfo::labeled(egui::Role::Slider, true, name);
        response.widget_info(|| info.clone());
        let hot = response.hovered() || response.dragged();
        if hot {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        let painter = ui.painter().with_clip_rect(self.rect);
        painter.vline(
            x,
            self.rect.top() + RULER..=self.rect.bottom(),
            Stroke::new(if hot { 2.0 } else { 1.0 }, color),
        );
        painter.rect_filled(grip, 2.0, color);
        let icon = if left {
            crate::icons::CARET_RIGHT
        } else {
            crate::icons::CARET_LEFT
        };
        painter.text(
            grip.center(),
            Align2::CENTER_CENTER,
            icon,
            theme::regular(9.0),
            theme(ui).on_accent,
        );
        let mut time = time;
        if response.dragged()
            && let Some(at) = ui.input(|i| i.pointer.latest_pos())
        {
            let grabbed = ui.input(|i| i.pointer.press_origin()).map_or(0.0, |from| from.x);
            // From where it was taken, so that it doesn't jump.
            let off = ui.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || grabbed - x));
            time = self.time(at.x - off);
            if response.drag_delta().x != 0.0 {
                response.mark_changed();
            }
        } else {
            ui.data_mut(|d| d.remove::<f32>(id));
        }
        (response, time)
    }

    /// Where it is while it plays.
    pub fn cursor(self, ui: &Ui, time: f32) {
        self.cursor_in(ui, time, theme(ui).text);
    }

    pub fn cursor_in(self, ui: &Ui, time: f32, color: Color32) {
        let painter = ui.painter().with_clip_rect(self.rect);
        let line = Stroke::new(1.5, color);
        painter.vline(self.x(time), self.rect.top() + 4.0..=self.rect.bottom(), line);
    }

    /// `rect` between two times.
    pub fn between(self, from: f32, to: f32) -> Rect {
        let top = self.rect.top() + RULER;
        let [a, b] = [from, to].map(|time| self.x(time).clamp(self.rect.left(), self.rect.right()));
        Rect::from_min_max(Pos2::new(a, top), Pos2::new(b, self.rect.bottom()))
    }
}

/// A time as exactly as steps of `each` need it: `1:05`, `3.25`.
pub fn clock(time: f32, each: f32) -> String {
    let digits = if each >= 1.0 {
        0
    } else if each >= 0.1 {
        1
    } else if each >= 0.01 {
        2
    } else {
        3
    };
    if time >= 60.0 {
        let minutes = (time / 60.0).floor();
        let width = if digits == 0 { 2 } else { digits + 3 };
        format!("{minutes}:{:0width$.digits$}", time - minutes * 60.0)
    } else {
        format!("{time:.digits$}")
    }
}
