### Fixed
- A 3D navmesh whose carving rebuild fails (for example a loaded carving
  bake with a damaged layer) no longer panics with "cached polygon
  reference" on the next obstacle change or navigation step: the failed
  `NavMesh3D::update_carving` refreshes the mesh's polygon list before it
  returns the error.
