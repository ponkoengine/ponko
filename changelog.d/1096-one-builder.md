<!-- area: API and crate layout -->
### Breaking changes
- `Game::run` and `Game::try_run` take no closure: startup code goes in `Game::setup`.
  There is one builder and one way to start it. `setup` accepts what `run` did, a closure that may return another one to run every frame, and can be called several times.
  Instead: write `.setup(closure).run()`, and `.run()` where the closure was empty.
  Before:
  ```rust
  Game::new("My Game", 800, 600).run(|ctx| {
      let crab = ctx.gfx.load_texture("crab.png");
      move |ctx: &mut Ctx| ctx.gfx.draw(crab, vec2(400.0, 300.0))
  });
  ```
  After:
  ```rust
  Game::new("My Game", 800, 600)
      .setup(|ctx| {
          let crab = ctx.gfx.load_texture("crab.png");
          move |ctx: &mut Ctx| ctx.gfx.draw(crab, vec2(400.0, 300.0))
      })
      .run();
  ```
- `ConfiguredGame` and `Game::configured` are removed.
  `Game::setup` and `Game::try_setup` return the `Game`, so systems, settings and setups come in any order.
  Instead: write `Game` for the type and leave `.configured()` out.
  Before:
  ```rust
  fn game() -> ConfiguredGame {
      Game::new("Crabs", 800, 600).sim_system(movement).setup(setup)
  }
  ```
  After:
  ```rust
  fn game() -> Game {
      Game::new("Crabs", 800, 600).setup(setup).sim_system(movement)
  }
  # fn setup(_ctx: &mut Ctx) {}
  # fn movement(_ctx: &mut Ctx) {}
  ```
- The headless runners take no closure; the forms with one end in `_with`.
  `run_headless(ticks)`, `try_run_headless(ticks)`, `profile_headless(warmup, ticks)` and `run_headless_scenario(scenario)` run a game as it is.
  Instead: for a closure that borrows a local variable, or a short test, call `run_headless_with(ticks, closure)`, `try_run_headless_with`, `profile_headless_with` or `run_headless_scenario_with`; it runs after the stored setups. Drop an empty closure.
  Before:
  ```rust
  let world = Game::new("test", 1, 1).run_headless(60, |ctx| {
      ctx.world.insert_resource(0_u32);
  });
  ```
  After:
  ```rust
  let world = Game::new("test", 1, 1).run_headless_with(60, |ctx| {
      ctx.world.insert_resource(0_u32);
  });
  # let _ = world;
  ```
- `Game::run_server` takes only its `ServerConfig`.
  Instead: put the startup code in `Game::setup`.
  Before:
  ```rust
  Game::new("server", 1, 1).run_server(ServerConfig::new(), |ctx| ctx.world.insert_resource(0_u32));
  ```
  After:
  ```rust
  # use ponko::server::ServerConfig;
  Game::new("server", 1, 1)
      .setup(|ctx| ctx.world.insert_resource(0_u32))
      .run_server(ServerConfig::new());
  ```
