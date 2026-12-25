//! Coverage bitmaps for glyphs fontdue doesn't have. It reads a font's
//! outlines when the font is loaded, and only those a character or an
//! OpenType `GSUB` substitution leads to; the shaper also finds glyphs
//! another way (Apple's `morx` tables, which macOS's Arabic and Thai fonts
//! are built on), and those would be drawn as nothing.

/// Glyph `id` of face `index` in the font file `bytes`, `px` pixels to the
/// em, as fontdue's `rasterize_indexed` gives one: its place and size (the
/// advance is 0) and a coverage byte per pixel, top row first. `None` if the
/// font has no outline for it, as for a space.
pub(super) fn rasterize(bytes: &[u8], index: u32, id: u16, px: f32) -> Option<(fontdue::Metrics, Vec<u8>)> {
    let face = ttf_parser::Face::parse(bytes, index).ok()?;
    let mut lines = Lines {
        scale: px / f32::from(face.units_per_em().max(1)),
        ..Default::default()
    };
    face.outline_glyph(ttf_parser::GlyphId(id), &mut lines)?;
    ttf_parser::OutlineBuilder::close(&mut lines);
    let (first, _) = lines.lines.first()?;
    let (mut min, mut max) = (*first, *first);
    for p in lines.lines.iter().flat_map(|(a, b)| [a, b]) {
        min = [min[0].min(p[0]), min[1].min(p[1])];
        max = [max[0].max(p[0]), max[1].max(p[1])];
    }
    let (left, bottom) = (min[0].floor(), min[1].floor());
    let (right, top) = (max[0].ceil(), max[1].ceil());
    let (width, height) = ((right - left) as usize, (top - bottom) as usize);
    if width == 0 || height == 0 {
        return None;
    }
    // Two columns more than the bitmap: a line on its right edge writes there.
    let stride = width + 2;
    let mut cells = vec![0.0f32; stride * height];
    for (a, b) in &lines.lines {
        // Down from the bitmap's top left corner.
        add_line(&mut cells, stride, [a[0] - left, top - a[1]], [b[0] - left, top - b[1]]);
    }
    let mut coverage = Vec::with_capacity(width * height);
    for row in cells.chunks_exact(stride) {
        let mut sum = 0.0f32;
        coverage.extend(row[..width].iter().map(|cell| {
            sum += cell;
            (sum.abs().min(1.0) * 255.0).round() as u8
        }));
    }
    let metrics = fontdue::Metrics {
        xmin: left as i32,
        ymin: bottom as i32,
        width,
        height,
        ..Default::default()
    };
    Some((metrics, coverage))
}

/// Adds the line `a` to `b` to `cells`: in each row it crosses, how much of
/// the pixels right of it it covers, as differences along the row (their
/// running sum is the coverage).
fn add_line(cells: &mut [f32], stride: usize, a: [f32; 2], b: [f32; 2]) {
    if a[1] == b[1] {
        return;
    }
    let (sign, a, b) = if a[1] < b[1] { (1.0, a, b) } else { (-1.0, b, a) };
    let slope = (b[0] - a[0]) / (b[1] - a[1]);
    let rows = cells.len() / stride;
    let mut x = a[0];
    for row in a[1].max(0.0) as usize..(b[1].ceil() as usize).min(rows) {
        let y = row as f32;
        let tall = (y + 1.0).min(b[1]) - y.max(a[1]);
        let next = x + slope * tall;
        let covers = tall * sign;
        let (from, to) = if x < next { (x, next) } else { (next, x) };
        let first = from.max(0.0) as usize;
        let last = (to.ceil() as usize).clamp(first + 1, stride - 1);
        let cells = &mut cells[row * stride..][..stride];
        // What is right of the line in each pixel it crosses, summed so far.
        let mut before = 0.0;
        for (i, cell) in cells[..last].iter_mut().enumerate().skip(first) {
            let share = right_of(from, to, i as f32);
            *cell += covers * (share - before);
            before = share;
        }
        cells[last] += covers * (1.0 - before);
        x = next;
    }
}

/// How much of the pixel from `x` to `x + 1` is right of a line that goes
/// from `from` to `to` over the pixel's height.
fn right_of(from: f32, to: f32, x: f32) -> f32 {
    let end = x + 1.0;
    if to - from < 1e-6 {
        return (end - from).clamp(0.0, 1.0);
    }
    // The part of the height where the line is left of the pixel covers all
    // of it, where it is inside the pixel half of that on average.
    let at = |v: f32| ((v - from) / (to - from)).clamp(0.0, 1.0);
    let (enters, leaves) = (at(x), at(end));
    let inside = leaves - enters;
    let middle = (from.max(x) + to.min(end)) * 0.5;
    enters + inside * (end - middle)
}

