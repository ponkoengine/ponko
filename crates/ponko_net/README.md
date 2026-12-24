# ponko_net

The network protocols of the [Ponko](https://ponko.dev/) engine: lockstep
sessions, messages with reliable and unreliable lanes, lobbies with their relay,
rollback, and the transports under them (UDP, WebSocket, WebRTC, Steam). A game
doesn't depend on this crate: `ponko::net` has everything in it, with what
needs the engine (replication, the players in `ctx.net`) beside it.

It knows entities and worlds (`ponko_ecs`) but nothing of the engine, so its
tests build in seconds:

```sh
cargo test -p ponko_net --features lobby
```
