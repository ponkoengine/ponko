# Multiplayer: pick a model

> **Maturity: [tested](maturity.md).** Game: none. Tests: `tests/net.rs`,
> `tests/net_replication.rs`, `tests/net_messages.rs`,
> `tests/net_rollback.rs`, on loopback. Platforms: Linux, macOS and Windows,
> headless (the workspace tests in the list of checks). Graphics: not
> involved. Missing: a reference game and a run over a real network.

**A few friends, and one of them hosts?** [A small game with
friends](friends.md) has a whole game in one page, and what happens when
somebody's connection breaks or the host goes home. This chapter is for
choosing between the ways when yours is another sort of game.

One question decides: **should one machine own the truth, or can every
machine run the whole game?**

| Your game | Model | What crosses the network |
|---|---|---|
| Action, co-op, shooters, arenas, sandboxes, anything people join and leave | **[Replication](replication.md)** (take this one if unsure): a server runs the game, players see the result, and each player's own character answers at once | What changed near each player; players send only their controls |
| Strategy, tactics, huge simulations, for a few players | **[Lockstep](lockstep.md)**: every machine runs the same ticks from the same inputs ([Legions](legions.md#two-players) is one) | Only inputs, about 50 bytes a tick, however big the world |

Lockstep needs the same build on every machine, a deterministic simulation
(Ponko's is, see [the simulation clock](sim-clock.md)), and every player's
input before a tick can run.

Why these two: they answer different questions, and everything else the
engine has is a part of one of them. Replication sends the state, so it takes
any game, but a world of 100,000 moving units would need megabytes a second
for each player. Lockstep sends only inputs, so that world costs the same as an
empty one, but everyone has to simulate all of it.

Whichever it is, `ctx.net.status()` is what a menu shows:

```rust
# use ponko::prelude::*;
use ponko::net::NetStatus;

fn status_line(ctx: &Ctx) -> String {
    match ctx.net.status() {
        NetStatus::Offline => "Not connected".into(),
        NetStatus::Connecting => "Connecting...".into(),
        NetStatus::Online { players } => format!("{players} players"),
        NetStatus::Failed(why) => why, // a sentence: full, no answer, another version
        _ => String::new(),
    }
}
# let _ = status_line;
```

A card game, a lobby or a chat has no world to keep in step: send
[messages](messages.md). Two chapters are experimental and may change in any
release: [rollback](rollback.md), and the [parts](net-parts.md) replication is
built from, for a protocol of your own.

## Play it on a bad connection

`PONKO_NET_LINK=mobile` starts your game on a phone's connection, whichever
model it uses. [Which presets to play through before a
release](replication.md#play-it-on-a-bad-connection).

## Transports

Both models run over UDP (`Lockstep::host`, `NetMessages::host`), WebSocket
for [players in a browser](lockstep.md#in-the-browser) (`accept_web`,
`join_web`), [Steam](lockstep.md#over-steam), or the [lobby server's
relay](lobby.md#game-sessions-through-the-relay) for players who can't reach
each other (`Lockstep::host_relay`, `NetMessages::host_relay`); messages, and
replication over them, also over [WebRTC](webrtc.md). The game is the same on
each. [Putting a game online](online.md) is one complete setup.

A scripted network loses, delays, reorders and duplicates packets on a
deterministic clock, so a multiplayer test runs in milliseconds and the same
way every time.

## The replication path, step by step

Most games take this path, which [A small game with friends](friends.md) walks in
one page. Each step is a section of [Replication](replication.md):

1. [Declare what replicates](replication.md#declare-what-replicates):
   which components, and how precisely each field travels.
2. [Mark entities](replication.md#mark-entities) on the server; clients
   get them, and lose them when they despawn or leave the client's interest.
3. [Host and join](replication.md#host-and-join) from the menu, with an
   address or a short code. The host is the server, who joins is a client, and
   both have the list of players with their names.
4. [Send controls and predict your own player](replication.md#your-own-player-at-once-prediction).
5. [Events](replication.md#events-things-that-happen-once) for things
   that happen once: a hit, a pickup, a chat line.
6. [Interest and the bandwidth budget](replication.md#interest-and-the-budget),
   once the world is big.
7. [Test it](replication.md#test-it) with a scripted network, then
   [run a dedicated server](servers.md).

[Orb Arena](replication.md#orb-arena-the-reference-game) is the
reference: a small game that does all of it, with a dedicated server and a
headless test that plays it with bots.
