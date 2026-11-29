### Added
- Italic text without an italic font file. Rich text has `[i]…[/i]`: it uses
  the font named `italic` (`Ui::set_inline_font`) when there is one, and
  otherwise slants the run's own font about 12 degrees to the right from the
  baseline, as `[b]` draws a font heavier when no font is named `bold`. The
  two combine (`[b][i]…[/i][/b]`), and a font asked for inside italics is
  slanted too. `Ui::set_italic(id, true)` (`.italic()` on a builder, read
  back with `Ui::is_italic`) does the same for a whole label, button caption,
  toggle or text input, rich or plain. Slanted glyphs are rasterized larger,
  sheared and averaged down, so they are as smooth as upright ones and are
  drawn like any other glyph. A slanted run measures wider by the lean of
  its last letter (the slant over half the font size), and wraps in the room
  that leaves. Rust-only for now.

### Changed
- `[i]` and `[/i]` in a rich node's text are markup now, as `[b]` is; write
  `[[i]` to show the brackets.
