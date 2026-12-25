//! What is drawn under outlined and shadowed letters: each glyph's shape
//! grown outwards, with a sharp or a fading edge, packed into the glyph atlas
//! like the glyph itself. One quad per letter, whatever the width.

use super::{Font, Glyph, GlyphId, SLANT_SAMPLES, SLANTED, Text, TextParams, slant};
use crate::color::Color;
use glam::Vec2;

/// How far a glyph's shape is grown, and over how far its edge then fades
/// out, in quarters of a physical pixel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[doc(hidden)]
pub struct Edge {
    grow: u16,
    blur: u16,
}

/// The widest outline or shadow edge, in physical pixels.
const MAX_REACH: f32 = 256.0;

impl Edge {
    /// `grow` and `blur` in physical pixels.
    pub fn new(grow: f32, blur: f32) -> Self {
        let quarters = |v: f32| (v.clamp(0.0, MAX_REACH) * 4.0).round() as u16;
        Self {
            grow: quarters(grow),
            blur: quarters(blur),
        }
    }

    /// The glyph's own shape.
    pub fn is_none(self) -> bool {
        self == Self::default()
    }
}

/// One of the shapes under a text: moved by `offset` window pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
#[doc(hidden)]
pub struct Under {
    pub edge: Edge,
    pub color: Color,
    pub offset: Vec2,
}

/// The halo's reach at full strength and the distance it fades out over, for
/// each pixel of the text's size, and how opaque it is.
const HALO_GROW: f32 = 0.04;
const HALO_BLUR: f32 = 0.16;
const HALO_ALPHA: f32 = 0.7;

impl TextParams {
    /// Whether anything is drawn under the letters.
    #[doc(hidden)]
    pub fn has_edges(&self) -> bool {
        self.halo || self.outline.width > 0.0 || self.shadow.color.a > 0.0
    }

    /// The shadow and the outline of text in these settings at `scale`
    /// physical pixels per window pixel, in drawing order. `pixel_font`:
    /// the letters are hard pixels, and so are their edges.
    #[doc(hidden)]
    pub fn under(&self, scale: f32, pixel_font: bool) -> [Option<Under>; 2] {
        // Where the letters are see-through their edge shows through them:
        // it goes faster than they do.
        let faded = |c: Color| c.with_alpha(c.a * self.color.a * self.color.a);
        let grow = |width: f32| {
            let px = width.max(0.0) * scale;
            if pixel_font && px > 0.0 {
                px.round().max(1.0)
            } else {
                px
            }
        };
        let outline = (self.outline.width > 0.0 && self.outline.color.a > 0.0).then(|| Under {
            edge: Edge::new(grow(self.outline.width), 0.0),
            color: faded(self.outline.color),
            offset: Vec2::ZERO,
        });
        let shadow = (self.shadow.color.a > 0.0).then(|| Under {
            edge: Edge::new(grow(self.outline.width), self.shadow.blur.max(0.0) * scale),
            color: faded(self.shadow.color),
            offset: self.shadow.offset,
        });
        if outline.is_none() && shadow.is_none() && self.halo {
            let ink = crate::color::contrast_of(self.color);
            let (edge, alpha) = if pixel_font {
                (Edge::new(grow(self.size / 16.0), 0.0), 1.0)
            } else {
                let px = self.size * scale;
                // Small text needs a whole pixel or two of it.
                (Edge::new(px * HALO_GROW, (px * HALO_BLUR).max(2.0)), HALO_ALPHA)
            };
            let halo = Under {
                edge,
                color: faded(ink.with_alpha(alpha)),
                offset: Vec2::ZERO,
            };
            return [Some(halo), None];
        }
        [shadow, outline]
    }

