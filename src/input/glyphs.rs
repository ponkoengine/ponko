//! The pictures of button prompts: a [`GlyphAtlas`] draws every [`Glyph`]
//! into one texture.
//!
//! All the art is drawn here, from circles, rounded boxes, strokes and the
//! built-in monospace font: no platform artwork or logos. A game with its
//! own art keeps the [`Glyph`] lookup and draws its own images for them.

use glam::Vec2;

use super::controller::ControllerFamily;
use super::glyph::{GLYPH_COUNT, button_label};
use super::key_labels::KeyLabels;
use super::{GamepadAxis, GamepadButton, GamepadStick, Glyph, Glyphs, Key, MouseButton, WheelStep};
use crate::camera::Rect;
use crate::color::Color;
use crate::gfx::Graphics as Gfx;
use crate::texture::{DrawParams, Texture};

/// Every [`Glyph`] drawn into one RGBA image, a square cell each, for
/// prompts: upload it once with [`texture`](Self::texture) and draw cells
/// with [`draw_prompt`](Self::draw_prompt) or [`region`](Self::region), or
/// name single glyphs for rich text with [`inline_image`](Self::inline_image).
///
/// The art is the engine's own simple shapes (keycaps, a mouse, round face
/// buttons with letters or geometric symbols, shoulder buttons, sticks, a
/// d-pad), drawn on the CPU when the atlas is made: about 200 cells, so a
/// 48-pixel atlas is 768 × 624 and takes a few milliseconds to build. Make
/// it once in setup.
///
/// ```
/// use ponko::input::{ControllerFamily, GamepadButton, Glyph, GlyphAtlas};
/// let atlas = GlyphAtlas::new(32);
/// let (w, h) = atlas.size();
/// assert_eq!(atlas.rgba().len(), (w * h * 4) as usize);
/// let a = atlas.region(Glyph::Button(ControllerFamily::Xbox, GamepadButton::South));
/// assert_eq!(a.size(), glam::vec2(32.0, 32.0));
/// ```
#[derive(Debug, Clone)]
pub struct GlyphAtlas {
    cell: u32,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    texture: Option<Texture>,
    /// Whether `rgba` changed since `texture` was uploaded.
    dirty: bool,
    /// Glyphs made into their own textures for rich text, and whether each
    /// is up to date with `rgba`.
    inline: Vec<(Glyph, Texture, bool)>,
    /// The layout the key caps are labelled for.
    key_labels: KeyLabels,
}

/// The font on the key caps.
fn caps_font() -> &'static fontdue::Font {
    static FONT: std::sync::OnceLock<fontdue::Font> = std::sync::OnceLock::new();
    FONT.get_or_init(|| {
        fontdue::Font::from_bytes(epaint_default_fonts::HACK_REGULAR, fontdue::FontSettings::default())
            .expect("invariant: the built-in font is valid")
    })
}

/// How high a picture of a button in a text is drawn, in pixels.
const PICTURE: u32 = 48;

/// How large the letters of a key are, in cell units.
const CAP_TEXT: f32 = 0.5;

/// How wide the picture of a key with the name `cap` is in a text, in pixels:
/// a long name stays as large as a short one, on a longer key.
fn cap_width(cap: &str) -> u32 {
    if cap.chars().count() <= 2 {
        return PICTURE;
    }
    let letters = caps_font().metrics('m', CAP_TEXT * PICTURE as f32).advance_width * cap.chars().count() as f32;
    let around = 0.32 * PICTURE as f32;
    ((letters + around).ceil() as u32).clamp(PICTURE, 5 * PICTURE)
}

impl crate::ui::GlyphPictures for Gfx {
    /// The picture of `glyph` for a text, with the keys labelled as in
    /// `labels`; made on the first call.
    fn glyph_picture(&mut self, glyph: Glyph, labels: &KeyLabels) -> Texture {
        let cap = match glyph {
            Glyph::Key(key) => labels.cap(key),
            _ => "",
        };
        let mut made = self.glyph_pictures.iter();
        if let Some((.., texture)) = made.find(|(of, label, _)| *of == glyph && label == cap) {
            return *texture;
        }
        let wide = match glyph {
            // They have an arrow, no name.
            Glyph::Key(Key::Up | Key::Down | Key::Left | Key::Right) => PICTURE,
            _ => cap_width(cap),
        };
        let mut canvas = Canvas::wide(PICTURE, wide);
        paint(&mut canvas, caps_font(), glyph, labels);
        let texture = self.create_texture(wide, PICTURE, &canvas.pixels);
        self.glyph_pictures.push((glyph, cap.to_string(), texture));
        texture
    }
}

