<!-- area: Rendering -->
### Added
- `ponko_bench`'s render scenes `sparse-batches` and `sparse-batches-gpu`:
  32 kinds of instance batch with three distance levels, a few instances of
  each kind in every 64 m cell of a 1 km square, added as one instance cell
  per cell and kind (8,192 cells, about 300,000 instances), on the CPU path
  and on the GPU-driven path.
