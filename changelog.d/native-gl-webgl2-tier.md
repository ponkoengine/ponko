<!-- area: Rendering -->
### Fixed
- On native OpenGL (wgpu's `gl` backend, as on Linux without Vulkan) the
  engine opens its device with WebGL2's limits and draws as on WebGL2.
  Desktop OpenGL drivers report compute shaders, but wgpu's GL backend can't
  run the passes that need them: temporal antialiasing, ambient occlusion
  and occlusion culling failed to build their shaders (no depth texel loads
  in its shading language) and some compute and render-target passes ran
  past its 16 texture slots. They now take their WebGL2 fallbacks, and
  `Graphics::capabilities()` reports them unavailable there (issue #884).
