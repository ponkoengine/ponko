<!-- area: Rendering -->
### Changed
- Mesh vertices take 36 bytes on the GPU instead of 48: the normal is kept
  as four signed bytes (`Snorm8x4`) and the second texture coordinates
  (`MeshData::uvs1`) as half floats, as most engines keep them. Meshes take
  a quarter less video memory, and every pass reads less per vertex.
  Positions and the first texture coordinates stay full floats.
- Replacing a GPU-driven instance cell with as many instances (and the same
  levels and options) writes its records where they are, instead of
  releasing and placing its pool ranges and views again.
- A 3D physics step looks only at the entities whose body components
  changed or were removed since the last step (through the world's change
  ticks), instead of comparing every body's components each step: a world
  of many still colliders costs nothing per step for them. The first step,
  and the first after a world load or a restored state, still looks at all.
- The physics step's parts show as profiling scopes (`physics3d/sync`,
  `stream`, `characters`, `vehicles`, `simulate`, `write_back`).
