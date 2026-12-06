<!-- area: Rendering -->
### Added
- Texture compute passes (`fn compute(c: Cell) -> vec4<f32>`) run on GPUs
  without compute shaders (WebGL2) as fragment passes, at both stages, with
  the same results: the same game code and WGSL, no `cfg`. The engine draws
  the pass over a scratch texture reading the target as it was, then draws
  it back, so passes reading their own neighbours, mipmapped targets and
  `read_render_target` work as on the compute path. It costs one more
  full-screen draw per pass. A GPU test compares a diffusion on both paths
  and against a CPU reference. What can't run as a fragment pass (barriers,
  workgroup or storage memory, atomics, `textureStore`, derivatives,
  implicit-level sampling, `discard`, ...) is an `ErrorKind::Shader` naming
  the construct there, and a warning on GPUs with compute shaders. The book's
  "Compute passes on WebGL2" lists the rules. The `compute` and
  `scene_compute` gallery demos now run on WebGL2, and the gallery check
  holds `compute` to moving there (a new optional `moves` field).

### Changed
- `Graphics::try_create_compute` no longer returns an error for a texture
  pass on WebGL2. Making a buffer compute pass there still succeeds and the
  pass still does nothing, now with a warning that says why. The `compute`
  entry of the GPU capability report says texture passes run as fragment
  passes.
