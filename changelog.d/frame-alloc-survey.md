<!-- area: Development and releases -->
### Added
- Tests that count heap allocations per frame and hold each scene to a
  bound: headless frames of an empty game, a 2D scene with sprites,
  physics and a tile map, a UI screen with text, particles and audio
  (`tests/frame_allocs.rs`); the three reference games' walk-throughs and
  an animated skinned scene (`tests/frame_allocs_games.rs`); and whole
  drawn frames offscreen (`frame_alloc_render_test`). The guide's
  performance chapter has the counts, "Allocations per frame".
