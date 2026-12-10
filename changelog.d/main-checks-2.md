### Fixed
- The helper behind thin translucency in the mesh shaders is now
  `ponko_translucent_light`, in the reserved `ponko_` namespace, so a game
  shader that declares its own `translucent_light` compiles again.
- Builds with `-D warnings` no longer fail on code only some feature sets
  use: the batched-write limit of the upload path (without `3d`), the 2D
  editor's alignment axes (without `inspector`) and the DLSS inputs and
  shaders (with `dlss` off Windows).
- `Game::fixed_hz(0)` keeps its panic message ("the rate must be at least
  1 Hz"), now pinned by a test.
