### Added
- `Graphics::warm_render_pipelines_for(budget)` warms render pipelines a
  slice at a time for a loading screen, on several threads where the
  platform has them, and returns a `PipelineWarmup` (built, total,
  `fraction()`, `done()`).
- `Graphics::pipeline_manifest()` records the pipeline variants a run built
  (a `PipelineManifest` with a text form), and
  `Graphics::warm_render_pipelines_from(manifest, budget)` warms only those
  at the next launch.
- `Graphics::open_pipeline_cache(dir)` and `Graphics::save_pipeline_cache()`
  keep the driver's pipeline cache between launches where wgpu has one
  (Vulkan); elsewhere they report `PipelineDiskCache::Unsupported`.
- Benchmarks print the pipelines their measured frames made and the time it
  took; traces have `pipelines created` and `pipeline ms` counter tracks.

### Changed
- `Graphics::warm_render_pipelines` builds on several threads where the
  platform has them, and also builds stencil materials' own pipelines
  (switching the scene depth to its stencil format first, as the next
  frame would), which frames built when they first drew one.
