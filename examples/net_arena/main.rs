//! Orb Arena: the multiplayer reference game. Players collect drifting
//! orbs in a walled square; the server owns everything, clients send their
//! controls and predict their own player. It is built only on declared
//! replication ([`ponko::net::Replication`]): no packet code anywhere.
//!
//!   `net_arena`                     the menu: host, join, leave
//!   `net_arena host`                host and play at once (UDP 7777)
//!   `net_arena server [addr]`       a dedicated server: no window, logs only
//!   `net_arena code`                the same, joined with the code it prints: it asks the
//!                                   lobby server in `PONKO_LOBBY` (`--features lobby`)
//!   `net_arena join <addr>`         join one at once, such as `127.0.0.1:7777`
//!
//! Add `--bot` to let a bot play instead of the keyboard (it hosts unless it
//! is told to join). Browser clients can
//! join a server too: it also accepts WebSocket connections on port 7778
//! (`server [addr] --web <addr>` picks another), and the web build joins the
//! server its page names (`?server=ws://host:port`, or with a code
//! `?lobby=host:port&code=ABCDEF`; without it, the menu asks). The browser smoke test (`web/smoke/replication.mjs`)
//! runs a dedicated server on free ports and checks that a headless browser
//! tab joins it and sees replicated orbs move.
//!
//! Move with the arrow keys or WASD, dash with Shift, wave with Space.
//!
//! The menu is `menu.rs`. The rules live in `game.rs`, which `tests/net_arena.rs` also plays with
//! no window: a dedicated server and two bots over an in-memory network
//! that loses, delays and reorders packets (`cargo test --test net_arena`).

mod game;
mod menu;

use game::*;
#[cfg(not(target_arch = "wasm32"))]
use ponko::net::NetMessages;
use ponko::net::{HostOptions, NetEvent, Replica, Replicated};
use ponko::prelude::*;

