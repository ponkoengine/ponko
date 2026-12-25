//! Load fonts and lay out text for drawing. Use [`TextAlign`] to align
//! UI labels to the start, center, or end of a line.
//!
//! ```
//! use ponko::prelude::*;
//!
//! fn draw_score(ctx: &mut Ctx) {
//!     ctx.gfx.draw_text("Score 1200", vec2(20.0, 20.0), 24.0, Color::WHITE);
//! }
//! ```
//!
//! See [Cameras, text and UI](https://ponko.dev/guide/camera-ui.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
//!
//! Glyphs are rasterized at the window's physical pixel size the first time
//! they're drawn, packed into one atlas texture, and drawn as sprites in
//! screen space. Steady-state frames only look glyphs up.

#![deny(missing_docs)]

use std::collections::HashMap;

use glam::Vec2;
use unicode_segmentation::UnicodeSegmentation;

use crate::color::Color;

/// Makes `out` the text that `text` prints; `out`'s memory is used again.
pub(crate) fn print_into(out: &mut String, text: impl std::fmt::Display) {
    use std::fmt::Write;
    out.clear();
    // Only a `Display` of the game's own can fail; what it wrote is shown.
    let _ = write!(out, "{text}");
}

/// The end of the letter of `text` that starts at byte `at`: what a reader
/// takes for one, with its marks (`é` written as two characters, a Thai
/// consonant and its tone, a flag). `text.len()` past the last.
pub(crate) fn next_letter(text: &str, at: usize) -> usize {
    text[at..].graphemes(true).next().map_or(text.len(), |l| at + l.len())
}

/// The start of the letter of `text` that ends at byte `at`, 0 before the
/// first.
pub(crate) fn letter_before(text: &str, at: usize) -> usize {
    text[..at].grapheme_indices(true).next_back().map_or(0, |(i, _)| i)
}

/// Where Backspace deletes from, with the caret at byte `at` of `text`: the
/// start of the letter before it. In the scripts whose vowels and tones are
/// typed after the consonant (Hebrew and Arabic to Burmese, Khmer) it takes
/// the last of those off alone, as text fields elsewhere do.
pub(crate) fn backspace_from(text: &str, at: usize) -> usize {
    let start = letter_before(text, at);
    match text[start..at].chars().next() {
        Some(
            '\u{590}'..='\u{109F}' | '\u{1700}'..='\u{1CFF}' | '\u{A800}'..='\u{ABFF}' | '\u{11000}'..='\u{11FFF}',
        ) => text[..at].char_indices().next_back().map_or(0, |(i, _)| i),
        _ => start,
    }
}

mod atlas;
mod edge;
#[cfg(feature = "text-shaping")]
mod outline;
#[cfg(feature = "text-shaping")]
pub(crate) mod shape;
#[cfg(all(feature = "system-fonts", not(target_arch = "wasm32")))]
mod system;

/// A loaded font. Get one from [`Graphics::load_font`](crate::gfx::Graphics::load_font);
/// [`Font::DEFAULT`] is always there.
///
/// ```
/// # use ponko::prelude::*;
/// # fn hud(ctx: &mut Ctx) {
/// let params = TextParams::default().with_font(Font::DEFAULT).with_size(24.0);
/// ctx.gfx.draw_text_ex("Score: 120", vec2(16.0, 16.0), params);
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(transparent)]
pub struct Font(pub(crate) u32);

impl Font {
    /// The built-in font (Ubuntu Light, Ubuntu Font Licence), used by
    /// [`Graphics::draw_text`](crate::gfx::Graphics::draw_text).
    pub const DEFAULT: Font = Font(0);
}

/// Text drawn into an image of its own ([`Graphics::text_image`](crate::gfx::Graphics::text_image)):
/// `width` × `height` pixels, four bytes each (RGBA, straight alpha), top
/// row first.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct TextImage {
    /// Pixels across.
    pub width: u32,
    /// Pixels down.
    pub height: u32,
    /// The pixels, `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

/// A line around every letter of a text, in one color: set it with
/// [`TextParams::with_outline`] for text you draw yourself, and with
/// [`UiBuilder::text_outline`](crate::ui::UiBuilder::text_outline) or
/// [`UiTheme::text_outline`](crate::ui::UiTheme::text_outline) in the UI.
///
/// It is drawn from the letters' shapes at the size they have on the screen,
/// so it is sharp at any width and window scale. A pixel font drawn at its
/// own size (or twice, three times that) gets a hard outline in whole
/// pixels.
///
/// ```
/// use ponko::{color::Color, text::TextOutline};
/// assert_eq!(TextOutline::default(), TextOutline::NONE);
/// assert_eq!(TextOutline::new(Color::BLACK, 2.0).width, 2.0);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextOutline {
    /// Its color.
    pub color: Color,
    /// How far it reaches out from the letters, in the units of the text's
    /// size; 0: no outline.
    pub width: f32,
}

impl TextOutline {
    /// No outline.
    pub const NONE: Self = Self {
        color: Color::BLACK,
        width: 0.0,
    };

    /// An outline in `color`, reaching `width` out from the letters.
    #[must_use]
    pub const fn new(color: Color, width: f32) -> Self {
        Self { color, width }
    }
}

impl Default for TextOutline {
    fn default() -> Self {
        Self::NONE
    }
}

/// The shadow of a text: its letters (with their outline) again behind it,
/// moved and in one color. Set it with [`TextParams::with_shadow`], or in
/// the UI with [`UiBuilder::text_shadow`](crate::ui::UiBuilder::text_shadow)
/// or [`UiTheme::text_shadow`](crate::ui::UiTheme::text_shadow).
///
/// ```
/// use ponko::{color::Color, math::vec2, text::TextShadow};
/// let soft = TextShadow { blur: 4.0, ..TextShadow::new(vec2(0.0, 2.0), Color::BLACK) };
/// assert_ne!(soft, TextShadow::NONE);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextShadow {
    /// How far right and down it falls, in the units of the text's size.
    pub offset: Vec2,
    /// Its color; see-through (alpha 0): no shadow.
    pub color: Color,
    /// How far its edge fades out, in the units of the text's size; 0: a
    /// hard edge.
    pub blur: f32,
}

impl TextShadow {
    /// No shadow.
    pub const NONE: Self = Self {
        offset: Vec2::ZERO,
        color: Color::rgba(0.0, 0.0, 0.0, 0.0),
        blur: 0.0,
    };

    /// A hard shadow in `color`, `offset` right and down of the letters.
    #[must_use]
    pub const fn new(offset: Vec2, color: Color) -> Self {
        Self {
            offset,
            color,
            blur: 0.0,
        }
    }
}

impl Default for TextShadow {
    fn default() -> Self {
        Self::NONE
    }
}

/// Optional settings for [`Graphics::draw_text_ex`](crate::gfx::Graphics::draw_text_ex).
///
/// ```
/// # use ponko::prelude::*;
/// let title = TextParams::default().with_size(48.0).with_color(Color::hex(0xffcc00));
/// assert_eq!((title.size, title.z), (48.0, 0.0));
/// ```
///
/// It is `#[non_exhaustive]`, so later versions can add settings: start
/// from `TextParams::default()` and chain the `with_*` methods (or set the
/// public fields on a mutable value).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextParams {
    /// The font to draw with.
    pub font: Font,
    /// Height of a line in window pixels. Default 16.
    pub size: f32,
    /// Default white.
    pub color: Color,
    /// Draw order among screen-space drawing; higher is on top. Default 0.
    pub z: f32,
    /// Slanted to the right from the baseline, for a font that comes
    /// without an italic face (by the angle of
    /// [`Graphics::set_italic_slant_degrees`](crate::gfx::Graphics::set_italic_slant_degrees)).
    /// The text measures as upright; its last letter leans a little past
    /// its end. Default false.
    pub italic: bool,
    /// A line around the letters. Default none.
    pub outline: TextOutline,
    /// A shadow behind the letters. Default none.
    pub shadow: TextShadow,
    /// A thin soft edge around letters that have no outline and no shadow,
    /// dark around light text and light around dark text, so that they can
    /// be read over any picture. It doesn't show on a plain dark or light
    /// background. Default true.
    pub halo: bool,
}

impl Default for TextParams {
    fn default() -> Self {
        Self {
            font: Font::DEFAULT,
            size: 16.0,
            color: Color::WHITE,
            z: 0.0,
            italic: false,
            outline: TextOutline::NONE,
            shadow: TextShadow::NONE,
            halo: true,
        }
    }
}

impl TextParams {
    /// Same settings drawn with `font`.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let params = TextParams::default().with_font(Font::DEFAULT);
    /// assert_eq!(params.font, Font::DEFAULT);
    /// ```
    #[must_use]
    pub fn with_font(self, font: Font) -> Self {
        Self { font, ..self }
    }
    /// Same settings with line height `size` in window pixels.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let title = TextParams::default().with_size(48.0);
    /// assert_eq!(title.size, 48.0);
    /// ```
    #[must_use]
    pub fn with_size(self, size: f32) -> Self {
        Self { size, ..self }
    }
    /// Same settings with text color `color`.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let red = TextParams::default().with_color(Color::RED);
    /// assert_eq!(red.color, Color::RED);
    /// ```
    #[must_use]
    pub fn with_color(self, color: Color) -> Self {
        Self { color, ..self }
    }
    /// Same settings with draw order `z` among screen-space drawing.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let on_top = TextParams::default().with_z(10.0);
    /// assert_eq!(on_top.z, 10.0);
    /// ```
    #[must_use]
    pub fn with_z(self, z: f32) -> Self {
        Self { z, ..self }
    }

