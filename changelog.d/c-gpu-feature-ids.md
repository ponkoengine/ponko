### Added

- C and C++: the GPU feature queries (`ponko_ctx_gpu_feature`, `ponko_gpu_tier_feature`, `ctx.gpu_has`, `ponko::gpu_tier_has`) take the MetalFX spatial and temporal upscalers, frame generation, FSR upscaling and DLSS Super Resolution detection, as `PonkoGpuFeature` values 13 to 17 (`ponko::gpu_feature::metalfx_spatial_upscaling` and so on).

### Fixed

- C and C++: the `PonkoGpuFeature` IDs no longer follow the order of the Rust `GpuFeature` list. They are pinned (0 to 12 keep their numbers, new features are appended), so an ID the C header doesn't declare is refused with `PONKO_INVALID_ARGUMENT` instead of reaching a different feature.
