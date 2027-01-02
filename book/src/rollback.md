# Rollback

> **Maturity: [experimental](maturity.md).** Game: none. Tests: `tests/net_rollback.rs`,
> `tests/game_rollback.rs`, `tests/game_rollback_3d.rs`,
> on loopback. Platforms: Linux, macOS and Windows, headless (the workspace
> tests in the list of checks). Graphics: not involved. Missing: a game that uses it, and
> hosting, joining and a relay: the game carries the packets itself. It may
> become a setting of lockstep or go.

[Lockstep](lockstep.md) waits: a tick runs once every player's input for it is in, and
input delay hides the round trip. That suits strategy games; a fighting or
racing game wants the press to show on the next frame whatever the ping.
**Rollback** (GGPO-style) runs every tick at once: inputs that haven't
arrived are **predicted** (each player keeps pressing what they pressed
last), and when a real input differs, the game **loads** the state saved
before that tick and **re-simulates** the ticks since with the real
inputs. It costs a save every tick and a few extra ticks when a guess was
wrong, so it fits games whose state is small and whose tick is cheap.

`ponko::net::Rollback` is the session: input delay, prediction, the saved
states, when to roll back, a stall when a peer falls too far behind, and
the packets that carry inputs between peers. The game implements
`RollbackGame`: save and load **its own** state, and advance one tick from
every player's input. What the state holds is up to the game; here, an ECS
world whose bodies are copied component by component:

```rust
use ponko::net::{Rollback, RollbackGame};
use serde::{Deserialize, Serialize};

#[derive(Component, Clone, Copy)]
struct Body { pos: Vec2, vel: Vec2 }

/// One player's input for one tick. `Default` is "nothing pressed".
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default)]
struct Pad { x: i8, jump: bool }

struct Match { world: World, tick: u64 }

/// What a save holds: every body, and the tick.
#[derive(Default)]
struct Saved { tick: u64, bodies: Vec<(Entity, Body)> }

impl RollbackGame<Pad> for Match {
    type State = Saved;
    fn save(&mut self, into: &mut Saved) {
        into.tick = self.tick;
        into.bodies.clear(); // reuses the buffer: no allocation per tick
        into.bodies.extend(self.world.query::<(Entity, &Body)>().iter().map(|(e, b)| (e, *b)));
    }
    fn load(&mut self, from: &Saved) {
        self.tick = from.tick;
        for &(e, b) in &from.bodies {
            *self.world.get_mut::<Body>(e).unwrap() = b;
        }
    }
    fn advance(&mut self, inputs: &[Pad]) {
        // Everything a tick reads comes from the state and `inputs`; the
        // randomness is seeded by the tick, so a re-simulation repeats it.
        let mut rng = Rng::new(self.tick);
#         let _ = (inputs, rng.u64());
        self.tick += 1;
    }
}

# let mut world = World::new();
# let mut game = Match { world, tick: 0 };
# let pressed = Pad::default();
# fn send_to_peers(_: &[u8]) {}
# let received: Vec<Vec<u8>> = Vec::new();
// Player 0 of 2: two ticks of input delay, at most 8 ticks predicted.
let mut session = Rollback::new(2, 0).input_delay(2).max_prediction(8);
// Every fixed tick: what arrived, the tick, and a packet out.
for packet in &received {
    session.receive(packet);
}
session.advance(&mut game, pressed);
send_to_peers(session.packet());
```

- **Packets:** `packet()` is one datagram (at most 1,400 bytes) for every
  other peer; send it each tick over any unreliable transport, such as
  [messages](messages.md) on `Lane::Unreliable`. It repeats
  every input the peers haven't acknowledged, so a lost packet costs only
  bytes. `receive` takes theirs, in any order, duplicates included, and
  ignores packets from a session with other settings.
- **Input delay** (default 2 ticks, at most 16): input given now is used
  that many ticks later on every peer. Two ticks make a 33 ms round trip
  invisible at 60 Hz; 0 rolls back every time an input changes. Every
  peer must use the same delay.
