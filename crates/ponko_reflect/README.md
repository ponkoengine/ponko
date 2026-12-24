# ponko_reflect

The core of the [Ponko](https://ponko.dev/) engine's reflection: components
and resources by name, as JSON. A game doesn't depend on this crate: `ponko`
has everything in it at `ponko::reflect`.

- `src/lib.rs` has the registry, and saving and loading a world.
- `src/shape.rs` and `src/schema.rs` say what a value may be, for tools.
- `src/hash.rs`, `src/capture.rs` and `src/migrate.rs` are the hash of a
  world, saving on another thread, and old saves.

It names no component. What a part of the engine adds to saves and schemas it
puts on the list of `src/parts.rs`, in its own file; how a sprite, a model or
a collider is written is in [src/reflect](../../src/reflect) of the engine.
