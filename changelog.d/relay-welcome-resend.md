### Fixed

- A lockstep session through the lobby relay starts again when packets are lost or reordered: the host sends a player its welcome with every start message until that player runs, so a missed welcome no longer leaves the player waiting until the timeout.
