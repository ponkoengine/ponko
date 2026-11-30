### Added
- `ctx.gfx.set_italic_slant(degrees)` sets the angle italic text without an
  italic font leans at (`[i]` in rich text, `Ui::set_italic`), read back
  with `ctx.gfx.italic_slant()`. It starts at 12 degrees, as before, and is
  kept between 0 and 45; text is measured and drawn again when it changes.
  Rust-only for now.
- `TextParams::italic` (`with_italic(true)`) draws immediate-mode text
  (`draw_text_ex`) slanted, as `Ui::set_italic` does for a label. The text
  measures as upright.
