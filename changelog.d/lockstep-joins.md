### Changed
- Lockstep speaks protocol 5: every player and server needs the new build,
  since a build ignores the hellos of another version.
- A lockstep UDP host (`Lockstep::host`, `Lockstep::serve`) gives a joiner a slot only
  once it echoed a cookie, which proves that it receives at its address. It
  takes one more round trip. WebSocket, WebRTC, Steam and relay sessions
  skip it.

### Fixed
- A goodbye or a refusal ends a lockstep session only if it carries that
  session's nonce.
