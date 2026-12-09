### Added
- Camera-relative rendering (`Graphics::set_camera_relative`, #738): the
  main view is drawn from a render origin near the camera (its x and z on a
  1,024 m grid), so a scene far from zero draws as steadily as the same
  scene at zero. Each vertex shader subtracts the origin from the model's
  translation. The frame's matrices, lights, decals, probes, shadow views,
  volumetric clouds and temporal history are restated from it on the CPU.
  Material shaders read it as `ponko_render_origin()`, and the terrain and
  water shaders add it back for their world-fixed patterns. It is off by
  default, and nothing changes with it off.
