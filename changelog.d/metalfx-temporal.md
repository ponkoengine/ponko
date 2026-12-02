<!-- area: Rendering -->
### Added
- `Upscaler::MetalFxTemporal`: on macOS, Apple's MetalFX temporal scaler
  rebuilds the window's resolution from the jittered frame, its depth and
  motion, and the frames before, replacing the antialiasing. Elsewhere, on
  an unsupported GPU or outside its scale range, the engine's temporal
  upscaler takes over. `GpuFeature::MetalFxTemporalUpscaling` and
  `GpuCapabilities::metalfx_temporal_render_scale` (`RenderScaleRange`)
  report it. C: `PONKO_UPSCALER_METALFX_TEMPORAL`; C++:
  `ponko::upscaler::metalfx_temporal`.
