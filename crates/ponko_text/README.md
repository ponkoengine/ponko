# ponko_text

The text of the [Ponko](https://ponko.dev/) engine: fonts, line breaking,
shaping and the glyph atlas. A game doesn't depend on this crate: `ponko` has
everything in it at `ponko::text` and `ponko::locale`.

- `src/text.rs` is `Text`: the loaded fonts with their fallbacks, measuring and
  laying out, and the glyphs as they are drawn. Its public types say how a game
  wants a text (`TextParams`, `TextAlign`, `TextOutline`).
- `src/text/shape.rs` lays out scripts that need it (feature `text-shaping`):
  ligatures, joined letters, right-to-left lines and where a line may break.
- `src/text/atlas.rs` places glyphs on the pages of the atlas,
  `src/text/edge.rs` makes the outlines and shadows around them, and
  `src/text/outline.rs` draws glyphs that only have a number.
- `src/locale.rs` has the string tables of a game's languages with their plurals and
  numbers; the engine's own words are in `lang/`.
- `src/text/system.rs` finds the fonts of the computer (feature `system-fonts`).

It knows no GPU, asset folder or UI. What draws text, loads a font by name is
the engine's ([src/text2d.rs](../../src/text2d.rs)); rich text is
[ponko_ui](../ponko_ui/README.md)'s.
