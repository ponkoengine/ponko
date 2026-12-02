### Fixed
- A navmesh bake with `NavBakeSettings::carving` rasterizes, for each tile,
  only the triangles that reach the tile and its border instead of every
  triangle of the level, as the plain bake already did. Big levels with
  carving bake many times faster; the baked mesh is the same.
