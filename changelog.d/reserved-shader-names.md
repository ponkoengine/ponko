<!-- area: Rendering -->
### Fixed
- A game's shader that declares a function, variable, struct or constant of its own called
  `terrain_height`, `terrain_normal`, `terrain_height_covers`, `instance_emissive`, `tent_below`,
  `drawn_position`, `fog_keep`, `additive_color`, `light_shaft_read` or the like compiles again, as it did with 0.2.0-rc.1.
  The engine had added these names to the code it composes around material, sky, effect and compute
  shaders (and to `ponko cook`'s copy) since rc.1, and a shader that used one of them failed with
  "redefinition of" (#840).

### Changed
- The engine reserves the prefix `ponko_` in a game's WGSL: every name it has put in scope of a game's
  shader since 0.2.0-rc.1, and every one it adds from now on, starts with `ponko_`, and a game's shader
  doesn't declare `ponko_` names other than the hooks documented under the prefix. Names in scope at
  rc.1 stay. The guide ("Names the engine reserves") and STABILITY.md ("Shaders") have the rule, and a
  test against a list of the rc.1 names (`tests/fixtures/shaders/engine-names-0.2.0-rc.1.txt`) holds
  every kind of game shader and the cook to it.
- The shader helpers and hook added after rc.1 have their `ponko_` names only: `ponko_terrain_height`,
  `ponko_terrain_normal`, `ponko_terrain_height_covers` and the material hook `ponko_drawn_position`
  (per-instance emissive was already `ponko_instance_emissive()`). Their unprefixed spellings never
  shipped in a release, so dropping them breaks no released shader. The engine's internal helpers
  added since rc.1 are renamed under the prefix too (the terrain map's texel read and binding, the shadow
  tent filter, the light shafts' read, the additive blend, the WebGL2 compute entry points).
- `ponko cook` drops its pass-through `ponko_drawn_position` when the game's material defines the
  hook, as the engine does (before, a material with its own hook failed the cook).
