<!-- area: Rendering -->
### Added
- Rain and snow in every view: window views (`ctx.scene3d.views`) and
  target cameras draw precipitation round their own camera, so
  picture-in-picture views, thumbnails and screenshot cameras have it too.
  Target cameras without particles and item icons draw none.
- `Precipitation::map` (`PrecipitationMap`): how hard it falls from place
  to place, as amounts on a grid over the ground. Particles thin out
  smoothly between its points; material shaders read it with
  `ponko_weather_amount` and `ponko_weather_at`.
- `Precipitation::ground`, `height_fade` and `distant_radius`: as the
  camera climbs, the drops round it thin out and a distant layer of larger,
  fainter particles below it comes in, so rain seen from kilometres up is
  streaks and haze, not drops round the camera.
- `MaterialDesc::weathering` and `TerrainMaterialDesc::weathering`: wet
  surfaces darken and gloss, and snow settles on upward faces, following
  `Weather::wetness` and `Weather::snow_cover` and the map, on models,
  instance batches and terrain.
