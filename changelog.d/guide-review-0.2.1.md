### Added
- `scripts/guide-review.py --links` follows a chapter's links and anchors in
  the built guide, and `--names` lists the C, crate, environment and
  `Type::member` names its prose uses that the release doesn't have.

### Fixed
- The Android chapter said a 3D game on a phone starts at
  `GraphicsQuality::Low` with the quality autotuner moving its render scale;
  nothing picks a preset per platform, and `set_quality` pins the two
  settings the autotuner moves. It now says how to choose either.
- The `Strings::PSEUDO` documentation showed three padding dots for "Play";
  the pseudo-locale adds two, as the guide and the tests say.
