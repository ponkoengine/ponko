# ponko_render

The renderer of the [Ponko](https://ponko.dev/) engine: sprite batches, 3D
models, light, shadows and effects, with [wgpu](https://wgpu.rs/). A game
doesn't depend on this crate: `ponko` has everything in it under the paths the
guide names (`ponko::render::MaterialDesc`, `ponko::d3::Post`).

- `src/render` talks to the GPU: devices, pipelines, passes, shaders.
- `src/three` is what a 3D scene is made of (meshes, materials, lights,
  skeletons, crowds, terrain tiles) and what is collected of it each frame.
- `src/light2d.rs`, `src/post2d.rs` and `src/sprite_material.rs` are 2D light,
  2D effects and sprite shaders.

It knows components and numbers, not games: it never sees `Ctx`, `Graphics` or
a window's events. What loads files, spawns scenes and holds the handles is in
the engine, in the file of the same name (`src/three/crowd.rs` there has the
methods of `Graphics` for the crowds of `src/three/crowd.rs` here).
