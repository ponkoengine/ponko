<!-- area: Rendering -->
### Fixed
- Terrain height map byte estimates now saturate at `u64::MAX` if the descriptor's dimensions exceed what the estimate can represent.
