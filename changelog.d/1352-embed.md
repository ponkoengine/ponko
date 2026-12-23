### Added
- Feature `embed`: a game drawn inside another program's window
  (`ponko::embed`). `Game::embed` runs a game on a GPU device the host
  opened with `embed::device_descriptor`, `Embedded::frame` draws it into a
  texture, and `Embedded::view` is what the host shows. For editors and
  tools with an engine view in them.
- Built-in shapes to load by name without a file: the textures
  `shape:square`, `shape:circle` and `shape:triangle`
  (`assets::BUILT_IN_TEXTURES`) and the meshes `shape:cube`,
  `shape:sphere`, `shape:plane`, `shape:cylinder`, `shape:cone` and
  `shape:capsule` (`assets::BUILT_IN_MESHES`). Scenes name them like any
  other asset.
- `Graphics::mesh_bounds` gives the sphere a mesh fits in.
- `reflect::component_list` lists the reflected components and resources
  with their JSON Schemas and default values. A game run with
  `PONKO_COMPONENTS=<file>` writes it there without opening a window.
