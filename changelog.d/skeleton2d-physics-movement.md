### Added
- `Skeleton::physics_movement` scales how much of its entity's movement a 2D
  skeleton's physics constraints feel (1 by default, 0 turns it off; saved with
  the skeleton), and `Skeleton::moved` tells a `manual` skeleton how far it
  moved. C and C++: `ponko_ctx_skeleton2d_set_physics_movement`, `_moved` and
  `_reset_physics`.

### Changed
- 2D skeletons' physics constraints feel their entity's movement, as the guide
  says: capes, hair and tails trail behind a character that runs, jumps or
  turns, the right way round for flipped and scaled ones. Call `reset_physics`
  after a teleport.
