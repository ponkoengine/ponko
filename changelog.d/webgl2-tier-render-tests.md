<!-- area: Development and releases -->
### Fixed
- The offscreen render tests pass under `PONKO_GPU_TIER=webgl2` again: the
  ones that asserted what a compute-capable desktop device does (the
  sky kit's volumetric clouds, crowds and instance cells on the GPU path,
  TAA history, MetalFX's temporal scaler, the screen reflections the
  allocation budget's control turns on, the water kit's GPU FFT, the CPU
  route of instance batches and cells) skip with
  the reason or expect the tier's own path. The split-screen spot light
  test sizes the lights' shadow atlas within the device's largest texture
  as a game's frame does, so it now draws (and passes) on the `baseline`
  and `webgl2` tiers, and the video memory test's probe texture fits a
  2048-texel limit.
