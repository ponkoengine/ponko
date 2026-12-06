### Added

- `WaterGlint` (strength and sharpness) and `Water::spawn_with_glint`,
  `try_spawn_with_glint` and `Water::glint`: the strength and the width of the
  sun's glint on the water, which were fixed in the surface shader. The
  defaults (1 and 600) draw the picture the water always drew, and
  `Water::spawn` uses them; 0 removes the glint, a lower strength softens it,
  a lower sharpness makes it wider and dimmer. C and C++: `glint` and
  `glint_sharpness` in `PonkoWaterDesc` version 3 (an older program keeps the
  default glint). The water guide has a section on them.
