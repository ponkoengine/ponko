<!-- area: Rendering -->
### Breaking changes
- `GpuFeature::ALL` is removed.
  Its type is an array of a fixed length, `[GpuFeature; 13]`, so every new feature (MetalFX, frame generation, FSR, DLSS) would have changed it.
  Instead: use `GpuFeature::all()`, a `&'static [GpuFeature]` of every feature in the report's order. It starts with the same thirteen.
  Before:
  ```rust
  use ponko::render::GpuFeature;
  for feature in GpuFeature::ALL {
      println!("{feature:?}");
  }
  ```
  After:
  ```rust
  use ponko::render::GpuFeature;
  for feature in GpuFeature::all() {
      println!("{feature:?}");
  }
  ```
