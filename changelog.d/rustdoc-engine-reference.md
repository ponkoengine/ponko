### Changed
- The engine's API reference: every top-level module of `ponko` opens with
  what it is for and links its guide chapter, and the most-used types and
  functions (`Game`, `Ctx`, `Color`, the transforms, `Sprite`, drawing,
  input, time, materials and meshes, the UI and input scenarios) have doc
  examples that run and assert their result. Doc comments now give units,
  coordinate spaces and when a call takes effect where they were missing
  (`Transform2D::position` is in world units, `draw_text` draws nothing
  headless, `default_material` returns one shared handle, unknown action
  names read `false`).

### Fixed
- `ponko::access` cited the UI accessibility chapter for its maturity level;
  it now cites "Declared system access".

### Added
- `scripts/check-docsrs.py`, a step of the `docs` check: builds every
  published crate's documentation with the features docs.rs uses and rustdoc
  warnings denied (`--toolchain nightly` adds its `--cfg docsrs`).
