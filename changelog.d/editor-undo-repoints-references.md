### Fixed

- Editor: undoing a delete brought the entities back under new ids, but components of other entities that still named the old ids weren't updated. Delete a part of a prefab instance, then the instance, and undo both: the instance's part list named an entity that didn't exist, and the scene saved it that way, so the instance had lost a part for good. Undo now points such references at the entities that came back.
