//! Colors for sprites, shapes, text, and materials.

/// An RGBA color. Components are 0.0 to 1.0, in sRGB (the values you'd pick
/// in a paint program or see in CSS).
///
/// ```
/// # use ponko_base as ponko;
/// # use ponko::prelude::*;
/// let sky = Color::rgb(0.4, 0.7, 1.0);
/// let ghost = Color::WHITE.with_alpha(0.5);
/// let orange = Color::hex(0xFF8800);
/// assert_eq!(sky.a, 1.0);
/// assert_eq!(ghost.a, 0.5);
/// assert_eq!(orange.r, 1.0);
/// ```
///
/// In a data file a color is written either way:
///
/// ```
/// # use ponko_base as ponko;
/// # use ponko::prelude::*;
/// #[derive(serde::Deserialize)]
/// struct Truck { paint: Color, lights: Color }
///
/// let truck: Truck = serde_json::from_str(
///     r##"{ "paint": "#8a5a2b", "lights": { "r": 1.0, "g": 0.9, "b": 0.6, "a": 1.0 } }"##,
/// )?;
/// assert_eq!(truck.paint, Color::hex(0x8A5A2B));
/// # assert_eq!(truck.lights.g, 0.9);
/// # Ok::<(), serde_json::Error>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
#[repr(C)] // shared with C/C++ (`PonkoColor`)
pub struct Color {
    /// Red, 0 to 1.
    pub r: f32,
    /// Green, 0 to 1.
    pub g: f32,
    /// Blue, 0 to 1.
    pub b: f32,
    /// Opacity: 0 transparent, 1 opaque.
    pub a: f32,
}

impl Color {
    /// White.
    pub const WHITE: Color = Color::rgb(1.0, 1.0, 1.0);
    /// Black.
    pub const BLACK: Color = Color::rgb(0.0, 0.0, 0.0);
    /// Middle gray.
    pub const GRAY: Color = Color::rgb(0.5, 0.5, 0.5);
    /// Red.
    pub const RED: Color = Color::rgb(1.0, 0.0, 0.0);
    /// Green.
    pub const GREEN: Color = Color::rgb(0.0, 1.0, 0.0);
    /// Blue.
    pub const BLUE: Color = Color::rgb(0.0, 0.0, 1.0);
    /// Yellow.
    pub const YELLOW: Color = Color::rgb(1.0, 1.0, 0.0);
    /// Fully transparent (draws nothing).
    pub const TRANSPARENT: Color = Color::rgba(0.0, 0.0, 0.0, 0.0);
    /// A soft dark blue-gray, the default clear color.
    pub const PONKO_DARK: Color = Color::rgb(0.11, 0.12, 0.15);

    /// An opaque color from red, green and blue sRGB values in 0.0 to 1.0.
    /// The channels are stored as given.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let teal = Color::rgb(0.0, 0.5, 0.5);
    /// assert_eq!((teal.g, teal.b, teal.a), (0.5, 0.5, 1.0));
    /// ```
    #[must_use]
    pub const fn rgb(r: f32, g: f32, b: f32) -> Color {
        Color { r, g, b, a: 1.0 }
    }

    /// A color with transparency (`a`: 0.0 invisible, 1.0 opaque).
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let shadow = Color::rgba(0.0, 0.0, 0.0, 0.3);
    /// assert_eq!(shadow.a, 0.3);
    /// assert_eq!(shadow, Color::BLACK.with_alpha(0.3));
    /// ```
    #[must_use]
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Color {
        Color { r, g, b, a }
    }

    /// An opaque color from a `0xRRGGBB` hex number. Each eight-bit sRGB
    /// channel is divided by 255.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let crab_orange = Color::hex(0xE8743B);
    /// assert_eq!(crab_orange.r, 232.0 / 255.0);
    /// assert_eq!(crab_orange.a, 1.0);
    /// ```
    #[must_use]
    pub const fn hex(rgb: u32) -> Color {
        Color::rgb(
            ((rgb >> 16) & 0xFF) as f32 / 255.0,
            ((rgb >> 8) & 0xFF) as f32 / 255.0,
            (rgb & 0xFF) as f32 / 255.0,
        )
    }