    /// Same settings drawn slanted (`true`) or upright.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let aside = TextParams::default().with_italic(true);
    /// assert!(aside.italic);
    /// ```
    #[must_use]
    pub fn with_italic(self, italic: bool) -> Self {
        Self { italic, ..self }
    }

    /// Same settings with a line in `color` around the letters, reaching
    /// `width` window pixels out from them. The text measures as without it.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let damage = TextParams::default().with_size(28.0).with_outline(Color::BLACK, 2.0);
    /// assert_eq!(damage.outline.width, 2.0);
    /// ```
    #[must_use]
    pub fn with_outline(self, color: Color, width: f32) -> Self {
        Self {
            outline: TextOutline::new(color, width),
            ..self
        }
    }

    /// Same settings with a shadow in `color`, `offset` window pixels right
    /// and down of the letters. [`with_shadow_blur`](Self::with_shadow_blur)
    /// makes it soft.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let title = TextParams::default().with_shadow(vec2(2.0, 2.0), Color::BLACK.with_alpha(0.5));
    /// assert_eq!(title.shadow.offset, vec2(2.0, 2.0));
    /// ```
    #[must_use]
    pub fn with_shadow(self, offset: Vec2, color: Color) -> Self {
        Self {
            shadow: TextShadow {
                offset,
                color,
                ..self.shadow
            },
            ..self
        }
    }

    /// Same settings with the shadow's edge fading out over `blur` window
    /// pixels.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let glow = TextParams::default().with_shadow(Vec2::ZERO, Color::YELLOW).with_shadow_blur(8.0);
    /// assert_eq!(glow.shadow.blur, 8.0);
    /// ```
    #[must_use]
    pub fn with_shadow_blur(self, blur: f32) -> Self {
        Self {
            shadow: TextShadow { blur, ..self.shadow },
            ..self
        }
    }

    /// Same settings with ([`halo`](Self::halo), the default) or without the
    /// thin soft edge that keeps plain text readable over a picture.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// assert!(!TextParams::default().with_halo(false).halo);
    /// ```
    #[must_use]
    pub fn with_halo(self, halo: bool) -> Self {
        Self { halo, ..self }
    }
}

/// How text is laid out with the `text-shaping` cargo feature: which
/// strings go through the shaper (ligatures, OpenType kerning, complex
/// scripts, right-to-left and mixed-direction lines) and which take the
/// per-character fast path. Set it with
/// [`Graphics::set_text_shaping`](crate::gfx::Graphics::set_text_shaping).
///
/// Without the feature nothing is shaped and this setting changes nothing.
///
/// ```
/// # use ponko::prelude::*;
/// # fn setup(ctx: &mut Ctx) {
/// // Latin text with the font's ligatures ("fi", "ffl") and kerning pairs.
/// ctx.gfx.set_text_shaping(TextShaping::Always);
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u32)]
pub enum TextShaping {
    /// ASCII strings keep the per-character fast path (the font's `kern`
    /// pairs, no ligatures); every other string is shaped. The default.
    #[default]
    Auto = 0,
    /// Every string is shaped, ASCII ones too.
    Always = 1,
}

/// Where each line of a text block sits across its width: at the start of
/// the line, centered, or at its end. Start and end follow each line's
/// writing direction, so a right-to-left line set to `Start` lines up along
/// the right edge.
///
/// One enum for every text block: UI labels take it in
/// [`UiPaint::align`](crate::ui::UiPaint::align) (and `.align(...)` on a
/// label), and text in the 3D world in [`d3::Text`](crate::d3::Text)'s
/// `align`. Until 0.3.0 the UI's was
/// `ui::UiTextAlign` and 3D text had `Left`, `Center` and `Right`.
///
/// ```
/// use ponko::text::TextAlign;
/// let paint = ponko::ui::UiPaint { align: TextAlign::Center, ..Default::default() };
/// assert_eq!(paint.align, TextAlign::Center);
/// assert_eq!(TextAlign::default(), TextAlign::Start);
/// ```
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextAlign {
    /// At the start of each line (the left in left-to-right text). The
    /// default.
    #[default]
    Start,
    /// Each line centered.
    Center,
    /// At the end of each line (the right in left-to-right text).
    End,
}

/// How far right a slanted glyph leans for each unit above the baseline
/// (and left below it) unless the game sets another slant
/// ([`Text::set_italic_slant_degrees`]): the tangent of 12 degrees. Text with no
/// italic font is slanted by it ([`Text::layout_styled`]).
pub(crate) const ITALIC_SLANT: f32 = 0.2126;
/// The steepest slant a game can ask for, in degrees.
const MAX_SLANT_DEGREES: f32 = 45.0;
/// The bit of a cached glyph's pixel size that marks the slanted glyph.
const SLANTED: u32 = 1 << 31;
/// A slanted glyph is rasterized this many times larger, sheared and
/// averaged down, so its edges are as smooth as an upright glyph's.
const SLANT_SAMPLES: u32 = 4;

#[derive(Clone, Copy)]
pub(crate) struct Glyph {
    /// Where on its atlas page, in pixels (`None` for glyphs with no pixels, like space).
    pub at: Option<[u32; 2]>,
    /// Which page of the atlas it is on.
    pub page: u16,
    /// Bitmap size in physical pixels.
    pub size: [u32; 2],
    /// Bitmap offset from the pen position: x right, y up from the baseline.
    pub offset: [f32; 2],
}

/// One glyph to draw, in physical pixels relative to the text's origin.
pub(crate) struct Placed {
    pub pos: Vec2,
    pub glyph: Glyph,
    /// Which line it's on, from 0.
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    pub line: u32,
    /// The font it is from and what it is there, for its edge
    /// ([`Text::edge_glyph`]).
    pub source: (Font, GlyphId),
}

/// A glyph of a font: the one its character map gives a character, or (in
/// shaped text) one by its index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum GlyphId {
    Char(char),
    #[cfg(feature = "text-shaping")]
    Index(u16),
}

/// Line height in pixels SDF glyphs are made at.
#[cfg_attr(not(feature = "3d"), allow(dead_code))]
pub(crate) const SDF_PX: f32 = 64.0;
/// How far, in those pixels, SDF glyphs record the distance to the edge:
/// outlines and soft edges can reach this far out.
#[cfg_attr(not(feature = "3d"), allow(dead_code))]
pub(crate) const SDF_SPREAD: u32 = 8;

/// The longest side the signed-distance atlas grows to, in pixels: 64 MiB on
/// the GPU, about 2,600 Chinese characters.
const SDF_MAX_SIDE: u32 = 4096;
/// Frames the signed-distance atlas stays full at its largest before it
/// starts over, so letters left out don't mean making the others each frame.
const SDF_FULL_FRAMES: u32 = 120;

/// Signed-distance glyphs, made once per font and character at
/// [`SDF_PX`] and drawn at any size: the alpha channel is the distance to
/// the glyph's edge, 0.5 on it, more inside.
#[cfg_attr(not(feature = "3d"), allow(dead_code))]
#[derive(Default)]
pub(crate) struct SdfAtlas {
    glyphs: HashMap<(u32, char), Glyph>,
    shelves: atlas::Shelves,
    /// A glyph found no room: nothing is made until it starts over.
    full: bool,
    /// Frames it has been full at its largest.
    full_for: u32,
    warned: bool,
    /// Glyphs made but not yet on the GPU: atlas position, size, RGBA.
    pub uploads: Vec<([u32; 2], [u32; 2], Vec<u8>)>,
}

/// A glyph for the GPU: its atlas page, its position on it, its size, RGBA.
pub(crate) type GlyphUpload = (usize, [u32; 2], [u32; 2], Vec<u8>);

pub(crate) struct Text {
    /// Fonts by slot; a freed font's slot goes to the next one loaded,
    /// under a new id (`ids`).
    fonts: Vec<Option<fontdue::Font>>,
    ids: ponko_base::slots::SlotIds,
    /// Which fonts are live (the built-in one always is).
    live: ponko_base::slots::SlotLiveSet,
    glyphs: HashMap<(u32, char, u32), Glyph>,
    /// The shapes under outlined and shadowed glyphs, by the glyph (as in
    /// `glyphs`) and the edge.
    edges: HashMap<(u32, GlyphId, u32, edge::Edge), Glyph>,
    /// Which fonts are pixel fonts at a size ([`Text::pixel_font`]).
    pixel_fonts: HashMap<(u32, u32), bool>,
    /// Where they go.
    pages: atlas::Pages,
    /// Glyphs rasterized but not yet on the GPU.
    pub uploads: Vec<GlyphUpload>,
    /// Reused per draw call.
    placed: Vec<Placed>,
    /// Each line's width in the last layout, in its pixels.
    line_widths: Vec<f32>,
    /// Signed-distance glyphs for text drawn at any size (3D text).
    pub sdf: SdfAtlas,
    /// Each font's fallback chain, by font slot: fonts tried in order for a
    /// character the font lacks.
    fallbacks: Vec<Vec<Font>>,
    /// Which strings are shaped (with `text-shaping`).
    shaping: TextShaping,
    /// The direction lines are laid out in ([`Text::set_direction`]).
    direction: Option<bool>,
    /// Shaping state: font data, shaped strings, glyphs by index.
    #[cfg(feature = "text-shaping")]
    shaper: shape::Shaper,
    /// Counts the changes that can change how text measures (fonts added,
    /// replaced or freed, fallback chains, shaping): the UI lays out again
    /// when it moves ([`Text::revision`]).
    revision: u64,
    /// Counts the times the glyph atlas was emptied ([`Text::atlas_resets`]).
    atlas_resets: u64,
    /// Counts the strings laid out or shaped ([`Text::layouts`]).
    layouts: u64,
    /// How far right a slanted glyph leans for each unit above the
    /// baseline ([`Text::italic_slant`]).
    italic_slant: f32,
}