#[cfg(not(target_arch = "wasm32"))]
const PORT: u16 = 7777;
#[cfg(not(target_arch = "wasm32"))]
const WEB_PORT: u16 = 7778;

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let bot = args.iter().any(|a| a == "--bot");
    let mut words: Vec<&str> = args.iter().map(String::as_str).filter(|a| *a != "--bot").collect();
    let default_web = format!("0.0.0.0:{WEB_PORT}");
    let web = match words.iter().position(|a| *a == "--web") {
        Some(i) if i + 1 < words.len() => {
            let addr = words[i + 1].to_string();
            words.drain(i..i + 2);
            addr
        }
        Some(_) => fail("--web needs an address, such as 127.0.0.1:7778"),
        None => default_web,
    };
    match words.as_slice() {
        [] if !bot => play(build("Orb Arena"), Start::Menu, bot),
        [] | ["host"] => play(build("Orb Arena"), Start::Host, bot),
        ["server"] => serve(&format!("0.0.0.0:{PORT}"), &web),
        ["server", addr] => serve(addr, &web),
        ["code"] => serve_with_code(),
        ["join", addr] => play(build("Orb Arena"), Start::Join(addr.to_string()), bot),
        _ => fail("usage: net_arena [host | server [addr] [--web <addr>] | code | join <addr>] [--bot]"),
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {
    // A page can't host for others by address: it joins the server it names
    // (`?server=ws://host:port`), the game with a code
    // (`?lobby=host:port&code=ABCDEF`), or the one typed into the menu. With
    // a lobby server and no code, it hosts and shows one.
    let search = web_sys::window()
        .expect("a page")
        .location()
        .search()
        .unwrap_or_default();
    let named = |what: &str| {
        let mut pairs = search.trim_start_matches('?').split('&');
        pairs.find_map(|pair| pair.strip_prefix(what)?.strip_prefix('='))
    };
    let start = named("server").or(named("code"));
    let start = match start {
        Some(to) => Start::Join(to.to_string()),
        None if named("lobby").is_some() => Start::Host,
        None => Start::Menu,
    };
    let mut game = build("Orb Arena").system(smoke::publish);
    if let Some(lobby) = named("lobby") {
        game = game.lobby(lobby);
    }
    play(game, start, false);
}

#[cfg(not(target_arch = "wasm32"))]
fn fail(message: &str) -> ! {
    eprintln!("net_arena: {message}");
    std::process::exit(2);
}

/// A UDP endpoint for up to 16 clients, browsers included (over WebSocket
/// on `web`).
#[cfg(not(target_arch = "wasm32"))]
fn host(addr: &str, web: &str) -> NetMessages {
    let net = NetMessages::host(addr, 16).unwrap_or_else(|e| fail(&format!("can't host on {addr}: {e}")));
    net.accept_web(web)
        .unwrap_or_else(|e| fail(&format!("can't accept browsers on {web}: {e}")))
}

// ANCHOR: dedicated
/// A dedicated server: the same game, no window, paced to wall time, with
/// JSON log lines and a clean stop on Ctrl-C.
#[cfg(not(target_arch = "wasm32"))]
fn serve(addr: &str, web: &str) {
    let net = host(addr, web);
    // Where it listens (port 0 picks a free one): the smoke test reads it.
    if let (Some(udp), Some(web)) = (net.local_addr(), net.web_addr()) {
        println!("serving on {udp}, browsers on ws://{web}");
    }
    let config = ponko::server::ServerConfig::new();
    build("Orb Arena server").messages(net).run_server(config);
}
// ANCHOR_END: dedicated

/// A dedicated server in a room of the lobby server, which prints its code.
#[cfg(not(target_arch = "wasm32"))]
fn serve_with_code() {
    let mut said = false;
    build("Orb Arena server")
        .setup(|ctx: &mut Ctx| {
            ctx.net.set_dedicated(true);
            if let Err(e) = ctx.net.host(HostOptions::new().players(8).code()) {
                fail(&e.to_string());
            }
        })
        .sim_system(move |ctx: &mut Ctx| {
            if let Some(code) = ctx.net.code().filter(|_| !said) {
                println!("join with {code}");
                said = true;
            }
        })
        .run_server(ponko::server::ServerConfig::new());
}

/// What a window starts with.
enum Start {
    Menu,
    Host,
    Join(String),
}

/// A window: the keyboard (or a bot) plays, the prefabs draw themselves.
fn play(game: Game, start: Start, bot: bool) {
    let game = if bot {
        game.sim_system(game::bot)
    } else {
        game.sim_system(keyboard)
    };
    game.system(menu::run)
        .system(overlay)
        .setup(move |ctx: &mut Ctx| {
            // The arena beside the menu.
            ctx.camera.look_at(vec2(-110.0, 0.0));
            menu::build(ctx);
            // The menu shows what went wrong, if anything does.
            match &start {
                Start::Menu => ctx.net.leave(),
                Start::Host => {
                    // A page can't be joined by address, only with a code.
                    let options = HostOptions::new().players(8);
                    let web = cfg!(target_arch = "wasm32");
                    let _ = ctx.net.host(if web { options.code() } else { options });
                }
                Start::Join(addr) => drop(ctx.net.join(addr, "")),
            }
        })
        .run();
}

// ANCHOR: controls
/// This tick's controls: replication sends them to the server and predicts
/// them here.
fn keyboard(ctx: &mut Ctx) {
    let key = |k: Key| if ctx.input.key_down(k) { 1.0_f32 } else { 0.0 };
    let stick = vec2(
        key(Key::Right).max(key(Key::D)) - key(Key::Left).max(key(Key::A)),
        // Down is positive: y grows downwards in 2D.
        key(Key::Down).max(key(Key::S)) - key(Key::Up).max(key(Key::W)),
    );
    let dash = ctx.input.key_down(Key::LeftShift) || ctx.input.key_down(Key::RightShift);
    ctx.net.replication.set_input(Controls { stick, dash });
    if ctx.input.key_pressed(Key::Space) {
        ctx.net.replication.to_server(&Wave);
    }
}
// ANCHOR_END: controls

/// Who waved last, and until when to show it.
#[derive(Default)]
struct Shout {
    by: Option<ponko::net::NetId>,
    until: f64,
}

/// The walls, the time left, and over each player their name and score.
fn overlay(ctx: &mut Ctx) {
    let now = ctx.time.elapsed();
    let mut shout = ctx.world.remove_resource::<Shout>().unwrap_or_default();
    for w in ctx.events.read::<NetEvent<Waved>>() {
        shout = Shout {
            by: Some(w.event.by),
            until: now + 2.0,
        };
    }
    let corners = [vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0)].map(|c| c * HALF);
    for (n, &from) in corners.iter().enumerate() {
        let wall = Color::rgb(0.3, 0.32, 0.4);
        ctx.gfx.draw_line(from, corners[(n + 1) % 4], 3.0, wall);
    }
    let round = ctx.world.resource::<Round>();
    let clock = match ctx.state::<Match>() {
        Match::Playing => format!("Round {}   {:.0}", round.number, round.seconds_left.ceil()),
        Match::Over => format!("Round {} is over", round.number),
    };
    let top = ctx.camera.world_to_screen(vec2(-50.0, -HALF)) + vec2(0.0, 8.0);
    ctx.gfx.draw_text(&clock, top, 18.0, Color::WHITE);
    let net = &ctx.net;
    ctx.world
        .query::<(Entity, &Player, &Score, Option<&Replica>, Option<&Replicated>)>()
        .for_each(|(e, p, score, replica, original)| {
            let id = replica
                .map(Replica::id)
                .or_else(|| original.and_then(Replicated::net_id));
            let owner = replica
                .and_then(Replica::owner)
                .or_else(|| original.and_then(Replicated::owner));
            let who = net.players().iter().find(|p| Some(p.id) == owner);
            let mut label = format!("{} {}", who.map_or("", |p| &p.name), score.0);
            if shout.by.is_some() && shout.by == id && now < shout.until {
                label += " hi!";
            }
            let color = if net.is_mine(e) { Color::YELLOW } else { Color::WHITE };
            // Text is placed in window pixels, the player in the world.
            let at = ctx.camera.world_to_screen(p.at) + vec2(-20.0, -34.0);
            ctx.gfx.draw_text(&label, at, 14.0, color);
        });
    ctx.world.insert_resource(shout);
}

