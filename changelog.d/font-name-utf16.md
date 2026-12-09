### Fixed
- A font file whose full name (name ID 4) isn't UTF-16 (an odd length, or a
  lone surrogate) is a `Decode` error ("its name table's full name isn't
  UTF-16") instead of reaching fontdue, which decodes that name unchecked:
  it panicked on such a file, and in a release build could build an invalid
  `char` (undefined behaviour). This covers every way a font loads
  (`Graphics::load_font`, `Text::add_font`, `add_font_at`, `replace_font`)
  and so fonts from mods and downloads. Found by the new fuzz target `font`.
