### Fixed

- **Text no longer loses letters when a frame needs many glyphs.** The glyph
  atlas was one 1024 x 1024 texture: a screen of large Chinese or Japanese text
  lost the letters past it and drew the rest again every frame. It now adds
  pages as a frame needs them, up to 16 (64 MiB), and gives them back once
  they are unused. The atlas of `Text3D` grows the same way, up to 4096 x 4096.
  If text still doesn't fit, one warning says so.
