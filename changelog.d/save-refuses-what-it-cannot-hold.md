<!-- area: Assets, scenes and saves -->
### Breaking changes
- `World::save` returns a `Result`.
  A component or resource whose value a save can't hold (such as a map with
  tuple keys) used to be left out of the save, with one line on stderr. The
  save now fails with `ReflectError::NotSaveable`, which names the component
  and the entity, or the resource.
  Instead: handle the error with `?`; to fix its cause, see "What can't be saved" in
  the guide's Saves and settings.
  Before:
  ```rust
  let save = world.save();
  ```
  After:
  ```rust
  let save = world.save()?;
  ```
- `WorldCapture::save` returns a `Result`.
  It fails for the same reasons as `World::save` on the world at the capture.
  Instead: handle the error with `?`, on the thread that builds the save.
  Before:
  ```rust
  let save = capture.save();
  ```
  After:
  ```rust
  # use ponko::reflect::WorldCapture;
  # let mut capture = WorldCapture::new();
  # capture.capture(world);
  let save = capture.save()?;
  ```

### Fixed
- A save that can't hold every reflected value fails and leaves the old slot or
  file as it was, instead of writing one with the value missing. This covers
  `save_world`, `save_world_in_background`, `save_world_by_region`,
  `save_scene`, the control endpoint's `world.save` and C's `ponko_world_save`.
- The editor's Play reports a world it couldn't put back at Stop instead of
  running it.
- A player joining a lockstep session whose host can't save its world is told
  why, instead of getting a world with values missing.
