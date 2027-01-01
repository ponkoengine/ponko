# ponko_world

What physics, navigation, animation, scenes and the renderer of the
[Ponko](https://ponko.dev/) engine share of a world. A game doesn't depend on
this crate: `ponko` has everything in it, at the same paths.

- `hierarchy.rs` has parents and children, the update that moves children with
  their parents, and what is hidden or disabled with them (`hierarchy/switch.rs`).
  `attach.rs` has the links.
- `time.rs` is the clock: ticks, frames, pauses and slow motion.
- `events.rs` passes messages between systems.
- `collision.rs` has what 2D and 3D physics have in common: layers, surfaces,
  the kinds of bodies, the events of a touch. No physics engine is in here.
- `moving_platform.rs` is a platform on a fixed way, and `spatial.rs` the grid
  that finds who is near a point.

It knows components and numbers, never `Ctx`, a file or a GPU, so its tests
build in seconds:

```sh
cargo test -p ponko_world --features 3d
```
