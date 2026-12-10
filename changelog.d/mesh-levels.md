<!-- area: Rendering -->
### Added
- Levels of detail made from the mesh. `ponko cook`'s new `"lods"` model
  setting (0 to 8) writes simplified copies of each indexed triangle
  primitive into the cooked GLB with meshoptimizer's simplifier, each
  aiming at half the triangles of the one before, keeping attributes,
  texture seams and the edges between primitives, with each level's error
  (the `PONKO_lod` extension, not required by other readers).
  `Graphics::load_mesh_levels` (and `try_load_mesh_levels`) loads them as
  `MeshLevels`, whose `lod_group()` picks each level's switch height from
  the errors and the mesh's size; `LodGroup::instance_levels` turns that
  into an instance batch's distance levels. An uncooked file loads as one
  level.
- `MeshData::simplified` and `simplified_parts` with `SimplifyOptions`
  (a triangle ratio, an error bound, locked borders), returning a
  `SimplifiedMesh` with its error, behind the new `mesh-simplify` feature
  (native builds only). About 15 ms to halve 100,000 triangles in a
  release build.
- `MeshData::extent`, the largest side of a mesh's bounds; `MeshLevel` and
  `MeshLevels`.
- `examples/mesh_levels.rs`: 4,900 rocks in one instance batch with and
  without simplified levels (1.55 ms against 14.8 ms a frame at 2560×1440
  on an Apple M4 Max).

### Fixed
- `ponko cook` no longer panics on a model with a primitive whose vertices
  aren't all used by its triangles: the vertex order is now worked out
  without meshopt's remap, which dropped the unused ones.
