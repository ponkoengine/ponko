<!-- area: Assets, scenes and saves -->
### Fixed
- After a load, a reference to an entity the save doesn't hold (it had
  `NotSaved`, or was despawned before the save) stays dead. The next entity
  spawned could get the same id: a turret then aimed at it, and
  `despawn_prefab` of a loaded prefab that had lost a part despawned it.
