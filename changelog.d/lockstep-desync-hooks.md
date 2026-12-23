<!-- area: Networking -->
### Added
- Lockstep checks a game's own state, not only the ECS world: `Lockstep::state_hash` takes a `StateHash` (or a closure) that adds named sections to every check, as a ready 64-bit hash (`StateSections::hash`) or as bytes for the engine to hash (`StateSections::bytes`). A game that keeps its hash up to date pays about 70 ns per check.
- A `Desync` names what differs: the reflected components (`components`), whether the world differs at all (`world`) and the game's sections (`sections`), with both totals (`ours`, `theirs`). `Lockstep::desyncs` lists the desyncs found since the tick before, for a system to react to.
- `Lockstep::desync_reports(dir)` writes a report of every desync on both peers: the tick, both hashes part by part and the game's `StateHash::dump` after that tick, so two peers' files can be diffed.
- `Lockstep::resyncs(max)` on the host: a player whose game differs from the host's takes the host's state again through the join path (its `JoinState`, or the world save), runs the ticks since and plays on in its slot without leaving; after `max` resyncs the next desync drops it. `Lockstep::resync_count` counts them, and `Lockstep::join_stats` covers the last one.
- `examples/lockstep_server.rs`: a headless dedicated server and clients for a game whose simulation lives in a resource; one client can diverge on purpose (`--diverge-after`), and `demo` shows the desync, the reports and the resync in one process.

### Changed
- The lockstep check message carries the world's own hash, the game's sections and the sender's resync count, and the join state carries the game's sections; protocol 3 (unreleased) gains `RESYNC` and `RESYNC_FROM` and `REJECT` reason 4. Peers must run the same build, as before.

### Breaking changes
- `net::Desync` is `#[non_exhaustive]` and has new fields (`world`, `sections`, `ours`, `theirs`, `report`).
  The engine makes desyncs; games read them. Reading fields works as before; only code that builds one by hand changes.
  Instead: read the desync the session reports; to test code that handles one, run two sessions with different worlds.
  Before:
  ```rust
  let d = ponko::net::Desync { tick: 120, player: 1, components: vec!["Transform2D".into()] };
  ```
  After:
  ```rust
  if let Some(d) = ctx.net.lockstep.desync() {
      println!("tick {}: {:?} {:?}", d.tick, d.components, d.sections);
  }
  ```
