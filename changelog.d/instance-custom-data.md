<!-- area: Rendering -->
### Added
- Instance batches and instance cells carry a custom `Vec4` per instance for
  material shaders: `Graphics::set_instance_custom` / `instance_custom`,
  `set_instance_cell_custom` / `instance_cell_custom`, and
  `InstanceCellData::with_custom` for streamed cells. A shader reads it with
  `ponko_instance_custom()` in `vertex` and `surface` (zero where nothing
  was set), on the GPU-driven path, the CPU path and WebGL2. Batches that
  set none keep their 96-byte records and draw as before; shaders that
  don't read it compile as before.
- `Graphics::set_instance_transforms` / `instance_transform` (and
  `set_instance_cell_transforms` / `instance_cell_transform`) move some
  instances of a batch or cell by stable index without making it again:
  once a frame the moved instances' records and their cells' boxes are
  written where they are, and culling and shadows follow. Moving 1% of a
  100,000-instance batch uploads about 1% of what `update_instance_batch`
  does (`crates/ponko_bench/INSTANCE_MOVES.md`).
