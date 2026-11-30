<!-- area: Rendering -->
### Changed
- The main view's model collection follows the world's change detection:
  a frame looks only at the models whose components were written since
  the last frame (and at those that lost a component), and when only the
  views moved it culls every model again from what it keeps, without
  going through the ECS. A still world of hundreds of thousands of static
  models costs next to nothing to collect. The collection turns on change
  tracking of the components it reads (`Transform3D`, `Model` and the
  optional ones a model is drawn with); the game loop keeps removal logs
  until the main view has read them.

### Added
- `World::history_start()` (ECS): the oldest tick from which removal
  logs and change stamps are complete.
