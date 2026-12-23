### Added
- `MessageStats::send_errors` counts the datagrams a socket or transport
  refused with an error.
- `Game::run_server` logs the errors of the message endpoint
  (`message_error`).

### Changed
- `NetMessages::poll` serves every peer before it returns an error. While
  thousands of events wait unread it still returns `WouldBlock`, but goes on
  serving; a peer that keeps sending is disconnected once 16,384 of its
  messages, or 16 MiB, are unread, instead of the whole endpoint stopping.

### Fixed
- A server that only uses `Replication` and never reads the message events
  keeps serving, however many players come and go.
- An address the system can't send to no longer keeps the peers after it from
  being served, and an unreachable or oversized datagram on receive no longer
  ends the poll.
