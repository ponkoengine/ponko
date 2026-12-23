### Added

- `Game::level_class("Coin", |e, object| ...)` says once what the objects of a
  class in Tiled and LDtk levels become. It holds for every level, for prefab
  objects too, and again when a level file is saved while the game runs.
  `object.text("to")`, `f32`, `i64`, `bool` and `color` read the properties set
  in the level editor; a missing or wrong one is an error that names the level,
  the object and the property. In debug builds, a class nobody registered is
  printed once with the name it is close to. The 2D tutorial, `level` and
  `ember_hop` use it instead of comparing class names. (#1325)
