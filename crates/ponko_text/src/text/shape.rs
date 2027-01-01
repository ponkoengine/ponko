//! Text shaping (feature `text-shaping`): strings that leave the
//! per-character fast path are split into lines, ordered with the Unicode
//! bidirectional algorithm, itemized into runs of one script and one font
//! (walking each font's fallback chain), and shaped with harfrust, the
//! HarfBuzz project's Rust port. fontdue still rasterizes, by glyph index.
//!
//! Shaped strings are cached in em units, so a string drawn every frame is
//! shaped once; a cache hit costs a hash of the string and one glyph lookup
//! per glyph, as on the fast path.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use glam::Vec2;
use unicode_bidi::BidiInfo;
use unicode_script::UnicodeScript;
use unicode_segmentation::UnicodeSegmentation;

use super::own::is_unseen;
use super::{Font, Glyph, Placed, Text, outline};

/// Shaped strings kept before the cache starts over.
const CACHE_MAX: usize = 2048;

/// A font file's bytes, for the shaper.
#[derive(Clone)]
enum Bytes {
    /// A font of the engine.
    Own(&'static [u8]),
    Owned(Arc<[u8]>),
}

impl Bytes {
    fn get(&self) -> &[u8] {
        match self {
            Bytes::Own(b) => b,
            Bytes::Owned(b) => b,
        }
    }
}

/// What the shaper keeps for one font.
struct Face {
    bytes: Bytes,
    /// Face index in a collection.
    index: u32,
    /// harfrust's per-font tables, made on first use.
    data: Option<harfrust::ShaperData>,
}

/// One shaped glyph, in em units (multiply by the pixel size).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ShapedGlyph {
    pub font: u32,
    pub id: u16,
    /// Pen position, from the line's left edge.
    pub x: f32,
    /// The glyph's offset right of the pen (marks placed on a letter).
    pub dx: f32,
    /// Offset up from the baseline.
    pub y: f32,
    pub advance: f32,
    /// Byte index in the string of the first character it shows.
    pub cluster: u32,
    pub line: u32,
    pub rtl: bool,
}

/// A shaped string.
pub(crate) struct Shaped {
    font: u32,
    text: Box<str>,
    pub glyphs: Vec<ShapedGlyph>,
    /// Each line's width in em units.
    pub widths: Vec<f32>,
    /// The direction it was laid out in ([`Text::set_direction`]).
    rtl: Option<bool>,
}

#[derive(Default)]
pub(crate) struct Shaper {
    faces: Vec<Option<Face>>,
    cache: HashMap<u64, Shaped>,
    buffer: Option<harfrust::UnicodeBuffer>,
    /// Bitmap glyphs by font, glyph index and pixel size.
    pub glyphs: HashMap<(u32, u16, u32), Glyph>,
    /// Signed-distance glyphs by font and glyph index.
    pub sdf_glyphs: HashMap<(u32, u16), Glyph>,
    /// Scratch for caret queries: (start, end, left, right, rtl) per cluster.
    clusters: Vec<(u32, u32, f32, f32, bool)>,
    /// What the text is written in ([`Text::set_language`]).
    language: Option<harfrust::Language>,
    #[cfg(all(feature = "system-fonts", not(target_arch = "wasm32")))]
    pub system: super::system::SystemFonts,
}

impl Shaper {
    /// Keeps a font's bytes for shaping.
    pub fn set_bytes(&mut self, id: u32, bytes: &[u8], index: u32) {
        self.set_face(id, Bytes::Owned(bytes.into()), index);
    }

    /// The same for a font of the engine, which needs no copy.
    pub fn set_own(&mut self, id: u32, bytes: &'static [u8]) {
        self.set_face(id, Bytes::Own(bytes), 0);
    }

    fn set_face(&mut self, id: u32, bytes: Bytes, index: u32) {
        // By slot: a freed font's slot goes to the next font loaded.
        let i = (id & ponko_base::slots::INDEX_MASK) as usize;
        if self.faces.len() <= i {
            self.faces.resize_with(i + 1, || None);
        }
        self.faces[i] = Some(Face {
            bytes,
            index,
            data: None,
        });
        self.forget_shapes();
    }

    /// Drops what was kept for font `id` (freed or replaced).
    pub fn forget_font(&mut self, id: u32) {
        if let Some(face) = self.faces.get_mut((id & ponko_base::slots::INDEX_MASK) as usize) {
            *face = None;
        }
        self.glyphs.retain(|k, _| k.0 != id);
        self.sdf_glyphs.retain(|k, _| k.0 != id);
        self.forget_shapes();
    }

    /// Forgets every shaped string (fonts or fallbacks changed).
    pub fn forget_shapes(&mut self) {
        self.cache.clear();
    }

    /// The face of font `id`, with its shaper tables made.
    fn face(&mut self, id: u32) -> Option<&Face> {
        let i = (id & ponko_base::slots::INDEX_MASK) as usize;
        if id == 0 && self.faces.first().is_none_or(Option::is_none) {
            if self.faces.is_empty() {
                self.faces.push(None);
            }
            self.faces[0] = Some(Face {
                bytes: Bytes::Own(epaint_default_fonts::UBUNTU_LIGHT),
                index: 0,
                data: None,
            });
        }
        let face = self.faces.get_mut(i)?.as_mut()?;
        if face.data.is_none() {
            let font = harfrust::FontRef::from_index(face.bytes.get(), face.index).ok()?;
            face.data = Some(harfrust::ShaperData::new(&font));
        }
        Some(face)
    }
}

