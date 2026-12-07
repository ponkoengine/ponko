<!-- area: Rendering -->
### Fixed
- The terrain height map works in browsers and on other devices with 16
  sampled textures per shader stage (WebGL2, a browser's WebGPU).
  `Graphics::create_terrain_height_map` no longer returns an
  `ErrorKind::Unsupported` error naming `max_sampled_textures_per_shader_stage`
  there: a material shader that calls `ponko_terrain_height`,
  `ponko_terrain_height_covers` or `ponko_terrain_normal` reads the map in
  place of its first texture array, `custom_array0`, in its vertex and
  fragment stages. A material shader that reads `custom_array0` itself keeps
  it and reads no map there, as before; so do screen effects. Devices with a
  slot to spare (20 or more per stage) are unchanged. In C,
  `ponko_ctx_create_terrain_height_map` no longer returns `PONKO_UNSUPPORTED`
  for this.
