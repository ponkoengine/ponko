### Changed
- A game with a window that plays a sound in a build without the `audio`
  feature says so once, on the first sound, with how to turn the feature
  on (it is a default feature: `default-features = false` drops it). Every
  sound call stays silent as before; headless runs say nothing.

### Fixed
- `cargo clippy --no-default-features --features window --tests` no longer
  stops on a test module placed before other items in the windowed loop.
