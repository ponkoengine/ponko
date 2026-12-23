### Added
- `Game::max_sim_time_per_frame` (C `ponko_game_max_sim_time_per_frame`, C++
  `game::max_sim_time_per_frame`) sets how long the simulation ticks of one
  frame may take before the ticks still due are dropped.

### Fixed
- A simulation a little too slow for real time no longer drops a game to a few
  frames a second. A frame starts no further tick once its ticks took 1/60 s:
  the game slows down and keeps its frame rate. Ticks asked for with
  `ctx.time.step()`, headless runs and servers still run every tick.
