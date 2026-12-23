//! Shows an image, sharp, at any size.

use eframe::egui::{self, Color32, ColorImage, Pos2, Rect, RichText, Sense, TextureHandle, TextureOptions, Ui, Vec2};

use super::{AssetEditor, EditorDef};
use crate::editor::Editor;
use crate::project::AssetKind;
use crate::theme::{size, theme};
use crate::{icons, widgets};

inventory::submit! {
    EditorDef {
        opens: |kind| kind == AssetKind::Image,
        make: |name| Box::new(Image { name, picture: None, zoom: None, shift: Vec2::ZERO }),
    }
}

struct Image {
    name: String,
    picture: Option<Result<TextureHandle, String>>,
    /// Points per pixel; `None` to fit the tab.
    zoom: Option<f32>,
    shift: Vec2,
}

impl AssetEditor for Image {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let t = theme(ui);
        let picture = self.picture.get_or_insert_with(|| {
            let file = editor.project.as_ref().map(|p| p.file(&self.name));
            let image = file
                .ok_or("no project is open".to_string())
                .and_then(|file| image::open(file).map(|i| i.into_rgba8()).map_err(|e| e.to_string()))?;
            let shape = [image.width() as usize, image.height() as usize];
            let pixels = ColorImage::from_rgba_unmultiplied(shape, &image);
            Ok(ui.ctx().load_texture(&self.name, pixels, TextureOptions::NEAREST))
        });
        let picture = match picture {
            Ok(picture) => picture.clone(),
            Err(error) => {
                widgets::empty(ui, icons::WARNING, "This image can't be shown", error, |_| {});
                return;
            }
        };
        let pixels = picture.size_vec2();
        widgets::toolbar(ui, |ui| {
            ui.label(
                RichText::new(format!("{} × {}", pixels.x, pixels.y))
                    .color(t.text_dim)
                    .size(size::SMALL),
            );
            if widgets::icon_button(ui, icons::FRAME_CORNERS, self.zoom.is_none(), "Fit the tab").clicked() {
                self.zoom = None;
                self.shift = Vec2::ZERO;
            }
        });
        let rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        let fit = ((rect.size() - Vec2::splat(40.0)) / pixels)
            .min_elem()
            .clamp(0.01, 16.0);
        let mut zoom = self.zoom.unwrap_or(fit);
        self.shift += response.drag_delta();
        if response.contains_pointer() {
            let scrolled = ui.input(|i| i.smooth_scroll_delta().y);
            let by = ui.input(egui::InputState::zoom_delta) * (scrolled * 0.004).exp();
            if (by - 1.0).abs() > 1e-4 {
                let at = ui.input(|i| i.pointer.hover_pos()).unwrap_or(rect.center()) - rect.center();
                zoom = (zoom * by).clamp(0.05, 64.0);
                self.shift = at - (at - self.shift) * (zoom / self.zoom.unwrap_or(fit));
                self.zoom = Some(zoom);
            }
        }
        let shown = Rect::from_center_size(rect.center() + self.shift, pixels * zoom);
        let painter = ui.painter().with_clip_rect(rect);
        painter.rect_filled(rect, 0.0, t.field);
        squares(&painter, shown.intersect(rect), t.panel, t.raised);
        let whole = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
        painter.image(picture.id(), shown, whole, Color32::WHITE);
    }
}

/// The pattern that shows where an image is see-through.
pub fn squares(painter: &egui::Painter, rect: Rect, a: Color32, b: Color32) {
    const SIDE: f32 = 12.0;
    if !rect.is_positive() {
        return;
    }
    let painter = painter.with_clip_rect(rect);
    painter.rect_filled(rect, 0.0, a);
    let (columns, rows) = (
        (rect.width() / SIDE).ceil() as i32,
        (rect.height() / SIDE).ceil() as i32,
    );
    for y in 0..rows {
        for x in (y % 2..columns).step_by(2) {
            let at = rect.min + Vec2::new(x as f32, y as f32) * SIDE;
            painter.rect_filled(Rect::from_min_size(at, Vec2::splat(SIDE)), 0.0, b);
        }
    }
}
