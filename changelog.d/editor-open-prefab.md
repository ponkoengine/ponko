### Fixed
- Editor: opening a 3D prefab no longer adds a `Transform2D` to its root, which
  the next save wrote into the file. It opens at the 3D origin.
- Editor: a prefab that fails to open leaves the scene untouched. The scene
  used to lose its glTF models, the unsaved edits to them and their undo steps.

### Changed
- `Assets::save_prefab` leaves out the root's 3D position, as it did for 2D:
  each spawn says where.
