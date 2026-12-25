//! Draws a colour picker's square and strips, from textures of its own.

use super::color_picker::Part;
use super::{Ui, UiId};
use crate::camera::Rect;
use crate::color::Color;
use crate::render::batch::{SpriteInstance, uv_region};
use crate::texture::Texture;
use glam::Vec2;

/// The square's texture is this many texels a side.
const SQUARE: u32 = 32;
/// The strips' textures are this many texels long.
const STRIP: u32 = 128;

/// The colour pickers' gradient textures, made and kept by the drawing.
#[derive(Debug, Default)]
pub(crate) struct ColorTextures {
    /// The hue circle along a strip.
    hue: Option<Texture>,
    /// White from clear to opaque along a strip.
    ramp: Option<Texture>,
    /// Each square's colours for the hue it was baked for.
    squares: Vec<Square>,
    /// Reused for baking.
    pixels: Vec<u8>,
    /// Every texture made or updated, with its pixels, for the offscreen
    /// render tests, whose rig has no renderer to make them.
    #[cfg(all(test, feature = "window", feature = "3d"))]
    pub(crate) uploads: Vec<(crate::texture::Texture, Vec<u8>)>,
}

/// A square's texture.
#[derive(Debug)]
struct Square {
    area: UiId,
    texture: Texture,
    hue: f32,
}

/// The part of a `texels`-long texture between its first and last texels'
/// centres: a quad drawn with it starts and ends exactly on the colours
/// baked at the ends.
fn centres(texels: u32) -> f32 {
    0.5 / texels as f32
}

impl crate::ctx::Ctx {
    /// What a colour picker's square or strip draws in its `content` box.
    pub(super) fn draw_color_parts(&mut self, ui: &Ui, id: UiId, content: Rect, z: f32) {
        let Some((part, color, [h, _, _])) = ui.color_part(id) else {
            return;
        };
        let Some(n) = ui.node(id) else { return };
        let scale = ui.scale();
        match part {
            Part::Area => {
                let texture = self.color_square(ui, id, h);
                let edge = centres(SQUARE);
                self.color_quad(
                    texture,
                    content,
                    [edge, edge],
                    [1.0 - 2.0 * edge; 2],
                    Color::WHITE,
                    z + 0.3,
                );
            }
            Part::Hue => {
                let texture = self.color_strip(true);
                let edge = centres(STRIP);
                self.color_quad(
                    texture,
                    content,
                    [edge, 0.5],
                    [1.0 - 2.0 * edge, 0.0],
                    Color::WHITE,
                    z + 0.3,
                );
                self.color_strip_thumb(content, n.value, scale, z);
            }
            Part::Alpha => {
                // A checkerboard under the colour, from clear to opaque.
                let cell = (content.size().y * 0.5).max(1.0);
                let (light, dark) = (Color::rgb(0.8, 0.8, 0.8), Color::rgb(0.55, 0.55, 0.55));
                let mut x = content.min.x;
                let mut column = 0;
                while x < content.max.x {
                    let w = cell.min(content.max.x - x);
                    for row in 0..2 {
                        let fill = if (column + row) % 2 == 0 { light } else { dark };
                        let y = content.min.y + row as f32 * cell;
                        let h = cell.min(content.max.y - y);
                        self.gfx.ui_fill(Rect::new(x, y, w, h), fill, z + 0.25);
                    }
                    x += cell;
                    column += 1;
                }
                let texture = self.color_strip(false);
                let edge = centres(STRIP);
                let tint = color.with_alpha(1.0);
                self.color_quad(texture, content, [edge, 0.5], [1.0 - 2.0 * edge, 0.0], tint, z + 0.3);
                self.color_strip_thumb(content, n.value, scale, z);
            }
        }
    }

    /// A strip's thumb at `value` along it: a white bar edged in black.
    fn color_strip_thumb(&mut self, content: Rect, value: f32, scale: f32, z: f32) {
        let x = content.min.x + value.clamp(0.0, 1.0) * content.size().x;
        let (outer, inner) = (4.0 * scale, 2.0 * scale);
        let tall = content.size().y + 4.0 * scale;
        let top = content.min.y - 2.0 * scale;
        self.gfx
            .ui_fill(Rect::new(x - outer * 0.5, top, outer, tall), Color::BLACK, z + 0.5);
        self.gfx.ui_fill(
            Rect::new(x - inner * 0.5, top + scale, inner, tall - 2.0 * scale),
            Color::WHITE,
            z + 0.55,
        );
    }