    /// A color from a `0xRRGGBBAA` hex number: like [`hex`](Self::hex), with
    /// the alpha in the last byte (`0x00` transparent, `0xFF` opaque).
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let half_orange = Color::hex_rgba(0xFF880080);
    /// assert_eq!(half_orange, Color::hex(0xFF8800).with_alpha(128.0 / 255.0));
    /// ```
    #[must_use]
    pub const fn hex_rgba(rgba: u32) -> Color {
        Color::rgba(
            ((rgba >> 24) & 0xFF) as f32 / 255.0,
            ((rgba >> 16) & 0xFF) as f32 / 255.0,
            ((rgba >> 8) & 0xFF) as f32 / 255.0,
            (rgba & 0xFF) as f32 / 255.0,
        )
    }

    /// The same color with a different alpha. The red, green and blue
    /// channels are kept as they are, not premultiplied.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let faded = Color::RED.with_alpha(0.25);
    /// assert_eq!((faded.r, faded.a), (Color::RED.r, 0.25));
    /// ```
    #[must_use]
    pub const fn with_alpha(self, a: f32) -> Color {
        Color { a, ..self }
    }

    /// Mixes `self` toward `other`: `t` of 0 gives `self`, 1 gives `other`,
    /// 0.5 the middle, in all four channels (alpha too).
    ///
    /// The mix is done on the sRGB values the type holds (what a paint
    /// program shows), not in linear light, so a mix of black and white at
    /// 0.5 is the middle gray `Color::GRAY`. `t` is clamped to 0 to 1: a
    /// value outside it gives the nearer end, never a color beyond the ends.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// // A health bar going from green to red as health falls.
    /// let health = 0.25;
    /// let bar = Color::RED.lerp(Color::GREEN, health);
    /// assert_eq!(bar, Color::rgb(0.75, 0.25, 0.0));
    /// assert_eq!(Color::BLACK.lerp(Color::WHITE, 0.5), Color::GRAY);
    /// ```
    #[must_use]
    pub fn lerp(self, other: Color, t: f32) -> Color {
        let t = t.clamp(0.0, 1.0);
        let mix = |a: f32, b: f32| a * (1.0 - t) + b * t;
        Color::rgba(
            mix(self.r, other.r),
            mix(self.g, other.g),
            mix(self.b, other.b),
            mix(self.a, other.a),
        )
    }

    /// An opaque color from hue, saturation and value (HSV, also called HSB),
    /// the model colour pickers use. `hue` is in degrees around the colour
    /// circle (0 red, 120 green, 240 blue; any value wraps), `saturation`
    /// and `value` are 0 to 1 (clamped).
    ///
    /// HSV here is a reshaping of the sRGB values the type holds, as in a
    /// paint program or CSS: no conversion to linear light, so
    /// `Color::hsv(h, s, v)` gives the same numbers a paint program shows
    /// for that HSV triple. [`to_hsv`](Self::to_hsv) is its inverse.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// assert_eq!(Color::hsv(0.0, 1.0, 1.0), Color::RED);
    /// assert_eq!(Color::hsv(240.0, 1.0, 1.0), Color::BLUE);
    /// assert_eq!(Color::hsv(90.0, 0.0, 0.5), Color::GRAY); // no saturation: a gray
    /// let orange = Color::hsv(30.0, 1.0, 1.0);
    /// assert_eq!((orange.r, orange.g, orange.b), (1.0, 0.5, 0.0));
    /// ```
    #[must_use]
    pub fn hsv(hue: f32, saturation: f32, value: f32) -> Color {
        let h = if hue.is_finite() {
            hue.rem_euclid(360.0) / 60.0
        } else {
            0.0
        };
        let s = if saturation.is_finite() {
            saturation.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let v = if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 };
        // The largest channel is `v`, the smallest `v * (1 - s)`; the middle
        // one ramps between them across each sixth of the circle.
        let low = v * (1.0 - s);
        let f = h - h.floor();
        let falling = v - (v - low) * f;
        let rising = low + (v - low) * f;
        let (r, g, b) = match h as u32 {
            0 => (v, rising, low),
            1 => (falling, v, low),
            2 => (low, v, rising),
            3 => (low, falling, v),
            4 => (rising, low, v),
            _ => (v, low, falling),
        };
        Color::rgb(r, g, b)
    }

