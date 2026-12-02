### Added
- Material shaders may define `fn drawn_position(v: Vertex) -> vec3<f32>`:
  where the camera draws a vertex while it is lit and fogged where it is
  (distant scenery slid inside a short far plane). Shadow maps draw it
  where it is.
- `FarTerrain::set_cull_sphere` and `FarTerrain::set_layers`.
- `TargetCamera::mesh_swaps` (a camera draws another mesh, or none, in
  place of a model's) and `TargetCamera::layer_reach` (per-layer cull
  distance). Plain models only. Rust only for now.
- `AutoExposure::neutral_band`, `correction` and `proportional`: a band the
  exposure leaves alone, the share of the rest it corrects, and a speed
  that grows with the distance to go. Rust only for now.
