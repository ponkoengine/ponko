<!-- area: Rendering -->
### Added
- `ModelFade` draws a share of a model's pixels in a fine dither pattern:
  the cheap way to fade a model in or out or cross-fade two
  (`ModelFade::incoming(t)` and `ModelFade::outgoing(t)` cover every pixel
  once). Changing it uploads only that model's instance; no material update
  or see-through pass. Works on plain and skinned models and `LodGroup`s,
  in every camera and the shadow maps.
- `LargeTerrain::update_for(ctx, &camera)` chooses the terrain's tiles for a
  given camera, such as the flat camera from `Handover::views` during a
  globe-to-map fade, so the flat side doesn't pop when it takes over.
- `Planet::refresh_region(min, max)` rebuilds only the loaded patches that
  read a point in a latitude/longitude box, off the main thread, and swaps
  them in together; `PlanetStats` gains `refreshing` and `swaps`.

### Changed
- `ctx.gfx.update_material` no longer makes the renderer re-sort and
  re-list every static instance batch row when only a material's values
  change (colours, textures, emissive, roughness): only
  a change to how it is drawn (shader, sides, transparency, refraction,
  cut-out) does. In the `sparse-batches` render scene (8,192 batch rows)
  a material update every frame no longer adds to the frame's prepare time.
