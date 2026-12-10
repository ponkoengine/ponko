<!-- area: Rendering -->
### Fixed
- On native OpenGL the 3D frame is drawn with one sample, as in a browser's
  WebGL2: wgpu's GL backend can't make the frame's multisampled textures
  there (`glTexStorage2DMultisample` is given a plain 2D target), so the
  depth attachment was incomplete and every 3D draw failed, leaving the
  frame black. A renderer made with more samples on OpenGL now draws with
  one too (issue #884).