impl GlyphAtlas {
    /// Cells per row.
    pub const COLUMNS: u32 = 16;

    /// Draws every glyph at `cell` pixels square (clamped to `16..=256`).
    ///
    /// ```
    /// let atlas = ponko::input::GlyphAtlas::new(48);
    /// assert_eq!(atlas.cell_size(), 48);
    /// ```
    #[must_use]
    pub fn new(cell: u32) -> Self {
        let cell = cell.clamp(16, 256);
        let rows = (GLYPH_COUNT as u32).div_ceil(Self::COLUMNS);
        let (width, height) = (Self::COLUMNS * cell, rows * cell);
        let rgba = vec![0; (width * height * 4) as usize];
        let mut atlas = Self {
            cell,
            width,
            height,
            rgba,
            texture: None,
            dirty: false,
            inline: Vec::new(),
            key_labels: KeyLabels::us(),
        };
        atlas.paint_cells(Glyph::all());
        atlas
    }

    /// Draws `glyphs` into their cells.
    fn paint_cells(&mut self, glyphs: impl Iterator<Item = Glyph>) {
        let font = caps_font();
        let (cell, width) = (self.cell, self.width);
        let mut canvas = Canvas::new(cell);
        for glyph in glyphs {
            canvas.clear();
            paint(&mut canvas, font, glyph, &self.key_labels);
            let i = glyph.index() as u32;
            let (x0, y0) = ((i % Self::COLUMNS) * cell, (i / Self::COLUMNS) * cell);
            for y in 0..cell {
                let row = ((y0 + y) * width + x0) as usize * 4;
                let src = (y * cell) as usize * 4;
                self.rgba[row..row + cell as usize * 4].copy_from_slice(&canvas.pixels[src..src + cell as usize * 4]);
            }
        }
    }

    /// Labels the key caps for a keyboard layout: pass
    /// [`ctx.input.key_labels()`](super::Input::key_labels) before drawing prompts,
    /// and a French player's `Key::W` cap reads `Z`. Only the caps whose
    /// label changed are drawn again (nothing at all when none did, so
    /// calling it every frame costs a comparison); the texture is updated
    /// on its next use.
    ///
    /// ```
    /// use ponko::input::{Glyph, GlyphAtlas, KeyLabels};
    /// use ponko::prelude::*;
    /// let mut atlas = GlyphAtlas::new(32);
    /// let us = atlas.glyph_rgba(Glyph::Key(Key::W));
    /// atlas.set_key_labels(&KeyLabels::from_layout(|k| (k == Key::W).then_some('z')));
    /// assert_ne!(atlas.glyph_rgba(Glyph::Key(Key::W)), us, "the cap reads Z now");
    /// assert_eq!(atlas.glyph_rgba(Glyph::Key(Key::Z)), GlyphAtlas::new(32).glyph_rgba(Glyph::Key(Key::Z)));
    /// ```
    pub fn set_key_labels(&mut self, labels: &KeyLabels) {
        if *labels == self.key_labels {
            return;
        }
        let changed: Vec<Glyph> = Key::ALL
            .into_iter()
            .filter(|&k| labels.cap(k) != self.key_labels.cap(k))
            .map(Glyph::Key)
            .collect();
        self.key_labels = labels.clone();
        if changed.is_empty() {
            return;
        }
        for (glyph, _, fresh) in &mut self.inline {
            if changed.contains(glyph) {
                *fresh = false;
            }
        }
        self.paint_cells(changed.into_iter());
        self.dirty = true;
    }

    /// The layout the key caps are labelled for ([`set_key_labels`](Self::set_key_labels)).
    #[must_use]
    pub fn key_labels(&self) -> &KeyLabels {
        &self.key_labels
    }

    /// The side of one cell, in pixels.
    ///
    /// ```
    /// assert_eq!(ponko::input::GlyphAtlas::new(8).cell_size(), 16, "clamped");
    /// ```
    #[must_use]
    pub fn cell_size(&self) -> u32 {
        self.cell
    }

