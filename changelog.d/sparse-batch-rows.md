<!-- area: Rendering -->
### Added
- `ponko_bench`'s render scenes `sparse-batches` and `sparse-batches-gpu`:
  32 kinds of instance batch with three distance levels, a few instances of
  each kind in every 64 m cell of a 1 km square, added as one instance cell
  per cell and kind (8,192 cells, about 300,000 instances), on the CPU path
  and on the GPU-driven path.

### Changed
- A frame no longer touches the instance batch rows (batches and instance
  cells) that no view sees: what the per-frame view test reads of each row
  (its box, sphere, how far its camera and shadow levels reach, its flags)
  is kept in one dense array, worked out when the row is set, and a row in
  no view this frame and in none the frame before is skipped whole. A
  light's shadow views no longer visit rows past the light's range, and rows
  without instances are in no view.
