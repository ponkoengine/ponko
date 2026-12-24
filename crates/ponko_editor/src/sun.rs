//! Where the sun stands, as a picture to drag it in: the sky seen from
//! below, with the horizon as a ring. Outside of the ring it is night.

use eframe::egui::{self, Align2, Color32, CursorIcon, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};

use crate::theme::{self, Theme, size, theme};

/// How large the ring of the horizon is, of the whole.
const HORIZON: f32 = 0.74;

/// How high the sun stands above the horizon and which way, in degrees: 0
/// is -Z, 90 is X.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sun {
    pub height: f32,
    pub turn: f32,
}

impl Sun {
    /// Moved by so many degrees; it goes no further than straight up.
    pub fn moved(self, up: f32, around: f32) -> Self {
        Self {
            height: (self.height + up).clamp(-90.0, 90.0),
            turn: (self.turn + around).rem_euclid(360.0),
        }
    }

    /// The way from the world to the sun.
    pub fn way(self) -> ponko::prelude::Vec3 {
        let (up, flat) = self.height.to_radians().sin_cos();
        let (x, z) = self.turn.to_radians().sin_cos();
        ponko::prelude::vec3(x * flat, up, -z * flat)
    }

    /// Where it is in a ring of size 1.
    fn on_dial(self) -> Vec2 {
        let far = if self.height >= 0.0 {
            (1.0 - self.height / 90.0) * HORIZON
        } else {
            HORIZON - self.height / 90.0 * (1.0 - HORIZON)
        };
        Vec2::angled((self.turn - 90.0).to_radians()) * far
    }

    fn of_dial(at: Vec2) -> Self {
        let far = at.length().min(1.0);
        let height = if far <= HORIZON {
            (1.0 - far / HORIZON) * 90.0
        } else {
            -(far - HORIZON) / (1.0 - HORIZON) * 90.0
        };
        Self {
            height: height.round(),
            turn: (at.angle().to_degrees() + 90.0).rem_euclid(360.0).round(),
        }
    }

    /// In words: "45° high", "10° below the horizon".
    pub fn in_words(self) -> String {
        let height = self.height.round();
        if height < 0.0 {
            format!("{:.0}° below the horizon", -height)
        } else if height > 88.0 {
            "Straight above".to_string()
        } else {
            format!("{height:.0}° high")
        }
    }
}

/// Draws the sky from below with the sun in it.
pub fn paint(painter: &egui::Painter, t: &Theme, rect: Rect, sun: Sun, hot: bool) {
    let (center, half) = (rect.center(), rect.width() / 2.0 - 1.0);
    let ring = half * HORIZON;
    painter.circle(center, half, t.field, Stroke::new(1.0, t.line));
    painter.circle(center, ring, t.raised, Stroke::new(1.0, t.active));
    let mark = |way: Vec2, text: &str, color: Color32| {
        let font = theme::semibold(size::SMALL - 1.0);
        painter.line_segment(
            [center + way * (ring - 4.0), center + way * ring],
            Stroke::new(1.5, color),
        );
        // In the ring of the night, where the sun rarely is.
        painter.text(
            center + way * (ring + half + 3.0) / 2.0,
            Align2::CENTER_CENTER,
            text,
            font,
            color,
        );
    };
    mark(Vec2::RIGHT, "X", t.axes[0]);
    mark(Vec2::DOWN, "Z", t.axes[2]);
    painter.circle_filled(center, 1.5, t.text_faint);
    let at: Pos2 = center + sun.on_dial() * half;
    let day = sun.height >= 0.0;
    let color = if day { t.kind_light } else { t.text_faint };
    painter.line_segment([center, at], Stroke::new(1.0, color.gamma_multiply(0.5)));
    if day {
        for i in 0..8 {
            let way = Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4);
            painter.line_segment([at + way * 7.5, at + way * 10.5], Stroke::new(1.5, color));
        }
    }
    let line = Stroke::new(1.5, if hot { t.text } else { t.panel });
    painter.circle(at, 5.5, color, line);
}

/// The same to drag the sun in; where it was dragged to.
pub fn dial(ui: &mut Ui, side: f32, sun: Sun) -> (Response, Option<Sun>) {
    let t = theme(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::click_and_drag());
    let info = egui::WidgetInfo::labeled(egui::Role::Slider, ui.is_enabled(), "Where the sun stands");
    response.widget_info(|| info.clone());
    let hot = response.hovered() || response.dragged() || response.has_focus();
    paint(ui.painter(), &t, rect, sun, hot);
    let mut to = None;
    if response.is_pointer_button_down_on()
        && let Some(at) = response.interact_pointer_pos()
    {
        to = Some(Sun::of_dial((at - rect.center()) / (side / 2.0 - 1.0)));
    }
    if crate::fields::by_keys(ui, &response, |x, y| to = Some(sun.moved(y * 50.0, x * 50.0))) {
        ui.request_repaint();
    }
    let response = response.on_hover_cursor(CursorIcon::Grab);
    (response, to.filter(|to| *to != sun))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sun_is_where_it_was_dragged_to() {
        for sun in [
            Sun {
                height: 45.0,
                turn: 115.0,
            },
            Sun {
                height: -30.0,
                turn: 270.0,
            },
            Sun {
                height: 0.0,
                turn: 10.0,
            },
        ] {
            assert_eq!(Sun::of_dial(sun.on_dial()), sun);
        }
        let low = Sun {
            height: 80.0,
            turn: 350.0,
        }
        .moved(20.0, 20.0);
        assert_eq!(
            low,
            Sun {
                height: 90.0,
                turn: 10.0
            }
        );
        assert!(
            (Sun {
                height: 0.0,
                turn: 90.0
            }
            .way()
                - ponko::prelude::Vec3::X)
                .length()
                < 1e-6
        );
    }
}
