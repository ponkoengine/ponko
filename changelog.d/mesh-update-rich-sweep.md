<!-- area: Rendering -->
### Added
- `Graphics::update_mesh` and `try_update_mesh` replace a mesh's triangles
  under the same handle: models, LOD groups, shadow meshes, instance
  batches (every level), shadows, bounds and culling draw the new geometry
  from the next frame. The shared mesh arena keeps the mesh's place when
  the new data fits and moves it otherwise, freeing the old place, so
  geometry redrawn every frame (a road being dragged out, a selection
  outline, a build preview, deforming ground) uses no new handles and
  doesn't grow the arena. Instance batches showing the mesh are rebuilt
  around its new bounds. Skinned, morphing, multi-material and resident
  meshes are refused with an `Error`.
- `SweepOptions` gains `colors` (one vertex colour per profile point),
  `path_colors`, `roll` and `scale` (one per path point, blended along the
  path): a coloured road with white edges, banking into curves and
  tapering, in one sweep.
- `SweepFrame`, `MeshData::sweep_along` and `sweep_along_chunks` sweep a
  profile through frames the game gives (position, right and up per
  sample) exactly, without smoothing them again, for transition curves and
  superelevation. `SweepFrame::along` samples a path into the frames
  `MeshData::sweep` uses, so several profiles (a road and its kerbs, a deck
  and two parapets) sweep over one sampling and line up exactly.
- `MeshData::append` joins two meshes into one, filling in channels only
  one of them has.