fn key(font: u32, text: &str, rtl: Option<bool>) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    font.hash(&mut h);
    rtl.hash(&mut h);
    text.hash(&mut h);
    h.finish()
}

/// `c`'s script for itemizing, `None` for characters that take their
/// neighbours' (spaces, punctuation, digits, combining marks).
fn script_of(c: char) -> Option<unicode_script::Script> {
    use unicode_script::Script;
    match c.script() {
        Script::Common | Script::Inherited | Script::Unknown => None,
        s => Some(s),
    }
}

fn hb_script(s: unicode_script::Script) -> Option<harfrust::Script> {
    let name = s.short_name().as_bytes();
    let tag: [u8; 4] = name.try_into().ok()?;
    harfrust::Script::from_iso15924_tag(harfrust::Tag::new(&tag))
}

/// One run to shape: a byte range of a line in one font, one script and one
/// direction.
struct Item {
    range: Range<usize>,
    font: Font,
    script: Option<unicode_script::Script>,
}

impl Text {
    /// Shapes `text` in `font` (cached) and returns its cache key.
    fn shaped(&mut self, text: &str, font: Font) -> u64 {
        let k = key(font.0, text, self.direction);
        if let Some(s) = self.shaper.cache.get(&k)
            && s.font == font.0
            && s.rtl == self.direction
            && &*s.text == text
        {
            return k;
        }
        let shaped = self.shape_uncached(text, font);
        if self.shaper.cache.len() >= CACHE_MAX {
            self.shaper.cache.clear();
        }
        self.shaper.cache.insert(k, shaped);
        k
    }

    /// Runs `f` on `text`'s shaped form (shaped now if it isn't cached).
    pub(crate) fn with_shaped<R>(&mut self, text: &str, font: Font, f: impl FnOnce(&mut Self, &Shaped) -> R) -> R {
        let k = self.shaped(text, font);
        let shaped = self.shaper.cache.remove(&k).expect("just shaped");
        let r = f(self, &shaped);
        self.shaper.cache.insert(k, shaped);
        r
    }

    fn shape_uncached(&mut self, text: &str, font: Font) -> Shaped {
        let mut out = Shaped {
            font: font.0,
            text: text.into(),
            glyphs: Vec::new(),
            widths: Vec::new(),
            rtl: self.direction,
        };
        let mut start = 0;
        for (line, paragraph) in text.split('\n').enumerate() {
            let x = self.shape_line(paragraph, start, line as u32, font, &mut out.glyphs);
            out.widths.push(x);
            start += paragraph.len() + 1;
        }
        out
    }

    /// Shapes one line (no `\n`) at byte `base` of the string into `out`;
    /// returns its width in em units.
    fn shape_line(&mut self, line_text: &str, base: usize, line: u32, font: Font, out: &mut Vec<ShapedGlyph>) -> f32 {
        let mut x = 0.0;
        if line_text.is_empty() {
            return x;
        }
        let level = self.direction.map(|rtl| {
            if rtl {
                unicode_bidi::Level::rtl()
            } else {
                unicode_bidi::Level::ltr()
            }
        });
        let bidi = BidiInfo::new(line_text, level);
        let mut items = Vec::new();
        for para in &bidi.paragraphs {
            let (levels, runs) = bidi.visual_runs(para, para.range.clone());
            for run in runs {
                let rtl = levels[run.start].is_rtl();
                self.itemize(line_text, run, font, &mut items);
                if rtl {
                    items.reverse();
                }
                for item in &items {
                    x = self.shape_item(line_text, item, rtl, x, base, line, out);
                }
            }
        }
        x
    }

    /// Splits `range` of `line` into runs of one font and one script.
    fn itemize(&mut self, line: &str, range: Range<usize>, font: Font, items: &mut Vec<Item>) {
        items.clear();
        let mut at = range.start;
        // By what a reader takes for one letter, so its marks are placed
        // on it by the font that draws it.
        for letter in line[range].graphemes(true) {
            let end = at + letter.len();
            let script = letter.chars().find_map(script_of);
            // Characters with no script of their own (spaces, punctuation)
            // stay in the current run when its font has them.
            let stays = script.is_none() && items.last().is_some_and(|cur| self.has_letter(cur.font, letter));
            if stays {
                items.last_mut().expect("checked just above").range.end = end;
            } else if let Some(f) = self.font_for_letter(font, letter) {
                add_to_run(items, at..end, f, script);
            } else {
                // No font has all of it: each character from the one that does.
                for (i, c) in letter.char_indices() {
                    let f = self.font_for(font, c);
                    add_to_run(items, at + i..at + i + c.len_utf8(), f, script);
                }
            }
            at = end;
        }
    }

