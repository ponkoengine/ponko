<!-- area: Rendering -->
### Fixed
- MetalFX upscaling (`Upscaler::MetalFxSpatial`, `Upscaler::MetalFxTemporal`)
  and frame generation on macOS no longer hold two of wgpu's texture guards
  at once. A debug build panicked on the first upscaled or generated frame
  ("attempted to acquire a snatch lock recursively"), and a release build
  could deadlock when another thread destroyed a buffer or texture meanwhile.
  Each Metal texture is now taken on its own and retained, before the
  command buffer is opened.
- Paced presentation (frame generation on macOS) lets go of the window
  surface's native object before it makes its wgpu texture.
