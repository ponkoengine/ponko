<!-- area: Assets, scenes and saves -->
### Fixed
- A prefab override, `set_json` and `set_resource_json` can change an enum to
  another variant with data (a `Collider`'s circle to a `Rect`, a game's
  `Ai::Patrol { .. }` to `Ai::Chase { .. }`). The old and the new variant were
  merged into one object, which failed with "expected map with a single key".
