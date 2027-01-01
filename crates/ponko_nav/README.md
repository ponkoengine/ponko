# ponko_nav

How the units of a [Ponko](https://ponko.dev/) game find their way and make up
their minds. A game doesn't depend on this crate: `ponko` has everything in it,
in `ponko::flow`, `ponko::nav`, `ponko::ai`, `ponko::d2` and `ponko::d3`.

- `flow.rs` has the grid and the flow fields over it, `nav2d.rs` the agents
  that walk over it by themselves.
- `nav3d/` has the navigation meshes (feature `navmesh`): baking them, looking
  for ways, obstacles that carve them, doors and ladders, and the crowd.
- `formation.rs` finds a place for each of a group, and `orders.rs` follows an
  order until everyone is there.
- `ai/` has behaviour trees, blackboards and utility scores.

It knows components and numbers, never `Ctx`, a file or a GPU. What it takes
from the engine (the colliders of a level, a mesh, a tile map) comes through
small hidden traits that `ponko` implements. So its tests build in seconds:

```sh
cargo test -p ponko_nav --features navmesh
```
