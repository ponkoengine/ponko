<!-- area: Rendering -->
### Fixed
- Bloom's halo now spreads over the flat sky's background (the clear color,
  with `sky.atmosphere` off) as it does over models, falling off smoothly
  with distance. Before, the post pass kept background pixels at the exact
  clear color and dropped the halo there, so a glowing object had no glow
  around it and only the silhouettes of models next to it lit up, as a bright
  outline (#823). Model pixels are unchanged, and background pixels the halo
  doesn't reach keep the exact clear color.
