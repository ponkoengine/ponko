### Fixed
- 3D games in Safari on WebGPU no longer freeze, or lose the device, right
  after setup on a first visit. Safari compiles each pipeline in its GPU
  process, and a frame shown while about 15 seconds of compiling was queued
  ahead of it left the canvas stuck. Now, while the browser compiles, the
  engine draws offscreen and holds frames back until the GPU reports the work
  done. The console notes how long it waited. The upload timer also no longer
  maps its staging buffers on a browser's WebGPU, so they can't come back
  empty (`RangeError: Length out of range of buffer`).

### Added
- `web/smoke/safari.mjs`: plays the gallery's 3D pages in the Safari app on
  a Mac, each with a cold shader cache, and checks that each draws and keeps
  drawing (a windowed step of the `web-examples` check).