/// The error for bytes that aren't a font this engine reads: what they are
/// instead, and the fix (see `assets::sniff`). Loaders put the path in front.
fn not_a_font(bytes: &[u8], detail: impl std::fmt::Display) -> crate::error::Error {
    use crate::assets::sniff;
    crate::error::Error::new(
        crate::error::ErrorKind::Decode,
        sniff::not_a(
            sniff::Class::Font,
            "the file",
            &sniff::Sniff::of(bytes),
            Some(&format!(
                "{detail}; ponko reads TrueType, OpenType and font collections"
            )),
        ),
    )
}

/// The bytes of a font file as a font; not one this engine reads is
/// [`ErrorKind::Decode`](crate::error::ErrorKind::Decode).
fn decode_font(bytes: &[u8]) -> Result<fontdue::Font, crate::error::Error> {
    decode_font_at(bytes, 0)
}

/// [`decode_font`] for face `index` of a font collection (0 for a single
/// font).
fn decode_font_at(bytes: &[u8], index: u32) -> Result<fontdue::Font, crate::error::Error> {
    check_font_name(bytes, index).map_err(|e| not_a_font(bytes, e))?;
    let settings = fontdue::FontSettings {
        collection_index: index,
        ..Default::default()
    };
    fontdue::Font::from_bytes(bytes, settings).map_err(|e| not_a_font(bytes, e))
}

/// Refuses a face whose full name (name ID 4, the first record in a Unicode
/// encoding) isn't UTF-16, before fontdue reads it: fontdue decodes that
/// record without checking it, so an odd length or a lone surrogate reads
/// past the record (a panic) or makes an invalid `char` (undefined
/// behaviour in a release build). A font file from a mod or a download can
/// hold either. A face ttf-parser can't read is left to fontdue, whose error
/// says why.
fn check_font_name(bytes: &[u8], index: u32) -> Result<(), &'static str> {
    let Ok(face) = ttf_parser::Face::parse(bytes, index) else {
        return Ok(());
    };
    // fontdue takes the first such record; so does this.
    let Some(name) = face.names().into_iter().find(|n| n.name_id == 4 && n.is_unicode()) else {
        return Ok(());
    };
    let text = name.name;
    let units = text.as_chunks::<2>().0.iter().map(|&pair| u16::from_be_bytes(pair));
    if text.len() % 2 == 0 && char::decode_utf16(units).all(|c| c.is_ok()) {
        Ok(())
    } else {
        Err("its name table's full name isn't UTF-16")
    }
}

impl SdfAtlas {
    /// The atlas's side in pixels.
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    pub fn side(&self) -> u32 {
        self.shelves.side
    }
}

impl Text {
    pub fn new() -> Self {
        Self {
            fonts: vec![None],
            ids: {
                let mut ids = ponko_base::slots::SlotIds::default();
                assert_eq!(ids.make(0, "font"), Font::DEFAULT.0);
                ids
            },
            live: {
                let mut live = ponko_base::slots::SlotLiveSet::default();
                live.insert(Font::DEFAULT.0);
                live
            },
            glyphs: HashMap::new(),
            edges: HashMap::new(),
            pixel_fonts: HashMap::new(),
            pages: atlas::Pages::default(),
            uploads: Vec::new(),
            placed: Vec::new(),
            line_widths: Vec::new(),
            sdf: SdfAtlas::default(),
            fallbacks: Vec::new(),
            shaping: TextShaping::Auto,
            direction: None,
            #[cfg(feature = "text-shaping")]
            shaper: shape::Shaper::default(),
            revision: 0,
            atlas_resets: 0,
            layouts: 0,
            italic_slant: ITALIC_SLANT,
        }
    }

    /// How far right slanted text leans for each unit above the baseline:
    /// the tangent of its angle.
    pub fn italic_slant(&self) -> f32 {
        self.italic_slant
    }

    /// Sets the angle slanted text leans at, in degrees from upright
    /// (kept between 0 and 45). Slanted glyphs drawn before are forgotten,
    /// and text measures again ([`Text::revision`]).
    pub fn set_italic_slant_degrees(&mut self, degrees: f32) {
        let degrees = if degrees.is_finite() {
            degrees.clamp(0.0, MAX_SLANT_DEGREES)
        } else {
            0.0
        };
        let slant = degrees.to_radians().tan();
        if (slant - self.italic_slant).abs() < 1e-4 {
            return;
        }
        self.italic_slant = slant;
        self.glyphs.retain(|key, _| key.2 & SLANTED == 0);
        self.edges.retain(|key, _| key.2 & SLANTED == 0);
        #[cfg(feature = "text-shaping")]
        self.shaper.glyphs.retain(|key, _| key.2 & SLANTED == 0);
        self.revision += 1;
    }

    /// Moves on whenever text may measure differently than before: a font
    /// added, replaced or freed, a fallback chain or the shaping changed.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The side of a glyph atlas page (and of the signed-distance atlas to
    /// begin with), in pixels: for what draws text without a renderer.
    #[cfg(any(test, feature = "bench-internals"))]
    pub const ATLAS_SIZE: u32 = atlas::PAGE;

    /// As if the glyph atlas had been in use for a while, for tests.
    #[cfg(test)]
    pub fn settle_atlas(&mut self) {
        self.pages.settle();
    }

    /// How many pages the glyph atlas has.
    pub fn atlas_pages(&self) -> usize {
        self.pages.len()
    }

    /// The side of page `page` of the glyph atlas, in pixels: larger
    /// than the others for one that holds a huge glyph.
    pub fn page_side(&self, page: usize) -> u32 {
        self.pages.side(page)
    }

    /// Lets the atlas have pages as large as the GPU's largest texture, for
    /// glyphs that need them.
    pub fn set_max_page_side(&mut self, side: u32) {
        self.pages.max_side = side;
    }

    /// Whether `font` is the built-in one or a loaded one not freed.
    pub fn has_font(&self, font: Font) -> bool {
        self.live.contains(font.0)
    }

    /// Fonts loaded and not freed, not counting the built-in one.
    pub fn loaded_fonts(&self) -> usize {
        self.live.len() - 1
    }

    /// Adds a font from the bytes of a font file.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Decode`](crate::error::ErrorKind::Decode) if they aren't a font
    /// this engine can read.
    pub fn add_font(&mut self, bytes: &[u8]) -> Result<Font, crate::error::Error> {
        self.add_font_at(bytes, 0)
    }

    /// [`add_font`](Self::add_font) for face `index` of a font collection
    /// (`.ttc`); 0 for a single font.
    pub fn add_font_at(&mut self, bytes: &[u8], index: u32) -> Result<Font, crate::error::Error> {
        let font = decode_font_at(bytes, index)?;
        let id = self.ids.make(self.fonts.len(), "font");
        let slot = (id & ponko_base::slots::INDEX_MASK) as usize;
        if slot == self.fonts.len() {
            self.fonts.push(None);
        }
        self.fonts[slot] = Some(font);
        if let Some(chain) = self.fallbacks.get_mut(slot) {
            chain.clear();
        }
        self.live.insert(id);
        self.revision += 1;
        #[cfg(feature = "text-shaping")]
        self.shaper.set_bytes(id, bytes, index);
        Ok(Font(id))
    }

    /// Sets the fonts tried, in order, for characters `font` has no glyph
    /// for. Freed fonts in the chain are skipped.
    pub fn set_fallbacks(&mut self, font: Font, fallbacks: &[Font]) {
        // A freed font's slot may hold a newer font: leave its chain alone.
        if !self.has_font(font) {
            return;
        }
        let i = (font.0 & ponko_base::slots::INDEX_MASK) as usize;
        if self.fallbacks.len() <= i {
            self.fallbacks.resize_with(i + 1, Vec::new);
        }
        self.fallbacks[i].clear();
        self.fallbacks[i].extend(fallbacks.iter().copied().filter(|&f| f != font));
        self.revision += 1;
        #[cfg(feature = "text-shaping")]
        self.shaper.forget_shapes();
    }

    /// `font`'s fallback chain.
    pub fn fallbacks(&self, font: Font) -> &[Font] {
        self.ids
            .slot(font.0)
            .and_then(|i| self.fallbacks.get(i))
            .map_or(&[], Vec::as_slice)
    }

    /// Which strings are shaped.
    pub fn shaping(&self) -> TextShaping {
        self.shaping
    }

    /// Sets which strings are shaped.
    pub fn set_shaping(&mut self, shaping: TextShaping) {
        if self.shaping != shaping {
            self.revision += 1;
        }
        self.shaping = shaping;
    }

