# Security: what reads untrusted bytes

<!-- Maturity: not a feature. Which code reads untrusted bytes and how it is
     guarded; the features it names carry their own levels. -->

A game reads bytes it didn't write: packets from other players and from
strangers, files a player, a mod or a download brings, and requests from
tools. This chapter lists every place in the engine that does, who can send
it bytes, what someone sending bad bytes would want, and what stops them.
`SECURITY.md` at the root of the repository says what is in scope and how
to report a problem.

What every entry point promises, whatever the bytes:

- **No crash and no hang.** A malformed packet or file is an error (a
  `Result`, a refused request, a dropped packet), never a panic, and no
  input makes a loader or a server loop for long.
- **No unbounded memory.** Sizes and counts written in a header are
  checked against limits *before* anything is allocated for them, and
  queues of anything a stranger can send are capped.
- **No reading or writing outside the game's folders.** Only the control
  endpoint writes files for others, and only below the game's folder.
- **No acting as another player.** Where the engine knows who a peer is
  (the session's link), a packet can only speak for its own link.

The fuzz targets in `fuzz/` (its README says how to run them) feed each
entry point random and mutated bytes; a finding is fixed in the loader and
kept fixed by a regression test next to it. Every target is named in the
fuzz list, `fuzz/targets.txt`, with the seconds a full run gives it, and
`python3 scripts/check-fuzz-list.py` fails for a target the list doesn't
name.

## Network entry points

| Entry point | Who can send it bytes | What an attacker wants | What stops it | Checked by |
|---|---|---|---|---|
| Lobby and relay server (`ponko_lobby`) | Anyone who can reach its port | Crash it, exhaust its memory or sockets, flood rooms, use the relay to flood players, speak for another member | Limits per address on requests, relay bytes and connections; caps on request size, relay payload, rooms, room size and text; idle connections and rooms closed; silent links dropped; relay frames carry the sender's id as the server knows it, never one the client wrote ([Lobbies](lobby.md#limits)) | `tests/limits.rs`, `tests/hostile.rs`, fuzz target `lobby` |
| STUN responder (`ponko_lobby`) | Anyone, with any source address (UDP) | Use the server to flood a third party (reflection) | Binding requests only, answered at most 20 a second per IP; the address table is capped; a response is never larger than 64 bytes | `tests/stun.rs`, fuzz target `stun` (requests answered, responses read by a client) |
| Message endpoint (`NetMessages`, UDP) | Anyone who can reach the port, with forged source addresses | Crash the game, hold every client slot, make it buffer without bound, inject messages into another player's link, use the host to flood a third party (reflection) | A hello must echo a cookie proving its address first ([forged hellos](#forged-hellos)), and hold a proof of [who the player is](#who-a-player-is): before that, no slot and no memory, and the only answer is a challenge no larger than the hello, at most 256 a second; datagrams of 1500 bytes at most; packets only count for a link whose address, nonce and tag match; messages over 1 MiB close the link; per-channel send and receive memory capped (4 MiB); a peer with 16,384 unread messages or 16 MiB of them is disconnected, as is the one with the most when all together pass 262,144 or 64 MiB, and join and leave events nobody reads are dropped; a link silent for 10 s is dropped; at most `max_clients` (≤ 1024) links | `net/message_conformance.rs`, the cookie tests in `net/messages.rs`, `tests/net_cookies.rs`, fuzz target `messages` |
| WebSocket transport (browsers, `accept_web`) | Any web page, any TCP client | Hold sockets with slow handshakes or silent connections, send huge frames | 64 handshakes in flight, each dropped after 5 s; 1100 connections at most; a connection that sends nothing for 30 s is dropped; frames over 64 KiB refused; 1 MiB queued for a slow reader, then packets are dropped (replication sends it no state while anything waits) | `net/websocket.rs` tests |
| WebRTC endpoints (feature `webrtc`) | Whoever the signaling channel lets through; then the peer | Crash the game through malformed signaling or data | Signaling text is parsed by the WebRTC stack (str0m, or the browser's); data channel messages go through the same message protocol and its limits | `net/rtc_tests.rs` |
| Lockstep (`Lockstep`) | The session's peers; anyone who can reach the port can ask to join | Take the player slots, desync or stall the game, crash it with malformed inputs | A UDP hello must echo a cookie proving its address before it gets a slot, the state or any answer but a challenge ([forged hellos](#forged-hellos)); a goodbye or a refusal counts only with the joiner's nonce; other datagrams from the session's peers only, parsed with bounds checks; state checksums catch desyncs. Nothing says who may join: whoever proves an address gets a free slot | `net/lockstep_conformance.rs`, fuzz target `lockstep` |
| Replication (`Replication`) | The server, for a client; any connected client, for the server | Crash or desync peers, make the server apply another player's input, move faster by sending more inputs, grow memory with events or entity ids | Snapshots read with a bounds-checked bit reader; a client's input only drives the entities it owns, at the tick rate it joined with, which `max_client_hz` limits; a client keeps history only for ids it received; events are limited in size (`MAX_EVENT_BYTES`), and a peer's unread ones in number and bytes; a client with other declarations is refused | `net/replication_conformance.rs`, fuzz target `replication` |
| Rollback (`Rollback`, `GameRollback`) | The session's peers, over whatever transport the game gives it | Crash or desync peers, make a peer run another tick's input | Packets checked whole before anything changes (magic, version, sender, player count, input delay, lengths); a tick range that would pass the last tick is refused; inputs more than 128 ticks ahead of the session are skipped, so none overwrites one not yet run; state checksums catch desyncs | `tests/net_rollback.rs`, fuzz target `rollback` |
| Steam transport (feature `steam`) | Steam friends and lobby members | As for the message endpoint | The same message protocol over Steam's relay | `net/steam_messages.rs` |

### Forged hellos

A UDP packet's source address is whatever the sender writes in it. If a
host answered every hello with a welcome and a connection slot, a stranger
forging addresses could fill its slots and its memory without ever
receiving a packet, and could make it send its answers to a victim of
their choice (reflection). So a UDP host, of messages
([`NetMessages`](messages.md)) or of lockstep (`Lockstep`), first checks that a
client can receive at its address, the way DTLS (HelloVerifyRequest), QUIC
(Retry) and WireGuard (cookies) do:

1. The client sends a hello. Every hello is padded to 169 bytes (of
   lockstep: 50 bytes).
2. Without a valid cookie in it, the host answers with one challenge of
   89 bytes (34) carrying a cookie, and keeps nothing: no connection slot, no
   allocation that outlives the call. The cookie is a keyed MAC
   (SipHash-2-4 with a 128-bit tag) over the client's IP address and
   port, the protocol version, the client's session nonce and the key
   period.
3. The client echoes the cookie in a second hello at once. The host
   recomputes the MAC, compares it in constant time, and only then makes
   the connection and welcomes the client.

What that holds:

- **One extra round trip on connect, none afterwards.** Packets of an
  open connection are matched by address and nonces as before.
- **Nothing to gain from forging.** A stranger who can't receive at the
  address never sees the cookie, and a cookie copied from another address
  or port, or made for another connection attempt, doesn't match.
- **Cookies expire.** The host makes a random key when it starts and a
  new one every 5 s, keeping the current and the previous one: a cookie
  is good for 5 to 10 s, and a restarted host knows none of the old ones.
- **No amplification.** The challenge (89 or 34 bytes) is smaller than the
  hello that caused it (169 or 50 bytes), and a shorter hello gets no challenge;
  a reflector gains nothing, which is stricter than QUIC's threefold
  allowance. A message host also answers the heartbeat of a connection it
  doesn't have (it gave the client up, or was started again) with a goodbye,
  which is smaller than the heartbeat and repeats its nonces, so it ends
  nothing for anyone but the client that has them. All these answers have
  a [budget](#the-challenge-budget), so the host can't be made to flood
  one victim either.
- **Always on, nothing to set up.** The check is part of UDP hosting, and
  C and C++ need no new call. Browser clients (`accept_web`), WebRTC and
  the Steam relay come over transports that have proved the address
  already, and skip it.

#### The challenge budget

A host answers strangers (challenges, refusals of another protocol
version, and the goodbye to a client it has given up) from two budgets, and
sends an answer only when both have it:

- **One per network: 16 answers a second.** A network is an IPv4 /24 or
  an IPv6 /56 (an IPv4-mapped IPv6 address counts as IPv4), about what
  one site or one customer of a provider holds. A flood from one network,
  forged or real, uses up its own budget and nobody else's, so clients
  joining from other networks still get their challenge on the first
  hello and connect in the usual round trips.
- **One for everyone: 256 answers a second.** Whatever the source, the
  host never sends more than that, so it is no use against a victim.

The per-network budgets live in a fixed table of 64 entries inside the
host, allocated with it and never grown. An entry is free again one
second after its network's last answer (its budget is full by then), so
nothing in the table outlives a second. While all 64 are in use, a hello
from a 65th network is answered from the global budget alone, as before
the table existed. A stranger who forges addresses from many networks at
once can therefore still use up the global budget and delay joins by a
second or two (a client resends its hello); stopping that needs a
network in front of the host that drops spoofed traffic. Both budgets
refill continuously, and a full budget allows a burst of one second's
worth. Nothing to set up, from Rust, C or C++.

The cookie only proves an address, not a player.

#### Who a player is

A player's game makes a secret once and keeps it in its [storage](storage.md).
It never leaves the machine. From it and the number of a host's world comes a
key pair (Ed25519) for that world alone, and the second hello carries a proof
made with it (`crates/ponko_net/src/identity.rs`):

- **Good for one connection.** The proof signs the world's number, the host's
  one-time key, the client's one-time key, its nonce and the cookie. Somebody
  who reads it can't use it again, and a host can't use it at another host.
- **Different in every world.** Two worlds see two keys that nobody can match.
- **Nobody else writes on the connection.** The two one-time keys agree (X25519)
  on a key that tags every packet (SipHash-2-4, 64 bits), one for each direction.
- **Coming back.** Who shows the key of a player who left, or whose connection
  has gone silent for a second, is that player. While the old connection is
  alive, the newcomer is somebody else.

It is not encryption: chat and moves can be read on the way. And it says that a
player is the same one as before, not who they are: a new storage folder is a
new player, so a ban needs an account of the game's own.

Lockstep (`Lockstep`) has the cookie only.

## Files

Every loader below gets its bytes from an asset source: `assets/`, a
pack, a download, a mod. A file can lie in its header about anything.

| Loader | What an attacker wants | What stops it | Checked by |
|---|---|---|---|
| Images (PNG, JPEG and the `image-*` formats) | Make the game allocate gigabytes from a small file, crash the decoder | The size in the header is checked before decoding: 16 384 pixels a side and 512 MiB of RGBA8 at most by default, and a game can change both (`ErrorKind::Limit`, see "Image size limits" below) | `assets.rs` tests, fuzz target `cooked_texture` |
| Cooked and compressed textures (KTX2, DDS) | The same; a supercompressed level that unpacks to terabytes | The same size limits; every level must unpack to exactly the bytes its size needs, and unpacking stops as soon as it passes them | `compressed.rs` tests, fuzz target `cooked_texture` |
| Video (WebM with AV1) | A picture size that allocates gigabytes before the first frame; a crafted container that crashes its reader | The container's picture size is checked against the image limits; the AV1 decoder refuses larger frames itself; a panic inside the Matroska reader (an element size that overflows its arithmetic, say) is a `Decode` error when the video loads and as it plays | `video.rs` and `video/demux.rs` tests, fuzz target `webm_audio` (the container as far as the soundtrack) |
| glTF models (`.glb`, `.gltf`) | Crash the loader, allocate without bound from accessor counts | Accessors and buffers are bounds-checked against the file; images go through the image limits | fuzz target `gltf` |
| Aseprite files and cooked Aseprite sheets | Huge canvases, frame and tile counts | Sheets are limited in size and in the bytes they decode to; cooked sheets are a JSON file and an image (image limits) | `ponko_aseprite` tests, fuzz target `aseprite` |
| Levels (LDtk `.ldtk`, Tiled `.tmx` / `.tmj`) | Layers or tilesets of billions of cells from a few bytes of text; compressed layer data that unpacks to gigabytes | Tile layers of 16 777 216 cells at most, tilesets of 1 048 576 tiles, tiles and sheets within the image limits (`ErrorKind::Limit`); compressed layer data stops unpacking at the cell limit | `tests/tilemaps.rs`, `tilemap/tiled.rs` tests, fuzz target `levels` |
| Asset packs (`ponko pack`) | Overflowing sizes in the header, an index that claims more entries than it holds | Header sizes checked, entries limited by the index's length, unpacked sizes limited by the deflate ratio | fuzz target `asset_pack` |
| Scenes, world saves and prefabs (JSON) | Crash the reader, a prefab that includes itself forever | Errors for malformed JSON and unknown types; prefab nesting depth is limited | fuzz targets `scene`, `prefab` |
| Save slots (`Storage::load_world`: JSON, or the binary format of a header, an LZ4 frame and MessagePack) | Crash the game when a player opens a save someone sent them | A damaged, cut-short or unknown-layout binary save is a `Decode` error naming the slot, and one that unpacks to over 64 MiB and 32 times its size a `Limit` error; the world is unchanged then | `tests/storage.rs`, fuzz target `save` |
| Fonts (TrueType, OpenType, collections) | Crash the text system, or worse, through the rasterizer's parser | A face whose full name isn't UTF-16 is refused before fontdue reads it (fontdue decodes that name unchecked); the rest of the file is read by fontdue and ttf-parser | `text.rs` tests, fuzz target `font` |
| Translation tables (`StringTable::from_json`) | Crash the game or make it build huge strings from a mod's language file | Malformed tables are a `Decode` error naming the key; placeholders only insert the game's own arguments, with at most 20 decimals | fuzz target `locale` |
| 2D skeletons (ponko's JSON, Spine JSON and atlases) | Crash the importer or the animation | Names that aren't there and malformed files are errors; unsupported Spine features are warnings | `tests/skeleton2d.rs`, `tests/skeleton2d_spine.rs`, fuzz target `skeleton2d` |
| Action maps (players' key bindings) | Crash the input system | Malformed bindings are an error; nothing else is read | fuzz target `action_map` |
| Unity imports (`ponko_unity`) | Crash the importer with a malformed project | Every read is bounds-checked | fuzz targets `unity_yaml`, `unity_binary` |
| Sounds: WAV (PCM and IMA or Microsoft ADPCM), AIFF, Ogg Vorbis, FLAC and MP3 (and, with `video`, the audio of a WebM file) | A sample rate, channel count or length in the header that allocates gigabytes (compressed silence can unpack to terabytes), a crafted header that crashes the decoder | The header is read before anything is decoded: a sample rate over 768 kHz, zero or more than two channels, or (for a sound decoded whole) a claimed length over 64 Mi frames (512 MiB of samples, about 25 minutes at 44.1 kHz; stream longer ones) is an error (`could not decode the sound: ...` naming the limit); a sound decoded whole stops with that error at the same length however short or missing its header's length was; a stream holds no decoded samples, so its length is not limited. A panic inside a format's reader (an overflowing size in a header, say) is an error too, not a crash, wherever the engine decodes sound: while a stream plays, too, on the desktop (where Kira decodes it on a thread of its own, through the engine's guarded decoder) and on the web, so a decoder that crashes part-way through a file ends that sound with an error in the log, not the thread or the game; a looping stream whose packets hold no frames ends instead of looping back forever | `audio/sound_file.rs` tests (one per format), `audio/stream_decoder.rs` tests and the backend's `a_decoder_panic_while_a_stream_plays_ends_that_sound_with_an_error_not_the_game`, fuzz targets `sound` and (with `video`) `webm_audio` |

### Image size limits

Every image decoder reads one setting, `ImageLimits`: the longest side in
pixels and the most bytes the decoded pixels may take (RGBA8, four bytes a
pixel). The defaults are 16 384 pixels, what nearly every desktop GPU takes as
a texture, and 512 MiB, past any game texture but small enough that a hostile
file can't exhaust a normal machine. A game that loads pictures from players or
the network (avatars, mods, user levels) should lower them for everything it
loads, and decode each untrusted picture under tighter limits still, which
doesn't change the game's. A tool that reads large source art (a height map, a
panorama to slice) raises them. Set them once at startup with
`Game::image_limits` (C: `ponko_game_image_limits`, C++: `game::image_limits`)
or later with `Assets::set_image_limits` (`ponko_ctx_set_image_limits`,
`ctx::set_image_limits`); they are for the whole process, not one game, and
`Graphics::try_decode_texture` (`ponko_ctx_try_decode_texture`,
`ctx::try_decode_texture`) takes limits of its own for one picture. A picture
past them fails with `ErrorKind::Limit` (`PONKO_ERROR_LIMIT`) before its
pixels are allocated, and the message names the limits in force. Raising a
limit doesn't promise a texture: a picture wider than the device's own
texture limit still fails at upload, with the usual error.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/image_limits.rs:image_limits}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:image_limits}}
```

</div>
</div>

#### Tighter limits for a source you don't trust

The limits above are the game's. An asset source (a mod pack, a download
cache, a folder) can carry limits of its own: pictures read from it are
decoded under them and everything else under the game's, so a game keeps
generous limits for its own art and gives mods tight ones. The mounted mods'
source id is `mods` (`ponko::mods::SOURCE_ID`); the call works before a source
exists, so set it in setup, before the mods are mounted. A source added with
`add_source_with_image_limits` (or `add_background_source_with_image_limits`)
has them from the start, and `clear_source_image_limits` takes them back. The
limits go with the decode to worker threads too, so asset groups and streamed
textures follow them. The pictures a model refers to, the layers of a texture
array, a level's tilesets, a terrain's weight maps and the sheet of an
Aseprite export follow the source their file came from.

In C: `ponko_ctx_set_source_image_limits`,
`ponko_ctx_clear_source_image_limits` and `ponko_ctx_source_image_limits`; in
C++: `ctx::set_source_image_limits`, `clear_source_image_limits` and
`source_image_limits`.

A refused picture's message says which limits refused it and where they came
from: `(1024 pixels a side, 8 MiB of pixels; the limits of asset source
"mods")`, or `the game's limits`, or, for `try_decode_texture`, `limits given
for this picture`.

Rust can list every source that has limits (`Assets::image_limit_sources`); C
and C++ read a source whose id they know. The limits in force are read only for
tools: the control endpoint's
`assets.image_limits` (and the MCP tool `image_limits`) lists the game's and
each source's, and the inspector's asset view shows them. Nothing remote can
raise them; they are set in code.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/image_limits_sources.rs:source_image_limits}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:source_image_limits}}
```

</div>
</div>

## The control endpoint

The control endpoint (`PONKO_CONTROL=1`, [the control endpoint](control.md))
lets tools drive a running game, so it is the one entry point that can
change the game and write files.

- **Who can send it bytes:** anything on the same machine that can open a
  TCP connection to `127.0.0.1`, which includes web pages in a browser.
- **What an attacker wants:** run requests without the token, guess the
  token, hold its connection slots, write or read files outside the game's
  folder.
- **What stops it:**
  - It is **off by default in every build.** `PONKO_CONTROL=1` opens it
    only in debug builds and in release builds with the `control-env`
    feature; a shipped release build without that feature opens it only if
    the game calls `Game::control_endpoint(true)`.
  - Every connection must send the instance's random 128-bit token (in the
    registry file only its user can read) with its first request, within
    10 s; the token is compared in time that doesn't depend on where it
    differs. Lines are 4 MiB at most, read before the token is checked;
    32 connections at most.
  - File paths in requests must be relative, made of plain names (no
    `..`, no hidden or device names) with the expected extension, and are
    resolved below the game's working folder (or `assets/`) with links
    followed: a link inside the folder can't lead out of it. New files are
    created without following links; overwriting refuses links, hard
    links and special files.
- **Checked by:** `tests/control.rs` and the `control.rs` tests
  (`the_endpoint_is_off_by_default`, `tokens_are_compared_whole`,
  `file_methods_refuse_paths_outside_the_game`), fuzz target `control`.

## The MCP server

`ponko-mcp` ([AI agents](agents.md)) reads JSON-RPC from the agent that
launched it, on its standard input, and the replies of the games it talks
to over the control endpoint.

- **Who can send it bytes:** the agent (and through it, whatever text the
  agent was given), and any game on the machine that registers itself.
- **What an attacker wants:** crash the server or hang it, so the agent
  loses its tools.
- **What stops it:** every request and reply is parsed as JSON and read
  field by field; a missing or mistyped field is an error the agent sees.
  `--read-only` hides every tool that changes a game. A game is a program
  the user runs, not a stranger: the server reads the screenshot file a
  game names, for one.
- **Checked by:** the `ponko_mcp` tests, fuzz target `mcp` (a request, then
  a fake game's replies to every call it makes).

## What the engine leaves to the game

- **Encryption and accounts.** The network transports carry readable traffic,
  like most game protocols, and lockstep's is not tagged either: where that
  matters, run them over a secure tunnel, and serve browsers through a TLS
  proxy. The engine knows a [player who comes back](#who-a-player-is), not who
  they are: accounts and bans are the game's.
- **Game rules.** The engine checks that a packet is well formed and
  speaks only for its own link; whether the move it describes is allowed
  is up to the game (the host's or server's simulation decides).
- **Floods of plain traffic.** Forged hellos cost a host no slots or
  memory ([forged hellos](#forged-hellos)), but a stranger can still send
  more packets than the link or the machine can take in. Volumetric
  floods are for the network in front of a public server: a firewall or
  a provider that drops spoofed and excess traffic.
