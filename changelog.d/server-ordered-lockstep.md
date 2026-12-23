### Added
- Server-ordered lockstep: `Lockstep::serve(addr, ServeOptions)` hosts a session
  in which the server decides the inputs of every tick on its own clock and
  never waits for a client, for persistent games with many players. Late
  inputs go into a later tick (never dropped, never waited for); clients
  run ticks as the server's packages arrive and catch up faster than real
  time (`Lockstep::backlog`); a client further behind than
  `ServeOptions::max_behind` is dropped (`Lockstep::drops`, `PlayerDrop`,
  `DropReason`) and can rejoin with its token. The server picks each
  client's input delay from the measured round trip and renegotiates it
  (`Lockstep::current_input_delay`, `Lockstep::player_link`, `PlayerLink`);
  `Lockstep::pending_inputs` lists a client's inputs sent but not run yet with
  their tick. Up to `MAX_SERVED_PLAYERS` (256) players; a dedicated server
  plays no slot (`ServeOptions::dedicated`, `Lockstep::has_player`) and runs
  under `Game::run_server`. Clients join with `Lockstep::join` as before.
  `Lockstep::serve_loopback` runs a server and clients in memory over a
  `LoopbackLink` with loss, delay and jitter.
- `LockstepStats::busy`: the time a lockstep session's own work took on the game
  thread.