    /// Whether `text` goes through the shaper.
    #[cfg(feature = "text-shaping")]
    fn shaped_path(&self, text: &str) -> bool {
        self.shaping == TextShaping::Always || !text.is_ascii() || self.direction == Some(true)
    }

    /// Lays `line`, a piece of a longer paragraph, out from now on in the
    /// paragraph's direction, right to left or not: a second line that
    /// begins with a Latin name still belongs to its Arabic paragraph.
    /// [`any_direction`](Self::any_direction) ends it.
    pub fn set_direction(&mut self, line: &str, rtl: bool) {
        // One that goes that way by itself is shaped once for both.
        self.direction = (Self::is_rtl(line) != rtl).then_some(rtl);
    }

    /// Each line is laid out in its own direction again: that of its first
    /// strong character.
    pub fn any_direction(&mut self) {
        self.direction = None;
    }

    /// Whether characters of `font` may be drawn with another font: it has
    /// a fallback chain (or system fonts are searched).
    fn chained(&self, font: Font) -> bool {
        #[cfg(all(feature = "system-fonts", not(target_arch = "wasm32")))]
        if self.shaper.system.fallback {
            return true;
        }
        !self.fallbacks(font).is_empty()
    }

    /// The font `c` is drawn with when the text's font is `font`: itself if
    /// it has the glyph, else the first font in its chain that does (then
    /// a system font, if those are searched), else itself.
    fn font_for(&mut self, font: Font, c: char) -> Font {
        if self.font(font).lookup_glyph_index(c) != 0 {
            return font;
        }
        let chain = self.fallbacks(font).len();
        for i in 0..chain {
            let f = self.fallbacks(font)[i];
            if self.has_font(f) && self.font(f).lookup_glyph_index(c) != 0 {
                return f;
            }
        }
        #[cfg(all(feature = "system-fonts", not(target_arch = "wasm32")))]
        if let Some(f) = self.system_font_for(font, c) {
            return f;
        }
        font
    }

    /// Drops a loaded font and its glyphs; true if it was live. Text in it
    /// uses the built-in font from now on, which is never freed.
    pub fn free_font(&mut self, font: Font) -> bool {
        if font == Font::DEFAULT || !self.live.remove(font.0) {
            return false;
        }
        let slot = (font.0 & ponko_base::slots::INDEX_MASK) as usize;
        self.fonts[slot] = None;
        if let Some(chain) = self.fallbacks.get_mut(slot) {
            chain.clear();
        }
        self.ids.release(font.0);
        self.revision += 1;
        self.glyphs.retain(|k, _| k.0 != font.0);
        self.edges.retain(|k, _| k.0 != font.0);
        self.pixel_fonts.retain(|k, _| k.0 != font.0);
        self.sdf.glyphs.retain(|k, _| k.0 != font.0);
        #[cfg(feature = "text-shaping")]
        self.shaper.forget_font(font.0);
        true
    }

    /// The font text in `font` is drawn with: itself, or the built-in one
    /// for a freed font or `Font::NONE`.
    fn resolve(&self, font: Font) -> Font {
        if self.has_font(font) { font } else { Font::DEFAULT }
    }

    /// Replaces a loaded font's data (hot reload); its glyphs are drawn again.
    ///
    /// # Errors
    ///
    /// As [`add_font`](Self::add_font); the old font stays then.
    pub fn replace_font(&mut self, font: Font, bytes: &[u8]) -> Result<(), crate::error::Error> {
        let new = decode_font(bytes)?;
        if !self.has_font(font) {
            return Ok(());
        }
        self.fonts[(font.0 & ponko_base::slots::INDEX_MASK) as usize] = Some(new);
        self.revision += 1;
        self.glyphs.retain(|k, _| k.0 != font.0);
        self.edges.retain(|k, _| k.0 != font.0);
        self.pixel_fonts.retain(|k, _| k.0 != font.0);
        self.sdf.glyphs.retain(|k, _| k.0 != font.0);
        #[cfg(feature = "text-shaping")]
        {
            self.shaper.forget_font(font.0);
            self.shaper.set_bytes(font.0, bytes, 0);
        }
        Ok(())
    }

    fn font(&mut self, font: Font) -> &fontdue::Font {
        // Callers pass a live font (`resolve`); anything else reads the built-in one.
        let slot = &mut self.fonts[self.ids.slot(font.0).unwrap_or(0)];
        slot.get_or_insert_with(|| {
            fontdue::Font::from_bytes(epaint_default_fonts::UBUNTU_LIGHT, fontdue::FontSettings::default())
                .expect("the built-in font is valid")
        })
    }

    /// Call once per frame before drawing: forgets every glyph if the atlas
    /// filled up with ones no longer shown (`atlas::Pages::begin_frame`), so
    /// it fills again with what's in use now.
    pub fn begin_frame(&mut self) -> bool {
        if self.sdf.full {
            self.sdf.full_for += 1;
            if self.sdf.full_for > SDF_FULL_FRAMES {
                self.sdf_start_over();
            }
        }
        if !self.pages.begin_frame() {
            return false;
        }
        self.glyphs.clear();
        self.edges.clear();
        #[cfg(feature = "text-shaping")]
        self.shaper.glyphs.clear();
        self.atlas_resets += 1;
        true
    }

    /// Forgets every signed-distance glyph.
    fn sdf_start_over(&mut self) {
        self.sdf.glyphs.clear();
        #[cfg(feature = "text-shaping")]
        self.shaper.sdf_glyphs.clear();
        self.sdf.shelves = atlas::Shelves::new(self.sdf.shelves.side);
        self.sdf.uploads.clear();
        (self.sdf.full, self.sdf.full_for) = (false, 0);
    }

    /// Lays out this frame's signed-distance text with `lay_out`, again if
    /// the atlas fills up: first with only the glyphs this frame shows, then
    /// in an atlas twice as wide, up to `max_side` and [`SDF_MAX_SIDE`]. At
    /// that size the glyphs that don't fit are left out.
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    pub fn fit_sdf(&mut self, max_side: u32, mut lay_out: impl FnMut(&mut Self)) {
        // Full already: at its largest, with letters left out.
        let mut fresh = self.sdf.full;
        lay_out(self);
        while self.sdf.full && self.sdf.full_for == 0 {
            if fresh {
                let side = self.sdf.shelves.side * 2;
                if side > max_side.min(SDF_MAX_SIDE) {
                    self.sdf.full_for = 1;
                    if !std::mem::replace(&mut self.sdf.warned, true) {
                        ponko_base::say!(
                            Warn,
                            "the 3D text on screen has more different letters than its {0} x {0} glyph \
                             atlas holds, so some are not drawn",
                            side / 2
                        );
                    }
                    return;
                }
                self.sdf.shelves.side = side;
            }
            fresh = true;
            self.sdf_start_over();
            lay_out(self);
        }
    }

    /// How many times [`begin_frame`](Self::begin_frame) emptied the glyph
    /// atlas: glyphs drawn before it moves may sit elsewhere in it now.
    pub fn atlas_resets(&self) -> u64 {
        self.atlas_resets
    }

