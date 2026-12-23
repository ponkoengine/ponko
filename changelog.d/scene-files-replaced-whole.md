<!-- area: Assets, scenes and saves -->
### Fixed
- `save_scene`, `save_prefab` and the editor's saves write a temporary file and
  rename it over the old one. A crash or a full disk in the middle left the
  level cut off or empty; now the old file stays, and a hot reload never reads
  half of a new one.
