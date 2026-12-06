<!-- area: Rendering -->
### Added
- 3D particles: `ParticleSettings::direction` (`d3::ParticleDirection`: `Shape`, the
  default and today's behaviour, `Axis(v)`, `Random` and `Outward`) sets which way
  particles start, whatever the shape, so dust and insects can start anywhere in
  a box and drift any way. `ParticleSettings::turbulence` (`d3::ParticleTurbulence`:
  `strength`, `frequency`, `scroll`) bends the paths with a seeded noise field; its
  default, strength 0, is off and bit-identical to before (#731).
- `ParticleEmitter::set_rate`, `set_gravity`, `set_color_over_life` and
  `set_turbulence` change a live 3D emitter without a burst, a gap or a
  reallocation (#731).
- C and C++: `PonkoParticleSettings3DEx` version 2 (`direction`, `direction_axis`,
  `turbulence_*`; a version 1 caller gets the defaults), `ponko_ctx_particle_set_rate`,
  `_set_gravity`, `_set_color_keys` and `_set_turbulence`; C++ `particle_settings::direction`,
  `direction_along` and `turbulence`, and `ctx::particle_set_rate`, `particle_set_gravity`,
  `particle_set_color_over_life` and `particle_set_turbulence`.
- The editor's 3D particles section edits the direction and the turbulence; scenes
  save them as `direction` and `turbulence` (older scenes load unchanged).
