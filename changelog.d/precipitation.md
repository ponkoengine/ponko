<!-- area: Rendering -->
### Added
- Rain and snow that follow the camera: `ctx.scene3d.precipitation` takes a
  `Precipitation` (`Precipitation::rain()`, `Precipitation::snow()`) with an
  intensity that fades smoothly when it changes, wind, fall speed, size,
  colour, a height they fall from and an optional `PrecipitationCover`, a
  height grid seen from above that keeps them out from under roofs and
  below water. The particles are fixed to the world in a box that wraps
  round the camera, so they stay continuous under fast camera moves and far
  from the origin, are lit by the sun and the sky at day and night, and are
  fogged like the scene. It is one instanced draw with no per-frame
  allocation. `ctx.scene3d.weather` (`Weather`) gives the drawn intensity
  and the ground's `wetness` and `snow_cover` to game code, and material
  shaders read them from `ponko_weather()`. See the `precipitation` example.

### Fixed
- The asset cook's mesh shader prelude declares the `Frame` uniform's
  `sky_kit` with its 8 entries again, so the layout test that compares it
  with the engine's passes.
