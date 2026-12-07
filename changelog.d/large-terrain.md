<!-- area: Rendering -->
### Added
- `ponko::terrain::LargeTerrain`: ground for worlds hundreds of kilometres
  across. It is a quadtree of terrain tiles with a configurable level count
  (`LargeTerrainDesc`), chosen by screen error (2 pixels by default) against
  the full-resolution heights. The game fills a `TerrainRegion` with heights
  from a function that runs on worker threads; the terrain asks for tiles
  coarser and nearer first, uploads a few a frame and frees what it no longer
  needs. Skirts are sized to the gap to a coarser or finer neighbour, so
  levels meet without cracks. `height_at`, `normal_at` and `finest_tile_at`
  read the finest loaded tile. It follows the engine's world origin
  (`ponko::origin::shift`) with no tile rebuilt, `set_origin` adds an origin of
  its own for games that keep one, and `stats` reports tiles, CPU and GPU bytes, uploads and
  update time. `TerrainTile`, `TERRAIN_LODS` and `FarTerrain` are unchanged.
- C API `ponko_large_terrain_*` with the versioned `PonkoLargeTerrainDesc`
  and `PonkoLargeTerrainStats`, a fill callback run on worker threads
  (`ponko_large_terrain_free` waits for tiles still building), and C++
  `ponko::large_terrain`.
- The `large_terrain` example: a procedural world 256 km across, with a
  `BENCH=1` flight that prints frame-time percentiles, memory, uploads and
  the worst frame.
