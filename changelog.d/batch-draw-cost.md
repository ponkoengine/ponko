<!-- area: Rendering -->
### Changed
- Instance batches with many instance cells cost far less CPU a frame: each
  view's passes draw from a list of the batch levels that draw anything in
  it (made once a frame), instead of looking at every level of every batch
  and cell in every pass; levels are drawn in order of pipeline and material,
  so a population of many kinds of one shader switches pipeline rarely; a
  batch finds its view for a slot and level by index; a cell is tested
  against a view once, and against each level's band by its distance alone;
  and a moved camera no longer tests every cell of every batch against the
  shadow bands when the batch as a whole is clear of them.
- The batches' draw order is worked out once a frame instead of on every
  `set_instance_batch`, so replacing or freeing many instance cells in one
  frame no longer re-sorts every live batch level for each call.
- The 3D instance upload compares unchanged buffers in blocks and copies
  only what changed into its mirror; a scene without unskinned morph
  targets no longer scans every model for them each frame.
- The benchmark report's `render cpu` line (and its JSON) also gives
  `prepare`, and the renderer's stages show as profiling scopes
  (`render/collect/*`, `render/prepare/*`, `render/record/batches`) in
  `PONKO_BENCH` reports and the performance overlay.
