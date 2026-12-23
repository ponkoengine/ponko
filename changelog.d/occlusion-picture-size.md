### Fixed
- Occlusion culling could leave out a model, an instance of a batch or a crowd
  character that was barely visible beside something nearer, towards the right
  and bottom edges of the picture, when the picture's width or height was not a
  multiple of the culling's tile size (8 pixels or more). The test looked up to
  one tile too far. Found by reading the code.
