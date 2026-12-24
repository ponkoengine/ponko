//! What is held shows: the lamp of an action in the list, and the large
//! display beside its keys.

use std::collections::HashMap;

use eframe::egui::{Align2, Color32, CornerRadius, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2};
use ponko::actions::{Action, Axis2Binding, AxisBinding};
use ponko::input::{GamepadStick, Input};

use crate::theme::{self, Theme, size, space, theme};

/// What an action is now.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Live {
    pub down: bool,
    pub at: Vec2,
}

impl Live {
    pub fn is_on(self) -> bool {
        self.down || self.at.length() > 0.02
    }
}

/// What `action` is in this frame.
pub fn now(input: &Input, name: &str, action: &Action) -> Live {
    match action {
        Action::Axis(_) => Live {
            down: false,
            at: Vec2::new(input.action_axis(name), 0.0),
        },
        Action::Axis2(_) => {
            let v = input.action_axis2(name);
            Live {
                down: false,
                at: Vec2::new(v.x, v.y),
            }
        }
        _ => Live {
            down: input.action_down(name),
            at: Vec2::ZERO,
        },
    }
}

/// Amounts that last a frame only, such as the mouse's movement, seen a
/// little longer.
#[derive(Default)]
pub struct Trails(pub HashMap<String, Vec2>);

/// Whether a source gives how far, not where: by how much, for a display.
fn per_frame(action: &Action) -> Option<Vec2> {
    match action {
        Action::Axis(list) => list.iter().find_map(|b| match b {
            AxisBinding::Wheel { scale, .. } | AxisBinding::Gesture { scale, .. } => {
                Some(Vec2::new(0.5 / scale.abs().max(1e-6), 0.0))
            }
            _ => None,
        }),
        Action::Axis2(list) => list.iter().find_map(|b| match b {
            Axis2Binding::Drag { scale } => Some(Vec2::splat(0.02 / scale.abs().max(1e-6))),
            _ => None,
        }),
        _ => None,
    }
}

impl Trails {
    /// What `action` is now; once a frame.
    pub fn live(&mut self, input: &Input, name: &str, action: &Action) -> Live {
        let live = now(input, name, action);
        if action.axes2().iter().any(|b| matches!(b, Axis2Binding::Mouse { .. })) {
            // How fast a hand moves jumps from frame to frame.
            let trail = self.0.entry(name.to_string()).or_default();
            let to = live.at.clamp(Vec2::splat(-1.0), Vec2::splat(1.0));
            *trail += (to - *trail) * 0.3;
            if to == Vec2::ZERO && trail.length() < 0.02 {
                *trail = Vec2::ZERO;
            }
            return Live {
                down: false,
                at: *trail,
            };
        }
        let Some(by) = per_frame(action) else {
            self.0.remove(name);
            return live;
        };
        let at = live.at;
        // Held keys and sticks beside the mouse are as they are.
        let steady = at.length() > 0.3 && at.length() <= 1.001;
        let trail = self.0.entry(name.to_string()).or_default();
        *trail = if steady { at } else { *trail * 0.86 + at * by };
        if trail.length() < 0.02 {
            *trail = Vec2::ZERO;
        }
        *trail = trail.clamp(Vec2::splat(-1.0), Vec2::splat(1.0));
        Live {
            down: false,
            at: *trail,
        }
    }

    pub fn is_moving(&self) -> bool {
        self.0.values().any(|trail| *trail != Vec2::ZERO)
    }
}

/// The small one in a row, its middle at `at`.
pub fn lamp(painter: &Painter, t: &Theme, at: Pos2, action: &Action, live: Live) {
    match action {
        Action::Axis(_) => {
            let rect = Rect::from_center_size(at, Vec2::new(28.0, 6.0));
            painter.rect_filled(rect, CornerRadius::same(3), t.active);
            let x = at.x + live.at.x.clamp(-1.0, 1.0) * 11.0;
            let color = if live.is_on() { t.accent } else { t.text_faint };
            painter.circle_filled(pos2(x, at.y), 4.0, color);
        }
        Action::Axis2(_) => {
            painter.circle(at, 9.0, t.field, Stroke::new(1.0, t.active));
            let color = if live.is_on() { t.accent } else { t.text_faint };
            painter.circle_filled(at + inside(live.at) * 6.0, 3.0, color);
        }
        _ => {
            if live.down {
                painter.circle_filled(at, 8.0, t.accent.gamma_multiply(0.3));
                painter.circle_filled(at, 5.0, t.accent);
            } else {
                painter.circle(at, 5.0, Color32::TRANSPARENT, Stroke::new(1.0, t.text_faint));
            }
        }
    }
}

fn inside(v: Vec2) -> Vec2 {
    if v.length() > 1.0 { v.normalized() } else { v }
}

