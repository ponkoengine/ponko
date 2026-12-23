<!-- area: Networking -->
### Added
- Server-ordered sessions (`Lockstep::serve`) check and resync like classic
  ones. The server compares every client's check (with the game's
  `StateHash` sections) and names a difference on both sides, with the
  section, the tick and the player, in `Lockstep::desync`, in `Lockstep::desyncs` for
  one tick and in a report when `Lockstep::desync_reports` is on. With
  `Lockstep::resyncs(max)` on the server, a client whose game differs takes the
  server's state again through the join capture and transfer, runs the
  ticks since and keeps its slot; the others don't wait. After `max`
  resyncs the next desync drops it with `DropReason::Desynced`, and its
  session ends with that reason. `PlayerLink::resyncs` counts them. A
  joiner whose loaded state differs from the server's is refused, as in a
  classic session.
- A server-ordered session's joins and resyncs that come within about two
  seconds share one capture of the state, and the server sends it to each
  client at a pace measured from that client's acknowledgements (a
  congestion window and a round-trip-based rate), a slice of clients per
  flush. Thirty-two clients joining a 50 MiB state in one second took one
  capture and about 50 MiB of server memory instead of 25 captures and
  1.2 GiB.

### Changed
- Server-ordered wire packets: `WELCOME` carries the server's player
  number, `ORDERS` the client's resync number, and the new `RESYNC` packet
  starts a resync. Sessions are not compatible with earlier development
  builds.
- A state transfer keeps its bookkeeping for the 256 chunks in flight only
  (it was per chunk of the whole state), and a joiner's state is no longer
  copied when it opens.
