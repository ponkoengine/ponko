<!-- area: Rendering -->

### Fixed
- Instance batches can sample an icon's render target on the frame that draws
  the icon. Icon views draw their own models and leave out the game's
  instance batches and crowds.