    /// The image's width and height, in pixels.
    ///
    /// ```
    /// let (w, _) = ponko::input::GlyphAtlas::new(16).size();
    /// assert_eq!(w, 16 * ponko::input::GlyphAtlas::COLUMNS);
    /// ```
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The image: RGBA8, straight alpha, rows top to bottom.
    ///
    /// ```
    /// let atlas = ponko::input::GlyphAtlas::new(16);
    /// assert!(atlas.rgba().iter().any(|&b| b != 0));
    /// ```
    #[must_use]
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// Where `glyph` is in the image, in pixels: the `region` for
    /// [`DrawParams::with_region`].
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::input::{Glyph, GlyphAtlas};
    /// let atlas = GlyphAtlas::new(32);
    /// assert_eq!(atlas.region(Glyph::Key(Key::A)), Rect::new(0.0, 0.0, 32.0, 32.0));
    /// ```
    #[must_use]
    pub fn region(&self, glyph: Glyph) -> Rect {
        let i = glyph.index() as u32;
        let c = self.cell as f32;
        Rect::new((i % Self::COLUMNS) as f32 * c, (i / Self::COLUMNS) as f32 * c, c, c)
    }

    /// One glyph's pixels: a `cell_size()` square, RGBA8.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let atlas = ponko::input::GlyphAtlas::new(16);
    /// assert_eq!(atlas.glyph_rgba(ponko::input::Glyph::Key(Key::Q)).len(), 16 * 16 * 4);
    /// ```
    #[must_use]
    pub fn glyph_rgba(&self, glyph: Glyph) -> Vec<u8> {
        let r = self.region(glyph);
        let (x0, y0, c) = (r.min.x as u32, r.min.y as u32, self.cell);
        let mut out = Vec::with_capacity((c * c * 4) as usize);
        for y in 0..c {
            let row = ((y0 + y) * self.width + x0) as usize * 4;
            out.extend_from_slice(&self.rgba[row..row + c as usize * 4]);
        }
        out
    }

    /// The atlas as a texture, uploaded on the first call.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) {
    /// let mut atlas = ponko::input::GlyphAtlas::new(48);
    /// let texture = atlas.texture(&mut ctx.gfx);
    /// # let _ = texture; }
    /// ```
    pub fn texture(&mut self, gfx: &mut Gfx) -> Texture {
        match self.texture {
            Some(texture) => {
                if std::mem::take(&mut self.dirty) {
                    gfx.update_texture(texture, &self.rgba);
                }
                texture
            }
            None => {
                self.dirty = false;
                *self
                    .texture
                    .insert(gfx.create_texture(self.width, self.height, &self.rgba))
            }
        }
    }

    /// Names `glyph` for rich text (`[img=<name>]`, with
    /// [`Glyph::name`]) and returns the markup that shows it, with its label
    /// as the alt text (keys labelled for the atlas's
    /// [`key_labels`](Self::key_labels)): `[img=pad.xbox.south alt=A]`. The
    /// glyph's texture is made on the first call for it, and drawn again on
    /// the first call after its key's label changed.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::input::GlyphAtlas;
    /// # fn prompt(ctx: &mut Ctx, atlas: &mut GlyphAtlas, label: ponko::ui::UiId) {
    /// let glyphs = ctx.input.action_glyphs("jump");
    /// let mut text = String::from("Press ");
    /// for glyph in glyphs.iter() {
    ///     text += &atlas.inline_image(&mut ctx.gfx, &mut ctx.ui, glyph);
    /// }
    /// text += " to jump";
    /// ctx.ui.set_text(label, &text);
    /// # }
    /// ```
    pub fn inline_image(&mut self, gfx: &mut Gfx, ui: &mut crate::ui::Ui, glyph: Glyph) -> String {
        let name = glyph.name();
        match self.inline.iter().position(|(g, ..)| *g == glyph) {
            None => {
                let texture = gfx.create_texture(self.cell, self.cell, &self.glyph_rgba(glyph));
                ui.set_inline_image(&name, texture);
                self.inline.push((glyph, texture, true));
            }
            Some(at) if !self.inline[at].2 => {
                let rgba = self.glyph_rgba(glyph);
                gfx.update_texture(self.inline[at].1, &rgba);
                self.inline[at].2 = true;
            }
            Some(_) => {}
        }
        format!(
            "[img={name} alt={}]",
            self.key_labels.glyph(glyph).replace(' ', "\u{a0}")
        )
    }

    /// Draws a prompt row in window pixels: the glyphs as `height`-pixel
    /// squares from `pos` (top-left), then `label` after them in `color`.
    /// Returns the row's width, to place the next prompt. Draws nothing for
    /// the glyphs when there are none (the label still shows).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::input::GlyphAtlas;
    /// fn hud(ctx: &mut Ctx, atlas: &mut GlyphAtlas) {
    ///     let jump = ctx.input.action_glyphs("jump");
    ///     let width = atlas.draw_prompt(&mut ctx.gfx, vec2(16.0, 16.0), 32.0, &jump, "Jump", Color::WHITE);
    ///     let back = ctx.input.action_glyphs("back");
    ///     atlas.draw_prompt(&mut ctx.gfx, vec2(32.0 + width, 16.0), 32.0, &back, "Back", Color::WHITE);
    /// }
    /// ```
    pub fn draw_prompt(
        &mut self,
        gfx: &mut Gfx,
        pos: Vec2,
        height: f32,
        glyphs: &Glyphs,
        label: &str,
        color: Color,
    ) -> f32 {
        let texture = self.texture(gfx);
        self.draw_prompt_on(gfx, texture, pos, height, glyphs, label, color)
    }

