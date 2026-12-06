### Added
- `NavMesh3D::to_bytes`, `from_bytes` and `load` save a baked navmesh to a file
  and bring it back without baking: the loaded mesh answers `find_path`,
  `sample_position` and agent routes exactly as the baked one did, and a
  carving bake carves the same. The file has a magic number, a format version
  (a file of another version is refused with an error that names both
  versions) and a SHA-256 checksum, and holds the bake only, not obstacles or
  carving. The loader checks every count and index against the bytes it has
  and never panics or over-allocates on corrupt or hostile bytes (new `navmesh`
  fuzz target). On a village of a thousand houses it loads in 3.7 ms where the
  bake takes 287 ms (21 ms against 345 ms with carving).
- `NavMesh3D::hash_inputs(&sources, &settings)` and `NavMesh3D::inputs_hash()`
  hash what a navmesh is baked from (settings, triangles and the baker's
  revision), so a game can tell a stale file from a current one and bake again.
- C and C++: `ponko_ctx_navmesh_to_bytes`, `ponko_ctx_load_navmesh_bytes`,
  `ponko_ctx_load_navmesh`, `ponko_nav_hash_inputs` and
  `ponko_ctx_navmesh_inputs_hash` (C++: `ctx.navmesh_to_bytes()`,
  `ctx.load_navmesh(bytes or path)`, `sources.hash_inputs(settings)`,
  `ctx.navmesh_inputs_hash()`).
- The `navmesh3d_bake` example bakes a village offline into a file and starts
  from it, baking again when the file is missing, damaged, from another version
  or stale; the navigation chapter has a section on it.
