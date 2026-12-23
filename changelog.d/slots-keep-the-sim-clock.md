<!-- area: Assets, scenes and saves -->
### Changed
- Save slots keep the simulation clock, and `Ctx::load_world` (C and C++ too)
  goes on from it: `sim_tick()` and `sim_time()` are what they were at the save,
  so a stored moment such as `ReadyAt(sim_time + 2.0)` has as long left as it
  had. Slots saved before keep loading and leave the clock alone; scenes and
  `World::save` don't hold it.
