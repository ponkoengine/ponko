<!-- area: Rendering -->
### Added
- `Lighting::shadow_splits`: where each sun cascade ends, as fractions of
  the shadow distance (Unity's cascade split ratios). A smaller near
  cascade gives sharper near shadows and fewer casters each frame.
- `PONKO_TRACE` traces show every profiling scope as it ran, on the thread
  it ran on: the renderer's stages (`render/collect`, `render/prepare/*`,
  `render/record`, `render/submit`, `render/pipeline_build`) nest inside
  the frame's `render` span. The renderer's counters (pipelines built,
  buffers created and outgrown, upload KiB, shadow maps drawn, draw calls)
  are counter tracks. A trace times the scopes by itself.
- `PONKO_BENCH` reports (text and JSON) list the ten slowest frames with
  their systems time, render split (collect, prepare, record, submit),
  pipelines built, buffers created and outgrown, upload size and shadow
  maps drawn.
- Benchmarks: the instance cells bench has a burst table (a thousand live
  cells replaced in one frame, `PONKO_CELLS_BENCH=burst`); `ponko_bench`
  has 3D hierarchy cases with and without change tracking on the
  transforms.

### Changed
- Replacing or freeing an instance cell no longer sums its batch's other
  cells or tests every cached shadow view: a batch keeps its cells'
  instance total, and the changed batches' boxes are tested against the
  shadow views once per frame.
- Instance cell groups on one pool page share one read bind group, and a
  pass doesn't bind it again for the next group of the same page.
- Shadow casters are tested against a point or spot light's range before
  its view planes; whether the instance batch distance bands hold between
  two eyes is worked out once per pair a frame.

### Fixed
- `Graphics::update_material` no longer drops every cached shadow map:
  only the sun cascades and light views drawn with that material are
  drawn again (all of them still when it starts or stops being
  transparent). A material updated every frame (a sky, a water surface)
  made `shadow_refresh`, `shadow_lag` and `shadow_sun_step` keep nothing.
- A material texture updated with `update_texture` (or a region or video
  frame) has its mipmaps remade with the next frame, in one command buffer
  for every texture changed since the last, instead of an encoder and a
  queue submit of its own per update.
- `World::update_hierarchy` keeps its fast flat placement (many roots
  moved) when the transforms' changes are tracked, as the 3D renderer
  tracks them, marking only the children it placed as changed.
- The engine builds with `3d` and without `window` again (`ponko_bench`).
