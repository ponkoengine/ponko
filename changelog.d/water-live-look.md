<!-- area: Rendering -->
### Added
- Running water changes its look without a rebuild: `Water::set_color`,
  `set_foam` and `set_glint` take effect at the water's next update, a few
  bytes written to its materials. The sun's glint is a material value now
  instead of a constant in the surface shader.
- `WaterGlint::low_sun` (`LowSunGlint`, `WaterGlint::with_low_sun`): below a
  sun elevation the glint eases towards a wider, dimmer one, so a sunrise or
  a sunset lays a soft shimmer on the water instead of a burning column. Off
  by default; the default look is unchanged.
- `water::rebuild_water(ctx, entity, quality, reflection)` changes a water
  body's quality and reflection in place, keeping the entity, its look and
  its waiting ripple contacts; the water example's quality keys use it.