/// The dead zone of a controller in the action, and the stick it reads.
fn dead_zone(action: &Action) -> Option<(f32, Option<GamepadStick>)> {
    match action {
        Action::Axis(list) => list.iter().find_map(|b| match b {
            AxisBinding::Gamepad { deadzone, .. } => Some((*deadzone, None)),
            _ => None,
        }),
        Action::Axis2(list) => list.iter().find_map(|b| match b {
            Axis2Binding::Gamepad { deadzone, stick, .. } => Some((*deadzone, Some(*stick))),
            _ => None,
        }),
        _ => None,
    }
}

/// The large one, where every key of the action can be tried.
pub fn display(ui: &mut Ui, input: &Input, action: &Action, live: Live) {
    let t = theme(ui);
    let high = if matches!(action, Action::Axis2(_)) {
        112.0
    } else {
        52.0
    };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), high), Sense::hover());
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let line = Stroke::new(1.0, if live.is_on() { t.accent } else { t.line });
    painter.rect(
        rect,
        CornerRadius::same(space::ROUND),
        t.field,
        line,
        StrokeKind::Inside,
    );
    let small = theme::regular(size::SMALL);
    let says =
        |at: Pos2, align: Align2, text: &str, color: Color32| painter.text(at, align, text, small.clone(), color);
    let zone = dead_zone(action);
    match action {
        Action::Axis(_) => {
            let bar = Rect::from_center_size(rect.center() + Vec2::new(0.0, -6.0), Vec2::new(rect.width() * 0.6, 8.0));
            painter.rect_filled(bar, CornerRadius::same(4), t.active);
            if let Some((dead, _)) = zone {
                let middle = Rect::from_center_size(bar.center(), Vec2::new(bar.width() * dead, 8.0));
                painter.rect_filled(middle, CornerRadius::ZERO, t.text_faint.gamma_multiply(0.5));
            }
            painter.vline(
                bar.center().x,
                bar.expand(3.0).y_range(),
                Stroke::new(1.0, t.text_faint),
            );
            let x = bar.center().x + live.at.x.clamp(-1.0, 1.0) * bar.width() / 2.0;
            painter.circle_filled(
                pos2(x, bar.center().y),
                7.0,
                if live.is_on() { t.accent } else { t.text_dim },
            );
            let text = format!("{:.2}", live.at.x + 0.0);
            says(
                rect.center_bottom() - Vec2::new(0.0, 5.0),
                Align2::CENTER_BOTTOM,
                &text,
                t.text_dim,
            );
            says(
                bar.left_center() - Vec2::new(12.0, 0.0),
                Align2::RIGHT_CENTER,
                "−1",
                t.text_faint,
            );
            says(
                bar.right_center() + Vec2::new(12.0, 0.0),
                Align2::LEFT_CENTER,
                "1",
                t.text_faint,
            );
        }
        Action::Axis2(_) => {
            let center = rect.left_center() + Vec2::new(high / 2.0 + 4.0, 0.0);
            let radius = high / 2.0 - 12.0;
            painter.circle(center, radius, t.panel, Stroke::new(1.0, t.active));
            let cross = Stroke::new(1.0, t.line);
            painter.hline(center.x - radius..=center.x + radius, center.y, cross);
            painter.vline(center.x, center.y - radius..=center.y + radius, cross);
            if let Some((dead, stick)) = zone {
                let shade = t.text_faint.gamma_multiply(0.35);
                let dead = (radius * dead.clamp(0.0, 1.0)).max(8.0);
                painter.circle(center, dead, shade, Stroke::new(1.0, t.text_faint));
                // Where the stick itself is.
                if let Some(stick) = stick {
                    for &pad in input.gamepads() {
                        let raw = input.gamepad_stick(pad, stick);
                        let at = center + inside(Vec2::new(raw.x, raw.y)) * radius;
                        painter.circle_stroke(at, 7.0, Stroke::new(1.5, t.text_faint));
                    }
                }
            }
            let color = if live.is_on() { t.accent } else { t.text_dim };
            painter.circle_filled(center + inside(live.at) * radius, 5.0, color);
            let left = center.x + radius + 22.0;
            let text = format!("across {:.2}\ndown {:.2}", live.at.x + 0.0, live.at.y + 0.0);
            says(pos2(left, center.y - 14.0), Align2::LEFT_CENTER, &text, t.text_dim);
            let about = if zone.is_some() {
                "The grey middle is the dead zone"
            } else {
                "Hold its keys to try them"
            };
            says(pos2(left, center.y + 22.0), Align2::LEFT_CENTER, about, t.text_faint);
        }
        _ => {
            let (text, color) = if live.down {
                ("Pressed", t.accent)
            } else {
                ("Press one of its keys to try it", t.text_faint)
            };
            let galley = painter.layout_no_wrap(text.into(), theme::regular(size::BODY), color);
            let x = rect.center().x - galley.size().x / 2.0 + 10.0;
            lamp(&painter, &t, pos2(x - 16.0, rect.center().y), action, live);
            painter.galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, color);
        }
    }
}
