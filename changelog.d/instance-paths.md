<!-- area: Rendering -->
### Added
- Path batches: instances that move along paths, placed on the GPU.
  `Graphics::create_path_batch(mesh, paths, motion, colors, options)` makes
  a batch whose instances follow `InstancePath`s (polylines or smooth
  Catmull-Rom curves, open or closed), each with its own `PathMotion`:
  path, offset, speed, what it does at the end (`PathEnd::Loop`,
  `PingPong`, `Stop`), and optionally a lane, a bob and banking into
  turns. On the GPU-driven path a compute pass places every instance
  before culling, from paths and motions uploaded once: a frame uploads
  the batch's clock (64 bytes), each cell's box is fitted to its instances
  every frame, the shadows they reach are drawn again while they move, and
  they draw their own motion vectors for temporal antialiasing. On the CPU
  path and WebGL2 the engine places them with the same arithmetic.
- `set_instance_path_motion` (changes a few instances' motions, uploading
  only theirs), `instance_path_motion` (where one is now),
  `set_instance_paths`, and a clock per batch: `set_instance_path_time`,
  `instance_path_time`, `set_instance_path_time_scale`,
  `set_instance_paths_paused`. `instance_transform` reads a path batch's
  instance where it is drawn.
- The `path_instances` example: 4,000 cars on a grid of streets and 400
  birds circling above.

### Changed
- `set_instance_transforms` returns `false` for a path batch (its
  instances follow their motions).
