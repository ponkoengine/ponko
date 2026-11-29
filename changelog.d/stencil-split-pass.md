### Fixed

- Rendering: a transparent material's stencil writes now take effect while a
  transparent material that reads the scene (refraction, depth fades) is on
  screen. The split transparent pass attached the depth read-only, stencil
  included, so `Stencil::once` on such a frame blended overlapping layers
  twice. That pass now samples a copy of the scene depth in those frames
  and writes the stencil. WebGL2 and OpenGL ES keep the read-only pass.