- **Prediction window** (`max_prediction`, default 8, at most 32): a peer
  runs at most that many ticks past the last tick it has everyone's input
  for, then `advance` returns `Advance::Stalled` until packets come. It is
  also the deepest rollback, so the worst tick costs one load and
  `max_prediction + 1` saves and ticks.
- **Desyncs:** give `RollbackGame::checksum` a hash of a saved state and the
  peers compare it every `checksum_every` confirmed ticks (default 60);
  `desync()` names the first tick and player that differ.
- `stats()` counts ticks, predicted ticks, rollbacks, re-simulated ticks,
  the deepest rollback, stalls and bytes sent; `confirmed_frame()` is the
  last tick that will never be rolled back.
- **Free when unused:** nothing runs unless a game makes a `Rollback`: no
  thread, no socket, no work in the engine's loop. The game calls it from
  its own fixed tick.

`tests/net_rollback.rs` plays two and four peers over a scripted network
with 4–8 ticks of latency (so packets reorder), 10% loss and duplicates:
every peer ends in exactly the world an offline run with the same inputs
reaches, and the confirmed checksums agree on every tick.

## Rolling back a whole `Game`

`ponko::net::GameRollback` is the same session with the engine as the
game: start it with `ctx.net.start_rollback`, and from then on every
simulation tick runs through it. Before each tick the engine saves the
world (every component, the entity allocator, the resources you registered),
both physics worlds, the events and the tick; when an input arrives that
differs from the prediction, it loads the state saved before that tick and
runs the simulation systems again up to the present, within the frame.
Simulation systems read every player's input for the tick; frame systems
give this player's input and carry the packets:

```rust
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default)]
struct Pad { x: i8, jump: bool }

/// `Clone`: a rollback copies every component.
#[derive(Component, Clone, Copy)]
struct Fighter { player: usize, x: f32 }

/// A simulation system: every player's input for this tick, real or predicted.
fn walk(ctx: &mut Ctx) {
    let Some(pads) = ctx.net.rollback_inputs::<Pad>() else { return };
    ctx.world.query::<&mut Fighter>().for_each(|f| f.x += f32::from(pads[f.player].x));
}

/// A frame system: this player's input out, the peers' packets in.
fn network(ctx: &mut Ctx) {
#     fn read_pad(_: &Ctx) -> Pad { Pad::default() }
#     fn send_to_peers(_: &[u8]) {}
#     fn received() -> Vec<Vec<u8>> { Vec::new() }
    let pad = read_pad(ctx);
    let Some(session) = ctx.net.rollback::<Pad>() else { return };
    session.set_input(pad);
    send_to_peers(session.packet());
    for packet in received() {
        session.receive(&packet);
    }
}

Game::new("duel", 640, 360)
    .sim_system(walk)
    .system(network)
    .run_headless_with(10, |ctx| {
        ctx.world.spawn((Fighter { player: 0, x: 0.0 },));
        ctx.world.spawn((Fighter { player: 1, x: 100.0 },));
        // Player 0 of 2, started on every peer at the same tick of the same world.
        ctx.net.start_rollback(ponko::net::GameRollback::<Pad>::new(2, 0).input_delay(2));
    });
```

The session's settings, packets, stalls and stats are `Rollback`'s
(above). What the engine does for you, and what stays yours:

