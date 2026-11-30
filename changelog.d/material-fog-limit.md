<!-- area: Rendering -->
### Added
- `MaterialDesc::fog_limit`: the most of a surface the distance and height
  fog may cover (default 1). Below 1, at least `1 - fog_limit` of the
  surface shows through however thick the fog: a sea drawn to the horizon
  keeps its line, a card meant as part of the sky takes none. Applies to
  custom shaders too (#733). Rust only for now.
