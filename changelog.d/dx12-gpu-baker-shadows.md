<!-- area: Rendering -->
### Fixed
- `bake_lighting_gpu` no longer leaks shadowed sun and lamp light into its
  lightmaps and probes on Direct3D 12 with AMD's driver: that driver compiled
  the shader's local traversal stack wrong, so shadow rays missed what they
  should hit and a closed room baked several times too bright. The stack is
  now a per-invocation private array; other backends and drivers bake the
  same light as before.
