<!-- area: Rendering -->
### Added
- Material shaders can call `ponko_set_translucency(through)` in `surface`:
  thin translucency for leaves, grass and paper, lit by the engine's sun
  (with its shadows and the clouds') from behind and by the sky's light
  through the surface, so foliage shaders no longer need to light
  themselves and return the result as emissive.
- `ponko_set_specular_occlusion(visible)`: how much of the reflected
  environment a pixel shows, apart from `occlusion`.
