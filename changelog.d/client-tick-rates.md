### Added
- `Replication::max_client_hz`: the fastest client a server takes.

### Changed
- A replication client says its tick rate when it joins. The server applies
  its inputs at that rate whatever the server's own is, and refuses a client
  above `max_client_hz` (60, or the server's rate if higher) with an error
  that names both rates. Clients and servers of different versions refuse
  each other.

### Fixed
- A 60 Hz client on a 30 or 20 Hz server catches up after a hitch instead of
  staying behind (#1123).
- A client that sends more inputs than its tick rate no longer moves faster.
