<!-- area: Rendering -->
### Added
- Merged far cells for dense instanced content (#745): `FarCellBuilder`
  merges a cell's copies (meshes, material colours, transforms, tints) into
  one mesh relative to the cell's origin and simplifies it on a grid about
  a pixel wide (`FarCellBuilder::pixel_size`); drawn as a one-copy instance
  batch starting at `switch_distance`, a whole town or forest cell is one
  draw kilometres away, follows `Ctx::shift_origin` without being rebuilt,
  and draws the same on every GPU tier. Opt-in: existing batches and
  `LodGroup`s draw as before.
- `MeshData::clustered(grid)`: the same vertex-clustering simplifier for
  one mesh, for far levels and shadow meshes.
- `ponko_bench render/far` and `crates/ponko_bench/FAR_FIELD.md`: towns
  and forests to 20 km drawn in full, with clustered levels, cards, baked
  impostor cards and merged cells, with GPU time, memory and image
  differences. Merged cells drew 92,800 copies to 20 km in 1.5–2.2 ms of
  GPU time at 1280 × 720 on an Apple M4 Max; impostors were measured and
  not adopted.
