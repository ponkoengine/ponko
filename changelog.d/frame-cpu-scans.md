<!-- area: Rendering -->
### Changed
- Automatic animators write morph weights by visiting only models posed by a
  skeleton (`SkinOf` or their own `Skeleton`), not every model of the world
  each frame.
- A texture update lets go of the shadow maps that read it in one pass over
  the maps, however many materials read it.
- While a frame's buffer writes are batched, scattered instance changes are
  uploaded in up to 128 copies a list instead of 16 writes, which re-sent
  large runs of unchanged instance records.
