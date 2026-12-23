### Fixed
- `CollisionStopped` is sent, in 2D and 3D, when a touching body is despawned
  or loses its body or collider, with the ids the two entities had: a counter
  on a pressure plate or in a damage zone no longer gets stuck.
- Changing a setting of a body, collider or character (friction, mass, size,
  a crouching character's height) updates it in place. It no longer sends a
  second `CollisionStarted` for what it already touches, and in 3D it no
  longer throws a moving body back by up to one physics step.
