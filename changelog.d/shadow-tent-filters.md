<!-- area: Rendering -->
### Added
- `ShadowFilter::Tent5` and `ShadowFilter::Tent7`: sun shadow filters with
  5x5 and 7x7 tent kernels (the tent integrated over each texel, folded
  into 9 and 16 bilinear lookups), the kernels other engines use for their
  medium and high soft shadows. Their edges are 2.8 and 3.9 shadow map
  texels wide from 10 % to 90 % (`Softest`: 2.4), and their lookup moves
  out along the normal by the tent's radius (2.5 and 3.5 texels) instead
  of 1.5. They draw the same on WebGL2. From C and C++ they are
  `shadow_filter` 5 and 6, with `PONKO_SHADOW_FILTER_SHARP` to
  `PONKO_SHADOW_FILTER_TENT7` (C++ `ponko::shadow_filter_sharp` to
  `shadow_filter_tent7`) naming every filter. `PONKO_RENDER_SHADOW_FILTER`
  of the rendering benchmark takes 5 and 6.