    /// [`draw_prompt`](Self::draw_prompt) with the atlas's texture given (the
    /// offscreen test draws with a stand-in).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_prompt_on(
        &self,
        gfx: &mut Gfx,
        texture: Texture,
        pos: Vec2,
        height: f32,
        glyphs: &Glyphs,
        label: &str,
        color: Color,
    ) -> f32 {
        let scale = height / self.cell as f32;
        let gap = (height * 0.15).round();
        let mut x = pos.x;
        for glyph in glyphs.iter() {
            let params = DrawParams::default()
                .with_space(crate::draw_space::DrawSpace::Screen)
                .with_region(self.region(glyph))
                .with_pivot(Vec2::ZERO)
                .with_scale(Vec2::splat(scale));
            gfx.draw_ex(texture, Vec2::new(x, pos.y), params);
            x += height + gap * 0.5;
        }
        if !label.is_empty() {
            if !glyphs.is_empty() {
                x += gap;
            }
            let size = height * 0.6;
            let text = gfx.measure_text(label, size);
            gfx.draw_text(label, Vec2::new(x, pos.y + (height - text.y) * 0.5), size, color);
            x += text.x;
        }
        x - pos.x
    }
}

// ---------------------------------------------------------------- drawing

/// One cell being drawn: straight-alpha RGBA, coordinates in cell units
/// (`0..1` across).
struct Canvas {
    /// How high it is, in pixels: one cell unit.
    side: u32,
    /// How wide: as much, but for a key with a long name in a text.
    wide: u32,
    pixels: Vec<u8>,
}

/// Colors of the art.
mod ink {
    pub const CAP: [u8; 3] = [232, 232, 236];
    pub const CAP_EDGE: [u8; 3] = [92, 96, 104];
    pub const CAP_TEXT: [u8; 3] = [32, 34, 38];
    pub const BODY: [u8; 3] = [44, 48, 56];
    pub const BODY_EDGE: [u8; 3] = [200, 204, 212];
    pub const LIGHT: [u8; 3] = [240, 240, 244];
    pub const DIM: [u8; 3] = [120, 124, 132];
    pub const ACCENT: [u8; 3] = [242, 178, 51];
    pub const GREEN: [u8; 3] = [96, 196, 104];
    pub const RED: [u8; 3] = [228, 92, 76];
    pub const BLUE: [u8; 3] = [86, 150, 228];
    pub const YELLOW: [u8; 3] = [240, 200, 64];
    pub const TEAL: [u8; 3] = [76, 196, 168];
    pub const PINK: [u8; 3] = [228, 140, 196];
}

impl Canvas {
    fn new(side: u32) -> Self {
        Self::wide(side, side)
    }

    fn wide(side: u32, wide: u32) -> Self {
        Self {
            side,
            wide,
            pixels: vec![0; (side * wide * 4) as usize],
        }
    }

    /// The middle of it, in cell units.
    fn middle(&self) -> Vec2 {
        v(self.wide as f32 / self.side as f32 / 2.0, CENTER.y)
    }

    fn clear(&mut self) {
        self.pixels.fill(0);
    }

    /// Blends `color` over every pixel by the coverage of the shape whose
    /// signed distance (cell units, negative inside) `sdf` gives.
    fn fill(&mut self, color: [u8; 3], sdf: impl Fn(Vec2) -> f32) {
        let side = self.side as f32;
        for y in 0..self.side {
            for x in 0..self.wide {
                let p = Vec2::new((x as f32 + 0.5) / side, (y as f32 + 0.5) / side);
                let coverage = (0.5 - sdf(p) * side).clamp(0.0, 1.0);
                if coverage > 0.0 {
                    self.blend(x, y, color, coverage);
                }
            }
        }
    }

