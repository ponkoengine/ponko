### Fixed
- Camera-relative rendering (`Graphics::set_camera_relative`) now covers
  particles, ribbons and trails, 3D text, `ctx.debug`'s 3D lines and labels,
  and screen-space reflections (#1018). Far from zero they no longer swim
  or snap to the `f32` grid: they are built measured from the render origin
  (particles, ribbons, trails and text on the CPU, debug lines in their
  vertex shader) and drawn with the camera measured from it, and the
  reflections rebuild positions from the depth measured from it. Ambient
  occlusion already did; a test now holds it to that. Nothing changes with
  it off.
