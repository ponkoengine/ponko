# Lockstep: every machine runs the game

> **Maturity: [tested](maturity.md).** Game: Legions with two
> players, a showcase rather than a reference game. Tests: `tests/net.rs`, `tests/net_join.rs`, `tests/net_desync.rs`,
> `tests/net_served.rs`, `tests/legions.rs`, on loopback. Platforms: Linux,
> macOS and Windows, headless (the workspace tests in the list of checks).
> Graphics: not involved. Missing: a run over a real network.

For games where every machine can run everything: strategy, tactics, huge
simulations. If one machine should own the truth, take
[replication](replication.md) instead ([pick a model](multiplayer.md)).

Lockstep is how RTS and simulation games do multiplayer: every player runs
the whole simulation, and only **inputs** cross the network. As long as
everyone applies the same inputs in the same order to the same start,
everyone has the same world, whether there are 10 units or 100,000. A
tick costs the same bandwidth either way: about 50 bytes per player.

Ponko's simulation is built for it already: a fixed clock, seeded
randomness per (seed, tick, system, entity), and deterministic queries and
physics. Lockstep adds the session: up to 8 players who can
[join while it runs](#joining-a-running-session), plain UDP (WebSocket
for [browser players](#in-the-browser)), no server to run.

## Host and join

One player hosts, the others join by address (`join_web` and `--web` are
for [browser players](#in-the-browser)):

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/lockstep.rs:session}}

{{#include ../../examples/lockstep.rs:play}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:lockstep_setup}}
```

</div>
</div>

The host is player 0; the others get 1, 2, ... in the order they join. The
game starts when everyone is in (or [sooner](#joining-a-running-session)). Until then, and whenever a player's input
is late, the simulation waits: frames (drawing, UI) go on, ticks don't.

## Inputs out, inputs in

A player's input is whatever you send with `ctx.net.lockstep.set_input(&value)`: a
serde type in Rust (a plain struct in C++, up to 1024 bytes; a
[server-ordered session](#large-commands) takes larger ones). Set it in a
frame system from the keys and mouse; the session sends it. Then
simulation systems read **every** player's input for the tick and apply
it:

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/lockstep.rs:input}}

{{#include ../../examples/lockstep.rs:simulate}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:lockstep_input}}
```

</div>
</div>

The last input set before a tick goes into it and is then cleared, so set
it every frame for held keys. Send whether a button is held, not that it was
just pressed: a frame may run no tick, and the next frame's input replaces it.
Find the press in the simulation, or read it and call `set_input` in a
simulation system, which sees [each press in one tick](input.md#presses-in-simulation-systems).
Without a session, `ctx.net` is offline: one
player whose input applies on the next tick. The same code runs alone and
online, so you can build the single-player game first.

## Input delay

Input set at tick `t` is used at tick `t + input_delay` on every machine
(default 3 ticks, 50 ms at 60 Hz). That's the time it has to reach the
others; as long as a packet gets there sooner, nobody ever waits. A longer
delay hides a worse connection but makes controls feel laggier. Set it on
the host: `Lockstep::host(addr, players)?.input_delay(5)`.

How fast a game of two ran at 60 Hz over the connections you can
[play on purpose](replication.md#play-it-on-a-bad-connection) (on one machine,
5 seconds each):

| Input delay | `good`, `wifi` | `mobile` | `bad` |
|---|---|---|---|
| 3 ticks | full speed | 96% | 42% |
| 5 ticks | full speed | 97% | 64% |
| 8 ticks | full speed | 98% | 90% |

Packets get lost; nobody notices. Every packet repeats all inputs the other
side hasn't acknowledged yet, so the next one fills the gap.

## Staying in sync

Lockstep only works if the simulation really is deterministic. The rules:

- **Change the world only in simulation systems**, driven by inputs. Frame
  systems may read it and draw it, never change it.
- **Same start**: the same setup and the same `Game::seed` everywhere (a
  joining player with another seed is refused).
- **No outside state**: no wall clock, no `HashMap` iteration order, no
  thread-dependent results. Use `ctx.random()` for randomness;
  `par_for_each` and the spatial grid are deterministic.
- **Across platforms**: players on different systems or processors need the
  `physics-determinism` feature. It covers physics and the engine's own
  systems around it, and vectors in your code, but not `f32::sin` and its
  like: [the list](determinism.md#between-a-mac-and-a-pc).

When something slips through, Ponko tells you. Every `checksum_every`
ticks (default 60) the peers compare a hash of every
[reflected](reflection.md) component and resource: the same
`ponko::reflect::world_hash` your own determinism tests can use, taken part
by part (`WorldHashParts`), read in place without making JSON. On a
mismatch, `ctx.net.lockstep.desync()` reports the tick, the player and **which
components differ**, so you know where to look:

```text
ponko lockstep: desync with player 1 at tick 119: Unit differ
```

Only reflected components are compared: in Rust, those that derive serde's
traits. So derive them for every component your simulation changes, and mark
one that differs between peers (a camera's, an effect's)
`#[component(no_reflect)]`.

### The game's own state, reports and resyncs

A simulation that keeps its state outside the ECS (a graph, a grid, an
economy in a resource the engine doesn't reflect) adds it to the check
with a **`StateHash`**: every `checksum_every` ticks its `hash` adds named
sections, each a 64-bit hash. A game that keeps a hash up to date as its
state changes hands it over as it is: that costs about 70 ns per check
(`cargo test --release -p ponko_net --lib desync::tests::cost_of_a_ready_hash
-- --ignored --nocapture`, an M4 Max), so under 2 ns a tick at the default
interval. `StateSections::bytes` hashes bytes for a game that has no hash
of its own. A desync then says what differs:
`desync.components` (the reflected world), `desync.world` (whether the
world differs at all) and `desync.sections` (the game's own):

```text
ponko lockstep: desync with player 2 at tick 119: section field differ
```

`ctx.net.lockstep.desyncs()` lists the desyncs found since the tick before, for a
system that shows or collects them; `ctx.net.lockstep.desync()` keeps the first one
until a resync.

**Reports.** `Lockstep::desync_reports(dir)` writes a file for every desync
this peer finds, on both sides of it:
`desync-t<tick>-p<this player>-vs-p<other>.txt` with the tick, both
totals, every part's hash on both sides (the differing ones marked) and
the game's `StateHash::dump` after that tick. Diff the two peers' files
to see where they went apart. With a dump, every check takes one, so keep
it cheap or check less often.

**Resyncs.** The host is the reference. With `Lockstep::resyncs(max)` on the
host, a player whose game differs takes the host's state again the way a
joiner does: the host captures at a tick from which the player still has
every input, sends the state (the game's `JoinState`, or the world save
and arrangement), and the player loads it, checks it against the host's
hash, runs the ticks since from the inputs it kept and goes on in its
slot, without leaving. Nobody else waits. `ctx.net.lockstep.resync_count()` counts
them and `ctx.net.lockstep.join_stats()` says what the last one cost. A player
that desyncs again after `max` resyncs is dropped: its slot goes vacant
and its session ends with the reason. Without `resyncs`, a desync is only
reported, as before.

```rust
# use ponko::net::{Lockstep, StateSections};
# use ponko::prelude::*;
# struct Economy { hash: u64 }
# fn main() -> Result<(), ponko::prelude::Error> {
let host = Lockstep::host("0.0.0.0:7777", 8)?
    .start_with(1)
    .state_hash(|world: &World, sections: &mut StateSections| {
        sections.hash("economy", world.resource::<Economy>().hash);
    })
    .resyncs(3)
    .desync_reports("desync-reports");
# let _ = host;
# Ok(())
# }
```

`examples/lockstep_server.rs` is a whole game of this kind: a dedicated
server and headless clients for a ring of cells kept in a resource. Its
`demo` runs the server and two clients in one process, one of them
corrupting its own field on purpose, and shows the desync, both reports
and the resync (`cargo run --example lockstep_server -- demo`). Its state
and hooks:

```rust
{{#include ../../examples/lockstep_server.rs:field}}
```

and the session every peer shares, with the server's:

```rust
{{#include ../../examples/lockstep_server.rs:session}}
```

### Each peer's own view

The world check covers every reflected component of every entity, and the
engine reflects render components such as `Model` and `d3::Transform`
(`Transform3D`). What the engine makes by itself from other state isn't
in it: the tiles, patches and colliders of streamed ground, a water's
surface, and effects of `play_effect`. Each peer has its own, around its own
camera, and a joiner makes its own again.

Entities that your game makes for one peer only (a marker over what this
player picked, models a headless server doesn't draw) go the same way with
[`World::spawn_derived`](ecs.md#derived-entities): they aren't checked or
sent, and never take an id from the simulation's entities. Made with a plain
`spawn`, they differ from the first check on, and a joiner is refused:

```text
joining at tick 2 failed: the loaded state differs from the server's (desync with player 4 at tick 2: Model, Transform3D differ; ...)
```

A game whose whole simulation lives in its own state (resources it hashes
itself) can leave the world out altogether. It says so with **`Lockstep::game_state_only()`** on every peer. The
checks then compare only its `StateHash` sections, and joins and resyncs
send only its `JoinState`. A joiner's world, and a resynced player's,
stays as it is, view entities and all; only the game's state is restored.
Desyncs still name the game's sections that differ.

```rust
# use ponko::net::{JoinState, Lockstep, StateSections};
# use ponko::prelude::*;
# struct Economy { hash: u64 }
# struct EconomyState;
# impl JoinState for EconomyState {
#     fn capture(&mut self, _: &World, _: &mut Vec<u8>) {}
#     fn restore(&mut self, _: &mut World, _: &[u8]) -> Result<(), Error> { Ok(()) }
# }
# fn main() -> Result<(), ponko::prelude::Error> {
let host = Lockstep::host("0.0.0.0:7777", 8)?
    .state_hash(|world: &World, sections: &mut StateSections| {
        sections.hash("economy", world.resource::<Economy>().hash);
    })
    .join_state(EconomyState)
    .game_state_only();
# let _ = host;
# Ok(())
# }
```

What is then **not checked**: every entity, every component and every
reflected resource in the world. Anything of the simulation kept there
(entities your simulation systems spawn, a reflected resource) must go
into the game's sections, or a desync in it goes unnoticed. Give the
setting to every peer: a peer without it still hashes its world, so its
checks differ from everyone else's at once rather than hiding anything.
It needs a `StateHash` and a `JoinState` on the same peer; without
either, the session is lost when the game starts, with a message naming
the missing one. It works the same in classic, relayed and
server-ordered sessions.

## Status

`ctx.net.lockstep.state()` says where the session is: `Connecting`, `Running`, or
`Lost` (the host left or was silent for longer than the timeout, 10 s by
default, the session didn't start within it, or the host refused us; a
host [frees the slot](#leaving-and-coming-back) of a player who goes
quiet instead;
`ctx.net.lockstep.error()` says why). A host of another Ponko version ignores a
joiner rather than refusing it, so a joiner that gets no answer says that
this may be why, and a host still missing players says how many joined. `ctx.net.lockstep.player()` and
`players()` say who's who; `stats()` counts packets and bytes sent.

## Joining a running session

A session doesn't have to wait for everyone: `start_with(n)` on the host
starts it with `n` players (the host counts), and the other slots are
**vacant** until somebody joins. A player joins a running session the same
way as one that is starting: `Lockstep::join(address)`.

```rust
# use ponko::net::Lockstep;
# fn main() -> Result<(), ponko::prelude::Error> {
// Runs at once; up to seven more players drop in and out.
let host = Lockstep::host("0.0.0.0:7777", 8)?.start_with(1);
# let _ = host;
# Ok(())
# }
```

In a simulation system, a vacant slot's input is empty, like that of a
player who set none. `ctx.net.lockstep.is_present(player)` tells them apart, and
`ctx.net.lockstep.player_changes()` says who joined or left in this tick
(`PlayerChange::Joined(p)`, `PlayerChange::Left(p)`): it is the same tick
on every peer, so spawning a joiner's units or removing a leaver's from it
stays deterministic.

### How a join works

1. The host checks that the joiner receives at its address (over UDP: a
   cookie it has to send back, see [forged hellos](security.md#forged-hellos)),
   welcomes it into a free slot and, at the end of a
   tick it runs, **captures** the state before tick `C`: the world's
   hash, its reflected components and resources (`World::save`, the same
   as a saved game) and its **arrangement** (`World::save_arrangement`:
   the order queries visit entities in and the ids the next spawns get, so
   the copy goes on exactly like the original). Only a copy of the
   reflected components (`WorldCapture`, see
   [large worlds](storage.md#large-worlds)) is taken on the game thread;
   the save, the hash's components, encoding and compression run on a
   background job.
   In a game with [physics](physics.md) the host first says in its input for
   the tick before `C` that **everybody makes the bodies again** after it, from
   the components. The joiner has only the components, so all of them go on
   from the same bodies, platforms, characters and joints included. Nobody
   sees it but for this: what touches is reported as `CollisionStarted` once
   more, sleeping bodies wake up, and a heap may settle by a hair.
2. From `C` on, the host **keeps every input** of every player until the
   joiner has them. The session goes on meanwhile: nobody waits for a join.
3. The state travels in chunks of up to 1,370 bytes, at most 256 in
   flight, each acknowledged and resent after 80 ms when it went missing;
   the joiner shows how far it is with `ctx.net.lockstep.join_progress()`.
4. The joiner checks the state (a checksum), **loads** it in place of its
   world (like `Ctx::load_scene`: what that replaces and what it keeps),
   arranges it like the host's, and compares the world's hash with the
   host's at `C`. A mismatch fails the join with a desync report
   (`ctx.net.lockstep.desync()`), naming the components that differ.
5. It then **catches up**: it runs the ticks since `C` with the inputs the
   host kept, several per frame, until it has run every tick the host sent.
6. It tells the host it is ready; the host picks the tick `A` from which
   the joiner's inputs count (the first one it hasn't filled vacant yet)
   and, from `A` on, waits for them like for anyone's. Every peer sees
   `PlayerChange::Joined` in tick `A`.

The joiner's `ctx.net.lockstep.join_stats()` says what it cost: bytes, download,
load and catch-up times; the host's says how long the capture held the
game thread.

**What the other players see**: the capture is the only time the
simulation waits for a join. The download and the catch-up don't hold
anybody up. The capture copies the world's reflected components on the
host's game thread, about 10 ns per entity; every player waits that long
once, on top of a normal tick. A world of a million entities in twelve
archetypes, measured with `cargo run --release -p ponko_bench --bin
capture` (an M4 Max, other builds running, median of five):

| Entities | Before: capture on the game thread (save, hash, arrangement) | After: capture on the game thread (a copy) |
|---|---|---|
| 100,000 | 694 ms | 1 ms |
| 1,000,000 | 4.2 s | 14 ms |

The rest of the join (the save and encoding on the job, the download,
the joiner's load and catch-up) is as before; for a million entities it
takes seconds, during which only the joiner waits. Measured end to end
with `cargo test --release --test net_join -- --ignored --nocapture` (one
small reflected component per entity, 60 ticks a second, three runs on a
busy machine; the job now makes the save as well as encoding it):

| Entities | State sent | Capture (game thread) | Save and encode (job) | Download (loopback) | Load | Catch-up | Longest wait between two ticks for the others |
|---|---|---|---|---|---|---|---|
| 10,000 | 217 KiB | 0.2–0.4 ms | 28–38 ms | 45–54 ms | 20–30 ms | under 1 ms | 35–43 ms (25–32 ms without a join) |
| 1,000,000 | 21 MiB | 5–7 ms | 7.0–9.6 s | 8.1–10.7 s | 6.3–15.8 s | 74–216 ms for 866–1,016 ticks | 37–138 ms (before: 1.6–2.7 s) |

A join no longer stops the others for long, but for a world of hundreds of
thousands of entities the joiner waits seconds: let players join between
rounds, or keep the state that matters in a smaller `JoinState`.

**The game's own state.** A simulation that keeps state outside the ECS
world (or more than the reflected part of it) gives a `JoinState` with
`Lockstep::join_state` on every peer: its `capture` writes what a joiner needs,
its `restore` puts it back, and the engine sends that in place of the
world. The world's hash is still checked after `restore`.

What the engine's capture doesn't carry, so a joining game must not depend
on it: events sent in the tick before `C` and not yet read, what the game
set on `ctx.physics` and `ctx.physics3d` itself while it ran (another gravity,
a pause; the [bodies](#how-a-join-works) are the same for everybody), `Changed`
/ `Added` filters (every component
counts as seen when the joiner starts), state kept in systems
(`Local`-style closures), [components that aren't
reflected](scenes.md#engine-components-a-save-leaves-out), and what the
navigation mesh keeps: a nav agent walks on along its path, but one with
`avoidance`, or on a mesh that obstacles `carve`, may go on a little
differently on the joiner's machine. Every peer
must register the same reflected components and resources.

### Leaving and coming back

- **A player who leaves** (the session dropped, or the game quit) says
  goodbye; one who goes quiet is dropped after `timeout`. Either way the
  host frees the slot from the first tick it has no input of them for,
  and every peer sees `PlayerChange::Left` in that tick. The others don't
  wait: a goodbye frees the slot at once, a silent player holds them up
  for at most the timeout.
- **Coming back**: `ctx.net.lockstep.token()` is a number the host gave this player
  for its slot. Keep it, and after a crash or a lost connection join with
  `Lockstep::join(address)?.rejoin(token)`: the player gets their own slot back
  (if nobody took it meanwhile; otherwise a free one) and catches up like
  any joiner. The token stays theirs until the slot goes to somebody
  else.
- **The host leaving** ends a peer-hosted session: the others run every
  tick they have inputs for and then lose it with `the host left the
  session`. To outlive any one player, run the host as a [dedicated
  server](servers.md).
- **Failures**: a state that arrives damaged, doesn't load, or loads into
  another world fails the join with the reason in `ctx.net.lockstep.error()`; the
  others never notice, and the slot is free again at once. A joiner that goes quiet while it downloads or
  catches up is dropped after the timeout, which includes a load that
  takes longer than it.

The slots stay at most 8. Every tick waits for every player, so each
player added is one more who can hold up everyone; the host relays every
player's input to every other player, every tick; and the input packets,
their acknowledgements (a 64-bit one per player) and the lobby relay count
players in a byte or a bit of one. For more players, the
[server-ordered mode](#server-ordered-sessions) changes the first two.

## Server-ordered sessions

For a persistent game with tens of players on a server, one slow or late
player must not stall the others. `Lockstep::serve`
starts a **server-ordered** session: the simulation is still lockstep
(every peer runs every tick from the same inputs), but one peer, the
server, decides what goes into each tick:

- **The server never waits.** It runs on its own clock (`Game::fixed_hz`),
  packs the inputs that have arrived into each tick and sends that one
  package to every client. An input that arrives after the tick it asked
  for goes into the next tick built: late inputs move, they are never
  dropped or waited for. A tick holds one input per player and fits a
  packet, unless it carries a [large command](#large-commands); what
  doesn't fit waits for the next tick.
- **Clients run what the server sent**, as it arrives. A client that falls
  behind (a hitch, a slow machine) runs several ticks per frame until it
  caught up; `ctx.net.lockstep.backlog()` says how many it still has, so a game can
  skip drawing meanwhile. One that falls further behind than
  `ServeOptions::max_behind` ticks is dropped: the server reports it in
  `ctx.net.lockstep.drops()`, every peer sees `PlayerChange::Left` in the same tick,
  and the client is lost with an error that says why. It comes back
  through the [rejoin flow](#leaving-and-coming-back), with its token.
- **The server picks each client's input delay** from the round trip it
  measures, and picks again every `renegotiate_every` ticks, within
  `min_input_delay..=max_input_delay`. `ctx.net.lockstep.current_input_delay()` is
  the delay in use; `ctx.net.lockstep.pending_inputs()` lists the client's inputs
  that are sent but haven't run, each with the tick it runs in (the one
  asked for until the server scheduled it), so the game can show an action
  at once. The server sees each client's numbers with
  `ctx.net.lockstep.player_link(player)`.
- **Up to 256 players** (`MAX_SERVED_PLAYERS`, 64 by default), and the
  server may play no slot of its own (`with_dedicated(true)`): a headless
  process under [`Game::run_server`](servers.md).

```rust
use ponko::net::{Lockstep, ServeOptions};
# fn main() -> Result<(), ponko::prelude::Error> {
// A dedicated server for 64 players, which drops a client 10 s behind.
let options = ServeOptions::default()
    .with_dedicated(true)
    .with_max_players(64)
    .with_max_behind(600);
let server = Lockstep::serve("0.0.0.0:7777", options)?;
// Players join it like any session, and rejoin with their token.
let player = Lockstep::join("127.0.0.1:7777")?;
# let _ = (server, player);
# Ok(())
# }
```

Every client [joins a running session](#joining-a-running-session): the
server captures its state at the end of a tick, the client downloads it,
loads it and is present from the next tick. The rest of the game code is
the same as in a classic session: `set_input`, `input(player)`,
`is_present`, `player_changes`, the world checks and `JoinState`. A game
shows pending actions from a frame system:

```rust
# use ponko::prelude::*;
# #[derive(serde::Serialize, serde::Deserialize)]
# struct Build { x: i32, y: i32 }
fn show_pending(ctx: &mut Ctx) {
    for pending in ctx.net.lockstep.pending_inputs() {
        if let Some(Build { x, y }) = pending.input::<Build>() {
            // Draw a ghost building at (x, y) until tick `pending.tick()`.
            let _ = (x, y, pending.tick(), pending.scheduled());
        }
    }
}
```

**Desyncs and resyncs** work as [in a classic session](#staying-in-sync),
with the server as the reference: every client sends its check
(`checksum_every`, with the game's `StateHash` sections) to the server,
which compares it with its own and sends its own back. A difference is
named on the server and on the client, each naming the other, with the
section and the tick, in `ctx.net.lockstep.desync()`, in `ctx.net.lockstep.desyncs()` for
that one tick and in a report with `desync_reports`. With
`Lockstep::resyncs(max)` on the server, a client whose game differs takes the
server's state again through the same capture and download as a join,
runs the ticks since and keeps its slot; the server and the other clients
never wait for it. `ctx.net.lockstep.player_link(player).resyncs` counts them on
the server. After `max` resyncs the next desync drops the client: the
server lists it in `ctx.net.lockstep.drops()` with `DropReason::Desynced`, every
peer sees it leave in the same tick, and the client's session ends with
that reason; it may rejoin with its token. A joiner whose loaded state
differs from the server's is refused, as in a classic session.

```rust
use ponko::net::{Lockstep, ServeOptions, StateSections};
# use ponko::prelude::*;
# struct Economy { hash: u64 }
# fn main() -> Result<(), ponko::prelude::Error> {
let options = ServeOptions::default().with_dedicated(true).with_max_players(64);
let server = Lockstep::serve("0.0.0.0:7777", options)?
    .checksum_every(60)
    .state_hash(|world: &World, sections: &mut StateSections| {
        sections.hash("economy", world.resource::<Economy>().hash);
    })
    .resyncs(3)
    .desync_reports("desync-reports");
# let _ = server;
# Ok(())
# }
```

### Large commands

Most inputs are a few bytes, but now and then one is a single large
command that must run whole: a long path, a pasted blueprint, an order for
a big selection. A server-ordered session takes inputs up to
`ServeOptions::max_input_bytes` (64 KiB by default, at most
`MAX_SERVED_INPUT_BYTES`, 128 KiB). One over 1024 bytes travels in parts,
and the server orders it into a tick only once it has all of it, so a
slow upload never holds up the others; a tick that comes out larger than
a packet reaches every client in parts too and runs there whole, in the
same tick and order as on the server. Small inputs go as before, with the
same packets and delay.

`ctx.net.lockstep.input_limit()` is the limit (the server's, once a client is
welcomed). `set_input` panics over it; `try_set_input_bytes` returns an
error instead, and also says `ErrorKind::Limit` while the player's earlier large
commands still wait for the server, so a game can keep a command until it
goes out:

```rust
use ponko::net::{Lockstep, ServeOptions};
# use ponko::prelude::*;
# fn main() -> Result<(), ponko::prelude::Error> {
let options = ServeOptions::default().with_max_input_bytes(128 * 1024);
let server = Lockstep::serve("0.0.0.0:7777", options)?;
# let _ = server;
# Ok(())
# }

/// Sends `command` (the game's own encoding), or keeps it for a later frame.
fn send_command(ctx: &mut Ctx, command: &mut Option<Vec<u8>>) {
    let Some(bytes) = command.as_deref() else { return };
    match ctx.net.lockstep.try_set_input_bytes(bytes) {
        Ok(()) => *command = None,
        Err(e) if e.kind() == ErrorKind::Limit => {}
        Err(e) => {
            // Over ctx.net.lockstep.input_limit(): split it in the game, or refuse it.
            eprintln!("{e}");
            *command = None;
        }
    }
}
```

A player's large commands run one after another, in the order sent, and
the server lets a tick larger than a packet out only once every client
has the previous one: a player who sends large commands faster than the
slowest client downloads them waits (`ErrorKind::Limit`), not the session.
Limits hold against a hostile client: the server keeps at most
`max_input_bytes` of partial and queued large commands per client, drops
parts for transfers it doesn't know, and drops a client that announces a
larger input with `DropReason::InputTooLarge`; its session ends with that
reason. A client that falls more than 16 MiB of large ticks behind is
dropped with `DropReason::TickHistoryLimit`. Classic lockstep (`Lockstep::host`,
`Lockstep::join` to a host, the lobby relay) keeps the 1024-byte limit, and the
C and C++ bindings too.

**Many joins at once.** Joins and resyncs that ask within about two
seconds of each other share one capture of the state: the game thread
copies it once, a background job encodes it, and every client downloads
the same bytes. The server sends each client its chunks at a pace it
learns from that client's acknowledgements (a window that grows while
chunks arrive and halves when they are lost), so a slow link doesn't take
bandwidth from the others, and it spreads a flush over the clients in
turn. While a capture is shared, the server keeps the ticks since it.

`Lockstep::serve_loopback(clients, options, link)` connects a server and its
clients in memory over a `LinkQuality` that loses, delays and reorders
packets, for tests; [`PONKO_NET_LINK=mobile`](replication.md#play-it-on-a-bad-connection)
plays a running session over one: `tests/net_served.rs` runs 64 and 128 players, a
client that stalls, late inputs and a drop and rejoin with it;
`tests/net_desync.rs` a served client that diverges and resyncs, and one
dropped after its resyncs.

What it costs and what it doesn't do yet:

- Bytes per tick, measured at 60 Hz on localhost with a dedicated server
  (`served_cost` in `tests/net_served.rs`, release build): with 8
  players each giving an order every tick, 161 B from the server to each
  client and 84 B back; with 64 players, 862 B and 83 B. With an order
  every 30 ticks, 39 B and 35 B at 8 players, 60 B and 35 B at 64. The
  server sends each client one packet per tick, so its upload grows with
  players times the size of a tick.
- The server's own work per tick (`LockstepStats::busy`, including its short
  polls between ticks) was about 20 to 40 µs with 8 players and 80 to
  160 µs with 64, on one desktop machine running every client as well.
- A warm server and client allocate nothing per tick
  (`tests/net_served_alloc.rs`).
- Thirty-two clients joining a running server with a 50 MiB state within
  one second (`many_joins_cost` in `tests/net_served_joins.rs`, release
  build, in memory with 2 ms each way): one capture, which held the game
  thread about 1 ms and encoded in 12 ms on a job; the server's memory
  grew by 52 MiB, about the state once; the joins took 1.2 to 2.7 s, and
  the longest gap between ticks on the server and the clients already in
  stayed at 19 to 24 ms (17 ms before the joins). Before captures were
  shared it took 25 captures and 1.2 GiB. Over UDP on one loaded machine
  the same burst moved about 67 MiB/s, so the last joiner took 24 s.

- Over UDP and WebSocket (`accept_web`) only: not yet through Steam or the
  lobby relay, and Rust only (no C or C++ binding yet).
- A client's inputs reach the others only through the server, so the
  smallest delay is a round trip to the server.

## Over Steam

With the `steam` feature, Steam carries the packets: players meet in a
friends-only Steam lobby, invites come from the Steam overlay, and Steam's
relays get through any router, with no port forwarding and no addresses
to type. The lockstep itself is the same, so nothing else in the game changes.

```toml
ponko = { version = "0.2", features = ["steam"] }
```

The host makes the lobby and invites; a friend either launches the game
from the invite (Steam passes `+connect_lobby`) or accepts it while the
game waits:

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/lockstep.rs:steam}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:steam_setup}}
```

</div>
</div>

Only players in the lobby reach the session. One who leaves it (or whose
game crashed: Steam takes them out) is gone from the session at once, and
the session ends when its host leaves, also though Steam then makes another
player the lobby's owner.

While connecting, `ctx.net.lockstep.steam_lobby()` is the lobby, and
`ctx.net.lockstep.steam_invite()` opens the overlay's invite dialog (the example
does that on the I key). The Steam calls take and return Ponko's own types:
`SteamClient` (started once with `SteamClient::init_app`), `SteamLobbyId` and
`SteamUserId` (64-bit numbers: `from_raw`, `raw`, and they print and parse as
that number), so a new version of the `steamworks` crate doesn't change your
code. With the `steamworks` client (below), they convert to and from its
`LobbyId` and `SteamId` with `From`/`into()`, as unstable as that client. Achievements, stats, cloud saves, rich presence, the overlay and the
Deck's text input are `ponko::steam::Steam` ([Shipping on Steam](steam.md);
`Steam::with_client` shares this client). For the parts of Steam Ponko
doesn't wrap (Workshop, inventory), `client.unstable_steamworks()`
is the `steamworks` client underneath and `ponko::net::unstable_steamworks`
the crate; those are
[unstable](https://github.com/ponkoengine/ponko/blob/main/STABILITY.md#unstable),
so their `steamworks` version may change in any Ponko release.

Shipping: the game needs Steam running, its Steam app id (480, Valve's
test app "Spacewar", works for development) and Valve's `libsteam_api`
library next to the executable (`libsteam_api.dylib`, `libsteam_api.so`
or `steam_api64.dll`). Cargo finds it for `cargo run`, examples and
tests, and `ponko package` puts it beside the program
([Shipping on Steam](steam.md#depots-from-ponko-package)). For C
and C++, build ponko_ffi with `--features steam`.

Try it with two Steam accounts on two machines:
`cargo run --example lockstep --features steam -- steam` on one, press I
to invite, and `cargo run --example lockstep --features steam -- steam-join`
on the other, then accept the invite.

## In the browser

A web build can't open UDP sockets, so browser players connect over
**WebSocket**, which every browser has. The host keeps its UDP socket for
desktop players and also listens for browsers with `accept_web`; a web
build joins with `Lockstep::join_web` and the host's URL. Desktop and browser
players are in one session and one player count, and the lockstep itself
is the same, so nothing else in the game changes (port 0 picks a free port;
`web_addr()` says which):

<div class="lang-pair">
<div>

```rust
# use ponko::net::Lockstep;
// The host (a desktop game, or a headless server): UDP on 7777 for
// desktop players, WebSocket on TCP port 7778 for browser players.
let host = Lockstep::host("0.0.0.0:7777", 4)?.accept_web("0.0.0.0:7778")?;
// The web build: the page's host, port 7778.
let browser = Lockstep::join_web("ws://127.0.0.1:7778")?;
# let _ = (host, browser);
# Ok::<(), ponko::prelude::Error>(())
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/multiplayer.cpp:lockstep_web}}
```

</div>
</div>

The lockstep example plays this way:
`cargo run --example lockstep -- host 7777 --players 3 --web 7778`, then
`web/build.sh lockstep`, serve `target/web/lockstep` and open it in two
browser windows (its page joins `?server=ws://...`, or port 7778 of the
page's own host). A desktop game can join over WebSocket too
(`join-web ws://127.0.0.1:7778`), for networks that only let web traffic
through.

Things to know:

- **Why WebSocket.** It works in every browser and needs nothing on the
  server but a TCP port. It is reliable and ordered, which costs nothing
  here: a lockstep tick waits for every player's input anyway, so an
  unreliable channel would make no tick run sooner. The packets are the
  same as over UDP, one WebSocket message each. An unreliable browser
  transport would help [messages](messages.md) more than
  lockstep: [WebRTC data channels](webrtc.md) (feature `webrtc`) carry
  message endpoints peer to peer, with real unreliable lanes, also between
  two browsers.
- **`https://` pages need `wss://`.** The host speaks plain `ws://`. A page
  served over HTTPS may only open `wss://` URLs, so put a TLS proxy (Caddy,
  nginx) in front of the WebSocket port and join `wss://your.host/...`.
  Connections are unauthenticated, like UDP sessions.
- **C and C++** games do the same: `ponko_game_lockstep_accept_web` and
  `ponko_game_lockstep_join_web`. `examples/cpp/multiplayer.cpp` hosts on
  the desktop and joins from a page, built with
  [`web/build-cpp.sh`](web.md#c-and-c).
- **A page never opens UDP.** `join` and `host` there are an error that names
  `join_web`.
- **Hidden tabs stop.** A browser gives a tab that isn't shown (behind
  another tab, or minimized) no animation frames, so its player stops
  sending inputs and the session waits for it. Players in one browser
  should use separate windows.

`web/smoke/multiplayer.mjs` in the engine's repository checks it in a
headless browser: two tabs of the web build, a native host and a native
client over UDP play the lockstep example together, and all four must end
up with the same world.

## Testing

`Lockstep::loopback(players)` connects sessions in memory, so a test can run a
whole match headless, one thread per player, and check that every world
ends identical:

```rust
{{#include ../../tests/net.rs:loopback}}
```

## Cost

Measured with `cargo run --release -p ponko_bench -- net`: 10,000 ticks of
a small input-driven sim take 2 ms offline and 8.5 ms as two loopback
peers in two threads (under 1 µs extra per tick, mostly waiting for the
other thread). The guest sends about 48 bytes per tick. At 60 ticks per
second that's under 3 KB/s per player, whatever the size of the world.

Try it: `cargo run --example lockstep -- host 7777` in one terminal and
`cargo run --example lockstep -- join 127.0.0.1:7777` in another. A whole
game is [Legions with two players](legions.md#two-players): 100,000 units,
players who come and go, and a recording of the battle.