    /// How many times a string was laid out or shaped: measured, drawn, or
    /// a caret, selection, click or line break found in it. For tests that
    /// text kept from an earlier frame is not laid out again.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn layouts(&self) -> u64 {
        self.layouts
    }

    /// Lays out `text` at `px` physical pixels per line. With `rasterize`,
    /// missing glyphs are drawn into the atlas (queued in `uploads`).
    /// Returns the size in physical pixels; the glyphs are in `placed()`.
    pub fn layout(&mut self, text: &str, font: Font, px: f32, rasterize: bool) -> Vec2 {
        self.layout_styled(text, font, px, rasterize, false)
    }

    /// [`layout`](Self::layout), with `slanted` placing glyphs sheared to
    /// the right by [`Text::italic_slant`] from the baseline: an oblique made
    /// from the font's upright glyphs. The advances, and so the size
    /// returned, are the upright text's.
    pub fn layout_styled(&mut self, text: &str, font: Font, px: f32, rasterize: bool, slanted: bool) -> Vec2 {
        self.layouts += 1;
        let font = self.resolve(font);
        let key_px = px.round().max(1.0) as u32 | if slanted { SLANTED } else { 0 };
        #[cfg(feature = "text-shaping")]
        if self.shaped_path(text) {
            return self.layout_shaped(text, font, px, |t, f, id| {
                match t.shaper.glyphs.get(&(f.0, id, key_px)) {
                    Some(g) => Some(*g),
                    None if rasterize => t.rasterize_indexed(f, id, px, key_px),
                    None => None,
                }
            });
        }
        self.layout_with(text, font, px, |t, f, c| match t.glyphs.get(&(f.0, c, key_px)) {
            Some(g) => Some(*g),
            None if rasterize => t.rasterize(f, c, px, key_px),
            None => None,
        })
    }

    /// Lays out `text` with signed-distance glyphs, at [`SDF_PX`] pixels
    /// per line (missing glyphs are made and queued in `sdf.uploads`).
    /// Returns the size in those pixels; the glyphs are in `placed()`,
    /// each line's width in `line_widths()`.
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    pub fn layout_sdf(&mut self, text: &str, font: Font) -> Vec2 {
        self.layouts += 1;
        let font = self.resolve(font);
        #[cfg(feature = "text-shaping")]
        if self.shaped_path(text) {
            return self.layout_shaped(text, font, SDF_PX, |t, f, id| {
                match t.shaper.sdf_glyphs.get(&(f.0, id)) {
                    Some(g) => Some(*g),
                    None => t.make_sdf_indexed(f, id),
                }
            });
        }
        self.layout_with(text, font, SDF_PX, |t, f, c| match t.sdf.glyphs.get(&(f.0, c)) {
            Some(g) => Some(*g),
            None => t.make_sdf(f, c),
        })
    }

    /// The ascent and line height of a line of `font` at `px` pixels, as
    /// [`layout`](Self::layout) places it (rich text lines up the baselines
    /// of runs in several fonts and sizes with it).
    pub fn line_box(&mut self, font: Font, px: f32) -> (f32, f32) {
        let font = self.resolve(font);
        self.line_metrics(font, px)
    }

    /// The line metrics of `font` at `px`: ascent and line height.
    fn line_metrics(&mut self, font: Font, px: f32) -> (f32, f32) {
        let lines = self.font(font).horizontal_line_metrics(px);
        lines.map_or((px * 0.8, px), |m| (m.ascent, m.new_line_size))
    }

    /// The per-character fast path: each character's glyph from the font's
    /// character map, the `kern` table's pairs, no shaping.
    fn layout_with(
        &mut self,
        text: &str,
        font: Font,
        px: f32,
        mut glyph_of: impl FnMut(&mut Self, Font, char) -> Option<Glyph>,
    ) -> Vec2 {
        let mut placed = std::mem::take(&mut self.placed);
        placed.clear();
        self.line_widths.clear();
        let (ascent, line_height) = self.line_metrics(font, px);
        let chained = self.chained(font);
        let (mut x, mut y, mut width) = (0.0f32, 0.0f32, 0.0f32);
        let mut line = 0;
        let mut prev: Option<(char, Font)> = None;
        for c in text.chars() {
            if c == '\n' {
                width = width.max(x);
                self.line_widths.push(x);
                x = 0.0;
                y += line_height;
                line += 1;
                prev = None;
                continue;
            }
            let used = if chained { self.font_for(font, c) } else { font };
            let f = self.font(used);
            if let Some((p, pf)) = prev
                && pf == used
            {
                x += f.horizontal_kern(p, c, px).unwrap_or(0.0);
            }
            let advance = f.metrics(c, px).advance_width;
            if let Some(glyph) = glyph_of(self, used, c) {
                let pos = Vec2::new(
                    (x + glyph.offset[0]).round(),
                    (y + ascent - glyph.offset[1] - glyph.size[1] as f32).round(),
                );
                placed.push(Placed {
                    pos,
                    glyph,
                    line,
                    source: (used, GlyphId::Char(c)),
                });
            }
            x += advance;
            prev = Some((c, used));
        }
        width = width.max(x);
        self.line_widths.push(x);
        self.placed = placed;
        Vec2::new(width, y + line_height)
    }

    /// `text` drawn at `px` pixels per line into a coverage image of its
    /// own (one byte per pixel, 0 to 255, top row first), with the same
    /// line breaks, kerning and font fallbacks as [`layout`](Self::layout)'s
    /// per-character path. Lines start at the left. Returns the width, the
    /// height and the pixels; an empty text is 0 by 0. The atlas isn't
    /// touched.
    pub fn rasterize_text(&mut self, text: &str, font: Font, px: f32) -> (u32, u32, Vec<u8>) {
        let font = self.resolve(font);
        let (ascent, line_height) = self.line_metrics(font, px);
        let chained = self.chained(font);
        // First every glyph and where it goes, then the image they fill.
        let mut glyphs: Vec<(f32, f32, fontdue::Metrics, Vec<u8>)> = Vec::new();
        let (mut x, mut y, mut width) = (0.0f32, 0.0f32, 0.0f32);
        let mut prev: Option<(char, Font)> = None;
        for c in text.chars() {
            if c == '\n' {
                width = width.max(x);
                x = 0.0;
                y += line_height;
                prev = None;
                continue;
            }
            let used = if chained { self.font_for(font, c) } else { font };
            let f = self.font(used);
            if let Some((p, pf)) = prev
                && pf == used
            {
                x += f.horizontal_kern(p, c, px).unwrap_or(0.0);
            }
            let (m, coverage) = f.rasterize(c, px);
            let gx = (x + m.xmin as f32).round();
            let gy = (y + ascent - m.ymin as f32 - m.height as f32).round();
            x += m.advance_width;
            glyphs.push((gx, gy, m, coverage));
            prev = Some((c, used));
        }
        width = width.max(x);
        if text.is_empty() {
            return (0, 0, Vec::new());
        }
        let (w, h) = (width.ceil().max(1.0) as u32, (y + line_height).ceil().max(1.0) as u32);
        let mut out = vec![0u8; (w * h) as usize];
        for (gx, gy, m, coverage) in glyphs {
            for row in 0..m.height {
                for col in 0..m.width {
                    let (ox, oy) = (gx as i64 + col as i64, gy as i64 + row as i64);
                    if ox < 0 || oy < 0 || ox >= i64::from(w) || oy >= i64::from(h) {
                        continue;
                    }
                    let at = (oy as u32 * w + ox as u32) as usize;
                    out[at] = out[at].max(coverage[row * m.width + col]);
                }
            }
        }
        (w, h, out)
    }

    /// Each line's width in the last layout.
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    pub fn line_widths(&self) -> &[f32] {
        &self.line_widths
    }

    pub fn placed(&self) -> &[Placed] {
        &self.placed
    }

    /// The caret's x, in pixels at `px`, before byte `index` of the
    /// one-line `text` (`index == text.len()`: after the last character).
    /// Shaped text puts it on the visual edge of the character there, so
    /// it moves left through right-to-left runs.
    pub fn caret_x(&mut self, text: &str, font: Font, px: f32, index: usize) -> f32 {
        #[cfg(feature = "text-shaping")]
        if self.shaped_path(text) {
            self.layouts += 1;
            let font = self.resolve(font);
            return self.caret_x_shaped(text, font, px, index);
        }
        self.layout(&text[..index], font, px, false).x
    }

    /// The pixel spans, left to right, that show bytes `lo..hi` of the
    /// one-line `text` selected: one span, or several where a selection
    /// crosses a change of direction.
    pub fn selection(&mut self, text: &str, font: Font, px: f32, lo: usize, hi: usize, out: &mut Vec<[f32; 2]>) {
        out.clear();
        #[cfg(feature = "text-shaping")]
        if self.shaped_path(text) {
            self.layouts += 1;
            let font = self.resolve(font);
            return self.selection_shaped(text, font, px, lo..hi, out);
        }
        let a = self.layout(&text[..lo], font, px, false).x;
        let b = self.layout(&text[..hi], font, px, false).x;
        out.push([a, b]);
    }

    /// The byte index of the character boundary of the one-line `text`
    /// nearest to `x` pixels from its left edge (a click in a text field).
    pub fn hit(&mut self, text: &str, font: Font, px: f32, x: f32) -> usize {
        #[cfg(feature = "text-shaping")]
        if self.shaped_path(text) {
            self.layouts += 1;
            let font = self.resolve(font);
            return self.hit_shaped(text, font, px, x);
        }
        let mut prev = 0.0;
        for (i, letter) in text.grapheme_indices(true) {
            let next = i + letter.len();
            let width = self.layout(&text[..next], font, px, false).x;
            if x < (prev + width) * 0.5 {
                return i;
            }
            prev = width;
        }
        text.len()
    }

    /// Where shaped text wraps: the end of `line`'s first line in `room`
    /// (its width in pixels; the range of widths that end it there
    /// narrowed), or `None` for text that takes the fast path (it wraps at
    /// spaces).
    #[cfg_attr(not(feature = "text-shaping"), allow(unused_variables))]
    pub fn wrap_end_shaped_or_none(&mut self, line: &str, font: Font, px: f32, room: &mut WrapRoom) -> Option<usize> {
        #[cfg(feature = "text-shaping")]
        if self.shaped_path(line) {
            self.layouts += 1;
            let font = self.resolve(font);
            return Some(self.wrap_end_shaped(line, font, px, room));
        }
        None
    }

    /// The widest piece of `text` that can't be wrapped, in pixels: the
    /// widest word, or for shaped text the widest piece between Unicode
    /// line-break opportunities (each character of Japanese text).
    pub fn min_content_width(&mut self, text: &str, font: Font, px: f32) -> f32 {
        #[cfg(feature = "text-shaping")]
        if self.shaped_path(text) {
            self.layouts += 1;
            let font = self.resolve(font);
            return self.min_content_shaped(text, font, px);
        }
        text.split_whitespace()
            .map(|word| self.layout(word, font, px, false).x)
            .fold(0.0, f32::max)
    }

    /// Whether `line` reads right to left (its first strong character is
    /// right to left). Always false without `text-shaping`.
    #[cfg_attr(not(feature = "text-shaping"), allow(unused_variables))]
    pub fn is_rtl(line: &str) -> bool {
        #[cfg(feature = "text-shaping")]
        return shape::is_rtl(line);
        #[cfg(not(feature = "text-shaping"))]
        false
    }

    /// Loads the system font of `family` (feature `system-fonts`, desktop).
    ///
    /// # Errors
    ///
    /// [`NotFound`](crate::error::ErrorKind::NotFound) if the system has no
    /// such family; [`Unsupported`](crate::error::ErrorKind::Unsupported)
    /// without the feature and on the web.
    pub fn system_font(&mut self, family: &str) -> Result<Font, crate::error::Error> {
        #[cfg(all(feature = "system-fonts", not(target_arch = "wasm32")))]
        return self.load_system_font(family);
        #[cfg(not(all(feature = "system-fonts", not(target_arch = "wasm32"))))]
        Err(crate::error::Error::new(
            crate::error::ErrorKind::Unsupported,
            if cfg!(target_arch = "wasm32") {
                "system fonts can't be read on the web: load the font from the game's assets".to_owned()
            } else {
                "system fonts need the `system-fonts` cargo feature".to_owned()
            },
        )
        .with_path(family))
    }

    /// Turns the search of system fonts for characters no loaded font has
    /// on or off; true if it can search (feature `system-fonts`, desktop).
    #[cfg_attr(
        not(all(feature = "system-fonts", not(target_arch = "wasm32"))),
        allow(unused_variables, clippy::unused_self)
    )]
    pub fn system_fallback(&mut self, on: bool) -> bool {
        #[cfg(all(feature = "system-fonts", not(target_arch = "wasm32")))]
        {
            self.set_system_fallback(on);
            true
        }
        #[cfg(not(all(feature = "system-fonts", not(target_arch = "wasm32"))))]
        false
    }

    fn rasterize(&mut self, font: Font, c: char, px: f32, key_px: u32) -> Option<Glyph> {
        if self.pages.is_full() {
            return None;
        }
        let (m, coverage) = if key_px & SLANTED == 0 {
            self.font(font).rasterize(c, px)
        } else {
            let (m, coverage) = self.font(font).rasterize(c, px * SLANT_SAMPLES as f32);
            slant(&m, &coverage, self.italic_slant)
        };
        let glyph = self.pack(&m, &coverage)?;
        self.glyphs.insert((font.0, c, key_px), glyph);
        Some(glyph)
    }

    /// Packs a rasterized glyph into the atlas and queues its upload;
    /// `None` if the atlas is full. A glyph larger than the GPU's largest
    /// texture is kept, with no pixels.
    fn pack(&mut self, m: &fontdue::Metrics, coverage: &[u8]) -> Option<Glyph> {
        let size = [m.width as u32, m.height as u32];
        let offset = [m.xmin as f32, m.ymin as f32];
        let (page, at) = if size[0] == 0 || size[1] == 0 || !self.pages.can_hold(size) {
            (0, None)
        } else {
            let (page, at) = self.pages.place(size)?;
            // White pixels, coverage as alpha: the sprite's color tints it.
            let rgba = coverage.iter().flat_map(|&a| [255, 255, 255, a]).collect();
            self.uploads.push((page, at, size, rgba));
            (page as u16, Some(at))
        };
        Some(Glyph { at, page, size, offset })
    }
}

