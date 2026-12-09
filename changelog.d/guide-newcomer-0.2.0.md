### Changed
- The guide marks what a reader with 0.2.0 from crates.io doesn't have yet: every section and call that is only on `main` says "Not in 0.2.0" (MetalFX, FSR and DLSS upscaling, frame generation, large worlds and terrain, far cells, the road sweep, pipeline warm-up, material inputs, ambient particles, joysticks and force feedback, the water's glint, scaled display modes, italic text and others).
- C and C++: a first program built from the release archive, with a `CMakeLists.txt` and a one-line compiler command, and which archives 0.2.0 has (macOS arm64 and x86_64, Windows x86_64).
- Both tutorials say how to download their art without a clone of the repository. The 2D tutorial shows the `play_moved` helper its save test calls. The 3D tutorial says to replace the template's tests, which test the cube it removes.

### Fixed
- `scripts/first-run.py --window` saves the first game's picture as `assets/crab.png`, where the guide says and the engine looks. It wrote `crab.png` next to `Cargo.toml`, so the windowed run stopped at "not found in assets/".
- `ponko_image_diff` and `ponko_aseprite` have a README, so their crates.io pages say what they are and that games don't depend on them directly. They have none at 0.2.0; the pages change with the next release.
