### Changed

- A world origin shift (`ponko::origin::shift`) moves GPU-driven instance
  batch and cell records in place, with a compute dispatch, instead of
  uploading every record again. With 4,096 cells and 65,536 instances live,
  a shift took 22.7 ms and uploaded 6.3 MB; it now takes 0.94 ms and
  uploads nothing.
- A shift also carries the renderer's history over: temporal
  antialiasing, motion blur, temporal ambient occlusion and volumetric
  cloud history, motion vectors, the occlusion culling grid and the held
  far shadow cascades. The frame after a shift is no longer a camera cut.