    /// The color's hue (degrees, 0 to under 360), saturation and value (0 to
    /// 1), from its sRGB channels clamped to 0 to 1; alpha is left out. The
    /// inverse of [`Color::hsv`]: `Color::hsv(h, s, v)` gives the color back
    /// to within float rounding (and exactly once packed to 8 bits per
    /// channel). A gray has no hue: it reads as 0, and black has no
    /// saturation either.
    ///
    /// ```
    /// # use ponko_base as ponko;
    /// # use ponko::prelude::*;
    /// let (h, s, v) = Color::hex(0xff8000).to_hsv();
    /// assert!((h - 30.1).abs() < 0.1 && s == 1.0 && v == 1.0);
    /// let (h, s, v) = Color::rgb(0.2, 0.6, 0.4).to_hsv();
    /// let back = Color::hsv(h, s, v);
    /// assert!((back.r - 0.2).abs() < 1e-6 && (back.g - 0.6).abs() < 1e-6 && (back.b - 0.4).abs() < 1e-6);
    /// ```
    #[must_use]
    pub fn to_hsv(self) -> (f32, f32, f32) {
        let c = |x: f32| if x.is_finite() { x.clamp(0.0, 1.0) } else { 0.0 };
        let (r, g, b) = (c(self.r), c(self.g), c(self.b));
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let d = max - min;
        let s = if max > 0.0 { d / max } else { 0.0 };
        if d <= 0.0 {
            return (0.0, s, max);
        }
        let sixth = if max == r {
            ((g - b) / d).rem_euclid(6.0)
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        let h = sixth * 60.0;
        (if h >= 360.0 { h - 360.0 } else { h }, s, max)
    }

    /// Packs into 4 bytes (sRGB), the format sprites are sent to the GPU in.
    #[doc(hidden)]
    pub fn to_rgba8(self) -> [u8; 4] {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        [q(self.r), q(self.g), q(self.b), q(self.a)]
    }

    /// Red, green, blue and alpha in linear light, which is what an sRGB
    /// render target expects.
    #[doc(hidden)]
    pub fn to_linear(self) -> [f64; 4] {
        fn lin(c: f32) -> f64 {
            let c = f64::from(c.clamp(0.0, 1.0));
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        [lin(self.r), lin(self.g), lin(self.b), f64::from(self.a.clamp(0.0, 1.0))]
    }
}

/// Reads a color from hex text: `#rgb`, `#rrggbb` or `#rrggbbaa` (the `#`
/// is optional, upper or lower case). The short form doubles each digit, so
/// `#f80` is `#ff8800`. No color names and no `rgb(...)`.
///
/// A bad string is an [`ErrorKind::Invalid`](crate::error::ErrorKind::Invalid)
/// [`Error`](crate::error::Error) whose message names the problem; parsing never
/// panics.
///
/// ```
/// # use ponko_base as ponko;
/// # use ponko::prelude::*;
/// let orange: Color = "#ff8800".parse().unwrap();
/// assert_eq!(orange, Color::hex(0xFF8800));
/// assert_eq!("f80".parse::<Color>().unwrap(), orange);
/// assert_eq!("#ff8800CC".parse::<Color>().unwrap(), Color::hex_rgba(0xFF8800CC));
///
/// let err = "#gg0000".parse::<Color>().unwrap_err();
/// assert!(err.message().contains("'g'"));
/// ```
impl std::str::FromStr for Color {
    type Err = crate::error::Error;

    fn from_str(text: &str) -> Result<Color, crate::error::Error> {
        const HELP: &str = "expected #rgb, #rrggbb or #rrggbbaa";
        let invalid = |message: String| crate::error::Error::new(crate::error::ErrorKind::Invalid, message);
        let digits = text.strip_prefix('#').unwrap_or(text);
        let mut values = Vec::with_capacity(8);
        for (index, ch) in digits.chars().enumerate() {
            match ch.to_digit(16) {
                Some(v) => values.push(v),
                None => {
                    return Err(invalid(format!(
                        "{text:?} is not a color: {ch:?} (character {} after the #) is not a hex digit; {HELP}",
                        index + 1
                    )));
                }
            }
        }
        let byte = |hi: u32, lo: u32| ((hi << 4) | lo) as f32 / 255.0;
        match values[..] {
            [r, g, b] => Ok(Color::rgb(byte(r, r), byte(g, g), byte(b, b))),
            [r1, r0, g1, g0, b1, b0] => Ok(Color::rgb(byte(r1, r0), byte(g1, g0), byte(b1, b0))),
            [r1, r0, g1, g0, b1, b0, a1, a0] => Ok(Color::rgba(byte(r1, r0), byte(g1, g0), byte(b1, b0), byte(a1, a0))),
            _ => Err(invalid(format!(
                "{text:?} is not a color: it has {} hex digits; {HELP}",
                values.len()
            ))),
        }
    }
}

/// Reads what [`Color`] is written as, `{"r": 1.0, "g": 0.5, "b": 0.0, "a": 1.0}`,
/// and hex text (`"#ff8000"`) where the format says what it holds (JSON).
impl<'de> serde::Deserialize<'de> for Color {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::value::{MapAccessDeserializer, SeqAccessDeserializer};
        use serde::de::{Deserializer, Error, MapAccess, SeqAccess, Visitor};

        const FIELDS: &[&str] = &["r", "g", "b", "a"];

        #[derive(serde::Deserialize)]
        #[serde(rename = "Color")]
        struct Parts {
            r: f32,
            g: f32,
            b: f32,
            a: f32,
        }
        impl From<Parts> for Color {
            fn from(p: Parts) -> Self {
                Color::rgba(p.r, p.g, p.b, p.a)
            }
        }

        struct Reader;
        impl<'de> Visitor<'de> for Reader {
            type Value = Color;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(r##"a color, "#rrggbb" or {"r": 1.0, "g": 0.5, "b": 0.0, "a": 1.0}"##)
            }
            // The formats that hold names and texts are asked what is there;
            // the others need to be told.
            fn visit_newtype_struct<D: Deserializer<'de>>(self, d: D) -> Result<Color, D::Error> {
                if d.is_human_readable() {
                    d.deserialize_any(self)
                } else {
                    d.deserialize_struct("Color", FIELDS, self)
                }
            }
            fn visit_str<E: Error>(self, text: &str) -> Result<Color, E> {
                text.parse().map_err(|e: crate::error::Error| E::custom(e.message()))
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Color, A::Error> {
                <Parts as serde::Deserialize>::deserialize(MapAccessDeserializer::new(map)).map(Color::from)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Color, A::Error> {
                <Parts as serde::Deserialize>::deserialize(SeqAccessDeserializer::new(seq)).map(Color::from)
            }
        }
        deserializer.deserialize_newtype_struct("Color", Reader)
    }
}

/// Writes a color as hex text, the other half of [`FromStr`](std::str::FromStr):
/// lowercase `#rrggbb` for an opaque color and `#rrggbbaa` otherwise. Each
/// channel is clamped to 0..=1 and rounded to the nearest byte, the same
/// 0–255 mapping parsing uses, so a color whose channels are whole bytes
/// reads back equal. Alpha is written when its byte is not 255.
///
/// ```
/// # use ponko_base as ponko;
/// # use ponko::prelude::*;
/// assert_eq!(Color::hex(0xFF8800).to_string(), "#ff8800");
/// assert_eq!(Color::hex_rgba(0xFF8800CC).to_string(), "#ff8800cc");
/// let orange: Color = Color::hex(0xFF8800).to_string().parse().unwrap();
/// assert_eq!(orange, Color::hex(0xFF8800));
/// ```
impl std::fmt::Display for Color {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [r, g, b, a] = self.to_rgba8();
        write!(f, "#{r:02x}{g:02x}{b:02x}")?;
        if a != 255 {
            write!(f, "{a:02x}")?;
        }
        Ok(())
    }
}

impl Default for Color {
    fn default() -> Self {
        Color::WHITE
    }
}

impl Color {
    /// WCAG relative luminance.
    #[doc(hidden)]
    pub fn lightness(self) -> f32 {
        let linear = |c: f32| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }
}

/// Black or white, whichever stands out more from `color`: text on it, or an
/// edge around text in it.
#[doc(hidden)]
pub fn contrast_of(color: Color) -> Color {
    // Where the contrast with black and with white is the same.
    if color.lightness() > 0.18 {
        Color::BLACK
    } else {
        Color::WHITE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_parses_channels() {
        assert_eq!(Color::hex(0xFF8000).to_rgba8(), [255, 128, 0, 255]);
    }

    #[test]
    fn json_colors_are_hex_text_or_four_parts() {
        let orange = Color::hex(0xFF8800);
        for text in [
            r##""#ff8800""##,
            r##""#f80""##,
            &serde_json::to_string(&orange).unwrap(),
        ] {
            assert_eq!(serde_json::from_str::<Color>(text).unwrap(), orange, "{text}");
            let value: serde_json::Value = serde_json::from_str(text).unwrap();
            assert_eq!(serde_json::from_value::<Color>(value).unwrap(), orange, "{text}");
        }
        let error = |text| serde_json::from_str::<Color>(text).unwrap_err().to_string();
        assert!(error(r##""#ff88""##).contains("4 hex digits"));
        assert!(error("7").contains("\"#rrggbb\""), "{}", error("7"));
        assert!(error(r#"{"r": 1.0, "g": 1.0, "b": 1.0}"#).contains("missing field `a`"));
    }

    #[test]
    fn hsv_round_trips_every_eighth_bit_level() {
        // Every channel level in steps of 5 (and both ends), through HSV and
        // back: the same 8-bit color.
        let levels: Vec<u8> = (0..=255u8).step_by(5).chain([1, 254]).collect();
        for &r in &levels {
            for &g in &levels {
                for &b in &levels {
                    let c = Color::rgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
                    let (h, s, v) = c.to_hsv();
                    assert!((0.0..360.0).contains(&h) && (0.0..=1.0).contains(&s) && (0.0..=1.0).contains(&v));
                    let back = Color::hsv(h, s, v);
                    assert_eq!(back.to_rgba8(), c.to_rgba8(), "{c:?} -> {h} {s} {v} -> {back:?}");
                    for (a, b) in [(back.r, c.r), (back.g, c.g), (back.b, c.b)] {
                        assert!((a - b).abs() < 1e-5, "{c:?} came back as {back:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn hsv_wraps_and_clamps() {
        assert_eq!(Color::hsv(360.0, 1.0, 1.0), Color::RED);
        assert_eq!(Color::hsv(-120.0, 1.0, 1.0), Color::BLUE);
        assert_eq!(Color::hsv(f32::NAN, 2.0, 2.0), Color::RED);
        assert_eq!(Color::rgba(2.0, -1.0, 0.0, 0.5).to_hsv(), (0.0, 1.0, 1.0));
        assert_eq!(Color::BLACK.to_hsv(), (0.0, 0.0, 0.0));
    }

    #[test]
    fn rgba8_clamps() {
        assert_eq!(Color::rgba(2.0, -1.0, 0.5, 1.0).to_rgba8(), [255, 0, 128, 255]);
    }

    #[test]
    fn linear_conversion_endpoints_and_midpoint() {
        let [r, g, b, a] = Color::rgb(0.0, 1.0, 0.5).to_linear();
        assert_eq!((r, a), (0.0, 1.0));
        assert!((g - 1.0).abs() < 1e-9);
        assert!((b - 0.214).abs() < 0.001);
    }

    #[test]
    fn lerp_at_zero_and_one_gives_the_ends_exactly() {
        let a = Color::rgba(0.1, 0.35, 0.9, 0.2);
        let b = Color::rgba(0.7, 0.05, 0.3, 1.0);
        assert_eq!(a.lerp(b, 0.0), a);
        assert_eq!(a.lerp(b, 1.0), b);
    }

    #[test]
    fn lerp_of_black_and_white_at_half_is_mid_gray() {
        assert_eq!(Color::BLACK.lerp(Color::WHITE, 0.5), Color::GRAY);
    }

    #[test]
    fn lerp_mixes_alpha_too() {
        let mixed = Color::WHITE.lerp(Color::TRANSPARENT, 0.25);
        assert_eq!(mixed.a, 0.75);
        assert_eq!((mixed.r, mixed.g, mixed.b), (0.75, 0.75, 0.75));
    }

    #[test]
    fn lerp_outside_zero_to_one_gives_the_nearer_end() {
        let (a, b) = (Color::RED, Color::BLUE);
        assert_eq!(a.lerp(b, -3.0), a);
        assert_eq!(a.lerp(b, 2.5), b);
        assert_eq!(a.lerp(b, f32::INFINITY), b);
    }

    #[test]
    fn hex_rgba_carries_alpha() {
        assert_eq!(Color::hex_rgba(0xFF880080).to_rgba8(), [255, 136, 0, 128]);
        assert_eq!(Color::hex_rgba(0x11223344).to_rgba8(), [0x11, 0x22, 0x33, 0x44]);
        assert_eq!(Color::hex_rgba(0xFF8800FF), Color::hex(0xFF8800));
    }

    #[test]
    fn text_parses_to_the_same_color_as_the_number() {
        assert_eq!("#ff8800".parse::<Color>().unwrap(), Color::hex(0xFF8800));
        assert_eq!("#FF8800".parse::<Color>().unwrap(), Color::hex(0xFF8800));
        assert_eq!("ff8800".parse::<Color>().unwrap(), Color::hex(0xFF8800));
        assert_eq!("#ff880080".parse::<Color>().unwrap(), Color::hex_rgba(0xFF880080));
        assert_eq!("#ff880080".parse::<Color>().unwrap().a, 128.0 / 255.0);
    }

    #[test]
    fn short_text_doubles_each_digit() {
        assert_eq!("#f80".parse::<Color>().unwrap(), "#ff8800".parse::<Color>().unwrap());
        assert_eq!("#F80".parse::<Color>().unwrap(), Color::hex(0xFF8800));
        assert_eq!("000".parse::<Color>().unwrap(), Color::BLACK);
        assert_eq!("#fff".parse::<Color>().unwrap(), Color::WHITE);
    }

    #[test]
    fn bad_text_is_an_error_that_names_the_problem() {
        for text in ["", "#", "#12", "#12345", "#1234567", "#123456789"] {
            let err = text.parse::<Color>().unwrap_err();
            assert_eq!(err.kind(), crate::error::ErrorKind::Invalid, "{text:?}");
            assert!(err.message().contains("hex digits"), "{text:?}: {err}");
            assert!(err.message().contains("#rrggbbaa"), "{text:?}: {err}");
        }
        let err = "#gg0000".parse::<Color>().unwrap_err();
        assert!(
            err.message().contains("'g'") && err.message().contains("not a hex digit"),
            "{err}"
        );
        assert!(err.message().contains("#gg0000"), "{err}");
    }

    #[test]
    fn text_with_multibyte_characters_is_an_error_not_a_panic() {
        for text in ["#é", "#ééé", "#ff88é0", "🦀", "#ff8800🦀", "日本語"] {
            let err = text.parse::<Color>().unwrap_err();
            assert_eq!(err.kind(), crate::error::ErrorKind::Invalid, "{text:?}");
        }
        let err = "#ff88é0".parse::<Color>().unwrap_err();
        assert!(
            err.message().contains("'é'") && err.message().contains("character 5"),
            "{err}"
        );
    }

    #[test]
    fn hex_text_reads_back_equal() {
        for c in [
            Color::hex(0xFF8800),
            Color::hex(0x000000),
            Color::hex(0x0a0b0c),
            Color::hex_rgba(0x11223344),
            Color::hex_rgba(0xFFFFFF00),
            Color::rgba(1.0, 0.0, 128.0 / 255.0, 7.0 / 255.0),
        ] {
            assert_eq!(c.to_string().parse::<Color>().unwrap(), c, "{c}");
        }
    }

    #[test]
    fn hex_text_writes_alpha_only_when_not_opaque() {
        assert_eq!(Color::hex(0xFF8800).to_string(), "#ff8800");
        assert_eq!(Color::WHITE.to_string(), "#ffffff");
        assert_eq!(Color::hex_rgba(0xFF8800FE).to_string(), "#ff8800fe");
        assert_eq!(Color::TRANSPARENT.to_string(), "#00000000");
    }

    #[test]
    fn hex_text_clamps_out_of_range_channels() {
        assert_eq!(Color::rgba(2.0, -1.0, 0.5, 1.0).to_string(), "#ff0080");
        assert_eq!(Color::rgba(0.0, 0.0, 0.0, 3.0).to_string(), "#000000");
        assert_eq!(Color::rgba(0.0, 0.0, 0.0, -1.0).to_string(), "#00000000");
    }
}