/// A glyph rasterized [`SLANT_SAMPLES`] times larger than it is drawn, as
/// the slanted glyph at the drawn size: each row moved right by
/// `lean` times its height above the baseline (left below it), then
/// averaged down. The metrics returned are the slanted bitmap's.
fn slant(m: &fontdue::Metrics, coverage: &[u8], lean: f32) -> (fontdue::Metrics, Vec<u8>) {
    let s = SLANT_SAMPLES as i32;
    let (w, h) = (m.width as i32, m.height as i32);
    let advance = m.advance_width / s as f32;
    if w == 0 || h == 0 {
        let empty = fontdue::Metrics {
            xmin: 0,
            ymin: 0,
            width: 0,
            height: 0,
            advance_width: advance,
            ..*m
        };
        return (empty, Vec::new());
    }
    // In the large raster's pixels, y up from the baseline.
    let (bottom, top) = (m.ymin, m.ymin + h);
    let shift = |row_top: i32| lean * (row_top as f32 - 0.5);
    let left = m.xmin as f32 + shift(bottom + 1);
    // A pixel moved by a fraction is split over two.
    let right = (m.xmin + w) as f32 + shift(top) + 1.0;
    let xmin = (left / s as f32).floor() as i32;
    let xmax = (right / s as f32).ceil() as i32;
    let ymin = bottom.div_euclid(s);
    let ymax = -(-top).div_euclid(s);
    let (out_w, out_h) = ((xmax - xmin) as usize, (ymax - ymin) as usize);
    let mut sums = vec![0.0f32; out_w * out_h];
    for row in 0..h {
        let row_top = top - row;
        let out_row = ((ymax * s - row_top) / s) as usize;
        let x = (m.xmin - xmin * s) as f32 + shift(row_top);
        let (whole, part) = (x.floor() as i32, x.fract());
        let line = &coverage[(row * w) as usize..((row + 1) * w) as usize];
        for (col, &a) in line.iter().enumerate() {
            if a != 0 {
                let at = whole + col as i32;
                let a = f32::from(a);
                sums[out_row * out_w + (at / s) as usize] += a * (1.0 - part);
                sums[out_row * out_w + ((at + 1) / s) as usize] += a * part;
            }
        }
    }
    let samples = (s * s) as f32;
    let slanted = sums
        .iter()
        .map(|sum| (sum / samples).round().min(255.0) as u8)
        .collect();
    let metrics = fontdue::Metrics {
        xmin,
        ymin,
        width: out_w,
        height: out_h,
        advance_width: advance,
        ..*m
    };
    (metrics, slanted)
}

impl Text {
    /// Makes `c`'s signed-distance glyph and packs it into the SDF atlas.
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    fn make_sdf(&mut self, font: Font, c: char) -> Option<Glyph> {
        if self.sdf.full {
            return None;
        }
        let (m, coverage) = self.font(font).rasterize(c, SDF_PX);
        let glyph = self.pack_sdf(&m, &coverage)?;
        self.sdf.glyphs.insert((font.0, c), glyph);
        Some(glyph)
    }

    /// Turns a glyph rasterized at [`SDF_PX`] into a distance field, packs
    /// it into the SDF atlas and queues its upload; `None` if it is full.
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    fn pack_sdf(&mut self, m: &fontdue::Metrics, coverage: &[u8]) -> Option<Glyph> {
        let spread = SDF_SPREAD;
        let (w, h) = (m.width as u32, m.height as u32);
        let size = if w == 0 || h == 0 {
            [0, 0]
        } else {
            [w + 2 * spread, h + 2 * spread]
        };
        let offset = [m.xmin as f32 - spread as f32, m.ymin as f32 - spread as f32];
        let at = if size[0] == 0 {
            None
        } else {
            let atlas = &mut self.sdf;
            let Some(at) = atlas.shelves.place(size) else {
                atlas.full = true;
                return None;
            };
            let distance = signed_distance(coverage, w, h, spread);
            let rgba = distance.iter().flat_map(|&a| [255, 255, 255, a]).collect();
            atlas.uploads.push((at, size, rgba));
            Some(at)
        };
        Some(Glyph {
            at,
            page: 0,
            size,
            offset,
        })
    }
}

/// A glyph's coverage (`w` x `h`) as a signed distance field `spread`
/// pixels larger on each side: 128 on the edge, up to 255 `spread` pixels
/// inside, down to 0 as far outside.
#[cfg_attr(not(feature = "3d"), allow(dead_code))]
fn signed_distance(coverage: &[u8], w: u32, h: u32, spread: u32) -> Vec<u8> {
    let (w, h, s) = (w as i32, h as i32, spread as i32);
    let at = |x: i32, y: i32| -> f32 {
        if x < 0 || y < 0 || x >= w || y >= h {
            0.0
        } else {
            f32::from(coverage[(y * w + x) as usize]) / 255.0
        }
    };
    let (out_w, out_h) = (w + 2 * s, h + 2 * s);
    let mut out = Vec::with_capacity((out_w * out_h) as usize);
    for oy in 0..out_h {
        for ox in 0..out_w {
            let (x, y) = (ox - s, oy - s);
            let a = at(x, y);
            let signed = if a > 0.0 && a < 1.0 {
                // On the edge: coverage says how far across it.
                a - 0.5
            } else {
                // The nearest pixel the edge runs through or past; it
                // crosses one half of coverage `b - 0.5` beyond that
                // pixel's center (for inside pixels; mirrored outside).
                let inside = a >= 1.0;
                let mut best = s as f32;
                for dy in -s..=s {
                    for dx in -s..=s {
                        let b = at(x + dx, y + dy);
                        let across = if inside { b - 0.5 } else { 0.5 - b };
                        if (inside && b >= 1.0) || (!inside && b <= 0.0) {
                            continue;
                        }
                        let d = ((dx * dx + dy * dy) as f32).sqrt() + across;
                        best = best.min(d);
                    }
                }
                if inside { best } else { -best }
            };
            let v = 0.5 + signed / (2.0 * s as f32);
            out.push((v.clamp(0.0, 1.0) * 255.0).round() as u8);
        }
    }
    out
}

/// The width text is wrapped at, and the range of widths that wrap it
/// the same way. Every decision of where a line ends compares something
/// measured with the width ([`exceeds`](Self::exceeds)); each comparison
/// narrows the range to the widths on the same side of what it measured,
/// so any width in the range takes every decision the same way and gives
/// the same lines ([`holds`](Self::holds)).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct WrapRoom {
    pub width: f32,
    /// The narrowest width that wraps the same way.
    pub lo: f32,
    /// The first width past it that wraps differently, or infinity.
    pub hi: f32,
}

