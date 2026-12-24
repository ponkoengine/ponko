# Parts for your own protocol

> **Maturity: [experimental](maturity.md).** Game: none. Tests: `tests/net_replication.rs`,
> `tests/net_prediction.rs`,
> on loopback. Platforms: Linux, macOS and Windows, headless (the workspace
> tests in the list of checks). Graphics: not involved. Missing: a game that writes its
> own protocol with them.

**An ordinary game doesn't need this chapter**: [replication](replication.md)
does everything here from a list of components. It is built from the same
pieces and adds the wire format, deltas against acknowledged baselines and a
bandwidth budget. These are in `ponko::net::parts`, for a game that keeps its
own packet format.

Client/server and co-op games usually don't run lockstep: each player owns
their own motion (and the vehicle they drive), the host owns the rest, and
state travels as snapshots on an unreliable lane. The engine moves the bytes
(`NetMessages`) and gives you small helpers for the parts every such game
rewrites, **without imposing a wire format**: they take decoded values and
return decisions. You keep your own packet codec. None of them touches the
network, so they're plain data structures that work (and test) without a
session, in Rust and from C and C++.

In Rust, `NetSnapshots` keeps one `SnapshotStream<Pose>` per entity id with
its duplicate filter (`accept`, `stream(id).push`, `sample(id, now)`,
`remove`). Keep it, and the `Interest` you update on your send tick, in a
resource. The engine drives neither: only the game knows when a packet
arrived and who is looking.

## Showing remote things smoothly: snapshot interpolation

Packets arrive unevenly, out of order, twice, or not at all; drawing each one
as it comes makes remote entities jitter. Instead, buffer the snapshots and
draw the entity a little in the past (**100 ms** by default), always between
two snapshots you already have.

A `SnapshotStream` is one remote entity's buffer plus an estimate of the
sender's clock. For each decoded packet, `push` the sender's timestamp, your
own clock and the state; every frame, `sample` your clock:

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/net_replication.rs:snapshots}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:snapshots}}
```

</div>
</div>

- **Pose:** a position, a rotation and an optional velocity. Position is
  interpolated linearly, or along a cubic Hermite curve when both
  neighbouring snapshots carry a velocity (smoother through turns, and at low
  send rates). Rotation uses slerp. Rust's `SnapshotStream<T>` and
  `SnapshotBuffer<T>` work for any state you implement `Interpolate` for
  (`f32`, `Vec2`, `Vec3` and `Quat` already are); C and C++ have the pose.
- **Late packets:** when the buffer runs dry, the entity is **extrapolated**
  from the newest snapshot (by its velocity, or the speed between the last two
  snapshots) for at most **250 ms**, then held where the prediction ended,
  never snapped back. `sample` says which one you got (`Interpolated`,
  `Extrapolated`, `Held`), which is handy for showing a "connection problem".
  Rotation is held, not predicted.
- **Out of order and duplicates:** snapshots are stored by timestamp, so a
  late one still lands in the right place and a second copy is ignored
  (`push` tells you which).
- **The clock:** timestamps are on the sender's clock, which is none of
  yours. `ClockSync` learns the offset from the packets alone, no round
  trips: it follows the fastest of the recent packets (the 4th smallest of
  the last 32, so jitter and late packets don't move it, and neither do a few
  freakishly fast ones) and smooths that, so it also follows clock drift.
  A clock that jumps (the sender restarted) is noticed after 8 packets and
  the estimate starts over. Use any clock you like for yours (`ctx.time.elapsed()`),
  the same one for `push` and `sample`.
- **Teleports:** `clear()` the stream when something respawns or teleports,
  or it slides across the map. `reset()` on a new connection.
- **Tuning:** `SnapshotConfig` has `delay` (make it more than the gap between
  your packets plus their jitter), `max_extrapolation` and `capacity`
  (snapshots kept; at least twice `delay` × your send rate).

With the `3d` feature, the `NetPose` component holds a stream and the system
`systems::apply_net_poses` sets the `d3::Transform` position and rotation of every entity
that has one, from `ctx.time.elapsed()`; add it with `Game::system` so entities move
every frame:

```rust
# let mut game = Game::new("t", 800, 600);
game.system(systems::apply_net_poses);
// from the message handler:
//   world.get_mut::<NetPose>(entity).unwrap().stream.push(sender_time, ctx.time.elapsed(), pose);
```

## Who may update what: authority epochs and sequence numbers

With mixed authority, a handoff (the guest takes the wheel of a car the host
was driving) races with updates still in flight from the old owner. An
`Authority` is an owner peer and an **epoch**; a handoff bumps the epoch, and
updates carry the epoch they were sent under, so a late packet from the
previous owner is recognised and dropped (`AuthorityCheck::Stale`) instead of
yanking the car back:

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/net_replication.rs:authority}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:authority}}
```

</div>
</div>

