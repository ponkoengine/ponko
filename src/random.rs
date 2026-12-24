//! Random numbers that keep simulations reproducible, even on all cores.
//!
//! See [Randomness and determinism](https://ponko.dev/guide/determinism.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `determinism.md`. Game: Ember Hop's autopilot gives
//! the same result on Linux, macOS and Windows with `physics-determinism`. Tests:
//! `tests/determinism.rs`, `tests/world_hash.rs`, `tests/physics.rs`. Platforms: Linux, macOS and
//! Windows, headless (the workspace tests in the list of checks). Graphics: not involved. Missing:
//! a run on Linux and Windows recorded under `check-results/` for this release (#500, #528); the
//! level is tested until it lands (#474).

pub use ponko_base::random::*;
