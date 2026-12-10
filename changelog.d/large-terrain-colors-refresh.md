<!-- area: Rendering -->
### Added
- `LargeTerrain::with_colors(size, colors)`: every tile of a large terrain,
  at every level, gets a `size` × `size` colour image of its own, filled by
  a second function on the worker threads with the tile's heights and drawn
  through the terrain's material (as its texture). Coarse tiles show the
  same ground in fewer pixels, so the far view is coloured too. The image
  and its material are uploaded with the tile (within `max_uploads`) and
  freed with it.
- `LargeTerrain::refresh_region(ctx, min, max)`: rebuilds the loaded tiles
  over a rectangle (where it's drawn, like `height_at`) at every level,
  for a game that digs, flattens or paints the ground. The old tiles draw
  until every tile of the refresh is uploaded, then all swap in in one
  update; tiles loading when it comes are asked for again. Tiles outside
  it aren't rebuilt.
- `LargeTerrainStats::refreshing`, `swaps` and `builds`, and the
  `terrain/refresh-finest` benchmarks in `ponko_bench`.