    /// `texture`'s part from `uv` `size` big, stretched over `rect`.
    fn color_quad(&mut self, texture: Texture, rect: Rect, uv: [f32; 2], size: [f32; 2], tint: Color, z: f32) {
        if rect.size().cmple(Vec2::ZERO).any() {
            return;
        }
        self.gfx.ui_list.push(
            texture.id,
            z,
            SpriteInstance::new(rect.min.into(), rect.size().into(), [0.0, 0.0], 0.0, tint.to_rgba8())
                .with_uv(uv_region(uv, size)),
        );
    }

    /// Makes the gradient textures every picker of the UI draws with, as
    /// size-only handles with no renderer, recording their pixels in
    /// [`ColorTextures::uploads`]: the offscreen render tests' rig uploads
    /// them before drawing.
    #[cfg(all(test, feature = "window", feature = "3d"))]
    pub(crate) fn make_color_textures_for_tests(&mut self) {
        if self.ui.pickers.list.is_empty() {
            return;
        }
        let headless = self.gfx.headless;
        self.gfx.headless = true;
        let ui = std::mem::take(&mut self.ui);
        self.color_strip(true);
        self.color_strip(false);
        for i in 0..ui.pickers.list.len() {
            let area = ui.pickers.list[i].parts.area;
            if let Some((_, _, [h, _, _])) = ui.color_part(area) {
                self.color_square(&ui, area, h);
            }
        }
        self.ui = ui;
        self.gfx.headless = headless;
    }

    /// The hue strip's texture (`hue`), or the clear-to-white ramp's.
    fn color_strip(&mut self, hue: bool) -> Texture {
        let colors = &mut self.ui_state.colors;
        if let Some(t) = if hue { colors.hue } else { colors.ramp } {
            return t;
        }
        let mut pixels = std::mem::take(&mut colors.pixels);
        pixels.clear();
        for x in 0..STRIP {
            let f = x as f32 / (STRIP - 1) as f32;
            let rgba = if hue {
                Color::hsv(f * 360.0, 1.0, 1.0).to_rgba8()
            } else {
                Color::WHITE.with_alpha(f).to_rgba8()
            };
            pixels.extend_from_slice(&rgba);
        }
        let texture = self.gfx.make_texture(STRIP, 1, &pixels);
        let colors = &mut self.ui_state.colors;
        #[cfg(all(test, feature = "window", feature = "3d"))]
        colors.uploads.push((texture, pixels.clone()));
        colors.pixels = pixels;
        if hue {
            colors.hue = Some(texture);
        } else {
            colors.ramp = Some(texture);
        }
        texture
    }

    /// Square `area`'s texture, baked for hue `h` (degrees): saturation
    /// from left to right, value from top to bottom, sRGB values as
    /// [`Color::hsv`] gives them. A square that is gone gives its texture
    /// to the next one.
    fn color_square(&mut self, ui: &Ui, area: UiId, h: f32) -> Texture {
        let colors = &mut self.ui_state.colors;
        let index = match colors.squares.iter().position(|s| s.area == area) {
            Some(i) => i,
            None => match colors.squares.iter().position(|s| ui.node(s.area).is_none()) {
                Some(i) => {
                    colors.squares[i].area = area;
                    colors.squares[i].hue = f32::NAN;
                    i
                }
                None => {
                    let blank = vec![0u8; (SQUARE * SQUARE * 4) as usize];
                    let texture = self.gfx.make_texture(SQUARE, SQUARE, &blank);
                    let colors = &mut self.ui_state.colors;
                    colors.squares.push(Square {
                        area,
                        texture,
                        hue: f32::NAN,
                    });
                    colors.squares.len() - 1
                }
            },
        };
        let colors = &mut self.ui_state.colors;
        let square = &colors.squares[index];
        let texture = square.texture;
        if square.hue == h {
            return texture;
        }
        let mut pixels = std::mem::take(&mut colors.pixels);
        pixels.clear();
        let last = (SQUARE - 1) as f32;
        for y in 0..SQUARE {
            for x in 0..SQUARE {
                let rgba = Color::hsv(h, x as f32 / last, 1.0 - y as f32 / last).to_rgba8();
                pixels.extend_from_slice(&rgba);
            }
        }
        self.gfx.update_engine_texture(texture, &pixels);
        let colors = &mut self.ui_state.colors;
        #[cfg(all(test, feature = "window", feature = "3d"))]
        colors.uploads.push((texture, pixels.clone()));
        colors.pixels = pixels;
        colors.squares[index].hue = h;
        texture
    }
}
