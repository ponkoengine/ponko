### Fixed
- Relay sessions (`Lockstep::host_relay`, `NetMessages::host_relay` and their
  `join_relay`) drop a member who leaves the lobby room as soon as the
  server says so, instead of relaying into the void until the 10 s silence
  timeout and reporting `peer timed out`: when the room's host leaves, a
  lockstep session is lost and message clients see `Disconnected`, both
  with `the host left the lobby room`; a client that leaves is
  disconnected on a message host (`left the lobby room`) and ends a
  lockstep host's session (`player N left the lobby room`).
