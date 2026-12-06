<!-- area: Rendering -->
### Added
- Terrain height for custom materials. `Graphics::create_terrain_height_map(&TerrainHeightMapDesc)` makes an
  `R32Float` image of the ground's height over a rectangle of the world, and material shaders read it in
  the vertex and the fragment stage as `ponko_terrain_height(xz)`, `ponko_terrain_normal(xz)` and
  `ponko_terrain_height_covers(xz)`: a layer that stands on the terrain, puddles, snow, grass roots, a
  decal-like sheet. `write_terrain_heights(&Heightfield, corner)` fills it from a tile,
  `write_terrain_heights_in` follows an edit and `clear_terrain_heights` drops a tile that streamed out;
  each uploads only the texels of the block it covers. A game that never asks has no texture and
  uploads nothing. Heights outside the map (and where nothing was written) read
  `TerrainHeightMapDesc::outside`. The map needs one more sampled texture slot per shader stage than
  the engine's other features (20 on a desktop adapter that offers it, and never at the cost of the extra images of #729's `// ponko: material inputs + textures`): on a device with 16 (WebGL2, a
  browser's WebGPU) `create_terrain_height_map` returns an `ErrorKind::Unsupported` error naming
  `max_sampled_textures_per_shader_stage`. Shadow passes read the map too, so geometry a `vertex`
  hook lifts casts its shadow where it is drawn. See "Terrain height in a shader" in the 3D guide and
  the cookbook's "Lay a layer on the ground" (`assets/shaders/ground_layer.wgsl`).
- C and C++: `ponko_ctx_create_terrain_height_map`, `ponko_ctx_free_terrain_height_map`,
  `ponko_ctx_write_terrain_heights`, `ponko_ctx_clear_terrain_heights` and `ponko_terrain_height_map_desc`
  (`PonkoTerrainHeightMapDesc`), with `ctx::create_terrain_height_map` and friends in `ponko.hpp`.
