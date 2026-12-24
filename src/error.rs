//! The engine's one error type, [`Error`], and what kind of failure it is,
//! [`ErrorKind`].
//!
//! See [Errors](https://ponko.dev/guide/errors.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `errors.md`. Game: none. Tests: `tests/errors.rs`,
//! `tests/error_messages.rs`, `tests/error_messages_files.rs`, `tests/startup_errors.rs`,
//! `tests/loader_convention.rs`, `tests/panic_locations.rs`. Platforms: Linux, macOS and Windows,
//! headless (the workspace tests in the list of checks). Graphics: not involved. Missing: a
//! reference game that uses it.

pub use ponko_base::error::*;
