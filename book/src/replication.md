# Replication: the server owns the world

> **Maturity: [tested](maturity.md).** Game: none. Tests:
> `tests/net_replication.rs`, on loopback. Platforms: Linux, macOS and
> Windows, headless (the workspace tests in the list of checks). Graphics: not
> involved. Missing: a reference game and a run over a real network.

New to this? [A small game with friends](friends.md) is the short way: a whole
game in one page. This chapter has every detail of it, to look things up in.

With replication, one game is the **server**: it runs the rules and owns
every entity. The others are **clients**: they send their controls, and
the engine keeps their worlds in step with the server's. You don't write
packets. You declare which components replicate and mark the entities that
do; the engine does the rest:

- every tick it sends each client what changed among the entities that
  client should see, as small differences from what that client already
  acknowledged;
- it rounds each number to the precision you asked for, so a position
  takes 15 bits instead of 32;
- it stays within a bandwidth budget per client, sending the most
  important changes first;
- it spawns, updates and despawns each client's copies;
- a client's own player moves at once (it is **predicted**) and the
  server corrects it if it ever disagrees;
- reliable **events** go both ways for things that happen once.

It works over every transport (UDP, WebSocket for browsers, Steam relays)
and survives loss, jitter, reordering and duplication. The rest of this
chapter is the path in order; [Orb Arena](#orb-arena-the-reference-game)
puts every step in one small game.

Replication is off until you declare something, and then free: a game
that never calls `Game::replication` sends and computes nothing for it.

## Declare what replicates

A replicated component derives `Replicate`. Each field says how precisely
it travels; a field without an option travels exactly.

<div class="lang-pair">
<div>

```rust
use ponko::net::{Replicate, Replication};

// A plain component, the same on the server and every client.
#[derive(Component, Replicate, Clone, Copy, Default)]
struct Fighter {
    #[replicate(min = -1000.0, max = 1000.0, step = 0.01)]
    x: f32,
    #[replicate(bits = 7)]
    hp: u8,
}

// What replicates, declared the same way on every side.
let game = Game::new("Arena", 800, 600)
    .replication(Replication::new().component::<Fighter>());
# let _ = game;
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:replication_declare}}
```

</div>
</div>

| Field option | Travels as | Bits |
|---|---|---|
| (none) | the exact value | the type's own (32 for `f32`, 1 for `bool`) |
| `#[replicate(min = -1000.0, max = 1000.0, step = 0.01)]` | rounded to the step, within the range (each component of a `Vec2` or `Vec3`) | enough for the steps: 18 here |
| `#[replicate(angle, bits = 12)]` | an angle in radians, wrapped to one turn | 12 |
| `#[replicate(bits = 7)]` | the low bits of an integer; for a `Quat`, the smallest three components | 7 (a `Quat`: 2 + 3 × 7) |
| `#[replicate(skip)]` | not sent: each side keeps its own value | 0 |

Fields of type `f32`, `bool`, `u8`, `u16`, `u32`, `i8`, `i16`, `i32`,
`Vec2`, `Vec3`, `Quat` and `NetId` work as they are. So do your own structs and
enums that derive `Replicate` too, and arrays of all these: `slips: [Slip; 5]`.
An enum's variants have no data; it takes as few bits as they need (two for
four). For anything else implement `ReplicateField`, or write
`Replicate::fields` by hand. `ponko::net::replicated_bits::<T>()` says what a value costs. The
engine's `d2::Transform` and `d3::Transform` replicate exactly, so the
simplest declaration is `Replication::new().interpolated::<Transform>()`.

Every side declares the same types in the same order: a client sends a
hash of its declarations when it joins, and the server refuses one that
differs, with a reason (`ctx.net.replication.error()`). Put the
declarations in one function both sides call, as Orb Arena's
`replication()` does.

## Spawn prefabs for everyone

Declare the prefabs the server spawns, and one call makes a crab with its
sprite, its sounds and its collider for every player, those who join later
included:

<div class="lang-pair">
<div>

```rust
use ponko::net::{Replicated, Replication, SpawnPlayer};

fn replication() -> Replication {
    Replication::new()
        .interpolated::<d2::Transform>() // where things are
        .prefab("prefabs/crab.json")
        .prefab("prefabs/player.json")
}

// On the server. `SpawnPlayer` comes there only.
fn spawn_players(ctx: &mut Ctx) {
    let new: Vec<_> = ctx.events.read::<SpawnPlayer>().to_vec();
    for new in new {
        let mark = Replicated::owned_by(new.player);
        ctx.spawn_replicated("prefabs/player.json", Vec2::ZERO, mark).expect("the prefab");
    }
}
# let game = Game::new("Crab Co-op", 1280, 720).replication(replication()).sim_system(spawn_players);
# let _ = game;
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:replication_prefab}}
```

</div>
</div>

Only the prefab's place in the list travels. Every machine spawns the file,
parts and all, and puts the replicated components on top: where the file and
the server disagree, the server is right. The same call works in a game played
alone and on a host that plays. `ctx.despawn_prefab(e)` takes it away
everywhere, parts included.

- **Where it is** travels like any component. Declare its `Transform`, or a
  component of your own that a system copies to the `Transform`, as Orb Arena
  does; otherwise every copy stays where the file has it.
- **What only the server needs**, a monster's brain, comes off on the clients
  with `.server_only::<Mood>()`.
