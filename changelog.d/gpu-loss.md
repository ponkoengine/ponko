<!-- area: Rendering -->
### Added
- `WindowEvent::GpuLost(reason)` tells a game that its GPU can't draw any more:
  the driver crashed or was reset, the GPU was removed or ran out of memory,
  or the window's surface is gone for good. Frame systems see it in one last
  frame, to save. In C it is `PONKO_WINDOW_EVENT_GPU_LOST`, in C++ `gpu_lost`.
- `ErrorKind::GpuLost` (C: `PONKO_ERROR_GPU_LOST`), the error a run ends with
  after that event.

### Changed
- A GPU error no longer reaches wgpu's own panic: a call the GPU refuses panics
  with the resource's name and what to look at, and running out of GPU memory
  ends the run as a lost GPU does, naming the resource that didn't fit.

### Fixed
- Losing the GPU on a desktop froze the window on its last frame with no word.
  The loss is logged with the driver's reason, the game gets
  `WindowEvent::GpuLost`, and the run ends with an error and a crash report.
- A window surface that can't be made again ends the run the same way instead
  of panicking in the middle of a frame.