    fn blend(&mut self, x: u32, y: u32, color: [u8; 3], alpha: f32) {
        let i = ((y * self.wide + x) * 4) as usize;
        let dst = &mut self.pixels[i..i + 4];
        let da = f32::from(dst[3]) / 255.0;
        let out_a = alpha + da * (1.0 - alpha);
        if out_a <= 0.0 {
            return;
        }
        for c in 0..3 {
            let v = (f32::from(color[c]) * alpha + f32::from(dst[c]) * da * (1.0 - alpha)) / out_a;
            dst[c] = v.round().clamp(0.0, 255.0) as u8;
        }
        dst[3] = (out_a * 255.0).round() as u8;
    }

    /// `text` centered on `center` (cell units), at most `height` tall and
    /// `width` wide (cell units).
    fn text(&mut self, font: &fontdue::Font, text: &str, center: Vec2, height: f32, width: f32, color: [u8; 3]) {
        if text.is_empty() {
            return;
        }
        let side = self.side as f32;
        let mut px = height * side;
        let advance = |px: f32| text.chars().map(|c| font.metrics(c, px).advance_width).sum::<f32>();
        let w = advance(px);
        if w > width * side {
            px *= width * side / w;
        }
        let total = advance(px);
        let Some(line) = font.horizontal_line_metrics(px) else {
            return;
        };
        // Caps sit centered: the cap height is about 0.7 of the ascent.
        let cap = line.ascent * 0.72;
        let baseline = center.y * side + cap * 0.5;
        let mut pen = center.x * side - total * 0.5;
        for ch in text.chars() {
            let (m, bitmap) = font.rasterize(ch, px);
            let left = (pen + m.xmin as f32).round() as i32;
            let top = (baseline - m.ymin as f32 - m.height as f32).round() as i32;
            for gy in 0..m.height {
                for gx in 0..m.width {
                    let a = f32::from(bitmap[gy * m.width + gx]) / 255.0;
                    let (x, y) = (left + gx as i32, top + gy as i32);
                    if a > 0.0 && x >= 0 && y >= 0 && (x as u32) < self.wide && (y as u32) < self.side {
                        self.blend(x as u32, y as u32, color, a);
                    }
                }
            }
            pen += m.advance_width;
        }
    }
}

fn circle(c: Vec2, r: f32) -> impl Fn(Vec2) -> f32 {
    move |p| (p - c).length() - r
}

fn ring(c: Vec2, r: f32, w: f32) -> impl Fn(Vec2) -> f32 {
    move |p| ((p - c).length() - r).abs() - w * 0.5
}

fn rounded(c: Vec2, half: Vec2, radius: f32) -> impl Fn(Vec2) -> f32 {
    move |p| {
        let q = (p - c).abs() - half + Vec2::splat(radius);
        q.max(Vec2::ZERO).length() + q.x.max(q.y).min(0.0) - radius
    }
}

fn segment(a: Vec2, b: Vec2, w: f32) -> impl Fn(Vec2) -> f32 {
    move |p| {
        let (pa, ba) = (p - a, b - a);
        let h = (pa.dot(ba) / ba.dot(ba)).clamp(0.0, 1.0);
        (pa - ba * h).length() - w * 0.5
    }
}

/// A filled triangle pointing `dir` (unit), centered on `c`, `r` from center
/// to tip.
fn arrow_head(c: Vec2, dir: Vec2, r: f32) -> impl Fn(Vec2) -> f32 {
    let side = dir.perp();
    let tip = c + dir * r;
    let a = c - dir * r * 0.6 + side * r * 0.85;
    let b = c - dir * r * 0.6 - side * r * 0.85;
    move |p| {
        // Distance to a convex triangle: the largest of its edge distances
        // (inside negative), good enough for coverage.
        let edge = |u: Vec2, v: Vec2| {
            let n = (v - u).perp().normalize();
            (p - u).dot(n)
        };
        // Wound so outward normals point away from the center.
        edge(tip, b).max(edge(b, a)).max(edge(a, tip))
    }
}

fn v(x: f32, y: f32) -> Vec2 {
    Vec2::new(x, y)
}

const CENTER: Vec2 = Vec2::new(0.5, 0.5);

