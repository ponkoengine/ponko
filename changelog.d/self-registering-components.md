<!-- area: ECS and systems -->
### Added
- Components reflect themselves: a type without generics that derives
  `Component`, `Serialize` and `Deserialize` is in saves, prefabs, the
  inspector and the agent tools of every game, on every platform, without
  `ctx.world.reflect::<T>()` in setup. `#[component(no_reflect)]` keeps one
  out, `#[component(name = "..")]` gives it another name there, and
  `World::reflect_as::<T>("..")` names a type from another crate.
- A save that leaves out components says so in the log, once for each, with
  the reason and what to do.
- `Brain`, `Blackboard`, `ReflectionProbe` and `ReflectionRefresh` are
  reflected in every game.

### Breaking changes
- Every component with serde's derives is in saves, tools and `world_hash`.
  One that was left out because the game never called `reflect` for it is in
  now, and lockstep peers compare it.
  Instead: mark a component that must stay out, such as one that differs
  between peers, with `#[component(no_reflect)]`.
  Before:
  ```rust
  #[derive(Component, serde::Serialize, serde::Deserialize)]
  struct CameraShake(f32);
  ```
  After:
  ```rust
  #[derive(Component, serde::Serialize, serde::Deserialize)]
  #[component(no_reflect)]
  struct CameraShake(f32);
  ```
- Two components of one name are a `ReflectError::NameClash` where the name is used.
  A game's own `Velocity` with serde's derives meets the engine's when
  `.physics()` is on, for example; a save with either of them fails and names both.
  Instead: give one another name with `#[component(name = "..")]`.
  Before:
  ```rust
  #[derive(Component, serde::Serialize, serde::Deserialize)]
  struct Velocity(Vec2);
  ```
  After:
  ```rust
  #[derive(Component, serde::Serialize, serde::Deserialize)]
  #[component(name = "WalkVelocity")]
  struct Velocity(Vec2);
  ```
- `Assets::scene_asset_field::<T>` takes a component.
  `T` was any type; only a component's name can be in a scene.
  Instead: name the component that has the field.
  Before:
  ```rust
  ctx.assets.scene_asset_field::<ItemData>("icon", load);
  ```
  After:
  ```rust
  # #[derive(Component, serde::Serialize, serde::Deserialize)]
  # struct ShopItem { icon: String }
  # fn f(ctx: &mut Ctx) {
  ctx.assets.scene_asset_field::<ShopItem>("icon", |ctx, name| ctx.gfx.try_load_texture(name).map(drop));
  # }
  ```
