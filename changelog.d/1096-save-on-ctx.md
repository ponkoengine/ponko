<!-- area: Assets, scenes and saves -->
### Breaking changes
- Saving a world, a scene or a prefab is on `ctx`, next to loading it.
  `Storage::save_world`, `save_world_in_background` and `save_world_by_region`, and `Assets::save_scene` and `save_prefab`, took the world as an argument; `Ctx` has the world. Files and slots are the same.
  Instead: call `ctx.save_world(slot)`, `ctx.save_world_in_background(slot)`, `ctx.save_world_by_region(slot)`, `ctx.save_scene(path)` and `ctx.save_prefab(entity, path)`. To save a world of your own, make it the context's world first (`ctx.world = world`).
  Before:
  ```rust
  ctx.storage.save_world(&ctx.world, "slot1")?;
  ctx.load_world("slot1")?;
  ctx.assets.save_scene(&ctx.world, "levels/beach.json")?;
  ```
  After:
  ```rust
  ctx.save_world("slot1")?;
  ctx.load_world("slot1")?;
  ctx.save_scene("levels/beach.json")?;
  ```
- `Ctx::load_scene_lockstep` is removed.
  It was `load_scene` under another name; the rules in a lockstep session are those of `load_scene`.
  Instead: call `ctx.load_scene(path)`.
  Before:
  ```rust
  ctx.load_scene_lockstep("levels/two.json")?;
  ```
  After:
  ```rust
  ctx.load_scene("levels/two.json")?;
  ```
