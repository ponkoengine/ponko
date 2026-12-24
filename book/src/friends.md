# A small game with friends

> **Maturity: [tested](maturity.md).** Game: none. Tests:
> `tests/net_replication.rs`, `tests/net_near.rs`, `crates/ponko_lobby/tests/next_host.rs`,
> `tests/net_nearby.rs`, `tests/net_pause.rs`, on loopback and a local network
> of one machine. Platforms: Linux, macOS and Windows, headless (the workspace
> tests in the list of checks). Graphics: not involved. Missing: a reference
> game and a run over a real network.

A few friends, one of them hosts, the others join. This chapter is the whole
way for such a game. Nearly all of it is the game itself: you say what everybody
sees and what a player presses, and the engine does the network.

## The whole game

Crabs that walk about, for two to four players. It runs as it is:

```rust,no_run
use ponko::net::{HostLeft, HostOptions, NetStatus, Replicate, Replicated, Replication, SpawnPlayer};
use ponko::prelude::*;

/// What everybody sees of a crab.
#[derive(Component, Replicate, Clone, Copy, Default, PartialEq)]
struct Crab {
    at: Vec2,
}

/// What a player holds down.
#[derive(Replicate, Clone, Copy, Default)]
struct Pad {
    walk: Vec2,
}

/// One tick of a crab. The server runs it, and so does its player's machine.
fn walk(crab: &mut Crab, pad: &Pad) {
    crab.at += pad.walk.clamp_length_max(1.0) * 3.0;
}

fn controls(ctx: &mut Ctx) {
    let key = |k| f32::from(ctx.input.key_down(k));
    let walk = vec2(key(Key::Right) - key(Key::Left), key(Key::Down) - key(Key::Up));
    ctx.net.replication.set_input(Pad { walk });
}

/// A crab for everyone who comes. This event is the server's.
fn new_players(ctx: &mut Ctx) {
    for new in ctx.events.read::<SpawnPlayer>() {
        ctx.commands.spawn((Crab::default(), Replicated::owned_by(new.player).stays()));
    }
}

fn draw(ctx: &mut Ctx) {
    let crabs: Vec<(Entity, Vec2)> = ctx.world.query::<(Entity, &Crab)>().iter().map(|(e, c)| (e, c.at)).collect();
    for (e, at) in crabs {
        let color = if ctx.net.is_mine(e) { Color::YELLOW } else { Color::WHITE };
        ctx.gfx.draw_circle(at, 12.0, color);
    }
}

/// H hosts, J joins the first game in the room.
fn menu(ctx: &mut Ctx) {
    let searching = !matches!(ctx.net.status(), NetStatus::Online { .. } | NetStatus::Connecting);
    let _ = ctx.net.look_for_games(searching);
    if searching && ctx.input.key_pressed(Key::H) {
        let _ = ctx.net.host(HostOptions::new().name("Mara").players(4));
    }
    let game = ctx.net.games_nearby().iter().find(|g| g.can_join()).cloned();
    if searching
        && ctx.input.key_pressed(Key::J)
        && let Some(game) = &game
    {
        let _ = ctx.net.join(&game.address, "Jo");
    }
    if ctx.input.key_pressed(Key::Escape) {
        ctx.net.leave();
    }
    let line = match (ctx.net.status(), game) {
        (NetStatus::Offline, Some(game)) => format!("H: host    J: join {}", game.name),
        (NetStatus::Offline, None) => "H: host".to_string(),
        (NetStatus::Connecting, _) => "Connecting...".to_string(),
        (NetStatus::Failed(why), _) => why, // a sentence for the player
        _ => String::new(),
    };
    ctx.gfx.draw_text(&line, vec2(-380.0, -280.0), 16.0, Color::WHITE);
}

fn main() {
    Game::new("Crabs", 800, 600)
        .replication(
            Replication::new()
                .input::<Pad>()
                .interpolated::<Crab>()
                .predicted::<Crab, Pad>(walk)
                .when_the_host_leaves(HostLeft::NextPlayerHosts),
        )
        .setup(|ctx: &mut Ctx| ctx.net.leave()) // begins in the menu
        .sim_system(new_players)
        .sim_system(controls)
        .system(menu)
        .system(draw)
        .run();
}
```

Start it twice on one computer, press H in one window and J in the other.

- **One machine decides.** The host's game is the server. Rules that change the
  world run there: `.add(Phase::AfterPhysics, score.run_if(on_server))`. That
  is also true in a game played alone, so there is one game to write.
- **Your own crab answers at once**, whatever the ping, since your machine runs
  `walk` too ([prediction](replication.md#your-own-player-at-once-prediction)).
  The others are shown smoothly, a tenth of a second late.
- **Drawing only looks.** What a frame system changes in the world isn't sent, and
  the next update takes it back.

## What comes next, a line each

| You want | You write |
|---|---|
| walls, slopes, moving platforms | [`predicted_in_level`](replication.md#walls-slopes-and-moving-platforms) in place of `predicted`, with a `Mover2D` or `Mover3D` in the crab |
| crates to push, balls to throw | [`.predicted_near::<Crate>(40.0)`](replication.md#things-a-player-pushes-and-throws), and they move at once too |
| monsters, coins, doors from files | [`.prefab("prefabs/coin.json")`](replication.md#spawn-prefabs-for-everyone) and `ctx.spawn_replicated` |
| a clock, a score, a round that ends | [`.resource::<Round>()`, `.state::<Screen>()`](replication.md#the-round-the-clock-the-score) |
| a hit, a sound, a chat line | [`.event::<Hit>()`](replication.md#events-things-that-happen-once) |
| the next level, together | [`ctx.load_shared_level("levels/2.json")`](shared-levels.md) |
| friends who live elsewhere | [`HostOptions::new().code()`](replication.md#a-code-instead-of-an-address): they type six letters. It needs a [lobby server](lobby.md), a small program that you run somewhere |
| friends in a browser | the same code, or [`web_port`](lobby.md#run-the-server) |

## When things go wrong

| What happens | What the players see |
|---|---|
| Somebody's game crashes, or their connection drops | Their crab waits, because it [`.stays()`](replication.md#when-a-player-leaves). When they join again, also after a restart, it is theirs |
| The host goes home, or their battery is empty | Another player's machine [is the server from there on](replication.md#when-the-host-leaves), in the same level with the same crabs |
| Somebody pauses, or closes the laptop for a moment | [Nobody loses their place](replication.md#when-somebody-pauses) |
| A new player comes in the middle | They get the level, the round and everything in it |
| Packets are lost or late | Nothing to do. [Play it on a bad connection](replication.md#play-it-on-a-bad-connection) with `PONKO_NET_LINK=mobile` before your friends do |
| Everybody wants to go on tomorrow | `ctx.save_world("evening")`: [each gets their own crab back](shared-levels.md#go-on-from-a-save) |
| Somebody has an older version | They can't join, and are told why |

What the server alone knows is gone with it. Keep what must outlive the host (a
score, who has which color) in a component on the player's crab or in a declared
resource, and make the rest anew on
[`HostChanged`](replication.md#when-the-host-leaves).

## Another kind of game

A strategy game with thousands of units takes [lockstep](lockstep.md) instead.
[Multiplayer: pick a model](multiplayer.md) helps to choose, and
[Replication](replication.md) has every detail of the way above.
