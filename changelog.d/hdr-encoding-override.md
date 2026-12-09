<!-- area: Rendering -->
### Added
- `PONKO_HDR_ENCODING=scrgb|pq|extended-srgb|sdr` pins the encoding HDR
  output may take when the window opens, so one path (HDR10 with its
  metadata, or the SDR fallback) can be checked on a real display without
  a test build. Unset, the renderer picks as before.
