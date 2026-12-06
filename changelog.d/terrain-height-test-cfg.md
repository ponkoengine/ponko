### Fixed
- The engine's library tests build again without the `3d` feature
  (`cargo test -p ponko --lib`, and the `test-features` lines that run it
  with default features): the terrain height slot test is 3D-only, like
  the methods it checks.
