<!-- area: Rendering -->
### Fixed
- `Graphics::warm_render_pipelines` (and its budgeted and listed forms) also
  builds auto exposure's metering passes, so a game that turns
  `AutoExposure` on mid-session no longer builds them in that frame (a
  hitch of tens of milliseconds on some drivers). A frame that still builds
  them (auto exposure on before warming) now counts them in
  `RenderStats::pipelines_built`.