Whoever decides (usually the host) calls `handoff` and announces
`(owner, epoch)` on a **reliable** lane; the others `adopt` it. An update that
overtakes its announcement is `Ahead`: drop it, or hold it until the
announcement arrives. If two peers hand the same entity off at once, `adopt`
breaks the tie in favour of the lower peer id, so everyone ends up with the
same owner.

For unreliable state updates, number them with a wrapping 16-bit sequence.
`seq_newer(a, b)` compares with wrap-around (65535 is followed by 0), and
`LatestWins` is the per-entity filter: it accepts an update only if its
`UpdateStamp { epoch, seq }` is newer than everything accepted before for the
same entity, which drops duplicates, reordered packets and updates from an old
epoch in one call (see `newest.accept(...)` in the snapshot example above).
Forget an entity with `forget` when it's gone, and after a long silence (half
the sequence range, 32,768 updates, is the limit for an unambiguous
comparison).

## Who needs what: interest by distance

Sending every entity to every peer doesn't scale. An `Interest` decides, per
peer, which entities to send and how often, from the position of that
peer's viewer(s) (the avatar, the camera) and the entities' positions. The
rings are `InterestConfig::tiers`; by default entities within 40 units are
sent every tick, within 120 units every 4th tick, and beyond that not at all.

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/net_replication.rs:interest}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:interest}}
```

</div>
</div>

Call `update` once per send tick with all viewers and entities. Then
`entries` (Rust: `due` for just the ones to send now) lists what each peer is
interested in, with the ring (`tier`), the distance and a `send` flag, and
`changes` reports entities that **entered** (spawn them on that peer) or
**left** (despawn them, also when the entity is gone from the world). An
entity that has just entered always has `send` set.

- **Hysteresis** (5 units by default): an entity moves to a closer ring only
  once it is that far inside it, and to a farther ring (or out of interest)
  only once it is that far outside. One standing on a boundary doesn't flicker
  in and out, and doesn't cost a spawn and a despawn every other tick.
- **Staggering:** the slow rings send on different ticks for different
  entities (by id), so a ring of 1,000 entities every 4th tick is 250 sends
  per tick, not 1,000 every 4th. Turn it off with `stagger: false`.
- **Scale:** the entities go into a spatial grid first, so a peer only looks
  at those near its viewers, and the buffers are reused. One `update` in a
  release build on a laptop: 1,000 entities and 4 peers took 28 µs, 5,000
  entities and 8 peers 65 µs, 20,000 entities and 8 peers 272 µs (about 350
  entries in range in total); with everything in range of everyone (5,000
  entities, 8 peers, 29,000 entries) 1.4 ms, about 50 ns per entry. A peer
  may have several viewers
  (split screen); an entity counts by its nearest. Positions are 3D; for a
  flat world, use a constant height.
- Peers that have no viewer in an `update` are forgotten, with their entities
  reported as left; call `remove_peer` when one disconnects.

## Your own player at once: client prediction

With the server in charge of the world, a client that sends its input and
waits for the result feels a round trip late (150 ms is enough to feel
sluggish). Instead the client **predicts**: it runs its own input through
the same step the server runs, at once, and keeps the inputs the server
hasn't confirmed. The server answers with its state and the number of the
last input in it; the client compares that with what it predicted for that
input, and only if they differ, starts again from the server's state and
**replays** the newer inputs. A correction moves the player, so the drawn
position **slides** there instead of jumping. As with the other helpers,
the packets are yours.

The step both sides run, for one input:

```rust
{{#include ../../examples/net_prediction.rs:step}}
```

A `Prediction` on the client, an `InputQueue` per client on the server, and
a `Smoothing` for what the client draws:

```rust
{{#include ../../examples/net_prediction.rs:setup}}
```

Every fixed tick the client predicts and sends the inputs the server hasn't
confirmed. Sending all of them (or the newest 16) every tick means a lost
packet costs nothing: the next one repeats it.

```rust
{{#include ../../examples/net_prediction.rs:client_tick}}
```

The server pushes every input it receives (repeats and late ones are
ignored), takes them in order with `pop`, and sends its state with `ack`:

```rust
{{#include ../../examples/net_prediction.rs:server_tick}}
```

The client reconciles each state and draws through the smoothing:

```rust
{{#include ../../examples/net_prediction.rs:reconcile}}
```

`examples/net_prediction.rs` runs this over an in-memory link with 150 ms of
round trip and every 10th packet lost, with a wind on the server that the
client doesn't know about: the player moves on the tick of the input, no
input is lost, every correction is under 0.07 units and slides in no faster
than the wind itself (0.034 units a frame), and the client ends exactly
where the server is.

- **Inputs:** `predict(input, step)` numbers each input with a wrapping
  16-bit sequence and keeps up to 256 unconfirmed ones (`with_capacity`
  for more); `unacked()` lists them. `previous()` and `state()` are the
  last two ticks, to draw between them.
- **Reconciling:** `reconcile(ack, state, step)` returns `Confirmed` when
  the server agrees (compared with `==`: give your state a `PartialEq`
  with a tolerance if the two sides can differ by rounding), `Corrected`
  with the state before the correction and the number of inputs replayed,
  or `Ignored` for a state older than one already reconciled, a duplicate,
  or an input never predicted. `reset` sets the state outright (respawns).
- **The server:** `InputQueue` keeps a client's inputs in order and gives
  each out once. With **one step per input** (`while let Some(..) = pop()`)
  the server's state after input *n* is exactly the client's prediction
  for *n*; a late packet makes the player catch up in one tick (limit the
  inputs per tick if a client could send too many). When the step is the
  engine's (a body or a character stepped with everything else), take
  **one input per tick** and repeat `last()` while none arrives; those
  ticks belong to no input, so the client is corrected after them.
  Inputs that never arrived in any packet are skipped (`stats().skipped`).
- **Smoothing:** `correct(before, after)` takes the jump; `apply(value)`
  is where to draw; `update(dt)` lets it fade. The offset halves every
  `half_life` (0.1 s); jumps bigger than `snap` show at once. It works for
  `f32`, `Vec2`, `Vec3`, `Quat` and `Pose` (position and rotation), and any
  type you implement `Smooth` for. The simulation always uses the corrected
  state: only the picture lags.

**What can be predicted.** Whatever your step function computes from the
state and the input: movement you integrate yourself (2D or 3D), a
kinematic body you move by its transform, and the walking character, whose
step is `ctx.physics3d.move_character` (see
[3D physics](physics3d.md#a-walking-character)): the same move the physics
step makes, bit for bit, so the server can step a `d3::Character` normally
and the client predicts and replays it with that call. Limits:

- Replay sees the world **as it is now**: other bodies are not moved back
  to where they were at the replayed tick. Static levels replay exactly;
  near moving things (other players, doors, platforms), expect small
  corrections, which the smoothing hides.
- **Dynamic bodies** (2D or 3D) are not rewound: the physics world can't
  step one body back in time. Predict a body the player drives with a step
  of your own (or as a kinematic body), let the server own the bodies it
  pushes, and show those with snapshot interpolation. Pushes from a
  predicted character happen on the server's step.
- Exact agreement needs the **same step on both sides**: the same code,
  numbers and fixed tick. Different builds or platforms may round
  differently (feature `physics-determinism` makes the physics agree);
  then corrections are tiny and smoothed rather than absent.

**From C and C++.** The state and the input are plain bytes there: a
`ponko::prediction<State, Input>` takes any trivially copyable types, and a
step that is any callable `void(State&, const Input&)`. The server keeps a
`ponko::input_queue<Input>` per client.

```cpp
{{#include ../../examples/cpp/guide.cpp:native_prediction}}
```

```cpp
{{#include ../../examples/cpp/guide.cpp:native_prediction_loop}}
```

- **Copies:** the state and every input are copied in and out; nothing
  keeps a pointer to yours. States are compared **byte for byte**, so give
  the state no padding and make the step produce the same bytes on both
  sides (fixed point, or rounded floats).
- **Replay is deterministic:** a correction calls the same step with the
  stored inputs, oldest first, so the same server state and inputs give the
  same result every time.
- **A step that throws** stops the call: the remaining replay steps are
  skipped, the exception comes out of `predict` or `reconcile`, and the
  state is whatever the finished steps left. Call `reset` with a state you
  trust before predicting again. The step must not call its own prediction.
- **Capacity** is 256 unconfirmed inputs by default (`prediction(state,
  capacity)`, at most 32768); `unacked(seqs, inputs, n)` copies them without
  allocating, and a steady predict-and-reconcile loop allocates nothing.
- `Smoothing` stays Rust-only: fade the drawn offset from `*r.before`
  yourself.

C has the same thing as `ponko_prediction_new` (state size, input size,
capacity), `ponko_prediction_predict` and `ponko_prediction_reconcile` with
a `PonkoPredictStepFn` (it returns `false` to stop the call; buffers are
16-byte aligned), and `ponko_input_queue_*`. This covers the client and
server bookkeeping only; sending the packets and running a live game over a
real network are still yours, as in Rust.

## Testing it

Everything above is pure data, so tests need no sockets: feed `push` with
recorded or simulated packets and a made-up clock. The engine's own tests also
run two `NetMessages::loopback_lossy` endpoints with extra delay and jitter,
exchanging snapshots built with these helpers
(`tests/net_replication.rs`), and every helper has tests for jitter,
reordering, packet loss, the extrapolation cap, handoff races, sequence
wrap-around and interest hysteresis. `tests/net_prediction.rs` plays a
client and a server over a lossy loopback with 150 ms of round trip, and
replays the character controller against the physics step.
