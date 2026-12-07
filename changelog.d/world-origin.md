### Added
- A world origin for large 3D worlds (`ponko::origin`): `origin::shift(ctx, delta)`
  and `origin::keep_near(ctx, focus, radius)` move local zero, and every 3D position
  the engine holds (entity transforms, cameras and camera rigs, 3D physics
  bodies and colliders without waking them, positional sound, world-space
  particles, trails, debug lines, instance batches and cells, the terrain
  height map) moves with it in the same call. `ctx.gfx.world_origin()` gives the
  origin in `f64` (`WorldOrigin::to_absolute`, `to_local`), and `OriginShifted`
  events tell the game what to move of its own. `CellStreamer::set_origin`
  keeps its cells on one absolute grid across shifts. `ponko::math` re-exports
  `DVec3`. C and C++: `ponko_ctx_shift_origin`, `ponko_ctx_keep_origin_near`,
  `ponko_ctx_world_origin`, `ponko_cells_set_origin`, `ponko_cells_corner`.