    /// How far, in window pixels, what is drawn under the letters can reach
    /// past them.
    #[doc(hidden)]
    pub fn edge_reach(&self) -> f32 {
        if !self.has_edges() {
            return 0.0;
        }
        let own = self.outline.width.max(0.0);
        let shadow = if self.shadow.color.a > 0.0 {
            own + self.shadow.blur.max(0.0) + self.shadow.offset.abs().max_element()
        } else {
            0.0
        };
        own.max(shadow).max(if self.halo { self.size * 0.2 } else { 0.0 }) + 2.0
    }
}

impl Text {
    /// Whether `font` at `px` pixels per line is a pixel font at a size its
    /// pixels fit: its letters have no half-covered pixels.
    #[doc(hidden)]
    pub fn pixel_font(&mut self, font: Font, px: f32) -> bool {
        let font = self.resolve(font);
        let key = (font.0, px.round().max(1.0) as u32);
        if let Some(&known) = self.pixel_fonts.get(&key) {
            return known;
        }
        let hard = |coverage: &[u8]| !coverage.is_empty() && coverage.iter().all(|&a| !(16..240).contains(&a));
        let font = self.font(font);
        let known = "OSa8".chars().all(|c| hard(&font.rasterize(c, px).1));
        self.pixel_fonts.insert(key, known);
        known
    }

    /// The shape under glyph `source` at `px` pixels per line, made when it
    /// is first asked for; `None` for a glyph without pixels or a full atlas.
    #[doc(hidden)]
    pub fn edge_glyph(
        &mut self,
        source: (Font, GlyphId),
        px: f32,
        slanted: bool,
        edge: Edge,
        hard: bool,
    ) -> Option<Glyph> {
        let (font, id) = source;
        let key = (
            font.0,
            id,
            px.round().max(1.0) as u32 | if slanted { SLANTED } else { 0 },
            edge,
        );
        if let Some(&glyph) = self.edges.get(&key) {
            return Some(glyph);
        }
        if self.pages.is_full() {
            return None;
        }
        let drawn = if slanted { px * SLANT_SAMPLES as f32 } else { px };
        let (m, coverage) = match id {
            GlyphId::Char(c) => self.font(font).rasterize(c, drawn),
            #[cfg(feature = "text-shaping")]
            GlyphId::Index(i) => self.coverage_indexed(font, i, drawn),
        };
        let (mut m, coverage) = if slanted {
            slant(&m, &coverage, self.italic_slant)
        } else {
            (m, coverage)
        };
        let (pad, grown) = grown(&coverage, m.width, m.height, edge, hard);
        if m.width > 0 && m.height > 0 {
            m.width += 2 * pad;
            m.height += 2 * pad;
            m.xmin -= pad as i32;
            m.ymin -= pad as i32;
        }
        let glyph = self.pack(&m, &grown)?;
        self.edges.insert(key, glyph);
        Some(glyph)
    }
}

