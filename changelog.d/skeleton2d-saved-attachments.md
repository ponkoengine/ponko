### Fixed
- Saves, scenes, prefabs, copies and undo keep what `set_attachment` put on a 2D
  skeleton (a sword in a hand, or nothing in a slot) and the mixes set with
  `set_ik_mix`: `Skeleton2D` has the fields `attachments` and `ik_mix`. A hot
  reload of the skeleton's file keeps them too, and its IK targets, for the slots
  and constraints that are still there by name.
