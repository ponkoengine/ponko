### Added
- Lockstep sessions take players while they run. A joiner gets the host's
  state in chunks while the others keep playing, runs the ticks since and
  takes part from a tick the host picks; its first check against the
  host's world fails the join with a desync report if they differ.
  `Lockstep::start_with(n)` starts a session before every slot is taken,
  `Lockstep::is_present` and `Lockstep::player_changes` (`PlayerChange::Joined` /
  `Left`, the same tick on every peer) say who plays, and
  `Lockstep::join_progress` / `Lockstep::join_stats` (`JoinProgress`, `JoinStats`)
  show the download and what it cost.
- `JoinState` and `Lockstep::join_state`: a game whose simulation lives
  outside the ECS world sends its own state to joiners.
- `Lockstep::token` and `Lockstep::rejoin(token)`: a player who lost the connection
  gets their own slot back.
- `World::save_arrangement` and `World::restore_arrangement`
  (`ArrangementError`): a world loaded from a save continues exactly as the
  original, with the same query order and the same ids for the next
  spawns.

### Changed
- The lockstep protocol is version 3; peers of earlier versions ignore
  each other, as before (`STABILITY.md`).
- A player who leaves or stops answering no longer ends a lockstep session
  for the others: the host frees the slot from an agreed tick and the game
  sees `PlayerChange::Left`. The host leaving still ends a peer-hosted
  session, now once the inputs it sent run out. Through the lobby relay,
  a client leaving the room frees its slot instead of ending the session.
