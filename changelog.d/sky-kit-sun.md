<!-- area: Rendering -->
### Added
- `SkyKit::sun` (`KitSun`): the sun the sky kit draws the sky for while the
  scene's directional light is something else, such as the moon on a
  moonlit night. The moon can then light the scene and cast shadows through
  `Lighting::sun_direction` while the sky, its twilight, the clouds'
  lighting, the stars and the ambient light stay dark for the sun below the
  horizon. Rust only for now.
