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

#[cfg(feature = "text-shaping")]
pub(crate) use ponko_text::text::shape;
pub(crate) use ponko_text::text::*;
pub use ponko_text::text::{Font, TextAlign, TextImage, TextOutline, TextParams, TextShadow, TextShaping};
