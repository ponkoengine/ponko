### Fixed

- Editor: a number too large for its field (1e39 typed into an `f32`, such as a position or a component's value) became infinite. Saves write infinity as `null`, so the scene (and Stop's snapshot of the world at Play) could no longer be loaded. The editor and its control methods now refuse such a value with a message naming the field, and the field keeps its value.
