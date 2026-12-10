<!-- area: Development and releases -->
### Fixed
- A frame's allocation count in the profiler (`PerfReport`, the HUD and
  allocation budgets) now covers the whole frame. It started after the
  retained UI's update, 3D UI panels and touch controls at the start of
  the frame, so what those allocated was never counted.
