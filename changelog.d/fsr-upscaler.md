<!-- area: Rendering -->
### Added
- `Upscaler::Fsr`: AMD FidelityFX Super Resolution 3.1's temporal upscaler,
  its shaders ported to WGSL, on every GPU with compute shaders (Vulkan,
  Direct3D 12, Metal). It reads the same jitter, motion, depth and reactive
  mask as MetalFX's temporal scaler and sharpens with RCAS; where compute
  shaders are missing the engine's temporal upscaler stands in.
  `GpuFeature::FsrUpscaling` reports it. C: `PONKO_UPSCALER_FSR`; C++:
  `ponko::upscaler::fsr`. The MIT notice is in `NOTICE`.
