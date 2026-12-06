### Fixed
- The browser build's clippy line for the 3D renderer passes again: the
  stencil material pipelines' `Arc` is allowed to be non-`Send` on wasm, like
  the shader sets it shares with.
