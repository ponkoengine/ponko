### Fixed
- A development build no longer stops with "invalid 3d frame: target camera
  depth is a Depth24PlusStencil8 texture, declared as Depth32Float" when a
  material with a stencil and a target camera are in the same frame: the
  frame check expects the target camera's depth in the scene depth's
  format, which is how it is made.
