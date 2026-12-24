//! Something to turn and look at from all sides, with an engine of its own:
//! the file in the large preview, the shape on a material's page.

use eframe::egui::{self, Color32, PointerButton, Pos2, Rect, Sense, Ui, Vec2};
use ponko::prelude::{Color, Vec2 as Point};

use crate::document::Document;
use crate::options::Options;
use crate::stage::{Look, Stage};
use crate::studio;
use crate::theme::theme;
use crate::view::{Camera, Kind};

pub struct Turntable {
    pub stage: Stage,
    /// What stands on it.
    pub doc: Document,
    pub camera: Camera,
    /// How large the map is that the engine shows without a document.
    pub map: Option<Point>,
    /// How much farther away the camera begins than it has to.
    pub away: f32,
    /// Whether the camera looks at it already.
    pub framed: bool,
}

impl Turntable {
    /// Whether it has something to do without being touched.
    pub fn is_busy(&self) -> bool {
        self.stage.is_busy() || !self.framed
    }

    /// Draws it in all of `ui`, and turns it with the pointer. `seconds` is
    /// how long what moves on it goes on.
    ///
    /// # Errors
    /// Says why nothing can be seen.
    pub fn ui(&mut self, ui: &mut Ui, back: Color32, seconds: f32) -> Result<(), String> {
        let t = theme(ui);
        let rect = ui.available_rect_before_wrap();
        let scale = ui.ctx().pixels_per_point();
        let pixels = [(rect.width() * scale) as u32, (rect.height() * scale) as u32];
        if pixels[0] < 8 || pixels[1] < 8 {
            return Ok(());
        }
        let size = Point::new(rect.width(), rect.height());
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        self.steer(ui, &response, rect);
        self.stage.sync(&mut self.doc, &std::collections::HashSet::new());
        if !self.framed && self.stage.progress().is_none() {
            self.framed = true;
            let seen = match self.map {
                Some(map) => {
                    studio::fit_flat(&mut self.camera, Point::ZERO, map, size);
                    true
                }
                None => studio::fit(&mut self.camera, &self.stage, &self.doc, size),
            };
            if !seen {
                let why = self.stage.problems().next().map(|(_, _, why)| why.to_string());
                return Err(why.unwrap_or_else(|| "Nothing in it can be seen".into()));
            }
            if self.camera.kind == Kind::Solid {
                let pivot = self.camera.pivot();
                self.camera.distance *= self.away;
                self.camera.look_at(pivot);
            } else {
                self.camera.zoom_by(1.0 / self.away, Point::ZERO);
            }
            // One small sprite isn't blown up to the whole window.
            self.camera.zoom = self.camera.zoom.min(12.0);
        }
        if seconds > 0.0 && self.framed {
            self.stage.go_on(seconds);
            ui.ctx().request_repaint();
        }
        let [r, g, b, _] = back.to_array().map(|c| f32::from(c) / 255.0);
        let look = Look {
            background: Color::rgb(r, g, b),
            options: Options {
                grid: false,
                ..Options::default()
            },
            line: Color::WHITE,
            axes: [Color::WHITE; 3],
            inset: None,
        };
        let picture = self.stage.draw(&self.camera, pixels, scale, &look, Vec::new());
        if self.stage.is_busy() {
            ui.ctx().request_repaint();
        }
        if self.framed {
            if let Some(picture) = picture {
                let whole = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
                ui.painter().image(picture, rect, whole, Color32::WHITE);
            }
        } else {
            let spin = Rect::from_center_size(rect.center(), Vec2::splat(22.0));
            ui.put(spin, egui::Spinner::new().size(22.0).color(t.accent));
        }
        Ok(())
    }

    fn steer(&mut self, ui: &Ui, response: &egui::Response, rect: Rect) {
        let by = ui.input(|i| i.pointer.delta());
        let by = Point::new(by.x, by.y);
        let solid = self.camera.kind == Kind::Solid;
        if solid && response.dragged_by(PointerButton::Primary) {
            self.camera.orbit(by);
        } else if response.dragged() {
            self.camera.pan(by, rect.height());
        }
        if response.hovered() {
            let (scrolled, pinch) = ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta()));
            let factor = pinch * (scrolled * 0.004).exp();
            if (factor - 1.0).abs() > 1e-4 {
                let at = ui.input(|i| i.pointer.hover_pos()).unwrap_or(rect.center()) - rect.center();
                self.camera.zoom_by(factor, Point::new(at.x, at.y));
            }
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
    }
}
