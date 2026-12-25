# Application messages

> **Maturity: [tested](maturity.md).** Game: none. Tests: `tests/net_messages.rs`,
> on loopback. Platforms: Linux, macOS and Windows, headless (the workspace
> tests in the list of checks). Graphics: not involved. Missing: a reference
> game and a run over a real network.

Your own bytes between a host and its clients: a turn-based game, a chat, a
lobby. It is also the transport under [replication](replication.md), which a
game with a moving world uses instead of writing a protocol.

For client/server games with their own packet format, give the game a
`NetMessages` endpoint with `Game::messages` (or set `ctx.net.messages`
later, from a menu). The engine polls it once per frame before any system
runs, also while the simulation is paused, so systems only read events and
send. Nothing else is done for you: no tick waits for a message, and no world
is kept in step.
A host accepts up to `max_clients` remote clients. Joining clients address
`PeerId::HOST`; hosts use the identifiers from `MessageEvent::Connected`.
The host can relay messages explicitly, or each P2P participant can host an
endpoint and join the others. Peer identifiers belong to one endpoint.

`Lane::Reliable` delivers complete messages once, in order, while the
connection survives. `Lane::Unreliable` never retries and discards messages
older than the most recently delivered message on that peer's lane.
Ordering is independent in each direction. Renet handles fragmentation and
reassembly for both lanes. Each application payload is limited to 1 MiB;
an unreliable fragmented message is lost if any fragment is missing.

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/net_messages.rs:messages}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:messages}}
```

</div>
</div>

`main` hosts in one game and joins from another:

```rust
{{#include ../../examples/net_messages.rs:play}}
```

Run the self-contained UDP example with
`cargo run --example net_messages --no-default-features`.
Browser clients join over WebSocket, as in [lockstep](lockstep.md#in-the-browser): the
host adds `.accept_web("0.0.0.0:7778")?` to `NetMessages::host`, and the web
build joins with `NetMessages::join_web("ws://host:7778")`. A WebSocket
delivers everything in order, so `Lane::Unreliable` messages arrive too,
only no sooner than reliable ones.
If the engine's poll fails (a socket error, or messages left unread),
`ctx.net.message_error()` says why until a poll works again, and a
dedicated server logs it. The other peers are served all the same. An endpoint
outside a game (a lobby server, a test) is polled by hand with `poll()`
once per frame; the C and C++ endpoint is polled by hand too.
`send(peer, lane, bytes)` copies the payload into a bounded channel queue;
`send_serde` encodes JSON and `MessageEvent::decode::<T>()` decodes it.
`send_to_all` targets connected peers and can partially succeed if a later
peer's queue is full. The application remains responsible for its packet
schema, authority and version negotiation. The [parts](net-parts.md) replication is built
from cover the common pieces without dictating a format.

Drain `events()` every frame, then apply any sends after dropping the
iterator (it borrows the endpoint); `next_event()` takes one at a time and
lets you send in between. Events include connections, complete
messages, and disconnections with diagnostic reasons. The default silence
and connection timeout is ten seconds; configure it with `.timeout(duration)`.
A client the host gave up while it stood still (a laptop that slept) hears
"peer timed out" as soon as it runs again, and so does one whose host was
started again.
The clock starts when you first poll the endpoint, so startup work before
that call uses none of the timeout. The joining endpoint attempts its first
hello immediately. After that, each poll advances protocol time by at most
half the configured timeout (minimum step limit of one nanosecond). This
gives peers time to respond after a stalled frame. The endpoint checks
for incoming packets before testing for silence. A peer that stays silent
across polls still times out.
`disconnect(peer)` discards pending messages, sends three best-effort leave
notifications and reports a local event. Dropping the endpoint does the same
for every peer, so a game that quits and a server that stops are noticed at
once, without a line of code. So is a browser player who closes the page:
their connection closes with it. Only when the notifications are lost, or the
machine or its network fails, do the others have to wait for the timeout.
`disconnect_because(peer, "The server restarts.")` sends a line along, which
is the reason in the other side's event.

`quality(peer)` says how good the connection is: the round trip, its jitter
and the share of the peer's packets that got lost, measured ten times a second
by the endpoint itself, over every transport and on both sides.

A full host refuses new connections with a disconnection event, and so
does a host of another protocol version (the reason starts with "version
mismatch"; hosts and clients from before message protocol 2 can't send
or read that refusal, and the join times out instead).

A version-2 host doesn't answer a version-1 hello at all, on purpose. A
version-1 client ignores every packet that doesn't start with its own
magic, and of the packets it does read, the only one that ends a join is
"host full": it would show "host is full", which is false and sends its
player looking for another server. Every other way to end a version-1
connection (a leave notification, a disconnect from the reliable layer)
comes after a welcome, so the old client would first report `Connected`.
A timeout ("peer timed out") at least doesn't claim a wrong cause, so the
join of an old client times out.

A UDP host checks that a joining client can receive at its address before
it gives the client anything: the first hello gets a small challenge with
a cookie, the client echoes it at once, and only then does the host make
the connection. That is one extra round trip on connect and none
afterwards; it is always on, and forged source addresses cost the host no
slot and no memory ([forged hellos](security.md#forged-hellos)).

Each Renet lane has a 4 MiB budget per direction per peer; a full send queue
returns `ErrorKind::Limit` so the application can retry or drop its update.
Read the events of the messages you use: from 4096 unread events or 4 MiB
on, polling still serves everyone but returns `ErrorKind::Limit`, and a peer that
goes on sending while 16,384 of its messages, or 16 MiB, wait unread is
disconnected and they are dropped. A server that only uses
[replication](replication.md) need not read events at all: joins and
leaves nobody reads don't add up. An error of sending to one peer affects
only that peer; `stats().send_errors` counts them. Polling handles
at most 256 incoming datagrams per call. `stats()` counts datagrams and bytes,
including retransmissions and control traffic. Buffers are reused for framing,
but owned messages and Renet packet batches allocate; this API does not promise
allocation-free frames.

`loopback(n)` builds an in-memory host and clients, intentionally reversing
packet arrival to exercise reordering. `loopback_lossy(n, drop_one_in)` also
drops every Nth datagram. `poll_elapsed(duration)` advances an explicit clock
for deterministic tests without sleeping, with the same first-poll and
per-poll limits as `poll()`. An endpoint the game polls (`Game::messages`)
counts wall time; `NetMessages::game_clock()` makes it count the game's
own time instead, the time since the last frame, with the same limits, so
a headless test that plays a minute in a fraction of a second still sees
its resends and timeouts happen (see [testing replication](replication.md#test-it)).

UDP sessions use nonblocking `std::net::UdpSocket` on the calling thread;
there is no async runtime or worker thread. They are **not encrypted**: who can
read the packets can read the game. Every packet carries a tag only the two ends
can make, so nobody else can write on a connection, and a player who joins again
is [known to the host](security.md#who-a-player-is) and has the same `PeerId`.
There are no accounts: who may join is the game's to decide. With feature `steam`, `NetMessages` uses Steam Networking
Messages on a separate channel from lockstep (or Networking Sockets, below). Steam sends unreliable packets without Nagle;
renet supplies delivery, ordering and fragmentation. Each transport packet is
at most 1,500 bytes, below Steam's message limit. `Lane::ReliableUnordered`
(`PONKO_LANE_RELIABLE_UNORDERED` in C++) retries without ordering messages.

Create one message endpoint per Steam client. The host creates a friends-only
lobby (1–249 clients plus host); join with its lobby id. Poll every frame and
drain the same events as UDP. Peer ids remain session-local; `steam_peer`
returns the authenticated Steam identity (a `SteamUserId`). Hosts do not automatically forward
client messages. The protocol metadata is checked before joining the message
handshake; applications should check their own game version before accepting
application messages. Host migration requires creating a new endpoint.
`NetMessages::steam_host_with` takes the lobby's visibility, as
`steam_sockets_host` does: a `Private` lobby is invite-only, and
`SteamLobby::invite_user` invites one player by `SteamUserId` (from your
own friend list) without the overlay (Rust-only for now; C and C++ use the
overlay's invite).

```rust,no_run
use ponko::net::{NetMessages, SteamLobbyVisibility, SteamUserId};
let client = ponko::net::SteamClient::init_app(480)?;
let friend = SteamUserId::from_raw(76_561_197_960_287_930); // picked from the game's friend list
let mut net = NetMessages::steam_host_with(&client, SteamLobbyVisibility::Private, 1)?;
net.poll()?;
if let Some(lobby) = net.steam_lobby().filter(|l| l.id().is_some()) {
    lobby.invite_user(friend)?; // the friend joins as from an overlay invite
}
# Ok::<(), ponko::prelude::Error>(())
```

<div class="lang-pair">
<div class="lang-rust">

```rust,no_run
use ponko::prelude::*;
let client = ponko::net::SteamClient::init_app(480)?;
let lobby_id = ponko::net::steam_lobby_from_args();
let mut net = match lobby_id {
    Some(id) => ponko::net::NetMessages::steam_join(&client, id)?,
    None => ponko::net::NetMessages::steam_host(&client, 3)?,
};
net.poll()?;
if lobby_id.is_none() {
    if let Some(lobby) = net.steam_lobby().filter(|l| l.id().is_some()) {
        lobby.set_metadata("version", "1")?;
        lobby.invite()?;
    }
}
# Ok::<(), ponko::prelude::Error>(())
```

</div>
<div class="lang-cpp">

```cpp
{{#include ../../examples/cpp/guide.cpp:steam_messages}}
```

</div>
</div>

## Steam Networking Sockets: connections

`steam_host` sends through Steam Networking Messages: no connections, each
packet addressed to a Steam user. It stays the default for games among
friends. `NetMessages::steam_sockets_host` sends the same message traffic
through Steam Networking Sockets instead: every lobby member opens a
connection to the host, relayed through Valve's network, and the host
accepts or refuses each one. Use it for a host that runs on its own (a
headless server process) and for games that want a connection per player.

| | `steam_host` (Messages) | `steam_sockets_host` (Sockets) |
|---|---|---|
| Transport | connectionless messages to a Steam user | one connection per client, to the host |
| Relayed by Valve | yes | yes |
| Lobby | friends-only (`steam_host_with`: the visibility you pass) | the visibility you pass (`Public` for a host nobody plays on) |
| Joining | `steam_join` | the same `steam_join`: it reads the host's choice from the lobby |
| Who can send to the host | lobby members (others are filtered) | lobby members; the host refuses other connections |
| Leaving the lobby | that player is gone from the session at once | the same, and the host closes the connection |

Everything else is the same: lanes, events, `steam_peer`, invites, lobby
metadata and the protocol check. The host's protocol metadata names its
carrier (`ponko-messages-2` for Messages, as before; `ponko-messages-2-sockets`
for Sockets), so a joiner from an older version refuses a Sockets host with
an error from `poll` instead of a silent timeout, and still joins a
Messages host. A dropped connection is dialed again while the client is
still in the lobby; renet's resends cover what was lost meanwhile, and the
session only ends if the gap outlasts the timeout.

The session ends for everyone when its host leaves the lobby or its game
crashes. Steam then makes another player the lobby's owner; that player
doesn't take the session over.

A dedicated host is a game process run headless (`Game::run_headless` or
no `Game` at all) that is signed in to a Steam account of its own: start it
with `steam_sockets_host`, give players its lobby id (invites, rich presence
or your own server list) and poll it every frame. Steam's anonymous game
server login (`SteamGameServer`, no account) is not wrapped yet.

<div class="lang-pair">
<div class="lang-rust">

```rust,no_run
use ponko::prelude::*;
// A host process nobody plays on, signed in to its own Steam account.
let client = ponko::net::SteamClient::init_app(480)?;
let public = ponko::net::SteamLobbyVisibility::Public;
let mut net = ponko::net::NetMessages::steam_sockets_host(&client, public, 16)?;
loop {
    net.poll()?; // players join with NetMessages::steam_join(&client, lobby id)
    for event in net.events() {
        let _ = event; // run the game
    }
    std::thread::sleep(std::time::Duration::from_millis(16));
}
# #[allow(unreachable_code)]
# Ok::<(), ponko::prelude::Error>(())
```

</div>
<div class="lang-cpp">

```cpp
{{#include ../../examples/cpp/guide.cpp:steam_sockets}}
```

</div>
</div>

For a lobby without a message endpoint, use `SteamLobby`. Visibility can be
friends-only, public or private; capacity includes the owner (1–250).
Creation and joining are asynchronous: `poll` runs callbacks and reports
errors, and `id` remains absent until ready. Metadata writes require ownership;
reads use Steam's callback-updated cache. Drop/free leaves the lobby, including
when a pending request completes after the handle was dropped. The existing
`steam_lobby_from_args` and `steam_wait_for_invite` helpers cover invites
(the overlay's, or one user's from `invite_user`) accepted before launch or
while running. Steam is initialized only by the
application (or the C API's first call with an app id), never by fake relay tests.

<div class="lang-pair">
<div class="lang-rust">

```rust,no_run
use ponko::prelude::*;
let client = ponko::net::SteamClient::init_app(480)?;
let mut lobby = ponko::net::SteamLobby::create(&client, ponko::net::SteamLobbyVisibility::Public, 4)?;
lobby.poll()?;
if lobby.id().is_some() {
    lobby.set_metadata("version", "1")?;
    let members = lobby.members();
    let version = lobby.metadata("version");
    lobby.invite()?;
    lobby.leave()?;
}
# Ok::<(), ponko::prelude::Error>(())
```

</div>
<div class="lang-cpp">

```cpp
{{#include ../../examples/cpp/guide.cpp:general_steam_lobby}}
```

</div>
</div>


The protocol layer uses [Renet](https://docs.rs/renet/2.0.0/renet/), whose
transport-independent channels provide retransmission, ordered delivery and
fragmentation without Bevy or an async runtime. `renet_steam` was evaluated,
but its Steamworks 0.12.2 dependency differs from this engine's 0.13.1, and
the engine instead adapts the existing renet packet protocol directly.
