### Fixed
- Levels share the texture of a tileset with a margin or spacing. Each spawn
  of a level made a new one that despawning didn't free, so a game that changed
  rooms used more GPU memory with each one. With hot reload on, editing the
  tileset's image now updates it.