impl WrapRoom {
    /// `width`, before any decision: every width wraps the same way.
    pub(crate) fn new(width: f32) -> Self {
        Self {
            width,
            lo: f32::NEG_INFINITY,
            hi: f32::INFINITY,
        }
    }

    /// Whether `measured` is wider than the room; the range keeps the
    /// widths that answer the same.
    pub(crate) fn exceeds(&mut self, measured: f32) -> bool {
        if measured > self.width {
            self.hi = self.hi.min(measured);
            true
        } else {
            self.lo = self.lo.max(measured);
            false
        }
    }

    /// Whether text wrapped at `width` takes every decision made so far
    /// the same way.
    pub(crate) fn holds(&self, width: f32) -> bool {
        self.lo <= width && width < self.hi
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A copy of the built-in font with its full name (the first name ID 4
    /// record in a Unicode encoding, the one fontdue decodes) changed by
    /// `edit`, which gets the font, the record's offset and the string's.
    fn with_full_name(edit: impl Fn(&mut Vec<u8>, usize, usize)) -> Vec<u8> {
        let mut font = epaint_default_fonts::UBUNTU_LIGHT.to_vec();
        let u16_at = |f: &[u8], at: usize| usize::from(u16::from_be_bytes([f[at], f[at + 1]]));
        let u32_at = |f: &[u8], at: usize| u32::from_be_bytes([f[at], f[at + 1], f[at + 2], f[at + 3]]) as usize;
        let tables = u16_at(&font, 4);
        let name = (0..tables)
            .map(|i| 12 + 16 * i)
            .find(|&at| &font[at..at + 4] == b"name")
            .map(|at| u32_at(&font, at + 8))
            .expect("the built-in font has a name table");
        let (count, strings) = (u16_at(&font, name + 2), name + u16_at(&font, name + 4));
        let record = (0..count)
            .map(|i| name + 6 + 12 * i)
            .find(|&at| {
                let (platform, encoding, id) = (u16_at(&font, at), u16_at(&font, at + 2), u16_at(&font, at + 6));
                id == 4 && (platform == 0 || (platform == 3 && encoding <= 1))
            })
            .expect("the built-in font has a Unicode full name");
        let string = strings + u16_at(&font, record + 10);
        edit(&mut font, record, string);
        font
    }

    #[test]
    fn a_font_whose_full_name_has_an_odd_length_is_a_decode_error() {
        let font = with_full_name(|f, record, _| {
            let len = u16::from_be_bytes([f[record + 8], f[record + 9]]);
            f[record + 8..record + 10].copy_from_slice(&(len - 1).to_be_bytes());
        });
        let e = Text::new().add_font(&font).unwrap_err();
        assert_eq!(e.kind(), crate::error::ErrorKind::Decode);
        assert!(e.message().contains("full name isn't UTF-16"), "{e}");
    }

    #[test]
    fn a_font_whose_full_name_has_a_lone_surrogate_is_a_decode_error() {
        for unit in [[0xDC, 0x00], [0xDF, 0xFF], [0xD8, 0x00]] {
            let font = with_full_name(|f, _, string| f[string..string + 2].copy_from_slice(&unit));
            let mut text = Text::new();
            assert!(text.add_font(&font).is_err(), "{unit:x?} first");
            assert!(text.add_font_at(&font, 0).is_err(), "{unit:x?} first, by index");
        }
        // The same edit with a real character loads: only the name changed.
        let font = with_full_name(|f, _, string| f[string..string + 2].copy_from_slice(&[0x00, 0x41]));
        assert!(Text::new().add_font(&font).is_ok());
    }

    /// A font loaded and freed again and again keeps one slot, every load
    /// is a new handle, a freed font stays dead, and a font in a reused
    /// slot starts without the freed one's fallbacks.
    #[test]
    fn fonts_loaded_and_freed_reuse_their_slot_and_stay_dead() {
        let mut t = Text::new();
        let bytes = epaint_default_fonts::UBUNTU_LIGHT;
        let first = t.add_font(bytes).unwrap();
        t.set_fallbacks(first, &[Font::DEFAULT]);
        let mut seen = std::collections::HashSet::from([first]);
        let mut last = first;
        for _ in 0..300 {
            assert!(t.free_font(last));
            assert!(!t.free_font(last), "freed once");
            let font = t.add_font(bytes).unwrap();
            assert!(seen.insert(font), "{font:?} given out twice");
            assert!(t.has_font(font) && !t.has_font(last));
            last = font;
        }
        assert_eq!(t.fonts.len(), 2, "the built-in font's slot and one more");
        assert_eq!(t.loaded_fonts(), 1);
        assert!(t.fallbacks(last).is_empty(), "no fallbacks inherited");
        t.set_fallbacks(first, &[Font::DEFAULT]);
        assert!(t.fallbacks(last).is_empty(), "a stale font can't set them");
        assert!(t.layout("Hi", last, 20.0, false).x > 0.0);
    }

    #[test]
    fn text_rasterizes_into_an_image_of_its_own() {
        let mut t = Text::new();
        let (w, h, pixels) = t.rasterize_text("Hi", Font::DEFAULT, 32.0);
        let size = t.layout("Hi", Font::DEFAULT, 32.0, false);
        assert_eq!(
            (w, h),
            (size.x.ceil() as u32, size.y.ceil() as u32),
            "the layout's size"
        );
        assert_eq!(pixels.len(), (w * h) as usize);
        assert!(pixels.contains(&255), "solid strokes");
        assert!(
            pixels.iter().filter(|&&p| p == 0).count() > pixels.len() / 3,
            "and gaps"
        );
        let (_, two, _) = t.rasterize_text("Hi\nHi", Font::DEFAULT, 32.0);
        assert!(two > h, "a second line");
        assert_eq!(t.rasterize_text("", Font::DEFAULT, 32.0), (0, 0, Vec::new()));
        assert!(t.uploads.is_empty(), "the atlas isn't touched");
    }

    #[test]
    fn layout_measures_lines_and_kerning() {
        let mut t = Text::new();
        let one = t.layout("Hello", Font::DEFAULT, 20.0, false);
        let two = t.layout("Hello\nHello", Font::DEFAULT, 20.0, false);
        assert!(one.x > 30.0 && one.x < 70.0, "{one}");
        assert_eq!(two.x, one.x);
        assert!((two.y - 2.0 * one.y).abs() < 0.01, "{one} {two}");
        assert_eq!(t.layout("", Font::DEFAULT, 20.0, false).x, 0.0);
    }

    #[test]
    fn glyphs_are_rasterized_once_and_packed_apart() {
        let mut t = Text::new();
        t.layout("abca", Font::DEFAULT, 32.0, true);
        assert_eq!(t.uploads.len(), 3, "a, b, c once each");
        assert_eq!(t.placed().len(), 4);
        let spots: Vec<_> = t.uploads.iter().map(|(_, at, size, _)| (*at, *size)).collect();
        for (i, (a, sa)) in spots.iter().enumerate() {
            for (b, sb) in &spots[i + 1..] {
                let apart =
                    a[0] + sa[0] <= b[0] || b[0] + sb[0] <= a[0] || a[1] + sa[1] <= b[1] || b[1] + sb[1] <= a[1];
                assert!(apart, "glyphs overlap in the atlas");
            }
        }
        t.uploads.clear();
        t.layout("cab", Font::DEFAULT, 32.0, true);
        assert!(t.uploads.is_empty(), "cached");
    }

    /// 600 letters and digits with a picture each: shaped text shares one for
    /// all characters a font doesn't have.
    fn six_hundred() -> String {
        let mut t = Text::new();
        let font = t.font(Font::DEFAULT);
        let mut pictures = std::collections::HashSet::new();
        let text: String = ('0'..)
            .filter(|c| c.is_alphanumeric())
            .filter(|&c| {
                let glyph = font.lookup_glyph_index(c);
                glyph != 0 && pictures.insert(glyph)
            })
            .take(600)
            .collect();
        assert_eq!(text.chars().count(), 600, "the default font has this many");
        text
    }

    #[test]
    fn a_screen_of_600_large_glyphs_has_all_of_them_and_draws_them_once() {
        let mut t = Text::new();
        let text = six_hundred();
        for frame in 0..6 {
            t.begin_frame();
            t.layout(&text, Font::DEFAULT, 64.0, true);
            assert!(t.placed().len() == 600 && t.placed().iter().all(|p| p.glyph.at.is_some()));
            let made = std::mem::take(&mut t.uploads).len();
            assert_eq!(made, if frame == 0 { 600 } else { 0 }, "frame {frame}");
        }
        // Opened on a long-lived atlas, it is drawn once more to drop what
        // is no longer shown, then never again.
        t.pages.settle();
        t.layout(&text, Font::DEFAULT, 63.0, true);
        t.uploads.clear();
        assert!(t.begin_frame());
        assert_eq!((t.atlas_resets(), t.glyphs.len()), (1, 0));
        t.layout(&text, Font::DEFAULT, 63.0, true);
        assert_eq!(std::mem::take(&mut t.uploads).len(), 600);
        for _ in 0..200 {
            assert!(!t.begin_frame());
            t.layout(&text, Font::DEFAULT, 63.0, true);
        }
        assert!(t.uploads.is_empty());
    }

    #[test]
    fn the_distance_atlas_grows_to_a_frames_glyphs_and_makes_them_once() {
        let mut t = Text::new();
        let text = six_hundred();
        let mut complete = false;
        let mut frame = |t: &mut Text, max| {
            t.begin_frame();
            t.fit_sdf(max, |t| {
                t.layout_sdf(&text, Font::DEFAULT);
                complete = t.placed().len() == 600;
            });
            (complete, std::mem::take(&mut t.sdf.uploads).len())
        };
        assert_eq!(frame(&mut t, 8192), (true, 600));
        assert!(t.sdf.side() > Text::ATLAS_SIZE);
        assert_eq!(frame(&mut t, 8192), (true, 0), "a steady screen makes nothing");
        // A GPU with smaller textures leaves letters out, and doesn't make
        // the others again each frame.
        let mut t = Text::new();
        assert!(!frame(&mut t, 1024).0);
        assert_eq!(frame(&mut t, 1024), (false, 0));
    }

    #[test]
    fn distance_fields_are_half_on_the_edge_and_rise_inside() {
        // A 4 x 4 square, fully covered, with a spread of 3.
        let field = signed_distance(&[255; 16], 4, 4, 3);
        let side = 10;
        let at = |x: usize, y: usize| field[y * side + x];
        // Center of the square: 2 px from the edge, inside.
        assert!(at(5, 5) > 128 + 20, "{}", at(5, 5));
        // Just inside and just outside the left edge (x = 3 is the first
        // covered column) are on either side of one half.
        assert!(at(3, 5) > 128 && at(2, 5) < 128, "{} {}", at(3, 5), at(2, 5));
        // Far outside: as low as the spread allows.
        assert_eq!(at(0, 0), 0);
        // Symmetric.
        assert_eq!(at(3, 5), at(6, 5));
    }

    #[test]
    fn sdf_glyphs_are_made_once_padded_by_the_spread() {
        let mut t = Text::new();
        let size = t.layout_sdf("Hi\nthere", Font::DEFAULT);
        assert_eq!(t.line_widths().len(), 2);
        assert!(size.y > SDF_PX * 1.5, "{size}");
        assert_eq!(t.placed().iter().filter(|p| p.line == 1).count(), 5);
        let made = t.sdf.uploads.len();
        assert_eq!(made, 6, "H, i, t, h, e, r (e twice)");
        let ([w, h], bitmap) = (t.sdf.uploads[0].1, t.font(Font::DEFAULT).rasterize('H', SDF_PX).0);
        assert_eq!(
            [w, h],
            [
                bitmap.width as u32 + 2 * SDF_SPREAD,
                bitmap.height as u32 + 2 * SDF_SPREAD
            ]
        );
        t.layout_sdf("there", Font::DEFAULT);
        assert_eq!(t.sdf.uploads.len(), made, "cached");
    }

    #[test]
    fn spaces_take_room_but_no_atlas_space() {
        let mut t = Text::new();
        let w = t.layout("a a", Font::DEFAULT, 20.0, true).x;
        assert!(w > t.layout("aa", Font::DEFAULT, 20.0, true).x);
        assert!(t.uploads.iter().all(|(_, _, size, _)| size[0] > 0));
    }

    /// A bar 2 pixels wide from 12 pixels above the baseline to 4 below,
    /// rasterized `SLANT_SAMPLES` times larger, as fontdue gives a glyph.
    fn bar() -> (fontdue::Metrics, Vec<u8>) {
        let s = SLANT_SAMPLES as usize;
        let m = fontdue::Metrics {
            xmin: SLANT_SAMPLES as i32,
            ymin: -4 * SLANT_SAMPLES as i32,
            width: 2 * s,
            height: 16 * s,
            ..Default::default()
        };
        (m, vec![255; m.width * m.height])
    }

    /// The center of the ink in row `row` (from the top) of a bitmap, from
    /// the pen position.
    fn row_center(m: &fontdue::Metrics, coverage: &[u8], row: usize) -> f32 {
        let line = &coverage[row * m.width..(row + 1) * m.width];
        let ink: f32 = line.iter().map(|&a| f32::from(a)).sum();
        let moment: f32 = line
            .iter()
            .enumerate()
            .map(|(x, &a)| (x as f32 + 0.5) * f32::from(a))
            .sum();
        m.xmin as f32 + moment / ink
    }

    #[test]
    fn a_slanted_glyph_leans_right_above_the_baseline_and_left_below_it() {
        let (m, coverage) = bar();
        let (slanted, pixels) = slant(&m, &coverage, ITALIC_SLANT);
        assert_eq!((slanted.ymin, slanted.height), (-4, 16), "as tall as the upright glyph");
        // The upright bar's center is 2 pixels right of the pen; each row
        // moves by the slant times its center's height above the baseline.
        for row in 0..16 {
            let above = 12.0 - (row as f32 + 0.5);
            let center = row_center(&slanted, &pixels, row);
            assert!(
                (center - (2.0 + ITALIC_SLANT * above)).abs() < 0.02,
                "row {row}: {center}"
            );
        }
        assert!(row_center(&slanted, &pixels, 0) - row_center(&slanted, &pixels, 15) > 3.0);
        // No ink is lost: every row is still 2 pixels of it, inside the
        // bitmap with nothing cut off at its sides.
        for row in 0..16 {
            let ink: u32 = (0..slanted.width)
                .map(|x| u32::from(pixels[row * slanted.width + x]))
                .sum();
            assert!(ink.abs_diff(2 * 255) <= 2, "row {row}: {ink}");
        }
        let empty = fontdue::Metrics::default();
        assert_eq!(
            slant(&empty, &[], ITALIC_SLANT).1,
            Vec::<u8>::new(),
            "a space stays empty"
        );
    }

    #[test]
    fn slanted_text_keeps_its_advances_and_its_own_glyphs() {
        let mut t = Text::new();
        let upright = t.layout("Hill", Font::DEFAULT, 20.0, true);
        let glyphs = t.glyphs.len();
        let boxes: Vec<(Vec2, [u32; 2])> = t.placed().iter().map(|p| (p.pos, p.glyph.size)).collect();
        assert_eq!(t.layout_styled("Hill", Font::DEFAULT, 20.0, true, true), upright);
        assert_eq!(
            t.glyphs.len(),
            glyphs * 2,
            "each letter has a slanted glyph beside its upright one"
        );
        for (p, (pos, size)) in t.placed().iter().zip(&boxes) {
            // A tall letter's slanted bitmap is wider and as tall, and
            // sits where the upright one does.
            assert!(
                p.glyph.size[0] > size[0] && p.glyph.size[1] == size[1],
                "{:?}",
                p.glyph.size
            );
            assert!((p.pos.x - pos.x).abs() <= 1.0 && p.pos.y == pos.y);
        }
        // Laid out again, nothing new is rasterized, and the upright
        // glyphs are still the upright ones.
        t.uploads.clear();
        t.layout_styled("Hill", Font::DEFAULT, 20.0, true, true);
        t.layout("Hill", Font::DEFAULT, 20.0, true);
        assert!(t.uploads.is_empty());
        assert_eq!(t.placed()[0].glyph.size, boxes[0].1);
    }

    #[test]
    fn a_new_slant_redraws_the_slanted_glyphs_and_keeps_the_upright_ones() {
        let mut t = Text::new();
        assert!((t.italic_slant() - ITALIC_SLANT).abs() < 1e-4, "12 degrees to start");
        t.layout("l", Font::DEFAULT, 40.0, true);
        t.layout_styled("l", Font::DEFAULT, 40.0, true, true);
        let gentle = t.placed()[0].glyph.size[0];
        let revision = t.revision();
        // The same angle again changes nothing.
        t.set_italic_slant_degrees(12.0);
        assert_eq!((t.glyphs.len(), t.revision()), (2, revision));
        t.set_italic_slant_degrees(30.0);
        assert!((t.italic_slant() - 30f32.to_radians().tan()).abs() < 1e-6);
        assert_eq!(t.glyphs.len(), 1, "only the upright glyph is kept");
        assert_eq!(t.revision(), revision + 1, "text measures again");
        t.layout_styled("l", Font::DEFAULT, 40.0, true, true);
        assert!(t.placed()[0].glyph.size[0] > gentle, "a steeper glyph is wider");
        // Out of range is brought back in; not a number is upright.
        t.set_italic_slant_degrees(80.0);
        assert!((t.italic_slant() - 1.0).abs() < 1e-5);
        t.set_italic_slant_degrees(f32::NAN);
        assert_eq!(t.italic_slant(), 0.0);
        t.set_italic_slant_degrees(-5.0);
        assert_eq!(t.italic_slant(), 0.0);
    }

    /// Text that is shaped (here for its accent) gets slanted glyphs too.
    #[cfg(feature = "text-shaping")]
    #[test]
    fn shaped_text_is_slanted_like_text_on_the_fast_path() {
        let mut t = Text::new();
        let upright = t.layout("H\u{e9}l", Font::DEFAULT, 20.0, true);
        let boxes: Vec<[u32; 2]> = t.placed().iter().map(|p| p.glyph.size).collect();
        assert_eq!(t.layout_styled("H\u{e9}l", Font::DEFAULT, 20.0, true, true), upright);
        assert_eq!(t.placed().len(), boxes.len());
        for (p, size) in t.placed().iter().zip(&boxes) {
            assert!(
                p.glyph.size[0] > size[0] && p.glyph.size[1] == size[1],
                "{:?} against {size:?}",
                p.glyph.size
            );
        }
    }
}
