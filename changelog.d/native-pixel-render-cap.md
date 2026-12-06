### Added

- Window settings can opt in to capping on-screen 3D rendering at the display's native pixel density in scaled modes. The cap composes with render scale and upscaling, and the UI retains its backing resolution. Rust, C and C++ expose native monitor dimensions. The log and performance HUD show backing, panel and 3D view sizes. (#768)
