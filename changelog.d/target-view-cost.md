<!-- area: Rendering -->
### Changed
- Target cameras are recorded in parts of their own, a depth half and a
  colour half per camera, so several busy target cameras (planar
  reflections) are recorded on several cores instead of one.
- A collect-only target camera (`TargetCamera::collect_only`) keeps only its
  plain models up to date while it isn't drawn; what a drawn frame works
  out from scratch anyway (level of detail picks, terrain tiles, skinned
  models, lights, particles, decals) waits until it draws.
- Culling from what is kept skips whole blocks of models that no view
  draws and whose bound is out of every view, and a camera without shadow
  cascades (a target camera) no longer culls every model again when the sun
  turns.

### Added
- `PONKO_BENCH_FRAMES=<path.csv>` writes every measured frame of a
  benchmark as a CSV row, with its slowest system.

### Fixed
- `WindowService::state` (and `mode`, `current_monitor`) read the window
  from the system on every call, a few calls into its window manager that
  now and then waited tens of milliseconds on other programs; called a few
  times a frame, they gave single frames of 30 to 40 ms. The state is read
  again after the window changed (an event or a request) and at least
  every five seconds.
- A benchmark's slowest frames, and a trace's frames, were listed with the
  next frame's work: a frame's length is measured when the next one starts.
