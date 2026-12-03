<!-- area: Rendering -->
### Added
- Cargo feature `dlss` (experimental, untested on supported hardware):
  `GpuFeature::DlssSuperResolution` says whether NVIDIA DLSS Super
  Resolution can run (Direct3D 12, NVIDIA NGX, an RTX GPU). The build reads
  NVIDIA's DLSS SDK from `PONKO_DLSS_SDK`; nothing of NVIDIA's is in the
  repository or shipped. `examples/dlss_probe.rs` prints what it reports.
  The book lists what a game using it must do under NVIDIA's licence.
