<!-- area: Rendering -->
### Added

- `GpuFeature::all()` returns every feature as a `&'static [GpuFeature]`, in the order of the capability report. It is a slice, so a release can add features without changing its type.

### Deprecated

- `GpuFeature::ALL` is deprecated since 0.2.1 and is again the `[GpuFeature; 13]` it was in 0.2.0: it lists the thirteen features of that release, not the ones added since (MetalFX, frame generation, FSR, DLSS). Use `GpuFeature::all()`. The const goes in the release that removes what 0.2.0 deprecated (#485).
