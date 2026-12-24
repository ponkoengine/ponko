//! The Ponko logo, from the repository's `assets/branding`: the file as it
//! is, never redrawn or recoloured.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, ColorImage, IconData, Id, Pos2, Rect, Sense, TextureHandle, TextureOptions, Ui, Vec2,
};
use image::imageops::{FilterType, resize};
use image::{ImageBuffer, Rgba};

const LARGE: &[u8] = include_bytes!("../../../assets/branding/ponko-face-1024.png");
const ICON: &[u8] = include_bytes!("../../../assets/branding/ponko-face-512.png");

fn read(file: &[u8]) -> image::RgbaImage {
    // The files are part of the program: a test reads them.
    image::load_from_memory(file)
        .map(image::DynamicImage::into_rgba8)
        .unwrap_or_default()
}

/// The icon of the window and in the dock.
pub fn window_icon() -> Arc<IconData> {
    let image = read(ICON);
    let (width, height) = image.dimensions();
    Arc::new(IconData {
        rgba: image.into_raw(),
        width,
        height,
    })
}

/// Shows the logo in a square of `side` points.
pub fn show(ui: &mut Ui, side: f32) {
    let scale = ui.ctx().pixels_per_point();
    let pixels = (side * scale).round().max(1.0) as u32;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    // One picture per size, made for exactly these pixels: the graphics
    // card's own scaling would blur or roughen it.
    let id = Id::unique(("logo", pixels));
    let known = ui.data(|d| d.get_temp::<TextureHandle>(id));
    let texture = known.unwrap_or_else(|| {
        let texture = ui.ctx().load_texture("logo", scaled(pixels), TextureOptions::LINEAR);
        ui.data_mut(|d| d.insert_temp(id, texture.clone()));
        texture
    });
    let snap = |v: f32| (v * scale).round() / scale;
    let corner = egui::pos2(snap(rect.left()), snap(rect.top()));
    let at = Rect::from_min_size(corner, Vec2::splat(pixels as f32 / scale));
    let whole = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
    ui.painter().image(texture.id(), at, whole, Color32::WHITE);
}

fn scaled(pixels: u32) -> ColorImage {
    let image = read(LARGE);
    // With its colours weighted by how opaque they are: what is invisible
    // must not darken the edges.
    let weighted = ImageBuffer::from_fn(image.width(), image.height(), |x, y| {
        let [r, g, b, a] = image.get_pixel(x, y).0.map(|v| f32::from(v) / 255.0);
        Rgba([r * a, g * a, b * a, a])
    });
    let small = resize(&weighted, pixels, pixels, FilterType::Lanczos3);
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let bytes: Vec<u8> = small
        .pixels()
        .flat_map(|p| {
            let [r, g, b, a] = p.0;
            [r.min(a), g.min(a), b.min(a), a].map(byte)
        })
        .collect();
    ColorImage::from_rgba_premultiplied([pixels as usize; 2], &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_files_can_be_read_at_any_size() {
        assert_eq!(window_icon().width, 512);
        for pixels in [20, 53, 104] {
            let image = scaled(pixels);
            assert_eq!(image.size, [pixels as usize; 2]);
            assert!(image.pixels.iter().any(|p| p.a() == 255), "something is there");
            assert_eq!(image.pixels[0].a(), 0, "and around it nothing");
        }
    }
}
