<!-- area: Rendering -->
### Fixed
- A pass taken off `ctx.scene3d.passes` (a compute pass of either stage, a
  screen or target effect, a target camera) no longer runs one more frame
  when the scene has nothing else 3D in it (no meshes, particles, lines or
  3D text), as compute shaders or as WebGL2 fragment passes. The frame
  was skipped, so the renderer drew the last frame's lists again; a scene
  that just emptied is now prepared once, empty, to take them back.