fn paint(canvas: &mut Canvas, font: &fontdue::Font, glyph: Glyph, labels: &KeyLabels) {
    match glyph {
        Glyph::Key(k) => paint_key(canvas, font, k, labels.cap(k)),
        Glyph::Mouse(b) => paint_mouse(canvas, Some(b)),
        Glyph::Wheel(step) => {
            paint_mouse(canvas, Some(MouseButton::Middle));
            let dir = match step {
                WheelStep::Up => v(0.0, -1.0),
                WheelStep::Down => v(0.0, 1.0),
                WheelStep::Left => v(-1.0, 0.0),
                WheelStep::Right => v(1.0, 0.0),
            };
            canvas.fill(ink::ACCENT, arrow_head(v(0.5, 0.66), dir, 0.11));
        }
        Glyph::MouseMotion => {
            paint_mouse(canvas, None);
            for dir in [v(0.0, -1.0), v(0.0, 1.0), v(-1.0, 0.0), v(1.0, 0.0)] {
                canvas.fill(ink::ACCENT, arrow_head(v(0.5, 0.66) + dir * 0.1, dir, 0.06));
            }
        }
        Glyph::Button(f, b) => paint_button(canvas, font, f, b),
        Glyph::Stick(_, s) => {
            paint_stick(canvas, font, if s == GamepadStick::Left { "L" } else { "R" });
            for dir in [v(0.0, -1.0), v(0.0, 1.0), v(-1.0, 0.0), v(1.0, 0.0)] {
                canvas.fill(ink::LIGHT, arrow_head(CENTER + dir * 0.4, dir, 0.06));
            }
        }
        Glyph::Axis(f, a) => match a {
            GamepadAxis::LeftTrigger => paint_button(canvas, font, f, GamepadButton::LeftTrigger),
            GamepadAxis::RightTrigger => paint_button(canvas, font, f, GamepadButton::RightTrigger),
            _ => {
                let left = matches!(a, GamepadAxis::LeftStickX | GamepadAxis::LeftStickY);
                paint_stick(canvas, font, if left { "L" } else { "R" });
                let horizontal = matches!(a, GamepadAxis::LeftStickX | GamepadAxis::RightStickX);
                let dirs = if horizontal {
                    [v(-1.0, 0.0), v(1.0, 0.0)]
                } else {
                    [v(0.0, -1.0), v(0.0, 1.0)]
                };
                for dir in dirs {
                    canvas.fill(ink::ACCENT, arrow_head(CENTER + dir * 0.4, dir, 0.08));
                }
            }
        },
        _ => {}
    }
}

fn paint_key(canvas: &mut Canvas, font: &fontdue::Font, k: Key, text: &str) {
    let middle = canvas.middle();
    let half = v(middle.x - 0.08, 0.40);
    // The cap's lower edge, then its face and outline.
    canvas.fill(ink::CAP_EDGE, rounded(middle + v(0.0, 0.04), half, 0.1));
    canvas.fill(ink::CAP_EDGE, rounded(middle, half, 0.1));
    canvas.fill(ink::CAP, rounded(middle - v(0.0, 0.01), half - v(0.04, 0.04), 0.07));
    let arrow = match k {
        Key::Up => Some(v(0.0, -1.0)),
        Key::Down => Some(v(0.0, 1.0)),
        Key::Left => Some(v(-1.0, 0.0)),
        Key::Right => Some(v(1.0, 0.0)),
        _ => None,
    };
    if let Some(dir) = arrow {
        canvas.fill(ink::CAP_TEXT, segment(CENTER - dir * 0.18, CENTER + dir * 0.05, 0.07));
        canvas.fill(ink::CAP_TEXT, arrow_head(CENTER + dir * 0.06, dir, 0.14));
        return;
    }
    let room = canvas.wide > canvas.side || text.chars().count() <= 2;
    let height = if room { CAP_TEXT } else { 0.34 };
    canvas.text(
        font,
        text,
        middle - v(0.0, 0.01),
        height,
        2.0 * middle.x - 0.3,
        ink::CAP_TEXT,
    );
}

/// A mouse with one of its buttons marked.
fn paint_mouse(canvas: &mut Canvas, b: Option<MouseButton>) {
    let body = rounded(CENTER, v(0.28, 0.40), 0.26);
    canvas.fill(ink::CAP_EDGE, &body);
    canvas.fill(ink::CAP, rounded(CENTER, v(0.24, 0.36), 0.22));
    // The buttons' split line and the wheel.
    let top = CENTER.y - 0.36;
    let split = CENTER.y - 0.05;
    let inside = rounded(CENTER, v(0.24, 0.36), 0.22);
    let half_box = |left: bool| {
        let inside = rounded(CENTER, v(0.24, 0.36), 0.22);
        move |p: Vec2| {
            let side = if left { p.x - CENTER.x } else { CENTER.x - p.x };
            inside(p).max(side).max(p.y - split)
        }
    };
    match b {
        Some(MouseButton::Left) => canvas.fill(ink::ACCENT, half_box(true)),
        Some(MouseButton::Right) => canvas.fill(ink::ACCENT, half_box(false)),
        _ => {}
    }
    canvas.fill(ink::CAP_EDGE, segment(v(0.24, split), v(0.76, split), 0.03));
    canvas.fill(ink::CAP_EDGE, move |p: Vec2| {
        inside(p).max(segment(v(0.5, top), v(0.5, split), 0.03)(p))
    });
    let wheel = rounded(v(0.5, CENTER.y - 0.2), v(0.045, 0.08), 0.04);
    let wheel_color = if b == Some(MouseButton::Middle) {
        ink::ACCENT
    } else {
        ink::CAP_EDGE
    };
    canvas.fill(wheel_color, wheel);
    if let Some(b @ (MouseButton::Back | MouseButton::Forward)) = b {
        let y = if b == MouseButton::Back { 0.58 } else { 0.42 };
        canvas.fill(ink::ACCENT, rounded(v(0.2, y), v(0.05, 0.07), 0.03));
        let dir = if b == MouseButton::Back {
            v(-1.0, 0.0)
        } else {
            v(1.0, 0.0)
        };
        canvas.fill(ink::CAP_TEXT, arrow_head(v(0.5, 0.66), dir, 0.09));
    }
}

