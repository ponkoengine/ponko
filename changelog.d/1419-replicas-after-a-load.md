### Fixed
- A replication client that loads a level while connected keeps the server's
  things: their copies are put back at once from the state last received, also
  those that never change, and the player's own character is predicted on. An
  update or a despawn from the server no longer lands on the level's own
  entity that got a copy's old id.

### Added
- `World::clears` counts how often a world was cleared or reset, for code that
  keeps entities and has to notice that they are gone.
