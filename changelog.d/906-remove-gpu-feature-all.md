<!-- area: Rendering -->
### Breaking changes
- `GpuFeature::ALL` is removed.
  0.2.1 deprecated it: it was frozen at the thirteen features of 0.2.0 and missed every feature added since (MetalFX, frame generation, FSR, DLSS). An item deprecated during 0.2.x goes in 0.3.0 (STABILITY.md, "Deprecation").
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
