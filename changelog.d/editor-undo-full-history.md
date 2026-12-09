### Fixed

- Editor: once the undo history held its 200 steps, a change made of several steps (reparenting a selection, a new child, reverting prefab or glTF overrides, keeping values from Play) was recorded as separate steps, and a refused reparent of several entities was no longer taken back. A change of more than 200 steps lost its first steps, so undo couldn't take it back completely. Such changes are one step again however full the history is.