/// A glyph's coverage (`w` x `h`) grown by `edge`, in an image larger by the
/// padding returned on each side. `hard`: whole pixels, on or off.
fn grown(coverage: &[u8], w: usize, h: usize, edge: Edge, hard: bool) -> (usize, Vec<u8>) {
    let (grow, blur) = (f32::from(edge.grow) / 4.0, f32::from(edge.blur) / 4.0);
    let pad = (grow + blur).ceil() as usize + 1;
    if w == 0 || h == 0 {
        return (0, Vec::new());
    }
    let (out_w, out_h) = (w + 2 * pad, h + 2 * pad);
    let at = |x: isize, y: isize| -> f32 {
        let (x, y) = (x - pad as isize, y - pad as isize);
        if x < 0 || y < 0 || x >= w as isize || y >= h as isize {
            0.0
        } else {
            f32::from(coverage[y as usize * w + x as usize]) / 255.0
        }
    };
    // Up and down each column first: how far to the nearest pixel the glyph
    // touches. Then along each row: the nearest of those.
    const FAR: i32 = i32::MAX / 4;
    let mut up_down = vec![FAR; out_w * out_h];
    for x in 0..out_w {
        let touched = |y: usize| at(x as isize, y as isize) > 0.0;
        let mut last: Option<usize> = None;
        for y in 0..out_h {
            if touched(y) {
                last = Some(y);
            }
            if let Some(l) = last {
                up_down[y * out_w + x] = l as i32 - y as i32;
            }
        }
        let mut next: Option<usize> = None;
        for y in (0..out_h).rev() {
            if touched(y) {
                next = Some(y);
            }
            let here = &mut up_down[y * out_w + x];
            if let Some(n) = next
                && (n as i32 - y as i32) < here.abs()
            {
                *here = n as i32 - y as i32;
            }
        }
    }
    let reach = pad as i32;
    let mut out = Vec::with_capacity(out_w * out_h);
    for y in 0..out_h as i32 {
        for x in 0..out_w as i32 {
            if at(x as isize, y as isize) >= 1.0 {
                out.push(255);
                continue;
            }
            let mut nearest = (i32::MAX, 0, 0);
            for sx in (x - reach).max(0)..=(x + reach).min(out_w as i32 - 1) {
                let dy = up_down[(y * out_w as i32 + sx) as usize];
                if dy.abs() <= reach {
                    let square = (sx - x) * (sx - x) + dy * dy;
                    if square < nearest.0 {
                        nearest = (square, sx, y + dy);
                    }
                }
            }
            if nearest.0 == i32::MAX {
                out.push(0);
                continue;
            }
            if hard {
                let d = (nearest.0 as f32).sqrt();
                out.push(if d <= grow + 0.5 { 255 } else { 0 });
                continue;
            }
            // The glyph's edge runs through that pixel or one beside it,
            // where its coverage says.
            let mut d = f32::INFINITY;
            for ny in nearest.2 - 1..=nearest.2 + 1 {
                for nx in nearest.1 - 1..=nearest.1 + 1 {
                    let a = at(nx as isize, ny as isize);
                    if a > 0.0 {
                        let (dx, dy) = ((nx - x) as f32, (ny - y) as f32);
                        d = d.min((dx * dx + dy * dy).sqrt() + 0.5 - a);
                    }
                }
            }
            let v = if blur > 0.0 {
                let t = ((grow + blur - d) / blur).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            } else {
                (grow + 0.5 - d).clamp(0.0, 1.0)
            };
            out.push((v * 255.0).round() as u8);
        }
    }
    (pad, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_outline_reaches_its_width_and_a_pixel_fonts_is_hard() {
        // One full pixel grown by two.
        let (pad, smooth) = grown(&[255], 1, 1, Edge::new(2.0, 0.0), false);
        let side = 1 + 2 * pad;
        let row = &smooth[pad * side..(pad + 1) * side];
        assert_eq!(row[pad], 255);
        assert_eq!((row[pad + 1], row[pad + 2], row[pad + 3]), (255, 255, 0));
        let (pad, hard) = grown(&[255], 1, 1, Edge::new(1.0, 0.0), true);
        let side = 1 + 2 * pad;
        assert!(hard.iter().all(|&a| a == 0 || a == 255));
        // With its corners: nine pixels.
        assert_eq!(hard.iter().filter(|&&a| a == 255).count(), 9);
        assert_eq!(hard[(pad - 1) * side + pad - 1], 255);
    }

    #[test]
    fn plain_text_has_a_halo_that_an_outline_or_a_shadow_replaces() {
        let plain = TextParams::default();
        let [Some(halo), None] = plain.under(1.0, false) else {
            panic!("one shape under plain text")
        };
        assert!(halo.color.r < 0.1, "dark around white text");
        let dark = plain.with_color(Color::BLACK).under(1.0, false)[0].unwrap();
        assert!(dark.color.r > 0.9, "light around black text");
        assert_eq!(plain.with_halo(false).under(1.0, false), [None, None]);
        let [None, Some(outline)] = plain.with_outline(Color::RED, 3.0).under(2.0, false) else {
            panic!("the outline alone")
        };
        assert_eq!(outline.edge, Edge::new(6.0, 0.0));
    }
}
