### Fixed
- The 3D tutorial's game (`tutorial_3d`) shows its yard again: its HUD's
  root, a panel filling the window, was opaque and hid the whole 3D view.
  The guide's HUD examples (the UI chapter and the cookbook, Rust and C++)
  now give a full-window HUD root a transparent background, and say why.
- `post_volumes` looks the way it walks, so the cave comes into view ahead
  instead of only from inside it.
- `reflection_refresh` starts its day in the morning rather than before
  sunrise, `physics` fits its 1000 x 700 box into any window (a browser
  page's canvas), `streaming` uploads the nearest finished tiles first and
  does more per frame when frames are slow, and `compute`'s readout fits a
  narrow window. The `prefabs` example's carts come back on the left once
  they roll out of the window, instead of leaving it empty after a few
  seconds.

### Changed
- The web gallery check (`web/smoke/gallery.mjs`) fails a page whose picture
  is one flat color with grey text on it, or nearly black (kind
  `picture`), instead of passing it because it keeps drawing; it looks again
  for a few seconds first, so a fade-in doesn't fail.
