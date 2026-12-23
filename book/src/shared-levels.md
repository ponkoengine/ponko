# Levels in multiplayer

> **Maturity: [tested](maturity.md).** Game: none. Tests:
> `tests/net_levels.rs`, over UDP on one machine. Platforms: Linux, macOS and
> Windows, headless (the workspace tests in the list of checks). Graphics: not
> involved. Missing: a reference game and a run over a real network.

A level made in the [editor](editor.md) has two sorts of things. The ground
and the scenery never change, so every player's machine can take them from its
own copy of the file. Doors, chests and enemies are the server's: it decides,
and everybody sees the same.

Say which is which in the level, and take everybody there with one call.

## Mark what is shared

In the editor's inspector, add **Shared** to the door. In the file that is:

```json
{ "entity": 12, "components": {
    "Transform2D": { "position": [320.0, 64.0] },
    "Sprite": { "texture": "door.png" },
    "Door": { "open": false },
    "Shared": {} } }
```

A shared thing is replicated like any other: which of its components travel is
what the [Replication](replication.md#declare-what-replicates) declares. No
code finds the door or marks it, and nothing appears twice: the door from a
client's own file **becomes** the copy of the server's. Nothing is sent for it
until something about it changes.

What isn't marked is each machine's own and costs nothing on the line. A
shared thing doesn't leave a client that is far from it, as other replicated
things do: beyond the [interest](replication.md#interest-and-the-budget) its
changes arrive about once a second.

## Go there together

```rust
use ponko::net::{Replicate, Replication, SpawnPlayer};
# use ponko::net::Replicated;

#[derive(Component, Replicate, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
struct Door {
    open: bool,
}

fn replication() -> Replication {
    Replication::new()
        .interpolated::<d2::Transform>()
        .component::<Door>()
        .prefab("prefabs/player.json")
}

// The host, from its menu or at the end of a level. Everybody goes there.
fn next_level(ctx: &mut Ctx, path: &str) {
    if ctx.net.is_server() {
        ctx.load_shared_level(path).expect("the level");
    }
}

// Each player needs a character in each level.
fn spawn_players(ctx: &mut Ctx) {
    let new: Vec<_> = ctx.events.read::<SpawnPlayer>().to_vec();
    for new in new {
        let mark = Replicated::owned_by(new.player);
        ctx.spawn_replicated("prefabs/player.json", Vec2::ZERO, mark).expect("the prefab");
    }
}
# let _ = (replication, next_level, spawn_players);
```

- **Who joins later** starts in the right level, with the doors as they are
  now. What the server removed from it is gone for them too.
- **When it begins.** The level begins once everybody has loaded it, or after
  10 seconds without the last ones, who come in when they are ready.
  `Replication::level_start` sets another time, or `LevelStart::AtOnce`. Every
  machine gets the event `LevelStarted` then, and the server a `SpawnPlayer`
  for each player who is there.
- **The rules run on the server while others load.** If your enemies shouldn't,
  return early while `ctx.net.level_loading()` is `Some`.
- **Hand things over.** Who takes the wheel of the level's car gets it with
  `set_owner(Some(player))`, so it answers them at once. When they leave the
  game it is the [server's again](replication.md#when-a-player-leaves).
- **What a player keeps** from one level to the next (coins, a hat) belongs in
  a resource on the server, by player id: the load takes everything in the
  world away, characters included.
- **In a game played alone** the same call is an ordinary load.

## A loading screen

```rust
fn loading_screen(ctx: &mut Ctx) {
    let Some(ready) = ctx.net.level_loading() else { return };
    ctx.gfx.draw_text(&format!("{:.0}%", ready * 100.0), Vec2::ZERO, 32.0, Color::WHITE);
    for (row, p) in ctx.net.players().iter().filter(|p| p.loading).enumerate() {
        let at = vec2(0.0, 40.0 + row as f32 * 20.0);
        ctx.gfx.draw_text(&format!("waiting for {}", p.name), at, 16.0, Color::WHITE);
    }
}
# let _ = loading_screen;
```

One frame with it is drawn before the file is read, so the screen is up while
a big level loads.

## The same file on every machine

A client compares its copy of the level with the host's. If it is missing, or
not the same, the player leaves the game, and
`ctx.net.status()` says which level it was: that one has another version of
the game.

The call takes a path under `assets/`. A level made at run time, or one a
player built, has to reach the others as [replicated things](replication.md).

From C it is `ponko_ctx_load_shared_level`, in C++ `ctx.load_shared_level(path)`.
