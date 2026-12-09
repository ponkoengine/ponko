<!-- area: Rendering -->
### Fixed
- The offscreen GPU tests run on devices without texture view formats (OpenGL):
  their textures and renderers follow the device as the window's renderer
  does, instead of failing validation before they draw (issue #884).
