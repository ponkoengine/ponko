### Fixed
- Terrain window: holding the paint brush ends at full weight for its layer,
  and a stroke does the same at any frame rate. Small steps were lost to
  rounding, so painting stopped short, the more so on a fast display, and a
  weak Raise, Lower or Smooth did nothing.
