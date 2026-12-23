### Added
- `Lockstep::game_state_only()`: the game's own `StateHash` sections and `JoinState` are a lockstep session's whole synced state. The ECS world is left out of the desync checks, the join capture and the joiner's first check, so each peer's world can hold its own view (its camera, the models it draws, streamed terrain tiles, effects, UI) and a headless server none. A joiner's or resynced player's world stays as it is; only the game's state is restored. Works for classic, relayed and server-ordered sessions. It needs a `StateHash` and a `JoinState` on the same peer: without either, the session is lost when the game starts, with a message naming the missing one.

### Changed
- A join or resync refused because the loaded world's components differ from the host's or server's now says that, if those components are each peer's own view, `Lockstep::game_state_only` is the way to keep them out of the check. Desync reports of a session with the setting say the world wasn't checked.
