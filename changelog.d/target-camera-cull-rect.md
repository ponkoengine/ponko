<!-- area: Rendering -->
### Added
- `TargetCamera::cull_rect` (and `with_cull_rect`): a target camera culls
  models, LOD groups and terrain tiles to a part of its view, given in its
  normalized view (`-1..1`). Its picture keeps its size; only the culling
  frustum is cropped. For a planar reflection whose picture is read only
  where the mirror is on screen (#725).