/// A round face button: the dark disc and its light rim.
fn face_disc(canvas: &mut Canvas) {
    canvas.fill(ink::BODY_EDGE, circle(CENTER, 0.44));
    canvas.fill(ink::BODY, circle(CENTER, 0.40));
}

fn paint_button(canvas: &mut Canvas, font: &fontdue::Font, f: ControllerFamily, b: GamepadButton) {
    use GamepadButton as B;
    let text = button_label(f, b).1;
    match b {
        B::South | B::East | B::North | B::West => {
            face_disc(canvas);
            match f {
                ControllerFamily::Xbox => {
                    let color = match b {
                        B::South => ink::GREEN,
                        B::East => ink::RED,
                        B::North => ink::YELLOW,
                        _ => ink::BLUE,
                    };
                    canvas.text(font, text, CENTER, 0.5, 0.6, color);
                }
                ControllerFamily::Nintendo => canvas.text(font, text, CENTER, 0.5, 0.6, ink::LIGHT),
                ControllerFamily::PlayStation => match b {
                    B::South => {
                        canvas.fill(ink::BLUE, segment(v(0.33, 0.33), v(0.67, 0.67), 0.07));
                        canvas.fill(ink::BLUE, segment(v(0.67, 0.33), v(0.33, 0.67), 0.07));
                    }
                    B::East => canvas.fill(ink::RED, ring(CENTER, 0.18, 0.07)),
                    B::North => {
                        let (a, b2, c) = (v(0.5, 0.29), v(0.69, 0.63), v(0.31, 0.63));
                        for (p, q) in [(a, b2), (b2, c), (c, a)] {
                            canvas.fill(ink::TEAL, segment(p, q, 0.065));
                        }
                    }
                    _ => {
                        let s = 0.17;
                        let corners = [
                            v(0.5 - s, 0.5 - s),
                            v(0.5 + s, 0.5 - s),
                            v(0.5 + s, 0.5 + s),
                            v(0.5 - s, 0.5 + s),
                        ];
                        for i in 0..4 {
                            canvas.fill(ink::PINK, segment(corners[i], corners[(i + 1) % 4], 0.065));
                        }
                    }
                },
                _ => {
                    // Four dots in a diamond, this button's lit.
                    let dirs = [
                        (B::South, v(0.0, 1.0)),
                        (B::East, v(1.0, 0.0)),
                        (B::North, v(0.0, -1.0)),
                        (B::West, v(-1.0, 0.0)),
                    ];
                    for (which, dir) in dirs {
                        let at = CENTER + dir * 0.2;
                        if which == b {
                            canvas.fill(ink::ACCENT, circle(at, 0.1));
                        } else {
                            canvas.fill(ink::DIM, ring(at, 0.075, 0.035));
                        }
                    }
                }
            }
        }
        B::LeftBumper | B::RightBumper => {
            canvas.fill(ink::BODY_EDGE, rounded(CENTER, v(0.44, 0.24), 0.12));
            canvas.fill(ink::BODY, rounded(CENTER, v(0.40, 0.20), 0.09));
            canvas.fill(ink::LIGHT, rounded(CENTER - v(0.0, 0.17), v(0.30, 0.012), 0.012));
            canvas.text(font, text, CENTER + v(0.0, 0.02), 0.34, 0.66, ink::LIGHT);
        }
        B::LeftTrigger | B::RightTrigger => {
            // A trigger: rounded on top, square below.
            let shape = |inset: f32| {
                let top = circle(v(0.5, 0.42), 0.38 - inset);
                let bottom = rounded(v(0.5, 0.6), v(0.38 - inset, 0.3 - inset), 0.06);
                move |p: Vec2| top(p).min(bottom(p)).max(p.y - (0.92 - inset)).max(0.08 + inset - p.y)
            };
            canvas.fill(ink::BODY_EDGE, shape(0.0));
            canvas.fill(ink::BODY, shape(0.04));
            canvas.text(font, text, CENTER + v(0.0, 0.06), 0.36, 0.62, ink::LIGHT);
        }
        B::Select | B::Start => {
            canvas.fill(ink::BODY_EDGE, rounded(CENTER, v(0.44, 0.2), 0.2));
            canvas.fill(ink::BODY, rounded(CENTER, v(0.40, 0.16), 0.16));
            let height = if text.chars().count() <= 1 { 0.42 } else { 0.26 };
            canvas.text(font, text, CENTER, height, 0.72, ink::LIGHT);
        }
        B::LeftStick | B::RightStick => {
            paint_stick(canvas, font, text);
            canvas.fill(ink::ACCENT, arrow_head(v(0.5, 0.86), v(0.0, 1.0), 0.07));
        }
        B::Touchpad => {
            canvas.fill(ink::BODY_EDGE, rounded(CENTER, v(0.42, 0.27), 0.09));
            canvas.fill(ink::BODY, rounded(CENTER, v(0.37, 0.22), 0.07));
            canvas.fill(ink::ACCENT, circle(CENTER, 0.08));
        }
        B::DPadUp | B::DPadDown | B::DPadLeft | B::DPadRight => {
            let plus = |w: f32, l: f32| {
                let a = rounded(CENTER, v(w, l), 0.05);
                let b2 = rounded(CENTER, v(l, w), 0.05);
                move |p: Vec2| a(p).min(b2(p))
            };
            canvas.fill(ink::BODY_EDGE, plus(0.17, 0.44));
            canvas.fill(ink::BODY, plus(0.13, 0.40));
            let dir = match b {
                B::DPadUp => v(0.0, -1.0),
                B::DPadDown => v(0.0, 1.0),
                B::DPadLeft => v(-1.0, 0.0),
                _ => v(1.0, 0.0),
            };
            canvas.fill(ink::ACCENT, arrow_head(CENTER + dir * 0.26, dir, 0.1));
        }
        _ => {}
    }
}

