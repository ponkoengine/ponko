<!-- area: Rendering -->
### Added
- `Graphics::update_texture_region` and `try_update_texture_region`:
  replace a block of a texture's pixels, uploading only that block (its
  mipmaps are remade with the next frame), for a large texture of which a
  little changes each frame.
