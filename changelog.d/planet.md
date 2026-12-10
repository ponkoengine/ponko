### Added
- Planets (`ponko::planet`, feature `3d`): `Planet` draws a sphere of a
  given radius as an equal-angle cube sphere, each face a quadtree of
  patches chosen by screen error, filled by the game on worker threads
  (`PlanetPatch`, `PatchSamples`: heights, day colours, night lights,
  water), with skirts against cracks between levels, `f64` placement that
  follows the world origin, an optional turn (`PlanetDesc::rotation`,
  `Planet::set_rotation`), heights and picking (`height_at`, `pick`,
  `pick_screen`). `planet_material` lights it by the sun with a night side,
  city lights and a glint on water; `Planet::set_atmosphere` adds a rim of
  air. `LatLon` places, `MapProjection` (equirectangular, Lambert conformal
  conic, or two closures of the game's), `GlobeCamera` (an orbit camera
  that spins and zooms the globe and sets its depth planes from its height)
  and `Handover` (the matching flat-map camera and a cross-fade blend, the
  place under the camera kept on screen). The `planet` example zooms from
  orbit into a flat `LargeTerrain` and back. `ponko::math` re-exports
  `DVec2`, `DQuat` and `DMat3`.
