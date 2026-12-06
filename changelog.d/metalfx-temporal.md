<!-- area: Rendering -->
### Added
- `Upscaler::MetalFxTemporal`: on macOS, Apple's MetalFX temporal scaler
  rebuilds the window's resolution from the jittered frame, its depth and
  motion, and the frames before, replacing the antialiasing. Elsewhere, on
  an unsupported GPU or outside its scale range, the engine's temporal
  upscaler takes over. `GpuFeature::MetalFxTemporalUpscaling` and
  `Graphics::metalfx_temporal_render_scale` (`RenderScaleRange`; in C, a
  `metalfx_temporal_render_scale` key of the GPU report's JSON) report it. C: `PONKO_UPSCALER_METALFX_TEMPORAL`; C++:
  `ponko::upscaler::metalfx_temporal`.
- A reactive mask for temporal upscalers: while one runs, the transparent
  pass starts from a copy of the opaque frame and a small pass after it
  marks how much see-through surfaces changed each pixel; MetalFX's
  temporal scaler reads it (macOS 14.4 and later), so moving particles and
  glass don't trail.
