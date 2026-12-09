### Fixed

- Editor control methods: `editor.transform` and `editor.drag` took a move, turn or scale whose result an `f32` can't hold (a translate of 1e39, or two scales of 1e30), and gave the entity an infinite transform. The scene then saved with `null` in it, reported as saved, and failed to open again. Such an edit is now refused and changes nothing, and point and vector parameters (`at`, `translate`, `from`, ...) too large for an `f32` are refused up front.
