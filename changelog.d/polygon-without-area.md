### Fixed
- A 2D polygon collider whose corners span no area (in a scene, a prefab, a
  save or from `Collider::polygon`) no longer stops the game: it touches next
  to nothing, and an error names the entity.
