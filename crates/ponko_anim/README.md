# ponko_anim

Animation of the [Ponko](https://ponko.dev/) engine that doesn't draw: 2D
skeletons (bones, clips, constraints, Ponko's file format and Spine's), the
parts of the state machine that 2D and 3D animation share, and paths. A game doesn't
depend on this crate: `ponko::skeleton2d`, `ponko::anim` and `ponko::path` have
it, with what loads and draws skeletons beside it.

It knows entities and the engine's small types (`ponko_base`), so its tests
build in seconds:

```sh
cargo test -p ponko_anim
```