- **Components** must be `Clone`; `#[derive(Component)]` notices, and a
  hand-written `impl Component` (or a generic one) is registered with
  `World::register_clone`. A tick panics with the component's name
  otherwise. C and C++ components are copied as bytes unless they have a
  destructor. **Resources** are saved if they derive `Resource` and
  `Clone`, or if registered with `World::snapshot_resource`, or with
  `World::snapshot_resource_part` when only a little of a large one changes;
  others (a menu that is open, a sound handle) keep their values through a
  rollback, and so does one with `#[resource(no_snapshot)]`. Give that to what
  only frames change. The engine registers
  its own: the state machines of `Game::state`, the clock of the timers and
  what changes on a [navmesh](#navmeshes).
  [Rewind](rewind.md) follows the same rules, for one player and while
  debugging.
- **[States](states.md)** come back with their stack, tick counts and
  waiting change. On-enter and on-exit work runs again with its tick; a
  state screen follows the state the frame shows.
- **The [hierarchy](hierarchy.md)** comes back too: what hangs off an entity
  that died goes in the same tick as without a rollback, and children keep
  their order.
- <a id="navmeshes"></a>**[Navmeshes](navigation3d.md):** the crowd goes back
  with the routes it follows, and the tiles that moving obstacles carved go
  back to what they were, so agents walk on exactly as they did. The ground
  isn't copied: a snapshot costs as much on a small level as on a large one.
  Two things can still make an agent plan its route again where it didn't
  the first time: a link that was added, moved or removed in the ticks that
  run again, and baking a part of the ground during a session. Open and close
  links with `NavLink::open` instead, and bake before the session starts.
- **Streamed ground** (`LargeTerrain`, `Planet`, `FarTerrain`) is made by the
  frames. When a rollback goes back to before it last changed, its next
  update puts its entities back, from the data it holds, without building
  anything again.
- **Entity ids:** a load restores the allocator too, so the next spawns,
  direct or through commands, get the ids they got the first time. While a
  session runs, the ids commands set aside are tidied after every tick
  instead of once a frame, so they don't depend on how many ticks a frame
  ran. Keep the same `ctx.world` while a session runs.
- **Events** sent in a tick that runs again reach simulation systems as
  they did the first time, including those read a tick later. Frame
  systems keep their read positions, so they aren't shown events again;
  events a frame system sent to simulation systems after the loaded tick
  are forgotten (send input through the session instead).
- **Sounds** started while a tick runs again are dropped: they were heard
  the first time. `ctx.net.is_resimulating()` tells your own one-shot
  output (rumble, log lines) to skip too. A wrong
  prediction's sound has been heard; a tick that runs again doesn't add
  the corrected one.
- **Animations and particles:** frames play sprite animations, 2D
  skeletons, 3D animators, particle emitters and trails, and no frame runs
  again. After each tick that does, the engine plays them for as long as the
  frames between it and the next tick took, so they go on where they were.
  Start them and burst particles in a simulation system as in any other game,
  also in a tick that runs again: an attack that was predicted right doesn't
  start over.
- **The clock:** the sim tick goes back with the state, so `ctx.random()`,
  `sim_time()` and `every(n)` systems repeat exactly. Timers and cooldowns
  are components or resources, so they are restored with them.
- **[Sequences](sequences.md)** go back to the step they were at: what a step
  did in a tick that runs again is done once more, and not twice. Start them in
  a simulation system or before the session.
- **Physics:** `ctx.physics` and `ctx.physics3d` are saved and loaded whole
  (`save_state` / `restore_state`, also callable yourself): bodies, colliders,
  joints, contacts, islands, the broad phase and the links to entities. A
  loaded world steps bit for bit like the original; a load builds a fresh
  rapier pipeline, as the joint solver keeps indices there. The world, the
  events and the change positions reuse their memory: once warm, saving and
  loading them allocates nothing (`tests/game_rollback_alloc.rs`). The
  physics don't yet: rapier (0.36) can only copy its world with `clone`,
  which allocates for every body, collider and contact pair, about 5.8
  allocations per body for each save and each load (580 at 100 boxes,
  7,950 at 1,000; 0.038 ms and 0.38 ms per save on an idle M4 Max), and a few even for an empty world when a physics feature is
  compiled in. Profiling shows them apart, in the `rollback/save physics`
  and `rollback/load physics` scopes.
- **Change detection:** a load restores every change stamp and removal
  log as old as it was at the save, and moves what each simulation system
  has seen by the same amount, so `Added` and `Changed` filters and
  `removed` show a tick that runs again exactly what they showed it the
  first time (`tests/game_rollback_changes.rs` counts them through many
  rollbacks against an offline run). Frame systems keep what they have
  seen: after a load they may be shown values the load put back as changed.
- **Not restored:** component hooks don't run on a load. The UI, the
  camera and everything frame systems keep are not part of the state.
- **Desyncs:** checksums are `world_hash`es (every reflected component and
  resource) of the saved worlds, taken only on the ticks the session
  compares (`checksum_every`).
- A stalled tick still counts as one of `run_headless`'s ticks. A game uses
  rollback or lockstep, not both.

`tests/game_rollback.rs` runs two headless games on two threads over a
scripted link (latency, jitter, 10% loss, duplicates; and one slow enough
that the peers stall): the game spawns and despawns through commands,
sends events read a tick later, plays sounds and draws from
`ctx.random()`. Every per-tick checksum agrees, and each peer's world at
the end has the world hash of an offline run at that tick, with and
without 2D physics. `tests/game_rollback_3d.rs` does the same with 3D
physics (players pushing a pile of boxes), packets 1 to 5 frames late and
handed over newest first, and one peer's packets held back for 7 frames,
which forces rollbacks of several ticks at once.

## From C and C++

The same session runs in a C or C++ game, with each player's input as a
plain struct of at most `PONKO_ROLLBACK_INPUT_MAX` (32) bytes:
`ponko_ctx_rollback_start` with a `PonkoRollbackConfig` (from
`ponko_rollback_config_default(players, player)`), then
`ponko_ctx_rollback_set_input`, `_packet` and `_receive` in a frame system
and `ponko_ctx_rollback_input` in simulation systems;
`_resimulating`, `_frames` (the frame and the confirmed frame), `_stats`,
`_desync` and `_stop` as in Rust. The C++ wrapper names them
`ctx::rollback_*`:

```cpp
{{#include ../../examples/cpp/guide.cpp:rollback_session}}
```

Components must be copyable: C and C++ components without a destructor
are copied as bytes. Name the resources that go back with
`ponko_world_snapshot_resource` (C++ `world.snapshot_resource<T>()`). World snapshots work on their own too:
`ponko_world_snapshot_new`, `ponko_world_save_snapshot`,
`ponko_world_restore_snapshot` (C++ `ponko::world_snapshot` with
`world.save_snapshot` and `world.restore_snapshot`). The C++ test
`rollback_two_peers` (`examples/cpp/tests.cpp`) runs two peers on two
threads over a link that delivers late and out of order; both end in the
world an offline run has.

## What a rollback must capture

Everything a tick reads that an earlier tick wrote. In this engine:

| State | Must the game save it? | Can it? |
|---|---|---|
| The tick | Yes: it seeds the randomness | A field in the state |
| `ctx.random()` | No: its numbers come from (seed, tick, system, entity), so a re-simulated tick draws the same ones | — |
| An `Rng` the game keeps | Yes | `Rng` is `Clone` |
| Components and resources | Those that change | Copy them, as above; `World::save` / `World::load` work but cost far more (below) |
| Spawned and despawned entities | Yes, if the tick spawns | `World::save_snapshot` / `restore_snapshot` keep the allocator, so later spawns get the same ids (`GameRollback` uses them). Not through `World::load`: it resets the entity allocator, so the next spawn can get another id than on a peer that didn't roll back (`a_world_load_does_not_restore_which_ids_new_spawns_get`) |
| 2D and 3D physics (rapier) | Yes: bodies, colliders, joints, contacts, islands, the broad phase | `ctx.physics.save_state` / `restore_state` (and `ctx.physics3d`'s): a loaded world steps bit for bit like the original. Your own rapier world: every part is `Clone`, but load it with a fresh `PhysicsPipeline`, as the joint solver keeps indices there |
| Events | Only those read in a later tick than they were sent | `GameRollback` restores the event store; with `Rollback` alone, keep such events in the state |
| Timers and cooldowns | Yes | Fields or components in the state |
| Sounds and effects | No: they are output | `GameRollback` drops the sounds and camera shakes of ticks that run again, and takes `play_effect`'s effects back with the tick that played them; otherwise play them only for confirmed ticks, or remember (tick, what) and skip repeats |
| Derived data rebuilt every tick (the spatial grid) | No | — |
| What each peer sees for itself (streamed ground, a water's surface, `play_effect`) | No | [Derived entities](ecs.md#derived-entities): not in the world hash, with ids of their own |

## What it costs

`cargo run --release -p ponko_bench -- rollback/` on an Apple M4 Max
(14 cores), on an idle machine (2026-11-22, revision `9235ea05`, load
average under 1.8): the median of three runs. A "tick" is the
test's game (players pushing a crowd); physics is a pile of 10 px boxes in
rapier that has settled for a second.

| Per operation (ms) | 100 | 1,000 | 10,000 |
|---|---|---|---|
| Typed copy, save | < 0.001 | 0.002 | 0.024 |
| Typed copy, load | < 0.001 | 0.005 | 0.049 |
| `World::save` (JSON) | 0.46 | 3.8 | 35 |
| `World::load` (JSON) | 0.026 | 0.26 | 2.7 |
| One tick of the game | < 0.001 | 0.001 | 0.010 |
| Rapier state, save (clone) | 0.038 | 0.38 | 14 |
| Rapier state, load | 0.037 | 0.37 | 6.0 |
| One rapier step | 0.017 | 0.20 | 7.7 |

The worst tick is one load plus `max_prediction + 1` saves and ticks;
with the default window of 8:

- **Without physics, typed copies:** 10,000 entities, about 0.4 ms. A
  whole two-peer session of 300 ticks with 1,000 entities over a 4–8 tick,
  10%-loss link took 4.2 ms for both peers (about 2.1 ms each) against
  0.31 ms for one offline run: 475 ticks re-simulated across both peers,
  and a save every tick.
- **`World::save` and `World::load`:** 1,000 entities already take about 34 ms
  (9 saves of 3.8 ms), and allocate about 22,000 times per save; one save
  of 10,000 entities takes 35 ms. Too slow for every tick, and they don't restore entity ids
  (above).
- **With 2D physics:** 1,000 bodies, about 6 ms (a third of a 60 Hz
  frame); 100 bodies, under 1 ms. At 10,000 bodies one step takes 7.7 ms
  and one save 14 ms, together more than a 60 Hz frame, so there is no time
  to re-simulate.

The whole-game numbers come from the same three runs. `snapshot` is `World::save_snapshot` and
`restore_snapshot` of the test's world (two players and a crowd, `Pos` and
`Vel`) into a reused snapshot: no allocation after the first save. A
`game` run is a whole `Game` running 300 ticks headless, offline or
through a `GameRollback` whose remote player's input arrives 4 frames late
and changes every 4 ticks (133 ticks run again); the engine saves before
every tick and hashes the world every 60.

| Per operation (ms) | 100 | 1,000 | 10,000 |
|---|---|---|---|
| World snapshot, save | < 0.001 | < 0.001 | 0.005 |
| World snapshot, restore | < 0.001 | < 0.001 | 0.005 |
| `Game`, 300 ticks offline | 0.56 | 0.82 | 3.6 |
| `Game`, 300 ticks through a session | 1.5 | 2.1 | 8.1 |
| `Game` with 2D physics, offline | 4.4 | 24 | — |
| `Game` with 2D physics, session | 13 | 82 | — |

The physics rows were 114 and 351 ms on a busy machine (2026-11-21, load
average 90 to 150); the idle runs agreed within 7% at 100 bodies and 14%
at 1,000.

- **Without physics** a session costs about 0.015 ms a tick at 10,000
  entities over the offline game: the snapshot is a copy of the component
  columns, far below the 1 ms a save and load of 10,000 entities may take.
  It is not incremental: copying only the archetypes that changed would
  need a change stamp per archetype, and the whole copy is already a few
  microseconds.
- **With physics** the save before every tick dominates: rapier's sets are
  cloned (about 8,000 allocations for 1,000 bodies). At 1,000 bodies the
  session adds 58 ms to the 300 ticks, about 0.2 ms a tick, so up to about
  a thousand bodies fit a 60 Hz frame with room to re-simulate, as with
  `Rollback` alone.

## When to use it

- `Rollback` with a `RollbackGame` for a game that owns a small state of its
  own, `GameRollback` for a whole `Game`: tens of thousands of entities
  without physics, about a thousand bodies with it.
- [Lockstep](lockstep.md) for big simulations: its cost doesn't grow with the
  world.
- [Replication](replication.md) when a server should own the truth. It
  predicts each player's own entity without rolling the world back.