    /// Whether `font` can draw all of `letter`, a base and its marks: with a
    /// glyph for each, or one for them together (the shaper composes them).
    fn has_letter(&mut self, font: Font, letter: &str) -> bool {
        use unicode_normalization::UnicodeNormalization;
        let font = self.font(font);
        letter.chars().all(|c| font.has_glyph(c) || is_unseen(c))
            || letter.nfc().all(|c| font.has_glyph(c) || is_unseen(c))
    }

    /// The font all of `letter` is drawn with when the text's font is
    /// `font`: the first of it, its fallback chain and the system's fonts
    /// that has it whole.
    fn font_for_letter(&mut self, font: Font, letter: &str) -> Option<Font> {
        let mut chars = letter.chars();
        if let (Some(c), None) = (chars.next(), chars.next()) {
            return Some(self.font_for(font, c));
        }
        if self.has_letter(font, letter) {
            return Some(font);
        }
        for i in 0..self.fallbacks(font).len() {
            let f = self.fallbacks(font)[i];
            if self.has_font(f) && self.has_letter(f, letter) {
                return Some(f);
            }
        }
        #[cfg(all(feature = "system-fonts", not(target_arch = "wasm32")))]
        for c in letter.chars().filter(|&c| !is_unseen(c)) {
            if let Some(f) = self.system_font_for(font, c)
                && self.has_letter(f, letter)
            {
                return Some(f);
            }
        }
        let mut i = 0;
        while let Some(f) = self.own_font(i) {
            if self.has_letter(f, letter) {
                return Some(f);
            }
            i += 1;
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn shape_item(
        &mut self,
        line_text: &str,
        item: &Item,
        rtl: bool,
        mut x: f32,
        base: usize,
        line: u32,
        out: &mut Vec<ShapedGlyph>,
    ) -> f32 {
        let mut buffer = self.shaper.buffer.take().unwrap_or_default();
        let language = self.shaper.language.clone();
        let Some(face) = self.shaper.face(item.font.0) else {
            self.shaper.buffer = Some(buffer);
            return x;
        };
        let Ok(font_ref) = harfrust::FontRef::from_index(face.bytes.get(), face.index) else {
            self.shaper.buffer = Some(buffer);
            return x;
        };
        let shaper = face.data.as_ref().expect("made by face()").shaper(&font_ref).build();
        let upem = shaper.units_per_em().max(1) as f32;
        buffer.push_str(&line_text[item.range.clone()]);
        buffer.set_pre_context(&line_text[..item.range.start]);
        buffer.set_post_context(&line_text[item.range.end..]);
        buffer.set_direction(if rtl {
            harfrust::Direction::RightToLeft
        } else {
            harfrust::Direction::LeftToRight
        });
        if let Some(script) = item.script.and_then(hb_script) {
            buffer.set_script(script);
        }
        if let Some(language) = language {
            buffer.set_language(language);
        }
        buffer.guess_segment_properties();
        let glyphs = shaper.shape(buffer, harfrust::ShapeOptions::new());
        for (info, pos) in glyphs.glyph_infos().iter().zip(glyphs.glyph_positions()) {
            out.push(ShapedGlyph {
                font: item.font.0,
                id: info.glyph_id as u16,
                x,
                dx: pos.x_offset as f32 / upem,
                y: pos.y_offset as f32 / upem,
                advance: pos.x_advance as f32 / upem,
                cluster: (base + item.range.start) as u32 + info.cluster,
                line,
                rtl,
            });
            x += pos.x_advance as f32 / upem;
        }
        self.shaper.buffer = Some(glyphs.clear());
        x
    }

    /// [`layout`](Text::layout) for shaped text: places the shaped glyphs
    /// at `px`, getting each one's bitmap from `glyph_of`.
    pub(super) fn layout_shaped(
        &mut self,
        text: &str,
        font: Font,
        px: f32,
        mut glyph_of: impl FnMut(&mut Self, Font, u16) -> Option<Glyph>,
    ) -> Vec2 {
        let (ascent, line_height) = self.line_metrics(font, px);
        self.with_shaped(text, font, |t, s| {
            let mut placed = std::mem::take(&mut t.placed);
            placed.clear();
            t.line_widths.clear();
            for g in &s.glyphs {
                if let Some(glyph) = glyph_of(t, Font(g.font), g.id) {
                    let top = g.line as f32 * line_height;
                    let pos = Vec2::new(
                        ((g.x + g.dx) * px + glyph.offset[0]).round(),
                        (top + ascent - g.y * px - glyph.offset[1] - glyph.size[1] as f32).round(),
                    );
                    placed.push(Placed {
                        pos,
                        glyph,
                        line: g.line,
                        source: (Font(g.font), super::GlyphId::Index(g.id)),
                    });
                }
            }
            t.placed = placed;
            let mut width = 0.0f32;
            for w in &s.widths {
                t.line_widths.push(w * px);
                width = width.max(w * px);
            }
            Vec2::new(width, (s.widths.len().max(1) - 1) as f32 * line_height + line_height)
        })
    }

    /// What fontdue makes of glyph `id`, or [`outline::rasterize`] for one
    /// it doesn't have.
    pub(super) fn coverage_indexed(&mut self, font: Font, id: u16, px: f32) -> (fontdue::Metrics, Vec<u8>) {
        let raster = self.font(font);
        // A broken font's substitutions can name a glyph past its last.
        if id >= raster.glyph_count() {
            return Default::default();
        }
        let (m, coverage) = raster.rasterize_indexed(id, px);
        if m.width == 0
            && let Some(face) = self.shaper.face(font.0)
            && let Some(drawn) = outline::rasterize(face.bytes.get(), face.index, id, px)
        {
            return drawn;
        }
        (m, coverage)
    }

    pub(super) fn rasterize_indexed(&mut self, font: Font, id: u16, px: f32, key_px: u32) -> Option<Glyph> {
        if self.pages.is_full() {
            return None;
        }
        let (m, coverage) = if key_px & super::SLANTED == 0 {
            self.coverage_indexed(font, id, px)
        } else {
            let (m, coverage) = self.coverage_indexed(font, id, px * super::SLANT_SAMPLES as f32);
            super::slant(&m, &coverage, self.italic_slant)
        };
        let glyph = self.pack(&m, &coverage)?;
        self.shaper.glyphs.insert((font.0, id, key_px), glyph);
        Some(glyph)
    }

    pub(super) fn make_sdf_indexed(&mut self, font: Font, id: u16) -> Option<Glyph> {
        if self.sdf.full {
            return None;
        }
        let (m, coverage) = self.coverage_indexed(font, id, super::SDF_PX);
        let glyph = self.pack_sdf(&m, &coverage)?;
        self.shaper.sdf_glyphs.insert((font.0, id), glyph);
        Some(glyph)
    }

    /// Fills the cluster scratch from the first line of `s`: each
    /// cluster's byte range and horizontal extent at `px`, in logical order.
    fn clusters(&mut self, s: &Shaped, px: f32) {
        let clusters = &mut self.shaper.clusters;
        clusters.clear();
        clusters.extend(
            s.glyphs
                .iter()
                .filter(|g| g.line == 0)
                .map(|g| (g.cluster, 0, g.x * px, (g.x + g.advance) * px, g.rtl)),
        );
        clusters.sort_by_key(|c| c.0);
        clusters.dedup_by(|c, kept| {
            let same = c.0 == kept.0;
            if same {
                kept.2 = kept.2.min(c.2);
                kept.3 = kept.3.max(c.3);
            }
            same
        });
        let line_end = s.text.find('\n').unwrap_or(s.text.len()) as u32;
        for i in 0..clusters.len() {
            clusters[i].1 = clusters.get(i + 1).map_or(line_end, |c| c.0);
        }
    }

    /// The caret's x before byte `index` of `text`'s first line, from the
    /// shaped clusters: the leading edge of the cluster that starts there
    /// (its left side left to right, its right side right to left), a
    /// share of a cluster that holds several characters (a ligature), the
    /// trailing edge of the last one at the end.
    fn caret_in(&self, text: &str, index: usize) -> f32 {
        let clusters = &self.shaper.clusters;
        let Some(last) = clusters.last() else { return 0.0 };
        let index = index as u32;
        if index >= last.1 {
            return if last.4 { last.2 } else { last.3 };
        }
        let Some(c) = clusters.iter().find(|c| c.0 <= index && index < c.1) else {
            return 0.0;
        };
        edge(text, c, index)
    }

    pub(super) fn caret_x_shaped(&mut self, text: &str, font: Font, px: f32, index: usize) -> f32 {
        self.with_shaped(text, font, |t, s| {
            t.clusters(s, px);
            t.caret_in(text, index)
        })
    }

    pub(super) fn selection_shaped(
        &mut self,
        text: &str,
        font: Font,
        px: f32,
        range: Range<usize>,
        out: &mut Vec<[f32; 2]>,
    ) {
        self.with_shaped(text, font, |t, s| {
            t.clusters(s, px);
            // Every cluster the range covers, merged where they touch: a
            // logical range can be several pieces on screen in mixed text.
            let mut spans: Vec<[f32; 2]> = t
                .shaper
                .clusters
                .iter()
                .filter(|c| (c.0 as usize) < range.end && (c.1 as usize) > range.start)
                .map(|c| {
                    let a = edge(text, c, (c.0 as usize).max(range.start) as u32);
                    let b = edge(text, c, (c.1 as usize).min(range.end) as u32);
                    [a.min(b), a.max(b)]
                })
                .collect();
            spans.sort_by(|a, b| a[0].total_cmp(&b[0]));
            for span in spans {
                match out.last_mut() {
                    Some(last) if span[0] <= last[1] + 0.5 => last[1] = last[1].max(span[1]),
                    _ => out.push(span),
                }
            }
        });
    }

    pub(super) fn hit_shaped(&mut self, text: &str, font: Font, px: f32, x: f32) -> usize {
        self.with_shaped(text, font, |t, s| {
            t.clusters(s, px);
            let end = text.find('\n').unwrap_or(text.len());
            let mut best = (f32::INFINITY, 0);
            for i in text[..end].grapheme_indices(true).map(|(i, _)| i).chain([end]) {
                let d = (t.caret_in(text, i) - x).abs();
                if d < best.0 {
                    best = (d, i);
                }
            }
            best.1
        })
    }

    /// Where to end the first line of `line` wrapped in `room` (pixels):
    /// the last Unicode line-break opportunity (UAX #14) that fits, with
    /// trailing spaces left out; inside the first word if none does.
    pub(super) fn wrap_end_shaped(
        &mut self,
        line: &str,
        font: Font,
        px: f32,
        room: &mut crate::text::WrapRoom,
    ) -> usize {
        self.with_shaped(line, font, |t, s| {
            let widths = Widths::new(s);
            let mut best = None;
            for at in line_breaks(line) {
                let end = line[..at].trim_end().len();
                if end == 0 {
                    continue;
                }
                if room.exceeds(widths.of(0..end) * px) {
                    break;
                }
                best = Some(if at == line.len() { at } else { end });
            }
            if let Some(end) = best {
                return end;
            }
            // The first word alone is too wide: break inside it, after at
            // least one letter.
            let first = super::next_letter(line, 0);
            let mut end = first;
            while end < line.len() {
                let next = super::next_letter(line, end);
                if room.exceeds(widths.of(0..next) * px) {
                    break;
                }
                end = next;
            }
            // A letter can be wider at the end of a word than inside it
            // (Arabic): what is left of the word has to fit as it is drawn.
            while end > first && end < line.len() {
                let width = t.with_shaped(&line[..end], font, |_, s| s.widths[0]);
                if !room.exceeds(width * px) {
                    break;
                }
                end = super::letter_before(line, end);
            }
            end
        })
    }

    /// The widest piece of `text` that can't be broken, in pixels.
    pub(super) fn min_content_shaped(&mut self, text: &str, font: Font, px: f32) -> f32 {
        self.with_shaped(text, font, |_, s| {
            let widths = Widths::new(s);
            let mut widest = 0.0f32;
            let mut start = 0;
            for at in line_breaks(text) {
                let end = text[..at].trim_end().len();
                widest = widest.max(widths.of(start..end) * px);
                start = at;
            }
            widest
        })
    }

    /// Says what language text is in from now on (`"ja"`, `"zh-Hans"`;
    /// empty for none): fonts can draw a character differently in each.
    pub fn set_language(&mut self, language: &str) {
        let language = language.parse().ok();
        if self.shaper.language != language {
            self.shaper.language = language;
            self.shaper.forget_shapes();
            self.revision += 1;
        }
    }
}

/// The widths of pieces of a shaped string, in em units.
struct Widths {
    /// Byte index of each cluster in the string, in order, and the width of
    /// all before it; the last one is past the end.
    before: Vec<(u32, f32)>,
}

impl Widths {
    fn new(s: &Shaped) -> Self {
        let mut before: Vec<_> = s.glyphs.iter().map(|g| (g.cluster, g.advance)).collect();
        before.sort_by_key(|g| g.0);
        let mut sum = 0.0;
        for g in &mut before {
            sum += std::mem::replace(&mut g.1, sum);
        }
        before.push((u32::MAX, sum));
        Self { before }
    }

    /// The width of the clusters that start in `bytes`.
    fn of(&self, bytes: Range<usize>) -> f32 {
        let at = |byte: usize| {
            let i = self.before.partition_point(|b| (b.0 as usize) < byte);
            self.before[i.min(self.before.len() - 1)].1
        };
        (at(bytes.end) - at(bytes.start)).max(0.0)
    }
}

/// Where a line of `text` may end (UAX #14), as the byte the next one starts
/// at, up to the end of the text: after spaces, between Chinese and Japanese
/// characters, and between the words of Thai, Lao, Khmer and Burmese, which
/// a dictionary finds.
#[doc(hidden)]
pub fn line_breaks(text: &str) -> impl Iterator<Item = usize> {
    icu_segmenter::LineSegmenter::new_dictionary(Default::default())
        .segment_str(text)
        .filter(|&at| at > 0)
}

/// Adds `range` to the last run if that is in `font` and `script`, else
/// starts a run.
fn add_to_run(items: &mut Vec<Item>, range: Range<usize>, font: Font, script: Option<unicode_script::Script>) {
    if let Some(cur) = items.last_mut()
        && cur.font == font
        && (script.is_none() || cur.script.is_none() || cur.script == script)
    {
        cur.range.end = range.end;
        cur.script = cur.script.or(script);
    } else {
        items.push(Item { range, font, script });
    }
}

/// The x of byte `index` inside cluster `c` (start, end, left, right,
/// right to left): its leading edge at the start, its trailing edge at the
/// end, a share of the way for a cluster of several letters (a ligature).
fn edge(text: &str, c: &(u32, u32, f32, f32, bool), index: u32) -> f32 {
    // Letters with their marks: a mark has no width of its own to stand in.
    let mut letters = (0, 0);
    if let Some(cluster) = text.get(c.0 as usize..c.1 as usize) {
        for (i, letter) in cluster.grapheme_indices(true) {
            letters.0 += u32::from(c.0 + (i + letter.len()) as u32 <= index);
            letters.1 += 1;
        }
    }
    let share = letters.0 as f32 / letters.1.max(1) as f32;
    let (left, right) = (c.2, c.3);
    if c.4 {
        right - share * (right - left)
    } else {
        left + share * (right - left)
    }
}

/// Whether `line` reads right to left: its first strong character is
/// (UAX #9, rules P2 and P3).
pub(crate) fn is_rtl(line: &str) -> bool {
    unicode_bidi::get_base_direction(line) == unicode_bidi::Direction::Rtl
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/../../assets/fonts/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    #[test]
    fn ascii_takes_the_fast_path_unless_shaping_is_always() {
        let mut t = Text::new();
        let fast = t.layout("office", Font::DEFAULT, 32.0, false);
        assert!(t.shaper.cache.is_empty(), "ASCII is not shaped by default");
        t.set_shaping(super::super::TextShaping::Always);
        let shaped = t.layout("office", Font::DEFAULT, 32.0, false);
        assert_eq!(t.shaper.cache.len(), 1);
        // Same font, same advances: within a pixel or two of kerning.
        assert!((fast.x - shaped.x).abs() < 3.0, "{fast} {shaped}");
    }

    #[test]
    fn a_shaped_string_is_shaped_once() {
        let mut t = Text::new();
        t.layout("café", Font::DEFAULT, 20.0, true);
        let glyphs = t.placed().len();
        assert_eq!(t.shaper.cache.len(), 1);
        t.uploads.clear();
        t.layout("café", Font::DEFAULT, 20.0, true);
        assert_eq!(t.shaper.cache.len(), 1);
        assert!(t.uploads.is_empty(), "glyphs cached by index");
        assert_eq!(t.placed().len(), glyphs);
    }

    #[test]
    fn arabic_letters_join_into_contextual_forms() {
        let mut t = Text::new();
        let arabic = t.add_font(&fixture("NotoSansArabic-Subset.ttf")).unwrap();
        // The same letter alone and inside a word: shaping picks a
        // different glyph for its joined form.
        // (Noto draws a letter's dots as a separate mark glyph, so compare
        // the glyphs of each letter's cluster.)
        let ids = |t: &mut Text, s: &str, cluster: u32| {
            t.with_shaped(s, arabic, |_, s| {
                s.glyphs
                    .iter()
                    .filter(|g| g.cluster == cluster)
                    .map(|g| g.id)
                    .collect::<Vec<_>>()
            })
        };
        let alone = ids(&mut t, "ب", 0);
        let first = ids(&mut t, "ببب", 0);
        let middle = ids(&mut t, "ببب", 2);
        let last = ids(&mut t, "ببب", 4);
        assert!(!alone.is_empty());
        for joined in [&first, &middle, &last] {
            assert_ne!(*joined, alone, "a joined beh is drawn with its own form");
        }
        assert_ne!(first, last);
        // Right to left: the first letter (its cluster 0) is drawn rightmost.
        t.with_shaped("ببب", arabic, |_, s| {
            let first = s.glyphs.iter().find(|g| g.cluster == 0).unwrap();
            assert!(s.glyphs.iter().all(|g| g.x <= first.x), "{:?}", s.glyphs);
            assert!(first.rtl);
        });
    }

    #[test]
    fn devanagari_reorders_the_short_i_before_its_consonant() {
        let mut t = Text::new();
        let hindi = t.add_font(&fixture("NotoSansDevanagari-Subset.ttf")).unwrap();
        // "कि": KA then the vowel sign I, which is drawn to KA's left.
        t.with_shaped("कि", hindi, |_, s| {
            assert_eq!(s.glyphs.len(), 2, "{:?}", s.glyphs);
            assert!(s.glyphs[0].x <= s.glyphs[1].x);
            assert_eq!(s.glyphs[0].cluster, s.glyphs[1].cluster, "one cluster");
        });
    }

    #[test]
    fn mixed_direction_lines_put_each_run_in_visual_order() {
        let mut t = Text::new();
        let arabic = t.add_font(&fixture("NotoSansArabic-Subset.ttf")).unwrap();
        t.set_fallbacks(Font::DEFAULT, &[arabic]);
        let text = "Level 3: مرحبا";
        t.with_shaped(text, Font::DEFAULT, |_, s| {
            let latin = s.glyphs.iter().filter(|g| g.font == 0).count();
            let ar: Vec<_> = s.glyphs.iter().filter(|g| g.font == arabic.0).collect();
            assert!(latin >= 8 && !ar.is_empty());
            // The left-to-right base keeps "Level 3:" on the left, the
            // Arabic word after it, its first letter on its right.
            let latin_right = s
                .glyphs
                .iter()
                .filter(|g| g.font == 0 && !g.rtl)
                .map(|g| g.x)
                .fold(0.0, f32::max);
            assert!(ar.iter().all(|g| g.x > latin_right - 0.01 && g.rtl));
            let first = ar.iter().min_by_key(|g| g.cluster).unwrap();
            assert!(ar.iter().all(|g| g.x <= first.x));
        });
    }

    #[test]
    fn missing_glyphs_come_from_the_fallback_chain() {
        let mut t = Text::new();
        let jp = t.add_font(&fixture("NotoSansJP-Subset.otf")).unwrap();
        let without = t.with_shaped("日本語", Font::DEFAULT, |_, s| {
            s.glyphs.iter().filter(|g| g.id == 0).count()
        });
        assert_eq!(without, 3, "the built-in font has no kanji");
        t.set_fallbacks(Font::DEFAULT, &[jp]);
        t.with_shaped("日本語", Font::DEFAULT, |_, s| {
            assert!(s.glyphs.iter().all(|g| g.id != 0 && g.font == jp.0), "{:?}", s.glyphs);
        });
        // A freed fallback is skipped.
        t.free_font(jp);
        let freed = t.with_shaped("日本語", Font::DEFAULT, |_, s| {
            s.glyphs.iter().filter(|g| g.font == 0).count()
        });
        assert_eq!(freed, 3);
    }

    #[test]
    fn three_d_text_is_shaped_into_distance_field_glyphs() {
        let mut t = Text::new();
        let arabic = t.add_font(&fixture("NotoSansArabic-Subset.ttf")).unwrap();
        let size = t.layout_sdf("مرحبا", arabic);
        let glyphs = t.with_shaped("مرحبا", arabic, |_, s| s.glyphs.len());
        assert!(size.x > 0.0 && !t.shaper.sdf_glyphs.is_empty());
        assert!(t.sdf.glyphs.is_empty(), "made by glyph index, not by character");
        assert_eq!(t.placed().len(), glyphs);
        let made = t.sdf.uploads.len();
        t.layout_sdf("مرحبا", arabic);
        assert_eq!(t.sdf.uploads.len(), made, "cached");
    }

    #[test]
    fn japanese_wraps_between_characters_and_latin_at_spaces() {
        let mut t = Text::new();
        let jp = t.add_font(&fixture("NotoSansJP-Subset.otf")).unwrap();
        t.set_fallbacks(Font::DEFAULT, &[jp]);
        let text = "日本語のテキスト";
        let full = t.layout(text, Font::DEFAULT, 20.0, false).x;
        let end = t.wrap_end_shaped(text, Font::DEFAULT, 20.0, &mut crate::text::WrapRoom::new(full * 0.5));
        // No spaces, yet it breaks between characters, about half way.
        assert!(end > 0 && end < text.len() && text.is_char_boundary(end), "{end}");
        let words = "été hiver";
        let full = t.layout(words, Font::DEFAULT, 20.0, false).x;
        assert_eq!(
            t.wrap_end_shaped(words, Font::DEFAULT, 20.0, &mut crate::text::WrapRoom::new(full - 1.0)),
            "été".len()
        );
    }

    #[test]
    fn carets_follow_the_visual_order_of_right_to_left_text() {
        let mut t = Text::new();
        let arabic = t.add_font(&fixture("NotoSansArabic-Subset.ttf")).unwrap();
        let text = "مرحبا";
        let width = t.layout(text, arabic, 20.0, false).x;
        // Before the first letter is the right edge; after the last, the left.
        assert!((t.caret_x_shaped(text, arabic, 20.0, 0) - width).abs() < 0.5);
        assert!(t.caret_x_shaped(text, arabic, 20.0, text.len()).abs() < 0.5);
        let mut previous = width + 1.0;
        for (i, _) in text.char_indices() {
            let x = t.caret_x_shaped(text, arabic, 20.0, i);
            assert!(x < previous, "moving forward moves the caret left");
            previous = x;
        }
        // A click lands on the boundary nearest to it.
        assert_eq!(t.hit_shaped(text, arabic, 20.0, width + 5.0), 0);
        assert_eq!(t.hit_shaped(text, arabic, 20.0, -5.0), text.len());
    }

    #[test]
    fn a_selection_across_a_direction_change_is_two_spans() {
        let mut t = Text::new();
        let arabic = t.add_font(&fixture("NotoSansArabic-Subset.ttf")).unwrap();
        t.set_fallbacks(Font::DEFAULT, &[arabic]);
        // "ab مرحبا cd": select from inside the Latin into the Arabic word.
        let text = "ab مرحبا cd";
        let from = 1;
        let to = "ab مر".len();
        let mut spans = Vec::new();
        t.selection_shaped(text, Font::DEFAULT, 20.0, from..to, &mut spans);
        assert_eq!(spans.len(), 2, "{spans:?}");
        assert!(spans.iter().all(|s| s[1] > s[0]));
    }

    /// A font whose `GSUB` table fontdue can't find, as one built on Apple's
    /// `morx` has none: the joined letters are still drawn.
    #[test]
    fn a_glyph_no_character_leads_to_is_drawn() {
        let mut t = Text::new();
        let mut bytes = fixture("NotoSansArabic-Subset.ttf");
        let whole = t.add_font(&bytes).unwrap();
        let ids: Vec<u16> = t.with_shaped("مرحبا", whole, |_, s| s.glyphs.iter().map(|g| g.id).collect());
        let at = bytes.windows(4).position(|w| w == b"GSUB").unwrap();
        bytes[at + 3] = b'0';
        let without = t.add_font(&bytes).unwrap();
        let mut left_out = 0;
        for id in ids {
            let (theirs, _) = t.font(without).rasterize_indexed(id, 32.0);
            left_out += u32::from(theirs.width == 0);
            let (own, coverage) = t.coverage_indexed(without, id, 32.0);
            assert!(own.width > 0 && coverage.contains(&255), "glyph {id}");
        }
        assert!(left_out > 0, "fontdue has every glyph: nothing was tested");
        assert_eq!(
            t.coverage_indexed(whole, u16::MAX, 32.0).0.width,
            0,
            "past the last glyph"
        );
    }

    #[test]
    fn a_letter_and_its_marks_are_drawn_by_one_font() {
        let mut t = Text::new();
        // The built-in font has é and no accent of its own.
        assert!(!t.font(Font::DEFAULT).has_glyph('\u{301}'));
        let whole = t.with_shaped("é", Font::DEFAULT, |_, s| (s.glyphs.len(), s.glyphs[0].id));
        let apart = t.with_shaped("e\u{301}", Font::DEFAULT, |_, s| (s.glyphs.len(), s.glyphs[0].id));
        assert_eq!(apart, whole);
    }

    #[test]
    fn a_line_goes_the_way_its_paragraph_does() {
        let mut t = Text::new();
        t.set_shaping(super::super::TextShaping::Always);
        let left_to_right = |t: &mut Text| {
            t.with_shaped("Ponko!", Font::DEFAULT, |_, s| {
                let mut glyphs: Vec<_> = s.glyphs.iter().collect();
                glyphs.sort_by(|a, b| a.x.total_cmp(&b.x));
                glyphs.iter().map(|g| g.cluster).collect::<Vec<_>>()
            })
        };
        assert_eq!(left_to_right(&mut t), [0, 1, 2, 3, 4, 5]);
        t.set_direction("Ponko!", true);
        assert_eq!(
            left_to_right(&mut t),
            [5, 0, 1, 2, 3, 4],
            "the end of the sentence is on the left"
        );
        t.any_direction();
        assert_eq!(left_to_right(&mut t), [0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn a_font_draws_a_language_its_way() {
        let mut t = Text::new();
        // Turkish has an i without a dot: fi is no ligature there.
        let glyphs = |t: &mut Text| t.with_shaped("ğfi", Font::DEFAULT, |_, s| s.glyphs.len());
        assert_eq!(glyphs(&mut t), 2);
        t.set_language("tr");
        assert_eq!(glyphs(&mut t), 3);
        let revision = t.revision();
        t.set_language("tr");
        assert_eq!(t.revision(), revision, "nothing changed");
        t.set_language("");
        assert_eq!(glyphs(&mut t), 2);
    }

    #[test]
    fn thai_breaks_between_words() {
        let text = "ภาษาไทยเป็นภาษาที่น้ำ";
        let mut at = 0;
        let words: Vec<&str> = line_breaks(text)
            .map(|end| &text[std::mem::replace(&mut at, end)..end])
            .collect();
        assert_eq!(words, ["ภาษา", "ไทย", "เป็น", "ภาษา", "ที่", "น้ำ"]);
        assert_eq!(line_breaks("one two").collect::<Vec<_>>(), [4, 7]);
        assert_eq!(line_breaks("").count(), 0);
    }

    #[test]
    fn a_word_is_broken_between_letters_and_what_is_left_fits() {
        let mut t = Text::new();
        let arabic = t.add_font(&fixture("NotoSansArabic-Subset.ttf")).unwrap();
        let hindi = t.add_font(&fixture("NotoSansDevanagari-Subset.ttf")).unwrap();
        for (text, font) in [
            ("مرحبابالعالم", arabic),
            ("हिन्दीहिन्दी", hindi),
            ("e\u{301}e\u{301}e\u{301}", Font::DEFAULT),
        ] {
            let full = t.layout(text, font, 40.0, false).x;
            let starts: Vec<usize> = text
                .grapheme_indices(true)
                .map(|(i, _)| i)
                .chain([text.len()])
                .collect();
            for part in 1..20 {
                let width = full * part as f32 / 20.0;
                let mut room = crate::text::WrapRoom::new(width);
                let end = t.wrap_end_shaped(text, font, 40.0, &mut room);
                assert!(starts.contains(&end), "{text} is cut inside a letter at {end}");
                let drawn = t.layout(&text[..end], font, 40.0, false).x;
                assert!(drawn <= width || end == starts[1], "{drawn} in {width}");
                assert!(room.holds(width));
            }
        }
    }

    #[test]
    fn the_caret_stands_between_letters_not_in_them() {
        let mut t = Text::new();
        let hindi = t.add_font(&fixture("NotoSansDevanagari-Subset.ttf")).unwrap();
        // कि is one letter to the reader: क and its vowel sign.
        let text = "किकि";
        let width = t.layout(text, hindi, 40.0, false).x;
        let half = "कि".len();
        assert_eq!(t.caret_x_shaped(text, hindi, 40.0, "क".len()), 0.0);
        assert!((t.caret_x_shaped(text, hindi, 40.0, half) - width / 2.0).abs() < 0.5);
        for x in 0..width as i32 {
            let at = t.hit_shaped(text, hindi, 40.0, x as f32);
            assert!([0, half, text.len()].contains(&at), "{at}");
        }
    }
}
