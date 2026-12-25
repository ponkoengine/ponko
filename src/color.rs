//! Colors for sprites, shapes, text, and materials.
//!
//! ```
//! use ponko::color::Color;
//!
//! let grass = Color::hex(0x5b8c3a);
//! let faded = grass.with_alpha(0.5);
//! assert_eq!(faded.a, 0.5);
//! assert_eq!(Color::rgb(1.0, 0.0, 0.0), Color::RED);
//! ```
//!
//! See [Drawing](https://ponko.dev/guide/drawing.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).

pub use ponko_base::color::*;
