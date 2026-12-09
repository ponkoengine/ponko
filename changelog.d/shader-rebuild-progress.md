<!-- area: Rendering -->
### Added
- `Graphics::shader_rebuild_progress`: while the material shaders are composed
  again off the frame for a new shadow filter or light shaft mode, how far the
  rebuild is (`PipelineWarmup`, sets built of sets); `None` when none runs. A
  settings screen can show that such a change is still being applied. It only
  reads and builds nothing.
