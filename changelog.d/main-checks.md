### Added
- C and C++: `PonkoLightingEx` version 2 has `shadow_strength`;
  `PonkoPostEx` version 6 has auto exposure's response
  (`auto_exposure_neutral_band`, `auto_exposure_correction`,
  `auto_exposure_proportional`); `PonkoWindowPropertiesEx` and
  `PonkoWindowStateEx` version 2 have `maximized`, set with
  `ponko_ctx_window_set_maximized` (C++ `ctx.window_set_maximized`).
- C and C++: `PonkoGpuFeature` has the five features added since
  0.2.0-rc.1 (`PONKO_GPU_FEATURE_METALFX_SPATIAL_UPSCALING`,
  `..._METALFX_TEMPORAL_UPSCALING`, `..._FRAME_GENERATION`,
  `..._FSR_UPSCALING`, `..._DLSS_SUPER_RESOLUTION`; C++ `gpu_feature::...`).
- `Post::auto_exposure_target`: auto exposure's target with the post
  settings' response.
- A `clippy-desktop` job in `scripts/checks.yml` lints the code only macOS
  and Windows compile.

### Changed
- The neutral band, correction and proportional speed of auto exposure
  live in `Post::auto_exposure_response` (`AutoExposureResponse`), not in
  `AutoExposure`, which stays as 0.2.0-rc.1 had it: code that builds an
  `AutoExposure` with all its fields keeps compiling.
- MetalFX's temporal render scales are read with
  `Graphics::metalfx_temporal_render_scale`, not a new `GpuCapabilities` field,
  so `GpuCapabilities` keeps the fields it had in 0.2.0-rc.1. The C GPU
  report's JSON keeps its `metalfx_temporal_render_scale` key.
- `scripts/semver-checks.py` counts `ponko_ffi`'s versioned descriptors
  growing at their end and C enums gaining values after their last one as
  C ABI growth, not as breaks, and removing a struct field that the last
  release tag never had as no break of any release (MAINTAINING.md,
  "Semver checks").
- `scripts/run-checks.py` refuses a Python older than 3.11 and says how to
  run it; the scripts need 3.11 (`tomllib`), not 3.10 as the guide said.

### Fixed
- `main` passes its own checks again: clippy with `-D warnings` on macOS
  (including two lints new in clippy 1.100), the unsafe code inventory
  (DLSS detection), C ABI coverage of the settings added since 0.2.0-rc.1,
  and the API snapshots.
