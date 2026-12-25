//! The engine's one error type, [`Error`], and what kind of failure it is,
//! [`ErrorKind`].
//!
//! ```
//! use ponko::prelude::*;
//! use ponko::error::ErrorKind;
//!
//! fn icon(ctx: &mut Ctx, name: &str) -> Texture {
//!     match ctx.gfx.try_load_texture(name) {
//!         Ok(texture) => texture,
//!         // A missing icon draws nothing.
//!         Err(err) if err.kind() == ErrorKind::NotFound => Texture::NONE,
//!         Err(err) => panic!("{err}"),
//!     }
//! }
//! ```
//!
//! See [Errors](https://ponko.dev/guide/errors.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).

pub use ponko_base::error::*;
