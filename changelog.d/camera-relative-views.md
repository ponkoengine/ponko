### Fixed
- Camera-relative rendering (`Graphics::set_camera_relative`) now covers
  target cameras, window views (split screen) and global illumination's
  probe views, with everything drawn in them (#1018). Each target camera
  and window view is measured from a render origin near its own camera,
  and the probe views from the main view's, so far from zero they draw as
  the same scene does at zero instead of snapping to the `f32` grid.
  Nothing changes with it off.
- With camera-relative rendering on, bounced light from global
  illumination (`Lighting::gi`) is lit again away from zero: the probe grid's
  corner was moved by the render origin in metres although it is kept in
  probe cells, so every surface looked up the wrong probes (or none) and
  went dark or wrongly tinted. It now matches the scene at zero, 200 km
  and 1,000 km out.
- A `d3::NavMesh` is now baked measured from the middle of its sources (on
  a 1,024 m grid), so crowd agents with `avoidance` walk 200 km or
  1,000 km out as they do at zero; before, the crowd stepped in `f32` that
  far out and picked other ways round, or stalled. Queries, agents and
  obstacles still take and give the game's coordinates. Saved navmesh
  files are format version 2 (with the mesh's zero); version 1 files
  still load.
