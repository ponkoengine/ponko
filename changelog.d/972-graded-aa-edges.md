<!-- area: Rendering -->
### Fixed
- 3D antialiased edges against the flat background (the clear color) are
  graded like the rest of the picture: the tone mapping pass grades the
  share of an edge pixel the model covers and keeps the clear color as it
  is, instead of mixing the model's ungraded light into the edge. Edges of
  bright models no longer show brighter than the model, nor of another
  hue, under multisampling, FXAA, SMAA, temporal antialiasing and the
  temporal upscaler (#972).
- Depth of field and motion blur blur coverage with the color, so their
  blurred edges against the background are graded the same way.

### Changed
- Light drawn over the background with no coverage of its own (an
  additive surface over the clear color) is graded as light on a black
  model, as bloom's halo already was, instead of being added ungraded.
- Temporal antialiasing's sharpening fades out across a model's edge
  against the background (it would overshoot into ungraded light there),
  and the history's coverage blends with the color's weights.
