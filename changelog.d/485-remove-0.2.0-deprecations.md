<!-- area: API and crate layout -->
### Breaking changes
- The `Ctx` shortcuts that forwarded to one service are removed: `dt`, `key_down`, `key_pressed`, `key_released`, `mouse_pos`, `draw`, `draw_text`, `load_texture`, `load_sound` and `play_sound`.
  0.2.0 deprecated them; each call has one spelling, on its service. `mouse_world`, `window_size`, `quit` and `random` stay on `Ctx`. C and C++ keep their flat names (`ctx.dt()`, `ponko_ctx_draw`): nothing changes there.
  Instead: call the service the deprecation warning named: `ctx.time.dt()`, `ctx.input.key_down(key)` (and `key_pressed`, `key_released`, `mouse_pos`), `ctx.gfx.draw`, `ctx.gfx.draw_text`, `ctx.gfx.load_texture`, `ctx.audio.load_sound` and `ctx.audio.play`.
  Before:
  ```rust
  let speed = 200.0 * ctx.dt();
  let crab = ctx.load_texture("crab.png");
  let jump = ctx.load_sound("jump.ogg");
  if ctx.key_pressed(Key::Space) {
      ctx.play_sound(jump);
  }
  ctx.draw(crab, ctx.mouse_pos());
  ctx.draw_text("Score", vec2(10.0, 10.0), 24.0, Color::WHITE);
  ```
  After:
  ```rust
  let speed = 200.0 * ctx.time.dt();
  let crab = ctx.gfx.load_texture("crab.png");
  let jump = ctx.audio.load_sound("jump.ogg");
  if ctx.input.key_pressed(Key::Space) {
      ctx.audio.play(jump);
  }
  let at = ctx.input.mouse_pos();
  ctx.gfx.draw(crab, at);
  ctx.gfx.draw_text("Score", vec2(10.0, 10.0), 24.0, Color::WHITE);
  # let _ = speed;
  ```
- The prelude's `Transform2D`, `Camera2D`, `Transform3D` and `Camera3D` aliases are removed.
  0.2.0 named the types after their module (`d2::Transform`, `d3::Camera`, ...) and kept the old names as deprecated aliases.
  Instead: import the module and use its names.
  Before:
  ```rust
  let t = Transform2D::at(vec2(10.0, 20.0));
  let cam: &Camera2D = &ctx.camera;
  ```
  After:
  ```rust
  # use ponko::d2;
  let t = d2::Transform::at(vec2(10.0, 20.0));
  let cam: &d2::Camera = &ctx.camera;
  # let _ = (t, cam);
  ```
- The `ponko::physics3d` module of 0.1 is removed.
  0.2.0 moved the 3D physics names into `ponko::d3` without the `3D` suffix and the systems into `ponko::systems`, and kept `ponko::physics3d` as deprecated aliases (`Physics3D`, `RigidBody3D`, `Collider3D`, `Shape3D`, `Velocity3D`, `Hit3D`, `QueryFilter3D`, `Joint3D` and its parts, `Character3D`, `Vehicle3D`, `Wheel3D`, `Ragdoll3D`, `ContactModifier3D`, `ContactPair3D`, `CollisionGroups`, `CollisionMesh`, `CollisionMeshData`, `ColliderFocus`, `FrictionCurve`, `RagdollBone`, `TerrainCollider`, `PHYSICS3D_HZ`, `step_physics3d`, `interpolate_physics3d` and their `_access` functions).
  Instead: use `ponko::d3::Physics`, `d3::RigidBody`, `d3::Collider`, ... (the same name without `3D`), `d3::Physics::HZ`, and `ponko::systems::step_physics3d` / `interpolate_physics3d`.
  Before:
  ```rust
  use ponko::physics3d::{Collider3D, RigidBody3D};
  world.spawn((RigidBody3D::dynamic(), Collider3D::sphere(0.5)));
  ```
  After:
  ```rust
  use ponko::d3::{Collider, RigidBody};
  world.spawn((RigidBody::dynamic(), Collider::sphere(0.5)));
  ```
- `ponko::d3` no longer re-exports the rendering, animation, particle and terrain types that moved out of it.
  0.2.0 gave them their topic modules and kept the `d3` names (`d3::Material`, `d3::Mesh`, `d3::Lighting`, `d3::Sky`, `d3::Post`, `d3::Shader`, `d3::ShadowMesh`, `d3::Animator`, `d3::AnimationClip`, `d3::Skeleton`, `d3::ParticleCurve`, `d3::TerrainTile`, `d3::TextureArray`, ...) as deprecated aliases. `use ponko::d3::*;` no longer brings them in.
  Instead: import them from `ponko::render`, `ponko::anim`, `ponko::particles` and `ponko::terrain`; `d3` keeps what is named after the dimension (`d3::Transform`, `d3::Camera`, `d3::MeshRenderer`, the physics).
  Before:
  ```rust
  use ponko::d3::{Animator, Lighting, Material, TerrainTile};
  ```
  After:
  ```rust
  use ponko::anim::Animator;
  use ponko::render::{Lighting, Material};
  use ponko::terrain::TerrainTile;
  ```
- `ponko::stream` and `ponko::terrain::CellStreamer` are removed.
  0.2.0 moved `Job` and `CellStreamer` to `ponko::streaming`, next to the asset streaming they work with.
  Instead: import them from `ponko::streaming`.
  Before:
  ```rust
  use ponko::stream::Job;
  use ponko::terrain::CellStreamer;
  ```
  After:
  ```rust
  use ponko::streaming::{CellStreamer, Job};
  ```
- `DrawParams::with_screen(bool)` is removed.
  0.2.0 deprecated it for `with_space`, which names the coordinates instead of a `bool`.
  Instead: `with_space(DrawSpace::Screen)` for window pixels (HUDs), `with_space(DrawSpace::World)` for world units through the camera.
  Before:
  ```rust
  let hud = DrawParams::default().with_screen(true);
  ```
  After:
  ```rust
  let hud = DrawParams::default().with_space(DrawSpace::Screen);
  # let _ = hud;
  ```
- `Input::start_scenario`, `Input::cancel_scenario` and `SceneSettings::quality_autotune_status(gfx)` are removed.
  0.2.0 deprecated them for the `Ctx` calls, which take the world, the clock and the graphics service themselves.
  Instead: `ctx.start_scenario(scenario)`, `ctx.cancel_scenario()` and `ctx.quality_autotune_status()`.
  Before:
  ```rust
  ctx.input.start_scenario(&mut ctx.world, &mut ctx.time, scenario);
  let status = ctx.scene3d.quality_autotune_status(&ctx.gfx);
  ```
  After:
  ```rust
  # let scenario = ponko::scenario::InputScenario::new();
  ctx.start_scenario(scenario);
  let status = ctx.quality_autotune_status();
  # let _ = status;
  ```
