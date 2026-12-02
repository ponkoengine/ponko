<!-- area: Rendering -->
### Added
- `Upscaler::MetalFxSpatial`: on macOS, a frame drawn below the window's
  size (`Post::render_scale`) is scaled to it by Apple's MetalFX spatial
  scaler instead of the bilinear stretch, before the UI. MetalFX is loaded
  at run time; elsewhere, or on a GPU it doesn't support, the frame is
  stretched as before. `GpuFeature::MetalFxSpatialUpscaling` in
  `Graphics::gpu_capabilities` says whether it runs. C:
  `PONKO_UPSCALER_METALFX_SPATIAL`; C++: `ponko::upscaler::metalfx_spatial`.
- `examples/3d`: `RENDER_SCALE` and `UPSCALER` switches, and U cycles the
  upscalers.
