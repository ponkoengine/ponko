### Fixed
- A prefab saved from an entity that is attached to another one spawns free.
  The file kept the link with the parent's entity id: the prefab vanished
  where no entity had that id, and stuck to a stranger where one did.
- Editor: attaching a prefab instance to a parent is part of where it stands:
  not listed as an override, kept by **Revert all**, and not written by
  **Apply to prefab**, which hung every other instance on that parent.
