# ponko_physics

How things fall, bounce and stop in a [Ponko](https://ponko.dev/) game. A game
doesn't depend on this crate: `ponko` has everything in it, in `ponko::d2`,
`ponko::d3` and `ctx.physics`, `ctx.physics3d`. The simulation is
[rapier](https://rapier.rs/)'s; here are the components and what a game asks.

- `physics2d/` (feature `2d`) and `physics3d/` (feature `3d`) are made alike:
  `mod.rs` has the bodies, the colliders and the step, `query.rs` the rays and
  the shapes, `character.rs` who walks, `joints.rs` what holds together,
  `state.rs` the copy for going back, `level.rs` the level on its own.
- 2D also has `one_way.rs`; 3D has cars (`car.rs`, `vehicle.rs`), ragdolls,
  hit zones, conveyors (`contacts.rs`) and colliders that come and go with who
  is near (`streaming.rs`).
- `links.rs` finds the body of an entity, `walls.rs` tells sound what is in its
  way, and `pair.rs` has what is said of two bodies that don't touch.

It knows a world, its events and numbers, never `Ctx`, a file or a GPU. So its
tests build in seconds:

```sh
cargo test -p ponko_physics --features 2d,3d
```
