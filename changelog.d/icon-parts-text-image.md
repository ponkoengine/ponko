<!-- area: Rendering -->
### Added
- `Icon::parts` and `IconPart` (with `Icon::with_part`): more meshes drawn
  in an item icon with the main one, each placed by its transform, all
  framed together.
- `Graphics::text_image` (and `TextImage`): a string drawn into an RGBA
  image of its own, to make a texture of words: a label on a box, a sign,
  writing baked into an icon. `Text::rasterize_text` gives the coverage.
