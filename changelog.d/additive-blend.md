### Added
- `Blend::Additive` for 3D materials: the surface adds its light to what is
  behind it instead of covering it (flames, muzzle flashes, tracers, glows,
  light cards), also with a custom shader. Black adds nothing, alpha scales
  what is added, and fog dims it with distance without tinting it. It is
  drawn with the see-through surfaces: after everything solid, without a
  depth write or a shadow. Rust only for now.
