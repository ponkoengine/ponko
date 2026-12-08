<!-- area: Networking -->
### Fixed
- On Windows, `NetMessages::poll` and `LobbyClient::poll` no longer fail
  with `ConnectionReset` (os error 10054) after a packet went to a port
  nobody listens on, for example while a client waits for a server or a
  lobby that isn't up yet. Windows reports such a send as an error of the
  next receive on a UDP socket; it is now skipped, as the lockstep
  transport already did. The WebRTC endpoints' socket skips it too. In C++
  this was an uncaught `ponko::error` from `lobby::poll()`.
