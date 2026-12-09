### Fixed
- `Graphics::video_memory()` sets `shared` on a software adapter (lavapipe, SwiftShader,
  WARP) as on an integrated GPU: its memory is the computer's. Its video-memory GPU test
  checks the figures there and skips the growth check, which a software renderer can't show.