/// What the web build shows the browser smoke test (`web/smoke/replication.mjs`):
/// `<html data-smoke>` with whether it joined, the replicas it holds, and
/// how far the replicated orbs moved since it first saw each.
#[cfg(target_arch = "wasm32")]
mod smoke {
    use std::collections::BTreeMap;

    use super::game::{Orb, Player};
    use ponko::net::Replica;
    use ponko::prelude::*;

    /// Where each orb (by net id) was when it was first seen.
    #[derive(Default)]
    struct FirstSeen(BTreeMap<u32, Vec2>);

    pub fn publish(ctx: &mut Ctx) {
        let mut first = ctx.world.remove_resource::<FirstSeen>().unwrap_or_default();
        let (mut orbs, mut moved, mut farthest) = (0usize, 0usize, 0.0f32);
        ctx.world.query::<(&Orb, &Replica)>().for_each(|(orb, replica)| {
            let from = *first.0.entry(replica.id().index()).or_insert(orb.at);
            let distance = from.distance(orb.at);
            orbs += 1;
            moved += usize::from(distance > 1.0);
            farthest = farthest.max(distance);
        });
        let mut replicas = 0usize;
        ctx.world.query::<&Replica>().for_each(|_| replicas += 1);
        let mut mine = false;
        ctx.world
            .query::<(&Player, &Replica)>()
            .for_each(|(_, r)| mine |= r.is_mine());
        ctx.world.insert_resource(first);
        let state = serde_json::json!({
            "fixture": "net_arena",
            "code": ctx.net.code(),
            "ticks": ctx.time.sim_tick(),
            "joined": ctx.net.replication.is_joined(),
            "error": ctx.net.replication.error(),
            "replicas": replicas,
            "orbs": orbs,
            "moved": moved,
            "farthest": farthest,
            "mine": mine,
        });
        if let Some(root) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.document_element())
        {
            let _ = root.set_attribute("data-smoke", &state.to_string());
        }
    }
}
