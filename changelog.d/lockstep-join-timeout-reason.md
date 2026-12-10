### Fixed
- A lockstep session that doesn't start within its timeout says why: a
  joiner names the host address and the likely causes, a host of another
  Ponko version among them (its packets are ignored, never refused); a
  host says how many players joined (`2 of 3 players joined within 10s`)
  instead of `nobody answered`, which was wrong when some had.
