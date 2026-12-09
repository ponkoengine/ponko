<!-- area: Rendering -->
### Added
- `PONKO_HDR_ENCODING=scrgb|pq|extended-srgb|sdr` pins the encoding HDR
  output may take when the window opens, so one path (HDR10 with its
  metadata, or the SDR fallback) can be checked on a real display without
  a test build. Unset, the renderer picks as before.

### Fixed
- HDR output at a headroom of 1 (macOS reports it at startup, while idle
  and on displays without EDR) clips to white as SDR does. It drew the
  SDR curve into the float frame image unclamped, and the antialiased
  edges of a bright model reached 33 times SDR white on a Liquid Retina
  XDR next to a highlight at 1.0. At any headroom an edge now stays within
  white, and above white within the model's highlight in proportion to its
  coverage. SDR output is unchanged.
- HDR output in PQ on macOS: UI and paper white now sit at the system's
  SDR white. They were written at `paper_white_nits` (200), which macOS
  composited at twice SDR white; the HDR10 metadata follows in the same nits.