/// A stick seen from above: the rim, the cap, and its letter.
fn paint_stick(canvas: &mut Canvas, font: &fontdue::Font, text: &str) {
    canvas.fill(ink::BODY_EDGE, circle(CENTER, 0.34));
    canvas.fill(ink::BODY, circle(CENTER, 0.30));
    canvas.fill(ink::DIM, ring(CENTER, 0.2, 0.025));
    canvas.text(font, text, CENTER, 0.3, 0.4, ink::LIGHT);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ink(atlas: &GlyphAtlas, glyph: Glyph) -> usize {
        atlas.glyph_rgba(glyph).chunks(4).filter(|p| p[3] > 128).count()
    }

    #[test]
    fn every_glyph_has_its_own_cell() {
        let mut seen = [false; GLYPH_COUNT];
        for glyph in Glyph::all() {
            let i = glyph.index();
            assert!(!seen[i], "{glyph:?} shares cell {i}");
            seen[i] = true;
        }
        assert!(seen.iter().all(|&s| s), "every cell is used");
    }

    #[test]
    fn every_glyph_is_drawn() {
        let atlas = GlyphAtlas::new(32);
        for glyph in Glyph::all() {
            assert!(ink(&atlas, glyph) > 40, "{glyph:?} has ink");
        }
    }

    #[test]
    fn families_draw_their_face_buttons_differently() {
        let atlas = GlyphAtlas::new(32);
        let cells: Vec<Vec<u8>> = ControllerFamily::ALL
            .iter()
            .map(|&f| atlas.glyph_rgba(Glyph::Button(f, GamepadButton::South)))
            .collect();
        for i in 0..cells.len() {
            for j in i + 1..cells.len() {
                assert_ne!(cells[i], cells[j], "families {i} and {j} differ");
            }
        }
    }

    #[test]
    fn names_are_unique() {
        let mut names: Vec<String> = Glyph::all().map(Glyph::name).collect();
        let n = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), n);
        assert_eq!(Glyph::Key(Key::LeftShift).name(), "key.left_shift");
    }

    #[test]
    fn every_glyph_has_a_label() {
        for glyph in Glyph::all() {
            assert!(!glyph.label().is_empty(), "{glyph:?}");
        }
    }
}
