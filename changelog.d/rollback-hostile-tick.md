### Fixed
- A rollback packet (`Rollback::receive`, `GameRollback::receive`) whose
  input range runs past the last tick a `u64` counts is refused (counted in
  `RollbackStats::rejected`); a debug build panicked on it with an overflow.
  Found by the new fuzz target `rollback`.
- A rollback session no longer takes inputs more than 128 ticks ahead of its
  own frame (half its ring of inputs; an honest peer is never more than 66
  ahead). A peer that sent them could overwrite inputs of ticks the session
  hadn't run yet; they are taken when the peer sends them again.
