<!-- area: Rendering -->
### Added

- `GpuFeature::all()` returns every feature as a `&'static [GpuFeature]`, in the order of the capability report. It is a slice, so a release can add features without changing its type.
