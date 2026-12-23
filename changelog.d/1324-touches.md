### Added
- `ctx.touched_by::<Coin>(player)` gives everything with a `Coin` the player
  began to touch, and `ctx.touches::<Bullet, Enemy>()` every pair of the two,
  always in this order, in 2D and 3D. The loop may change the world: an entity
  despawned in the loop, or before it in the same tick, is left out (#1324).
- `CollisionStarted` and `CollisionStopped` have `other(entity)`, the entity on
  the other side, and `involves(entity)`.
