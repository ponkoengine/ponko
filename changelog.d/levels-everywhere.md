<!-- area: Rendering -->
### Added
- `Graphics::create_path_batch_levels`: a path batch whose instances draw
  distance levels, the level picked per instance in the GPU culling pass
  from where the frame placed it (no instance upload a frame), or by the
  engine on the CPU path.
- Levels of whole models of several parts. `load_mesh_levels` reads levels
  authored in the file: `MSFT_lod` (with `MSFT_screencoverage`),
  `ponko:lod` groups and siblings named `<name>_LOD<n>`, measuring the
  error of a level that gives no screen height. Each level leaves out the
  parts no larger than its error, and further levels leave out ever larger
  parts (smaller than half the model's size, never the largest part).
- `MSFT_lod` is a supported glTF extension.
- `crates/ponko_bench/SCENE_LEVELS.md`: 100,000 copies of a model of
  parts with and without levels, standing and driving.

### Changed
- `load_mesh` draws only the first level of a group authored in the file
  (`MSFT_lod`, `ponko:lod`, `_LOD<n>` names) instead of every level on top
  of one another.
- `ponko cook` makes no `"lods"` levels for a file that authors its own.