- **Physics.** On a client, bodies follow what the server says: a `Dynamic`
  body becomes `Kinematic` there, so it still pushes things. What is near your
  own character can [move at once](#things-a-player-pushes-and-throws).
- **A file missing on one machine** shows as a magenta block, with one error
  that names the file. The game goes on.
- **A look that changes later** is state, so it is a component. A hat:

```rust
# use ponko::net::{Replicate, Replication};
#[derive(Component, Replicate, Clone, Copy, Default, PartialEq)]
struct Hat(u8); // declared with .component::<Hat>(); the server sets it

const HATS: [&str; 3] = ["crab.png", "crab_with_cap.png", "crab_with_crown.png"];

fn show_hats(ctx: &mut Ctx) {
    let hats = HATS.map(|file| ctx.gfx.load_texture(file));
    ctx.world
        .query::<(&Hat, &mut Sprite)>()
        .for_each(|(hat, sprite)| sprite.texture = hats[hat.0 as usize % 3]);
}
# let _ = (show_hats, Replication::new().component::<Hat>());
```

Things made in code, without a file, get their look from
`.on_spawn::<Orb>(|ctx, e| ...)`: it runs once for each new entity with an
`Orb`, on every machine, the server's own included.

## Mark entities

`spawn_replicated` marks the entity for you. For anything else, an entity
replicates when it carries `Replicated`, and its
declared components go to the clients. Despawning it (or removing the
marker) despawns it on every client.

<div class="lang-pair">
<div>

```rust
# use ponko::net::{Replicate, Replication};
# #[derive(Component, Replicate, Clone, Copy, Default)]
# struct Fighter {
#     #[replicate(min = -1000.0, max = 1000.0, step = 0.01)]
#     x: f32,
#     #[replicate(bits = 7)]
#     hp: u8,
# }
use ponko::net::{PeerId, Replicated};

let world = Game::new("Arena server", 1, 1)
    // A real server hosts: .messages(NetMessages::host("0.0.0.0:7777", 16)?)
    .replication(Replication::new().component::<Fighter>())
    .run_headless_with(3, |ctx| {
        ctx.world.spawn((
            Fighter { x: 1.5, hp: 100 },
            // The first client to join controls it.
            Replicated::owned_by(PeerId::from_bits(1)),
        ));
    });
# let _ = world;
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:replication_server}}
```

</div>
</div>

| `Replicated::...` | Means |
|---|---|
| `new()` | the server owns it (an orb, a door, a monster) |
| `owned_by(peer)` | a player controls it: that client's input moves it, it is in every packet to that client whatever the budget, and that client sees it as `Replica::is_mine` |
| `.with_priority(4.0)` | it matters more when the budget can't send everything (default 1) |
| `.global()` | every client gets it, whatever [interest](#interest-and-the-budget) says (a flag to capture). What isn't a thing at all, such as the clock, is a [resource](#the-round-the-clock-the-score) |
| `.stays()` | it waits for its player when they [leave](#when-a-player-leaves) (a house, a parked car) |
| `set_owner(Some(peer))` | hands it over: clients see a new authority epoch (`Replica::epoch`) and the old owner's predictions stop counting. When that player leaves it goes back |

`ctx.world.get_mut::<Replicated>(e)` changes all of it later: `set_owner`,
`set_priority`, `set_global`, `set_stays`. In C and C++ `replicate` does, on
what `replication_of` returned.

At the end of the tick an entity was marked in, the server gives it a
`NetId` (`Replicated::net_id`). Ids are the same on every side, so they are
what events and your own data use to name an entity:
`ctx.net.replication.entity(id)` finds it on any side.

On a client, each copy is an ordinary entity with the replicated
components and a `Replica` (its `id()`, `owner()`, `epoch()` and
`is_mine()`). The engine spawns and despawns copies. A copy of a
[prefab](#spawn-prefabs-for-everyone) has everything its file has; any other
has the replicated components and what `on_spawn` adds. Components the server
doesn't replicate never leave it.

### Loading a level

`ctx.load_shared_level` takes every player to a level of your game, with one
call on the server: [Levels in multiplayer](shared-levels.md).

`ctx.load_scene` changes only the game that calls it.

- **On a client** the level's file brings the ground, and the server's things
  aren't in it. Their copies go with the old world and are put back at once,
  from the state last received, whether they still change or not. Your own
  player goes on being predicted. They are **new entities**, so look up what
  you kept: `ctx.net.replication.entity(id)` gives the entity a `NetId` has
  now, and components your systems had added to a copy have to be added again (a
  prefab's own and those of `on_spawn` are).
  The level's own entities are never touched by the server. The same holds
  after `world.reset()`, `world.clear()` or a new `World`.
- **On the server** a [save](shared-levels.md#go-on-from-a-save) brings back who
  owns what. With any other scene the new world decides: mark its doors and monsters
  `Replicated`, and spawn the players again. The old copies leave the
  clients.

## The round, the clock, the score

What belongs to the whole game is a resource or a [state](states.md), as in a
game for one player. Declare it, and everyone has the server's:

```rust
use ponko::net::{Replicate, Replication, on_server};
use serde::{Deserialize, Serialize};

#[derive(Replicate, Clone, Copy, Default)]
struct Round {
    number: u16,
    #[replicate(min = 0.0, max = 600.0, step = 0.1)]
    seconds_left: f32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
enum Screen {
    Lobby,
    Playing,
    Over,
}

/// Only the server counts.
fn count_down(ctx: &mut Ctx) {
    let dt = ctx.time.fixed_dt();
    let round = ctx.world.resource_mut::<Round>();
    round.seconds_left -= dt;
    if round.seconds_left <= 0.0 {
        ctx.set_state(Screen::Over); // for everyone
    }
}

/// Everyone sees the time.
fn show_time(ctx: &mut Ctx) {
    let left = ctx.world.resource::<Round>().seconds_left;
    ctx.gfx.draw_text(format_args!("{left:.0}"), vec2(0.0, 200.0), 24.0, Color::WHITE);
}

let game = Game::new("Rounds", 800, 600)
    .state(Screen::Lobby)
    .replication(Replication::new().resource::<Round>().state::<Screen>())
    .add(Phase::AfterPhysics, count_down.run_if(on_server).run_if(in_state(Screen::Playing)))
    .system(show_time);
# let _ = game;
```

- **`.resource::<T>()`** needs no setup: the resource is there from the
  beginning, `T::default()` until something else is said. It costs traffic only
  when it changes, in the steps its fields travel in. A client that writes to
  it gets the server's value back, with a warning in development builds.
- **`.state::<S>()`** takes every client where the server goes, enter and exit
  systems included. Who joins during a round comes in there. A state that a
  player *pushes* on top, such as a pause menu, stays their own.
- **`.run_if(on_server)`** marks a system as one of the server's rules, where
  it is added to the game. It runs on the host, on a dedicated server and in a
  game played alone, and not in the menu after `leave()`.
- After `leave()`, and in the next game, both start as they did in the first.
  A player who takes over after the host was lost may set them right after
  `ctx.net.host`.

**Which one is mine?** `ctx.net.is_mine(entity)` answers it on a client, on the
host and alone, and `ctx.net.my_player()` is the first thing this player owns:
their character. Something spawned in this tick counts from the next one on.

## Host and join

One player hosts, from a menu, and the others join with an address or a short
code:

```rust
use ponko::net::{HostOptions, NetStatus};

fn menu(ctx: &mut Ctx) {
    // `let _`: a call that fails also says why in `status()`.
    if ctx.input.key_pressed(Key::H) {
        let _ = ctx.net.host(HostOptions::new().name("Mara").players(4));
    }
    if ctx.input.key_pressed(Key::J) {
        let _ = ctx.net.join("192.168.1.20", "Jo"); // port 7777 unless it names one
    }
    if ctx.input.key_pressed(Key::Escape) {
        ctx.net.leave();
    }
    let line = match ctx.net.status() {
        NetStatus::Offline => "Host or join?".to_string(),
        NetStatus::Connecting => "Connecting...".to_string(),
        NetStatus::Online { players } => format!("{players} players"),
        NetStatus::Failed(why) => why, // a sentence for the player
        _ => String::new(),
    };
    ctx.gfx.draw_text(&line, Vec2::ZERO, 16.0, Color::WHITE);
}
# let _ = menu;
```

| Call | What it does |
|---|---|
| `ctx.net.host(options)` | This machine is the server, and its player plays too. A game played alone until then goes on, open to others |
| `ctx.net.join(to, name)` | Enters the game at an address, a `ws://` URL or a room's code |
| `ctx.net.leave()` | Back to the menu. The others hear of it at once and everything replicated goes. When the host leaves, the game ends for everyone, unless [another player hosts then](#when-the-host-leaves) |
| `ctx.net.play_offline()` | After a `leave`: play alone |
| `ctx.net.is_server()` | Whether this machine decides what happens: true for the host and for a game played alone |

A game that starts in a menu calls `ctx.net.leave()` in its setup; otherwise
it starts as a game played alone.

### The games in the room

Nobody likes to type `192.168.1.20`. A Join screen shows the games on the local
network instead:

<div class="lang-pair">
<div>

```rust
# use ponko::net::NetStatus;
fn join_screen(ctx: &mut Ctx) {
    let _ = ctx.net.look_for_games(true); // only while the list is shown
    let games = ctx.net.games_nearby().to_vec();
    for (row, game) in games.iter().enumerate() {
        let mut line = format!("{}  {}/{}  {} ms", game.name, game.players, game.max_players, game.ping_ms);
        if !game.same_version {
            line += "  (another version)";
        }
        ctx.gfx.draw_text(&line, vec2(0.0, row as f32 * 20.0), 16.0, Color::WHITE);
    }
    if ctx.input.key_pressed(Key::Enter)
        && let Some(game) = games.iter().find(|g| g.can_join())
        && ctx.net.join(&game.address, "Jo").is_ok()
    {
        let _ = ctx.net.look_for_games(false);
    }
}
# let _ = join_screen;
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:nearby}}
```

</div>
</div>

- **A host is found** within a second, and gone from the list three or four
  seconds after it stopped. A game hosted with `ctx.net.host` is found by itself;
  `HostOptions::nearby(false)` (`PONKO_NEARBY_HIDDEN` in C and C++) keeps it off the lists. One with a
  [code](#a-code-instead-of-an-address) is found only with `nearby(true)`:
  whoever is on the network can join it then without the code.
- **Only this game** is listed: hosts are told apart by
  [`Game::app_id`](player-settings.md), or the title of a game without one. One with other
  replicated components, events or prefabs is another version:
  `same_version` is false and joining it would be refused.
- **What others hear**: everybody on the network can see the host's name, how many
  play, and where. Nothing goes out to the internet.
- **Where it works**: Windows, macOS and Linux, on UDP ports 7780 to 7787, which a
  firewall has to let in beside the game's own. Up to eight games are found on
  one machine. Networks that keep their guests apart (hotels, schools) pass no
  such messages: use a code there. macOS and iOS ask the player for permission
  once; on iOS, looking also needs Apple's
  `com.apple.developer.networking.multicast` entitlement. A browser can't look, and
  `look_for_games` returns an error there.

### A code instead of an address

Players at home usually can't reach each other's machines directly. With a
[lobby server](lobby.md) they don't have to: name it, and the host asks for a
code. It needs the `lobby` feature.

```rust
# use ponko::net::HostOptions;
# fn host(ctx: &mut Ctx) {
let _ = ctx.net.host(HostOptions::new().name("Mara").code());
// Once the lobby server answered, this is what to show, and what the others
// pass to `ctx.net.join`:
if let Some(code) = ctx.net.code() {
    println!("Join with {code}");
}
# }
# let game = Game::new("Crab Co-op", 1280, 720);
let game = game.lobby("play.example.com:7700");
# let _ = (game, host);
```

The host is the server only once the lobby server has answered, a moment later.
Until then `ctx.net.is_server()` is false and a level can't be loaded. To start
without that wait, begin alone and open the running game to others:

```rust
# use ponko::net::HostOptions;
# fn host(ctx: &mut Ctx) -> Result<(), ponko::error::Error> {
ctx.net.play_offline();
ctx.load_shared_level("levels/harbour.json")?;
ctx.net.host(HostOptions::new().name("Mara").code())?;
# Ok(())
# }
# let _ = host;
```

To try it on one machine, run `cargo run -p ponko_lobby` and start the game
with `PONKO_LOBBY=127.0.0.1:7700`.

The web build of the game uses the same codes, to join and to host, without a
change. A page can't reach the server's UDP port, so the lobby server also has to
listen for browsers:

| The page is on | What the web build asks for `play.example.com:7700` | The server needs |
|---|---|---|
| `http://`, on your own machine | `ws://play.example.com:7701` | `LOBBY_WEB=0.0.0.0:7701` |
| `https://` | `wss://play.example.com` | that, and a [proxy with a certificate](online.md#2-caddy-for-wss) |

### Who plays

`ctx.net.players()` is the same list on every machine: `name`, `ping_ms`,
`id`, `is_host` and `is_me`, the host first. Names are cleaned up and made
different (`Jo`, `Jo 2`). Every machine hears of everyone who comes and goes in
the events `PlayerJoined` and `PlayerLeft`: a line in the chat.

`ctx.net.kick(player, "You were away for ten minutes.")` on the server takes
someone out; `ctx.net.status()` on their machine says why.

**A player's `id` is theirs as long as the server runs.** Who loses the
connection, or whose game crashes, has the same one when they join again, under
any name. So what your game keeps for each player (a score, a color, a team)
belongs in a map on the server, by `id`, and is there again when they are.

The server gets one more event, `SpawnPlayer`, for each player who needs a
character:

```rust
use ponko::net::{Replicated, SpawnPlayer};
# #[derive(Component)]
# struct Crab;

fn spawn_players(ctx: &mut Ctx) {
    for new in ctx.events.read::<SpawnPlayer>() {
        ctx.commands.spawn((Crab, Replicated::owned_by(new.player)));
    }
}
# let _ = spawn_players;
```

The host and a player alone get one for themselves too, so this covers every
way to play, and on a client it does nothing.

### When a player leaves

They close the game, or lose the connection. What happens to their things
depends on how they got them:

| How it became theirs | When they leave |
|---|---|
| made for them: `Replicated::owned_by(player)` | it goes, with everything attached to it |
| handed to them: `set_owner(Some(player))` | it goes back to the player it was made for, or to the server. The car, the boat and the key of a level are never lost with a player |
| either, and it stays: `.stays()`, `set_stays(true)` | it waits, and is theirs again when they join again |

So a character that waits for its player, also after a crash, takes one word:

```rust
use ponko::net::{Replicated, SpawnPlayer};
# #[derive(Component)]
# struct Crab;

fn spawn_players(ctx: &mut Ctx) {
    // Only for players who have no character: whoever comes back has theirs.
    for new in ctx.events.read::<SpawnPlayer>() {
        ctx.commands.spawn((Crab, Replicated::owned_by(new.player).stays()));
    }
}
# let _ = spawn_players;
```

A player's character is the first thing made for them after `SpawnPlayer`, or
the first one after their last character was despawned. Without `.stays()` it
goes when they do, and they get a `SpawnPlayer` when they are back.

The engine knows a player by a secret it keeps in the game's
[storage](storage.md) (`ponko/player.key`); the server only ever sees a proof
that is good for its own world. Two windows of the game on one computer are two
players, and each is who it was when both are started again. In a browser a page
that is loaded again is the same player, and two pages at once are two. A new
computer, or a cleared browser, is a new player.

What a character carries is [attached](attachments.md) to it, and would go with it. The server
hears `PlayerLeft` while everything is still there, so a simulation system can
put it down first:

```rust
use ponko::attach::Attached;
use ponko::net::{PlayerLeft, Replicated};
# #[derive(Component)]
# struct DoorKey;

/// The key lies where the player was.
fn put_down(ctx: &mut Ctx) {
    for left in ctx.events.read::<PlayerLeft>().to_vec() {
        let mut keys = Vec::new();
        ctx.world
            .query::<(Entity, &Attached, &DoorKey)>()
            .for_each(|(key, to, _)| keys.push((key, to.to)));
        for (key, carrier) in keys {
            let owner = ctx.world.get::<Replicated>(carrier).and_then(Replicated::owner);
            if owner == Some(left.player) {
                ctx.world.remove_parent(key);
            }
        }
    }
}

let game = Game::new("Reef", 800, 600)
    .sim_system(put_down);
# let _ = game;
```

### When somebody pauses

A pause stops the ticks of one machine, not the others. Nobody loses their place
by it, however long it takes:

- **A client that pauses**, for a menu or a coffee, stands still for the others and
  stays in the game. What the server sends goes on being shown behind the menu, so
  right after the pause it sees what is there now. Its own systems and its own
  player don't run.
- **A host that pauses** stops the game for everybody: nothing moves but what each
  client predicts for its own player, which is put back afterwards. Who joins
  meanwhile is let in, and gets the world when it goes on.
- **Events wait** for the first tick after the pause and come then, in order. The
  newest 4096 of each player are kept, up to 4 MB. What a frame system sends
  during the pause goes at once.

To stop the game for everybody, let the host change a
[shared state](#the-round-the-clock-the-score) that
[pauses](states.md#a-stack-pause-over-play): every client goes there too, and can show why nothing moves. In a
game that goes on without a player, open the menu without a pause.

### When the host leaves

The player who hosts goes to bed, or their battery is empty. Unless told
otherwise the game is over then. One line lets another player's machine be the
server from there on:

```rust
use ponko::net::{HostLeft, Replication};

let replication = Replication::new()
    // your components, prefabs and inputs
    .when_the_host_leaves(HostLeft::NextPlayerHosts);
# let _ = replication;
```

The others are in the same level, each with the character they had, and nobody
gets a `SpawnPlayer`. What the leaving host's player had is treated as when any
[player leaves](#when-a-player-leaves).

| | |
|---|---|
| **Kept** | everything replicated: components, whose each thing is, the level, shared resources and states. With a code, also the code: a friend can still join, and so can the last host |
| **As in its file again** | what isn't replicated, on every machine: the level is loaded once more and the replicated things are put back into it. A crab from a prefab has its body and its brain (`server_only`) as in the file |
| **Gone** | what only the server knew in code: timers, a wave that was coming, `with_priority`. With [interest](#interest-and-the-budget) also what was too far from the new host to be sent to it, and with `seen_by` what it may not know of |

**The gap.** A host who leaves hands over at once, and it takes about as long as
loading the level. A host whose machine is lost is missed after ten seconds. In
between all stays on the screen as it was, `ctx.net.status()` is `Connecting`,
and no rules run. A player who doesn't find the new host in twenty seconds has
left.

**What the new host has to do** is up to your game. Every machine gets the event
`HostChanged`, and on the new host `ctx.net.is_server()` is true from then on:

<div class="lang-pair">
<div>

```rust
use ponko::net::HostChanged;
use std::collections::HashMap;
# use ponko::net::PeerId;
# struct Coins(HashMap<PeerId, u32>);
# struct NextWave(f32);

fn new_host(ctx: &mut Ctx) {
    for changed in ctx.events.read::<HostChanged>().to_vec() {
        println!("{} hosts now", changed.name);
        // The host's id is always the same, so two players changed places.
        let coins = ctx.world.resource_mut::<Coins>();
        coins.0 = coins.0.drain().map(|(id, n)| (changed.id_now(id), n)).collect();
        if ctx.net.is_server() {
            // Only the last host knew when the next one was due.
            ctx.world.insert_resource(NextWave(20.0));
        }
    }
}
# let _ = Game::new("t", 1, 1).sim_system(new_host);
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:next_host}}
```

</div>
</div>

What the next host must know, such as those coins, has to be replicated or kept
on every machine; a component on the player's character does it.

**Who can go on.** With a [code](#a-code-instead-of-an-address) everybody can:
the lobby server says who hosts next, and nobody learns anybody's address. By
address it works for players on one local network (or one computer). The host
tells them each other's addresses there, which are of no use anywhere else.
For somebody who came by address over the internet the game is over when the
host leaves: the engine doesn't hand their address to other players. Use a code
for those games.

A player whose own connection breaks can't tell that from a host who is gone:
on a local network they may find themselves hosting a game alone. They join the
others again as usual.

### An endpoint of your own

`Game::messages` starts a game connected, without a menu. A dedicated server
hosts this way ([Dedicated servers](servers.md)), and it is how a game runs
over [Steam](lockstep.md#over-steam) or [WebRTC](webrtc.md):

<div class="lang-pair">
<div>

```rust
use ponko::net::{NetMessages, Replication};

# fn game() -> Result<(), ponko::prelude::Error> {
// Up to 16 clients over UDP, and browsers over WebSocket.
let server = Game::new("Arena", 800, 600)
    .replication(Replication::new())
    .messages(NetMessages::host("0.0.0.0:7777", 16)?.accept_web("0.0.0.0:7778")?);
# let _ = server;
# Ok(())
# }
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/multiplayer.cpp:replicate_web}}
```

</div>
</div>

For a tool that needs more, `ctx.net.replication` has `role()`, `me()`,
`clients()`, `is_joined()` and `server_tick()`, the newest server tick this
client has seen.

## Showing it smoothly

A component declared with `component::<T>()` is set the moment its update
arrives. Movement arrives in steps (a packet a tick at best, fewer under a
tight budget), so for things that move, declare them `interpolated`:

```rust
use ponko::net::Replication;

let replication = Replication::new().interpolated::<ponko::d2::Transform>();
# let _ = replication;
```

Clients then show the component 0.1 s in the past, between the two values
around that time. Past the newest value it holds still, so something that
stopped doesn't drift on. `interpolated_with(SnapshotConfig { .. })` sets
the delay, the buffer and how far to extrapolate. It works for any component
with up to 32 floats: positions, speeds, angles (the short way round) and
rotations move smoothly, whole numbers and flags change when their time has
come. A client's own predicted entities are never delayed.

## Your own player at once: prediction

Waiting a round trip to see your own player move feels like wading
through mud. With prediction, a client moves its own entity the moment
the key is pressed, and the server's state only confirms it:

```rust
use ponko::net::{Replicate, Replication};

#[derive(Component, Replicate, Clone, Copy, Default, PartialEq)]
struct Runner {
    #[replicate(min = -500.0, max = 500.0, step = 0.01)]
    at: Vec2,
}

/// What a player presses each tick.
#[derive(Replicate, Clone, Copy, Default)]
struct Stick {
    #[replicate(min = -1.0, max = 1.0, step = 0.01)]
    dir: Vec2,
}

/// One input's movement: the server runs it, and so does the owner.
fn run(r: &mut Runner, s: &Stick) {
    r.at = (r.at + s.dir * 3.0).clamp(Vec2::splat(-490.0), Vec2::splat(490.0));
}

fn controls(ctx: &mut Ctx) {
    let x = ctx.input.key_down(Key::Right) as i32 - ctx.input.key_down(Key::Left) as i32;
    ctx.net.replication.set_input(Stick { dir: vec2(x as f32, 0.0) });
}

let game = Game::new("Runner", 800, 600)
    .replication(Replication::new().input::<Stick>().predicted::<Runner, Stick>(run))
    .sim_system(controls);
# let _ = game;
```

1. `input::<I>()` declares the one input type, and `set_input` gives this
   tick's. A tick without one sends `I::default()` (nothing pressed).
2. `predicted::<S, I>(step)` replicates `S` and names the step that applies
   an input to it. The owner runs `step` at once; the server runs it when
   the input arrives, once per input and in order. Other clients see `S`
   as a plain component, or smoothly with `.interpolated::<S>()` before it.
3. When the server's state for an input differs from the prediction, the
   client takes the server's and replays its newer inputs on top.

Both sides round the state and the input to their quantization after
every step, so a step that depends only on the state and the input
predicts **exactly**: no corrections, even under loss. Two rules keep it that
way:

- Put the whole movement in `step`. Changes other server
  systems make (a knockback, a teleport) arrive as [corrections](#corrections-that-do-not-jump).
- Read nothing else in `step`: no clock, no random numbers, no other
  entities. Walls and moving platforms are the exception, and come next.

### Walls, slopes and moving platforms

Most characters walk into things. `predicted_in_level` gives the step the level
as well, and a `Mover2D` or `Mover3D` walks through it as a
[physics character](physics.md#a-character-that-runs-and-jumps) does, with no
collision code of yours:

```rust
use ponko::d2;
use ponko::net::{LevelView, Mover2D, Replicate, Replicated, Replication, SpawnPlayer};

#[derive(Replicate, Clone, Copy, Default)]
struct Pad {
    #[replicate(bits = 2)]
    run: i8,
    jump: bool,
}

fn run(hero: &mut Mover2D, pad: &Pad, level: &LevelView<'_>) {
    hero.velocity.x = f32::from(pad.run) * 120.0;
    if pad.jump {
        hero.jump(320.0);
    }
    // What it walks as, and how: slopes, steps, coyote time.
    level.move_2d(hero, &d2::Collider::rect(vec2(12.0, 20.0)), &d2::Character::default());
}

fn spawn_heroes(ctx: &mut Ctx) {
    for new in ctx.events.read::<SpawnPlayer>() {
        ctx.commands.spawn((Mover2D::at(vec2(40.0, 80.0)), Replicated::owned_by(new.player)));
    }
}

/// Every frame: the sprite goes where its hero is.
fn show(ctx: &mut Ctx) {
    ctx.world
        .query::<(&Mover2D, &mut d2::Transform)>()
        .for_each(|(hero, at)| at.position = hero.position);
}

let game = Game::new("Crab Cliffs", 960, 640)
    .physics(vec2(0.0, 980.0))
    .replication(
        Replication::new()
            .interpolated::<Mover2D>()
            .predicted_in_level::<Mover2D, Pad>(run)
            .smooth_corrections::<Mover2D>(0.1, 80.0),
    )
    .sim_system(spawn_heroes)
    .system(show);
# let _ = game;
```

- **The level is every fixed collider** that is no sensor: tilemaps
  (`map.colliders(..)`), boxes, meshes, terrain. Load it on every side, from the
  same file; the ids and the order may differ. When one goes away or appears (a
  door), the step sees it from the next tick on.
- **Moving platforms** go along a [`MovingPlatform`](physics.md#moving-platforms):
  where it is depends only on the time, so nobody sends it, and your machine
  knows where it will be when the server gets your input. Riding one is exact.
- **Whatever else moves isn't in it**: other players, crates, cars. The hero
  walks into them, and [what they push](#things-a-player-pushes-and-throws)
  gives way. Where another player will be, your machine can't know. Let a system
  on the server push the hero back (that is a
  [correction](#corrections-that-do-not-jump), and it slides), or let players
  pass through each other.
- `level.physics()` and `level.physics3d()` answer rays and overlaps as
  `ctx.physics` does, for a wall jump or a ledge to hang on. `level.time` is
  the server's clock since the level began.
- A state of your own can have more than the mover: put a `Mover2D` in your
  component and call its `fields` in your `Replicate::fields`.

In [`tests/net_walk.rs`](https://github.com/ponkoengine/ponko/blob/main/tests/net_walk.rs) a hero
runs, jumps, drops through planks and rides platforms for 36 seconds, 100 ms
from the server and with 2% of the packets lost. It answers in the same tick, and
nothing is corrected.

**What it costs**, on an Apple M4 Max with other work running: ten steps of one
player, about what a client replays when it is corrected, took 9 µs in 2D and up
to 91 µs in 3D. A server that moves sixteen players took 14 µs a tick in 2D and
up to 172 µs in 3D. The levels are small (113 tiles, 12 boxes);
`cargo test --release --features physics,physics3d --test net_walk -- --ignored --nocapture` measures it on
your machine, and your own level goes in there easily.

### Things a player pushes and throws

A barrel belongs to nobody, so it moves when the server says so: with a ping of
100 ms you walk into it, and it gives way a moment later. One line changes
that. What is near your own character moves on your machine at once, with your
machine's physics, and is pulled to where the server has it:

```rust,no_run
# use ponko::d3;
# use ponko::net::{LevelView, Mover3D, Replicate, Replication};
# #[derive(Replicate, Clone, Copy, Default)]
# struct Pad { walk: Vec2 }
# #[derive(Component, Replicate, Clone, Copy, Default, PartialEq)]
# struct Barrel;
# #[derive(Component, Clone, Copy, Default, PartialEq)]
# struct Cook { mover: Mover3D }
# impl Replicate for Cook {
#     fn fields(&mut self, f: &mut ponko::net::Fields<'_>) { self.mover.fields(f); }
# }
# fn walk(cook: &mut Cook, pad: &Pad, level: &LevelView<'_>) {
#     cook.mover.velocity.x = pad.walk.x * 4.4;
#     level.move_3d(&mut cook.mover, &d3::Character::new(1.3, 0.32));
# }
# fn main() {
let replication = Replication::new()
    .input::<Pad>()
    .interpolated::<Cook>()
    .predicted_in_level::<Cook, Pad>(walk)
    .on_spawn::<Cook>(|ctx, e| {
        ctx.world.insert(e, d3::Transform::default());
        ctx.world.insert(e, d3::Velocity::default());
        ctx.world.insert(e, d3::RigidBody::kinematic());
        ctx.world.insert(e, d3::Collider::capsule(1.3, 0.32));
    })
    .component::<Barrel>()
    .interpolated::<d3::Transform>()
    .on_spawn::<Barrel>(|ctx, e| {
        ctx.world.insert(e, d3::RigidBody::dynamic());
        ctx.world.insert(e, d3::Collider::capsule(0.9, 0.4));
    })
    .predicted_near::<Barrel>(1.5); // from middle to middle

Game::new("Kitchen", 1280, 720)
    .physics3d(Vec3::Y * -9.81)
    .replication(replication)
    .add(Phase::BeforePhysics, bodies)
    .run();
# }

/// On every machine: a cook is solid and goes where its mover is.
fn bodies(ctx: &mut Ctx) {
    let dt = ctx.time.fixed_dt();
    ctx.world
        .query::<(&Cook, &d3::Transform, &mut d3::Velocity)>()
        .for_each(|(cook, at, velocity)| {
            let to = cook.mover.position + Vec3::Y * 0.65; // its middle
            velocity.linear = (to - at.position) / dt;
        });
}
```

It needs three things: the barrel's own transform is replicated, it has its body
on every machine, and the character is a kinematic body that the same system
moves everywhere. In 2D it is the same with `Transform2D`.

**Letting go and throwing** works the same way. Write what the hands do once, and
let it run on the server for everybody and on each machine for its own
character:

```rust
# use ponko::d3;
# use ponko::net::{NetId, Replicate};
# #[derive(Component, Replicate, Clone, Copy, Default, PartialEq)]
# struct Held { by: NetId }
# #[derive(Component)]
# struct Throws(bool);
fn throw(ctx: &mut Ctx) {
    let mut throwing = Vec::new();
    ctx.world.query::<(Entity, &Throws)>().for_each(|(e, t)| throwing.extend(t.0.then_some(e)));
    for cook in throwing {
        if !(ctx.net.is_server() || ctx.net.is_mine(cook)) {
            continue; // the server says what the others do
        }
        let mine = |held: &Held| ctx.net.replication.entity(held.by) == Some(cook);
        let held = ctx.world.query::<(Entity, &Held)>().iter().find(|(_, h)| mine(h)).map(|h| h.0);
        if let Some(thing) = held {
            ctx.world.remove::<Held>(thing);
            let velocity = d3::Velocity { linear: vec3(5.0, 3.0, 0.0), ..Default::default() };
            ctx.world.insert(thing, velocity);
        }
    }
}
# let _ = throw;
```

What you change of such a thing on your machine stays until the server has
answered. If it says no, because somebody else was quicker, its version comes
back. Let a system on every machine give the thing its body when nobody holds
it, and take it away when somebody does: then it follows from `Held`, and nobody
has to send it. What comes into the world or leaves it is still the server's
to say.

On a barrel of 0.8 m that a cook runs into at 4.4 m/s, and a box they throw, at
60 ticks a second and with 2% of the packets lost
([`tests/net_near.rs`](https://github.com/ponkoengine/ponko/blob/main/tests/net_near.rs)
prints it):

| Ping | The barrel moves after | The cook is inside it by | The box leaves the hand after |
|---|---|---|---|
| 0 ms | 12 ticks, with the line 3 | 0.92 m, with the line 0.13 m | 4 ticks, with the line 1 |
| 100 ms | 17 ticks, with the line 3 | 1.36 m, with the line 0.13 m | 9 ticks, with the line 1 |
| 250 ms | 25 ticks, with the line 3 | 2.06 m, with the line 0.13 m | 17 ticks, with the line 1 |

Every one of them ends in the same place as on the server.

- **Two players at one barrel**: each sees their own push at once, and the server
  adds them up. Both see the barrel slide a little to where it really is, and it
  comes to rest in the same place for everyone.
- **Keep the radius small**: what is near is simulated twice and corrected all
  the time. Reach and arm's length are enough, and what flies away from you is
  followed until it lies still.
- **It costs** no traffic. Your machine simulates what is near, as a game played
  alone would. Send the transform exactly (the default): a rounded one would be
  pulled about by the rounding.
- **Other players** are where the server had them a moment ago, and your own
  character is ahead of that. So two who walk at each other meet a little inside
  each other on their own screens. Let players pass through each other, or push
  them apart softly on the server.

### Corrections that do not jump

The server has the last word: someone pushes your player, a door closes, a
teleporter takes it elsewhere. Your machine didn't predict that, so it is put
right, and without help the character jumps on the screen. One line lets it
slide there:

```rust
# use ponko::net::{Replicate, Replication};
# #[derive(Component, Replicate, Clone, Copy, Default, PartialEq)]
# struct Runner(Vec2);
# #[derive(Replicate, Clone, Copy, Default)]
# struct Stick(Vec2);
# fn run(r: &mut Runner, s: &Stick) { r.0 += s.0; }
let replication = Replication::new()
    .predicted::<Runner, Stick>(run)
    .smooth_corrections::<Runner>(0.1, 80.0); // seconds, and the farthest it slides
# let _ = replication;
```

The simulation has the right value from the first tick: `.sim_system`s read
that one. Systems that run once a frame, with `.system`, read the value to
draw, which catches up, and also moves evenly at 144 frames a second. What
goes farther than the distance jumps, because a teleport should look like one.

The event `Corrected` says which entity was corrected, which component and how
far, for a sound or a shake of the camera. If you see many and nobody pushed,
the step isn't the same on both sides: it reads something it shouldn't.

**Tick rates may differ.** A client sends one input per tick of *its* game
and says its rate when it joins; the server applies that many a second,
whatever its own `fixed_hz` is, so 60 Hz clients can play on a 30 or 20 Hz
server that allows it with `max_client_hz(60.0)`. After a hitch it applies up to twice as many until the backlog is
gone, but over time never more than the client's rate, however many arrive.
Unless a step uses `level.dt`, it moves by one input and not by time, and a client with more ticks
moves further: run every client at the same rate, and give that rate to
`Replication::max_client_hz(hz)` if the server runs slower. The default
follows the tick rate. A client above it is refused, and
`replication.error()` names both rates.

On the server, `input_of::<I>(peer)` is the input it applied last for a
player (for aiming, say). On a listen server, `set_input` moves the
host's own entities (owned by `PeerId::HOST`). `client_stats()` counts
`confirmed`, `corrections` and `replayed` inputs.

## Events: things that happen once

State says where things *are*; events say what *happened*: a hit, a
pickup, a chat line, a vote. They are reliable and ordered, and arrive at
the start of a tick as `NetEvent<T>` in `ctx.events`, with the sender and
the server tick it was sent at.

```rust
use ponko::net::{NetEvent, Replication};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone)]
struct Chat {
    text: String,
}

// Any side: send a line. The server passes every line on to everyone.
fn chat(ctx: &mut Ctx) {
    if ctx.input.key_pressed(Key::Enter) {
        ctx.net.replication.to_server(&Chat { text: "gg".into() });
    }
    let heard: Vec<Chat> = ctx.events.read::<NetEvent<Chat>>().iter().map(|e| e.event.clone()).collect();
    for line in heard {
        ctx.net.replication.to_clients(&line); // does nothing on a client
    }
}

let game = Game::new("Chat", 800, 600)
    .replication(Replication::new().event::<Chat>())
    .sim_system(chat);
# let _ = game;
```

| Call | Goes to |
|---|---|
| `to_server(&e)` | the server (on the server itself, its own next tick) |
| `to_client(peer, &e)` | one client; `PeerId::HOST` is the host's own player |
| `to_clients(&e)` | every client that joined (not the host's own player) |

Events are serde values, so they can carry anything; name entities in them
by `NetId` (it serializes as a number). They travel in binary
([MessagePack](https://msgpack.org), fields by position rather than by
name), after a header of two varints (the event type and the tick):

| Event | Bytes per event | As JSON before |
|---|---|---|
| `Hit { target: NetId, damage: f32, at: Vec2, critical: bool }` | 26 | 76 |
| `Chat { text: "gg" }` | 9 | 24 |
| `Pickup::Coin(25)` (an enum variant travels by name) | 12 | 22 |
| `Pickup::Key { door: 7 }` | 12 | 29 |

Because fields travel by position, an event type can't leave fields out
(`#[serde(skip_serializing_if = ...)]`): the other side can't tell which
field is which and drops the event. Send the `Option` as it is instead. A client's `NetEvent::tick` is the
newest server tick it had seen when it sent the event: what it was looking
at, for judging what it aimed at.

**Every event arrives**, in the order it was sent, or the connection ends. An
event may take up to 8 MiB once it is packed (`MAX_EVENT_BYTES`), enough for a
whole map or everybody's inventory when a player joins; sending a larger one
panics and says so. When a game sends more than the connection carries, the
rest waits its turn on the sender. A player for whom more than 64 MiB wait is
disconnected: they would never catch up.

### Raw events: bytes you encode

An event type can also be declared by name, with plain bytes for events:
for C and C++ games, or a Rust game that encodes its own. `raw_event`
declares it, `to_server_raw`, `to_client_raw` and `to_clients_raw` send
the bytes, and they arrive unchanged as `NetEvent<RawEvent>`, every raw
type in one stream, told apart by `name()` (or `kind()`, the type's index
among the declared events, which is how C and C++ name them):

```rust
use ponko::net::{NetEvent, RawEvent, Replication};

fn ping(ctx: &mut Ctx) {
    if ctx.input.key_pressed(Key::P) {
        // An error, not a panic: an undeclared name, or too many bytes.
        if let Err(e) = ctx.net.replication.to_server_raw("ping", &[1, 2, 3]) {
            eprintln!("{e}");
        }
    }
    let pings: Vec<Vec<u8>> = ctx
        .events
        .read::<NetEvent<RawEvent>>()
        .iter()
        .filter(|e| e.event.name() == "ping")
        .map(|e| e.event.bytes.clone())
        .collect();
    for bytes in pings {
        let _ = ctx.net.replication.to_clients_raw("ping", &bytes);
    }
}

let game = Game::new("Ping", 800, 600)
    .replication(Replication::new().raw_event("ping"))
    .sim_system(ping);
# let _ = game;
```

Raw events share the typed events' lane: reliable, ordered (one order
with typed events), delivered at the start of a tick, at most
`MAX_EVENT_BYTES` each; a larger one is an error. Both sides declare
it, in the same place among the events; a raw `"Chat"` never matches a
typed `Chat`, and the server refuses a client whose declarations differ
that way.

## Interest and the budget

A small arena can send everything to everyone. A big world can't, and
shouldn't: a client only needs what is near it. Both limits are
declarations:

```rust
use ponko::net::{InterestConfig, InterestTier, Replication};

let replication = Replication::new()
    .interpolated::<ponko::d2::Transform>()
    // 32 KB/s for each client, at most.
    .budget(32_000)
    // Near things every tick, farther ones every 4th, the rest not at all.
    .interest(InterestConfig::default().with_tiers(vec![
            InterestTier { radius: 200.0, every: 1 },
            InterestTier { radius: 600.0, every: 4 },
        ]));
# let _ = replication;
```

**The budget** caps the bytes a client gets per second (64 KB/s by
default, `DEFAULT_BUDGET`). When the changes don't fit, the rest wait for
a later tick, and each waiting entity gains its priority every tick (scaled
by its interest ring), so the most important go first and nothing waits
forever. A client's own entities are always sent.

A player on a slow line gets less than the budget by itself. When more is sent
than the line carries, the rest queues on the way, and everything arrives later
and later. The server notices from the acknowledgements, sends what the line
takes, and tries a little more from time to time: such a player sees far things
move less often, but sees them where they are now. `peer_stats(peer)`'s `rate`
says what each client gets.

**Each change goes once.** Packets of state are unreliable, so the server
keeps what each client acknowledged as that client's baseline, and sends
changes against it. A change goes out once; while the acknowledgement is
on its way, the entity isn't sent again. It goes again only if the entity
changed again meanwhile, if the client acknowledged packets sent after its
one but not that one (it was lost: resent at once), or if the client hasn't
acknowledged it after a resend timeout. The timeout follows each client's
round trip, measured from its acknowledgements: the smoothed round trip
plus four of its deviations, at least two ticks and at most a second (0.2 s
until the first is measured), doubling with each try while nothing comes
back, up to 4 s. Spawns and despawns are resent the same way. On a link
with a round trip of 100 ms (six ticks at 60 Hz), sending a change in
every packet until it was acknowledged sent it six times. [Sent once,
resent when lost](#sent-once-resent-when-lost) has the details and the
numbers.

**Interest** sends each client only the entities within the outer ring,
nearer rings more often. An entity that leaves a client's rings is
despawned there and spawned again, in full, when it comes back. Where an
entity is comes from its `d2::Transform` or `d3::Transform`, or from your
`position(|world, entity| ...)` function. Where a client is comes from the
entities it owns, or `set_viewer(peer, Some(at))` for a spectator camera.
A player whose character died owns nothing for a moment: they go on seeing
what is around the place they were last, until they own something again.
Before the first character is there, a client sees only what goes to everyone.
Entities without a position, and `global()` ones, go to everyone. The
engine's `Interest` (with hysteresis, so things at the edge don't flicker
in and out) does the deciding.

**What a player may know of** is up to `seen_by(|world, player, entity| ...)`:
the server asks it for each client and entity, and what it says no to isn't sent
at all. What is despawned on a client that way comes back in full. A client's own
entities always go to it, and so do the things in the level's file, which are on
every machine anyway. [Fog of war](fog.md#playing-together) has an example.
Events aren't asked about: send those to the right clients yourself.

`peer_stats(peer)` on the server and `client_stats()` on a client count
packets, bytes, records, deltas, deferred entities and losses;
`resend_stats(peer)` on the server says what went again and why, and how
long it waits now ([Reading the resends](#reading-the-resends)).

## Play it on a bad connection

On one machine nothing is ever late, and the first evening with a friend is
where the rubber banding shows. Play your game over a worse line before that:

```sh
PONKO_NET_LINK=mobile cargo run -- --join 127.0.0.1
```

| Preset | Delay, each way | And up to | Lost | Like |
|---|---|---|---|---|
| `good` | 15 ms | 5 ms more | nothing | A cable, in the same country |
| `wifi` | 20 ms | 20 ms more | 1 in 200 | Wi-Fi in a full flat |
| `mobile` | 50 ms | 30 ms more | 1 in 50 | A phone |
| `bad` | 120 ms | 80 ms more | 1 in 20 | The other end of the world, over a bad line |

Three numbers work too: `PONKO_NET_LINK=80,30,0.02`. The variable is read in
debug builds only. In a running game the [inspector](inspector.md) has the
presets and three sliders under *Network*, with what a player feels: the round
trip, how late the others are drawn, and how often the server corrects your own
character. From code:

```rust
use ponko::net::LinkQuality;
# fn debug_keys(ctx: &mut Ctx) {
ctx.net.simulate_link(Some(LinkQuality::MOBILE));
ctx.net.simulate_link(Some(LinkQuality::new().delay_ms(80.0).jitter_ms(30.0).loss(0.02)));
ctx.net.simulate_link(None); // as it is
let feel = ctx.net.feel(); // ping_ms, others_late_ms, corrections_per_second
# let _ = feel;
# }
# let _ = debug_keys;
```

It holds back what this machine sends and what it receives, on every way to
connect, for replication and for lockstep, below everything that resends. Set
it on one side only: on both, the delays add up.

Before a release, play through **`wifi`** and **`mobile`** as a client: on
`mobile` the game should still feel right, with your own character moving at
once and the others smoothly. Then a few minutes on **`bad`**, where it may feel
slow but nothing may break: nobody stuck, nothing twice, no hit that counts for
one player only.

## Test it

Multiplayer bugs hide in timing, so tests play the network on purpose:
`NetMessages::loopback(n)` connects `n` endpoints in memory,
`NetMessages::loopback_lossy(n, k)` loses every `k`th datagram and delivers
the rest newest first, and `NetMessages::loopback_link(n, link)` plays a
link that loses a share of the datagrams and delays each one, some more
than others, so they overtake each other:

```rust
use std::time::Duration;
use ponko::net::{LinkQuality, NetMessages};

// 5% lost each way, a frame of delay plus up to 50 ms: packets overtake.
let link = LinkQuality::new()
    .loss(0.05)
    .delay_ms(17.0)
    .jitter_ms(50.0)
    .seed(1);
let nets: Vec<NetMessages> = NetMessages::loopback_link(3, link)
    .into_iter()
    .map(NetMessages::game_clock)
    .collect();
# assert_eq!(nets.len(), 3);
```

The dice are a hash of the seed, the sender and the datagram's number, so
the same seed loses and delays the same datagrams on every run (on game
time, with the sides taking turns as below).

C and C++ tests get the same link: `PonkoLoopbackLink` is a versioned
descriptor (loss as a share, delay and jitter in seconds, the seed) that
`ponko_net_messages_loopback_link` takes, and C++'s
`net_messages::loopback(players, link)` takes as `ponko::loopback_link`.
The delays count on each endpoint's own clock, so a test that steps the
endpoints itself polls them all with the same step
(`ponko_net_messages_poll_elapsed`, `net_messages::poll_elapsed`); endpoints a
game polls count its time with `game_clock`:

<div class="lang-pair">
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:loopback_link}}
```

</div>
<div>

```c
{{#include ../../examples/cpp/guide.c:loopback_link_c}}
```

</div>
</div>

To make a run the same every time:

1. **Count game time.** `NetMessages::game_clock()` makes an endpoint's
   resends and timeouts count the game's ticks instead of the wall clock.
   A headless test plays a minute of game in a fraction of a second, and
   on the wall clock nothing would ever be resent.
2. **Take turns.** Each side is a whole headless game on its own thread,
   and they play one frame each, always in the same order:

```rust,no_run
{{#include ../../tests/net_arena.rs:take_turns}}
```

```rust,no_run
{{#include ../../tests/net_arena.rs:play}}
```

Choose the loss period so it doesn't divide the resend time (100 ms, 7
frames at 60 Hz). With every 7th datagram lost, the same resent message
would be lost every time.

The engine's own suite (`src/net/replication_conformance.rs`) runs on a
scripted network with loss, jitter, reordering and duplication on a
deterministic clock. Its table lists what replication guarantees, each
with its test: replicas converge once changes stop, spawns and despawns
arrive once, changes travel as deltas, the budget holds, interest
despawns what leaves, prediction is exact, events arrive once and in
order. It runs again over the lossy loopback, UDP, WebSocket and the Steam
relay (`--features steam`).

## Two Crabs: a whole co-op game

Two coins lie far apart and can only be picked up at the same moment, one crab
at each. How many pairs do two players get in a minute? The game is one short
file, with nothing left out: hosting, joining, a crab for everyone who plays,
shared rules and a shared clock.

```sh
cargo run --example two_crabs                    # host, and wait for a friend
cargo run --example two_crabs -- join 127.0.0.1  # join, here or with the host's address
```

What it declares and what the host decides:

```rust,no_run
{{#include ../../examples/two_crabs.rs:game}}
```

`tests/two_crabs.rs` has two bots play it over the network.

## Orb Arena: the reference game

`examples/net_arena` is a small game built only on replication, with no
packet code: players collect drifting orbs in a walled square. The server
owns everything; clients send controls and predict their own player;
events announce every collection and every wave.

```sh
cargo run --example net_arena                         # the menu: host, join, leave
cargo run --example net_arena -- host                 # host and play at once
cargo run --example net_arena -- server               # a dedicated server: no window, logs only
cargo run --example net_arena -- join 127.0.0.1:7777  # join one
cargo run --example net_arena -- join 127.0.0.1:7777 --bot   # let a bot play
```

Move with the arrow keys or WASD, dash with Shift, wave with Space. While you
play the keys steer, so click Leave to go.
`tests/net_arena.rs` plays it with no window: a dedicated server and two
bots over a lossy network, checking that both bots see the same players
and scores as the server, that every collection reaches every bot once and
in order, and that prediction is corrected only when players bump into each other.

Everything that replicates, declared once in `game.rs`:

```rust,no_run
{{#include ../../examples/net_arena/game.rs:declare}}
```

The menu, all of it:

```rust,no_run
{{#include ../../examples/net_arena/menu.rs:menu}}
```

The server's rules, each added to the game with `.run_if(on_server)`:

```rust,no_run
{{#include ../../examples/net_arena/game.rs:server}}
```

A client's controls, every tick:

```rust,no_run
{{#include ../../examples/net_arena/main.rs:controls}}
```

The bot asks for its own player (`ctx.net.my_player()`) and steers like a
player would:

```rust,no_run
{{#include ../../examples/net_arena/game.rs:bot}}
```

## Dedicated servers and browsers

A dedicated server is the same game with no window, paced to wall time
([Dedicated servers](servers.md) covers logs, shutdown and containers):

```rust,no_run
{{#include ../../examples/net_arena/main.rs:dedicated}}
```

A browser can't host, but it can join: the server also accepts WebSocket
connections (`accept_web`), and the web build joins with
`NetMessages::join_web("ws://host:7778")`. Browser players and native
players share one session.

## What it costs

`crates/ponko_bench` measures a dedicated server replicating 1,000
entities to 16 clients at 60 Hz: each entity has a position on a 2 km
square to the centimetre, a heading and a health. Every side is a headless
game over the in-memory loopback, taking turns on game time, so the bytes
are exact: the same on every run and every machine.

```sh
cargo run --release -p ponko_bench --bin replication -- 3
```

| Scenario | Payload, B/s per client | On the wire, B/s per client | Entities a client holds | Server CPU per tick: median, p90 |
|---|---|---|---|---|
| All move, no budget | 571,428 | 588,949 | 1,000 | 0.76 ms, 0.80 ms |
| All move, 64 KB/s budget (the default) | 63,893 | 67,578 | 1,000 | 0.41 ms, 0.44 ms |
| 1 in 10 move, 64 KB/s | 62,006 | 65,636 | 1,000 | 0.19 ms, 0.20 ms |
| 1 in 20 move, 64 KB/s | 31,266 | 34,891 | 1,000 | 0.14 ms, 0.15 ms |
| All move, interest rings (250 m every tick, 500 m every 4th) | 62,246 (58,559 to 63,923 by client) | 65,905 | 235 | 0.39 ms, 0.41 ms |
| 1 in 10 move, 64 KB/s, 5% lost each way and reordered | 63,443 (63,055 to 63,831 by client) | 63,937 | 1,000 | 0.22 ms, 0.24 ms |

*Payload* is replication's packets; *on the wire* adds the transport's
framing, acknowledgements and resends. The last scenario runs over
`loopback_link` (above): 5% of the datagrams lost each way, a frame of
delay plus up to 50 ms, so about one packet in three arrives after one
sent later. Its *payload* is what the server sent, and *on the wire* what
the clients received, so the lost datagrams count in the first and not
the second. The server resent 125 records per second to each client, all
of them early (acknowledgements skipped their packet) and none on the
timeout; the lost bandwidth comes out of the budget, so the payload rises
from 62,006 to the 64 KB/s cap. The link is seeded, so these bytes are
exact too. Ten seconds were measured after a
two-second warm-up (everyone joining and getting the spawn burst). Server
CPU is its whole tick: receiving, the game's systems, finding what
changed, encoding and sending to all 16 clients.

The CPU times are the medians of three invocations of the command above
(three runs each) on a 14-core Apple M4 Max on an idle machine
(2026-11-22, revision `9235ea05`, load average 1.6 to 2.9); the medians of
the nine runs varied by under 0.02 ms in every scenario (0.756 to 0.776 ms
in the first). The byte counts are exact and don't change. Against the
idle-machine run of 2026-11-20 the `1 in 10` row fell from 0.26 to
0.19 ms, beyond the noise: changes are now sent once and resent only when
lost (next section), so a quiet entity costs less. The rows where
everything moves are 0.03 ms slower than that run, about the spread of
the two runs together, so take that as within the noise. The lossy link costs the
server 0.03 ms a tick more than the same scenario without losses (more
records, at the budget); on a busy machine (2026-11-21, load average 97 to
114) the two had measured 0.61 and 0.36 to 0.52 ms.

### Sent once, resent when lost

Sending a change in every packet until the client acknowledged it cost a
round trip's worth of packets per change. Sending it once, and again only
after the resend timeout, changes the bytes where entities change now and
then (the benchmark's loopback acknowledges within a few ticks; on real
links with longer round trips the saving grows with them):

| Scenario | Before: payload, on the wire (B/s per client) | After |
|---|---|---|
| 1 in 20 move, 64 KB/s | 63,893, 67,577 (at the budget) | 31,266, 34,891 |
| 1 in 10 move, 64 KB/s | 63,894, 67,578 (at the budget) | 62,006, 65,636 |
| All move, interest rings | 62,256, 65,915 | 62,246, 65,905 |
| All move (no budget, or 64 KB/s) | 571,428 / 63,893 | the same |

Before, the `1 in 20` scenario sat at the 64 KB/s budget, and entities
that moved waited behind ones resent; now it uses half of it. Where every
entity changes every tick there is nothing to resend, and nothing changed.

What sends a record again, once it went:

1. **The entity changed again.** The new state goes as soon as it is due.
2. **Acknowledgements skipped its packet.** The client acknowledges with
   the newest packet it has and a mask of the 64 before it. When it
   acknowledges a packet sent at a later tick but not the one that carried
   the record, that one is lost, and the record goes in the next packet:
   a round trip after the packet that followed it, instead of after the
   timeout. A record sent again since, or already acknowledged in a later
   packet, isn't. On a link that reorders packets, a packet called lost
   may still arrive; each time one does, the server waits a tick longer
   before calling the next one lost (packets sent that many ticks later
   must be acknowledged first), and after 128 acknowledged packets with no
   such case it waits a tick less.
3. **The resend timeout passed** without an acknowledgement: the smoothed
   round trip plus four deviations (above). Each time a timeout sends
   records again and nothing was acknowledged since, the next one waits
   twice as long, up to 4 s. The first acknowledgement brings it back to
   the plain timeout, and everything overdue goes at once.

The engine's suite measures both on its scripted network, a link of three
ticks each way (50 ms) at 60 Hz. The numbers are exact: the same on every
run and every machine.

A lost packet. Five entities change, and the packet carrying them is lost
(jitter of up to a tick each way, a round trip of 8.6 ticks):

| | Resent after |
|---|---|
| Before: on the timeout only | 12 ticks (the timeout) |
| After: when an acknowledgement skips it | 9 ticks |

On a link that keeps its timing steady the two meet: the timeout is the
round trip plus a tick, and so is the acknowledgement of the next packet.
The more the round trip varies, the longer the timeout and the more the
early resend saves. Over 20 seconds, with 100 counters each changing one
tick in 20 and losing 10% of the packets each way, ticks from a change on
the server to the client showing it:

| Link | Mean | Slowest 5% (the lost ones), mean | 99th percentile | Most | Server bytes/s |
|---|---|---|---|---|---|
| Jitter up to a tick: before | 6.02 | 20.0 | 24 | 44 | 1,630 |
| Jitter up to a tick: after | 5.80 | 18.2 | 23 | 37 | 1,632 |
| Jitter up to 3 ticks (packets overtake): before | 7.45 | 24.9 | 24 | 44 | 1,626 |
| Jitter up to 3 ticks: after | 7.17 | 22.7 | 25 | 40 | 1,635 |
| Jitter up to 3 ticks: after, without the reordering tolerance | 6.95 | 20.6 | 21 | 36 | 1,748 |

Without the tolerance, a link that reorders packets gets the late ones
resent too: 7.5% more bytes for the freshest replicas. The tolerance keeps
the bytes within 0.6% of before.

An outage. The link (round trip 8 ticks) is cut for 9 s, after five
entities changed and one was despawned:

| | Resent at (ticks into the outage) | Records, despawns sent | Server bytes/s | Client caught up after the link was back |
|---|---|---|---|---|
| Before | every 9 ticks | 300, 60 | 833 | 11 ticks |
| After | 9, 27, 63, 135, 279, 519 (the waits 9, 18, 36, 72, 144 and 240 ticks: 4 s) | 35, 7 | 565 | 18 ticks |

Most of the bytes left are the packet headers the server still sends
every tick (about 540 B/s). After the outage, the backed-off server waits
for the first acknowledgement before sending again: the client is up to
date a round trip plus the trip there (12 ticks) later, plus the 0.1 s
it shows interpolated values behind. Before, it was a matter of luck where
the 9-tick cycle stood: from 5 to 13 ticks for the data, plus the same
0.1 s. Changes made during an outage still go once, at once; only the
resends wait, so the budget is left for new changes.

The server's CPU per tick, in the `1 in 20` scenario, five runs of each,
the two builds alternating (2026-11-21, on the busy machine above): the
medians were 0.204 and 0.210 ms before (runs from 0.189 to 0.267 ms), and
0.138 and 0.160 ms after (0.136 to 0.290 ms): fewer records to encode,
though the busy machine's spread overlaps. In `all move, 64 KB/s` the
two builds didn't differ beyond the noise (0.92 to 0.95 ms both).

### Reading the resends

`resend_stats(peer)` on the server returns a `ResendStats` for that
client (`None` if it isn't one):

| Field | Counts |
|---|---|
| `early_resends` | records sent again at once because the client acknowledged later packets but not theirs |
| `timeout_resends` | records sent again because the resend timeout passed |
| `late_acks` | packets called lost (their records went again early) that were acknowledged after all: resends for nothing, each of which makes the server tolerate more reordering |
| `timeout_ticks` | the resend timeout now, in ticks, backed off |
| `backoff` | resend timeouts in a row with nothing acknowledged; each doubled the timeout |
| `reorder_ticks` | how late, in ticks, a packet may arrive behind later ones before it is called lost |

A resend is a record (a spawn, a state or a despawn) that goes again with
nothing changed since it last went; an entity that changed sends its new
state, which counts as new, not as a resend. A client's own entities go
in every packet and never count.

```rust
use ponko::prelude::*;

fn net_hud(ctx: &mut Ctx) {
    for peer in ctx.net.replication.clients() {
        let Some(r) = ctx.net.replication.resend_stats(peer) else { continue };
        if r.backoff > 2 {
            // Several timeouts in a row: this client hasn't answered for a while.
            let waits = f64::from(r.timeout_ticks) / 60.0;
            println!("{peer:?}: no answer, next resend in {waits:.1} s");
        }
    }
}
# let _ = net_hud;
```

Why a struct of its own and not more fields of `PeerStats`: `PeerStats`
is not `#[non_exhaustive]`, so a new field would break code that builds
one with a struct literal (a test's expected value, say), which the
[stability promises](../../STABILITY.md) rule out, and its C mirror
(`PonkoReplicationPeerStats`) would change layout. `ResendStats` is
`#[non_exhaustive]`, so it can grow; C and C++ read it with
`ponko_ctx_replication_resend_stats` and `ctx.replication_resend_stats(peer)`
(a `PonkoReplicationResendStats` of its own).

The engine's suite checks the counts on its scripted network: the five
records of a lost packet count as five early resends (five timeout
resends with the early rule off); on a link losing 10% and reordering up
to three ticks, some packets are late rather than lost and the server
learns a tolerance of a few ticks (with the tolerance off, more than twice
as many late acknowledgements and no tolerance); over a 9 s outage each
try sends the five records and the despawn again on the timeout,
`backoff` counts the tries, `timeout_ticks` stops at 4 s (240 ticks at
60 Hz), and the first acknowledgement brings both back.

### Only what changed

The server doesn't read and compare every replicated entity every tick.
Once a client has joined, it tracks the changes of the replicated
components ([change detection](ecs.md#change-detection), on the server only) and each tick
reads only:

- entities whose replicated components changed, or lost one;
- new entities, and ones handed to another owner;
- a rolling sweep of 1/64 of the rest, so that a write the world can't see
  (through a raw pointer, without `mark_changed`) still goes out, about a
  second later at 60 Hz.

For each client it then compares only those (and the ones whose baseline
the client just acknowledged) with what that client has. A world the game
replaces is read in full once.

So change only what changes: a mutable borrow counts as a change, written
or not. A query over `&mut Mover` marks every mover; one that reads with
`&Mover` and calls `get_mut` on the ones that move marks only those.
Values borrowed but left alone are still found equal and not sent, but
they cost the read.

The benchmark's `1 in 20 move, 64 KB/s` scenario moves 5% of the 1,000
entities each tick and borrows only those. Server CPU per tick, three runs
of each, the two builds alternating (2026-11-21, on the same M4 Max while
other builds kept it busy, load average about 90, so the absolute times
are higher than in the table above):

| Server tick, 5% change | Medians of the three runs |
|---|---|
| Before: every entity read and compared | 0.763, 0.736, 0.747 ms |
| After: only the changed ones | 0.578, 0.577, 0.585 ms |

The traffic is identical, byte for byte. With every entity changing every
tick (`all move, no budget`), the tracking's extra work didn't show beyond
the noise of the busy machine (2.23 to 2.48 ms before, 2.31 to 2.32 ms
after). The tracking costs 8 bytes per replicated component of each
entity on the server, and nothing on clients.

## Checks for a person

The tests above cover every transport in one process, and a browser
smoke test (`web/smoke/replication.mjs`, see its
[README](../../web/smoke/README.md#replication)) runs a dedicated server
and a headless browser tab of the web build: the tab must join, hold its
own player and see the replicated orbs move. Two things still need a
person:

- **A real browser, played.** Run `cargo run --example net_arena -- server`,
  build the example for the web ([Web builds](web.md)) and open it: it
  joins `ws://<the page's host>:7778` (or the server its page names with
  `?server=ws://host:port`). Join a native client too. Both should see each
  other move smoothly, scores should match, and a wave from either should
  show on both.
- **Two machines.** Run `net_arena server` on one, and
  `net_arena join <its address>:7777` on the other (and a second client
  anywhere). Move, collect and wave. Then pull the network cable or turn
  off Wi-Fi for a couple of seconds: the other players freeze, your own
  keeps moving, and everything catches up within a second of reconnecting.

## From C and C++

C and C++ games declare replicated components field by field (an offset,
a type and a quantization for each), mark entities, read the role, net ids
and replicas, and set viewers. That is `ponko_ctx_replication`,
`ponko_ctx_replicate` and the calls above, or `ctx.replicated<T>()`,
`ctx.replication()` and `ctx.replicate()` in C++. The budget and the
interest rings are arguments of `ponko_ctx_replication`.

Inputs, prediction, events and smooth motion work the same way, by name,
after `ponko_ctx_replication` in setup and the same on every side:

| C | C++ | Rust |
|---|---|---|
| `ponko_ctx_replication_input` | `ctx.replication_input<I>()` | `Replication::input` |
| `ponko_ctx_replication_predicted` | `ctx.replication_predicted<S, I>()` | `Replication::predicted` |
| `ponko_ctx_replication_interpolated` | `ctx.replication_interpolated()` | `Replication::interpolated_with` |
| `ponko_ctx_replication_event` | `ctx.replication_event()` | `Replication::raw_event` |
| `ponko_ctx_replication_when_the_host_leaves`, `ponko_ctx_net_host_changed` | `ctx.replication_when_the_host_leaves()`, `ctx.net_host_changed()` | [`Replication::when_the_host_leaves`](#when-the-host-leaves), `HostChanged` |
| `ponko_ctx_replication_predicted_near` | `ctx.replication_predicted_near()` | [`Replication::predicted_near`](#things-a-player-pushes-and-throws) |
| `ponko_ctx_replication_position` | `ctx.replication_position<T>()` | `Replication::position` |
| `ponko_ctx_set_replication_input`, `ponko_ctx_replication_input_of` | `ctx.set_replication_input()`, `ctx.replication_input_of<I>()` | `set_input`, `input_of` |
| `ponko_ctx_replication_send` | `ctx.replication_send()` | `to_server_raw`, `to_client_raw`, `to_clients_raw` |
| `ponko_ctx_net_events` | `ctx.net_events()` | `ctx.events.read::<NetEvent<RawEvent>>()` |

```cpp
{{#include ../../examples/cpp/guide.cpp:replication_inputs}}
```

- The input is one plain struct of which the declared fields travel,
  every tick and redundantly, so a lost packet costs nothing.
- The prediction step gets the component's bytes and one input's bytes.
  It must give the same result for the same bytes on every machine, and
  must not call into the ctx: it runs on the server for each input and on
  the owning client to predict and to replay after a correction.
- An interpolated component's float fields move between the values
  received, `delay` in the past, angle fields (`PONKO_FIELD_ANGLE`) the
  short way round; at most 32 float fields. Its other fields are set when
  they arrive.
- Events are [raw events](#raw-events-bytes-you-encode): bytes of a
  kind, numbered from 0 in the order they were declared (Rust
  `RawEvent::kind`, `Replication::raw_event_kind`). `ponko_ctx_net_events` hands every event that arrived since the
  system last read them as one array, valid until the system returns.
  It works inside `ponko_query` callbacks (not `ponko_query_par`), so read
  it once per system: a second read gives only newer events.
- `ponko_ctx_replication_position` makes interest use 2 or 3 floats of a
  component instead of the entities' transforms; an entity without that
  component reaches every client.