/// How far a line may be from the curve it stands for, in pixels.
const TOLERANCE: f32 = 0.05;

/// An outline in pixels, its curves as lines.
#[derive(Default)]
struct Lines {
    scale: f32,
    start: [f32; 2],
    at: [f32; 2],
    lines: Vec<([f32; 2], [f32; 2])>,
}

impl Lines {
    fn to(&mut self, p: [f32; 2]) {
        self.lines.push((self.at, p));
        self.at = p;
    }

    /// Lines along `curve` (0 to 1), whose control points bend `bend`
    /// pixels away from a straight one.
    fn curve(&mut self, bend: f32, curve: impl Fn(f32) -> [f32; 2]) {
        let parts = (bend / TOLERANCE).sqrt().ceil().clamp(1.0, 64.0) as u32;
        for i in 1..=parts {
            self.to(curve(i as f32 / parts as f32));
        }
    }
}

/// How far `b` is from the middle of `a` and `c`, twice.
fn bend(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    (a[0] - 2.0 * b[0] + c[0]).hypot(a[1] - 2.0 * b[1] + c[1])
}

impl ttf_parser::OutlineBuilder for Lines {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close();
        self.start = [x * self.scale, y * self.scale];
        self.at = self.start;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.to([x * self.scale, y * self.scale]);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let s = self.scale;
        let (a, b, c) = (self.at, [x1 * s, y1 * s], [x * s, y * s]);
        self.curve(bend(a, b, c) * 0.25, |t| {
            let u = 1.0 - t;
            [0, 1].map(|i| u * u * a[i] + 2.0 * u * t * b[i] + t * t * c[i])
        });
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let s = self.scale;
        let (a, b, c, d) = (self.at, [x1 * s, y1 * s], [x2 * s, y2 * s], [x * s, y * s]);
        self.curve(bend(a, b, c).max(bend(b, c, d)) * 0.75, |t| {
            let u = 1.0 - t;
            [0, 1].map(|i| u * u * u * a[i] + 3.0 * u * u * t * b[i] + 3.0 * u * t * t * c[i] + t * t * t * d[i])
        });
    }

    fn close(&mut self) {
        if self.at != self.start {
            self.to(self.start);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every glyph fontdue has comes out as fontdue draws it, in the same
    /// place: straight and curved outlines, TrueType and CFF.
    #[test]
    fn a_glyph_looks_as_fontdue_draws_it() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/");
        for (file, text) in [
            ("NotoSansArabic-Subset.ttf", "مرحبا"),
            ("NotoSansJP-Subset.otf", "日本語"),
        ] {
            let bytes = std::fs::read(format!("{folder}{file}")).unwrap();
            let font = fontdue::Font::from_bytes(&bytes[..], fontdue::FontSettings::default()).unwrap();
            for c in text.chars() {
                // The size fontdue makes its lines for, and a small one.
                for px in [13.0, 40.0] {
                    let id = font.lookup_glyph_index(c);
                    let (theirs, their_pixels) = font.rasterize_indexed(id, px);
                    let (ours, pixels) = rasterize(&bytes, 0, id, px).unwrap();
                    // fontdue's box can be a pixel larger; compare by place.
                    let ink = |m: &fontdue::Metrics, of: &[u8], x: i32, y: i32| {
                        let (col, row) = (x - m.xmin, m.ymin + m.height as i32 - 1 - y);
                        let inside = col >= 0 && row >= 0 && (col as usize) < m.width && (row as usize) < m.height;
                        if inside {
                            i32::from(of[row as usize * m.width + col as usize])
                        } else {
                            0
                        }
                    };
                    let mut off = 0;
                    for y in ours.ymin - 2..ours.ymin + ours.height as i32 + 2 {
                        for x in ours.xmin - 2..ours.xmin + ours.width as i32 + 2 {
                            off = off.max((ink(&theirs, &their_pixels, x, y) - ink(&ours, &pixels, x, y)).abs());
                        }
                    }
                    assert!(off <= 40, "{c} at {px}: {off} of 255 apart");
                }
            }
        }
    }

    #[test]
    fn a_space_and_a_broken_font_have_no_bitmap() {
        let font = epaint_default_fonts::UBUNTU_LIGHT;
        let space = ttf_parser::Face::parse(font, 0).unwrap().glyph_index(' ').unwrap();
        assert!(rasterize(font, 0, space.0, 20.0).is_none());
        assert!(rasterize(font, 0, u16::MAX, 20.0).is_none());
        assert!(rasterize(b"not a font", 0, 1, 20.0).is_none());
    }
}
