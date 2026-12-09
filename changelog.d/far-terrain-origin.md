### Added

- `FarTerrain::set_origin(origin)` makes far terrain follow a world origin
  shift: the corner, heights and cut cells stay where they are in the world,
  and meshes built after the shift are placed in the moved coordinates. C and
  C++: `ponko_far_terrain_set_origin`, `far_terrain::set_origin`.
