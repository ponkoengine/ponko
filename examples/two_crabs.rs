//! Two Crabs: a whole co-op game over the network, about as short as an
//! honest one gets. Two coins lie far apart, and can only be picked up at the
//! same moment, one crab at each. How many pairs in a minute?
//!
//!   cargo run --example two_crabs                    host, and wait for a friend
//!   cargo run --example two_crabs -- join <address>  join the friend's game
//!
//! Walk with the arrow keys or WASD. The host decides where the coins are and
//! what counts. Each player's own crab answers at once, and a friend who
//! leaves can come back.

use ponko::d2::Transform;
use ponko::net::{HostOptions, NetStatus, Replicate, Replicated, Replication, SpawnPlayer, on_server};
use ponko::prelude::*;

const CRAB: &str = "two_crabs/crab.json";
const COIN: &str = "two_crabs/coin.json";
/// Half the beach.
const BEACH: Vec2 = vec2(420.0, 260.0);

// ANCHOR: game
/// What a player holds down.
#[derive(Replicate, Clone, Copy, Default)]
pub struct Stick(#[replicate(min = -1.0, max = 1.0, step = 0.01)] pub Vec2);

/// How it goes, for both.
#[derive(Replicate, Clone, Copy, Default)]
pub struct Haul {
    pub pairs: u16,
    #[replicate(min = 0.0, max = 60.0, step = 0.1)]
    pub seconds_left: f32,
}

#[derive(Component)]
struct Coin;

/// One tick of a crab, on the host and, at once, on its player's machine.
fn walk(crab: &mut Transform, stick: &Stick) {
    crab.position = (crab.position + stick.0.clamp_length_max(1.0) * 5.0).clamp(-BEACH, BEACH);
}

/// The game. `tests/two_crabs.rs` plays it too.
pub fn game() -> Game {
    let shared = Replication::new()
        .prefab(CRAB)
        .prefab(COIN)
        .input::<Stick>()
        .interpolated::<Transform>() // the friend's crab, and the coins
        .predicted::<Transform, Stick>(walk) // my own crab
        .smooth_corrections::<Transform>(0.1, 80.0)
        .resource::<Haul>();
    Game::new("Two Crabs", 960, 640)
        .replication(shared)
        .sim_system(steer)
        .add(Phase::AfterPhysics, spawn_crabs.run_if(on_server))
        .add(Phase::AfterPhysics, pick_up.run_if(on_server))
        .system(show)
}

/// This tick's stick, for the host and for this machine's own crab.
fn steer(ctx: &mut Ctx) {
    let held = |keys: [Key; 2]| f32::from(u8::from(keys.iter().any(|&k| ctx.input.key_down(k))));
    let keys = vec2(
        held([Key::Right, Key::D]) - held([Key::Left, Key::A]),
        held([Key::Down, Key::S]) - held([Key::Up, Key::W]),
    );
    ctx.net.replication.set_input(Stick(keys));
}

/// A crab for everyone who plays.
fn spawn_crabs(ctx: &mut Ctx) {
    for new in ctx.events.read::<SpawnPlayer>() {
        let mark = Replicated::owned_by(new.player);
        ctx.later.run(move |ctx| {
            ctx.spawn_replicated(CRAB, Vec2::ZERO, mark).expect("the crab's prefab");
        });
    }
}

/// The rules: a pair whenever each coin has its crab, until the time is up.
/// The next pair then starts a new minute.
fn pick_up(ctx: &mut Ctx) {
    let crabs: Vec<Vec2> = (ctx.world.query::<(&Transform, &Replicated)>().iter())
        .filter(|(_, mark)| mark.owner().is_some())
        .map(|(at, _)| at.position)
        .collect();
    let coins: Vec<(Entity, Vec2)> = (ctx.world.query::<(Entity, &Transform, &Coin)>().iter())
        .map(|(e, at, _)| (e, at.position))
        .collect();
    let dt = ctx.time.fixed_dt();
    let haul = ctx.world.resource_mut::<Haul>();
    if crabs.len() > 1 {
        haul.seconds_left = (haul.seconds_left - dt).max(0.0); // it waits for the friend
    }
    if !(coins.iter()).all(|(_, coin)| crabs.iter().any(|crab| crab.distance(*coin) < 40.0)) {
        return;
    }
    if haul.seconds_left > 0.0 {
        haul.pairs += 1;
    } else {
        *haul = Haul {
            pairs: 0,
            seconds_left: 60.0,
        };
    }
    for (coin, _) in coins {
        ctx.despawn_prefab(coin);
    }
    let mut random = ctx.random().stream(0);
    for side in [-1.0, 1.0] {
        // One on each side, so one crab never does it alone.
        let spot = vec2(side * random.range(120.0, BEACH.x), random.range(-BEACH.y, BEACH.y));
        let coin = ctx
            .spawn_replicated(COIN, spot, Replicated::new())
            .expect("the coin's prefab");
        ctx.world.insert(coin, Coin);
    }
}

/// The clock and the pairs, or what the players wait for.
fn show(ctx: &mut Ctx) {
    let haul = ctx.world.resource::<Haul>();
    let line = match ctx.net.status() {
        NetStatus::Failed(why) => why,
        NetStatus::Connecting => "Joining...".into(),
        _ if ctx.net.players().len() < 2 => "Waiting for a friend".into(),
        _ if haul.seconds_left > 0.0 => format!("{} pairs   {:.0}", haul.pairs, haul.seconds_left.ceil()),
        _ => format!("{} pairs! Pick one up together to start", haul.pairs),
    };
    ctx.gfx.draw_text(&line, vec2(16.0, 12.0), 20.0, Color::WHITE);
}

// ANCHOR_END: game

fn main() {
    let join = std::env::args().skip_while(|a| a != "join").nth(1);
    game()
        .setup(move |ctx: &mut Ctx| {
            ctx.camera.look_at(Vec2::ZERO); // the middle of the beach
            // What goes wrong is shown by `show`.
            let _ = match &join {
                Some(address) => ctx.net.join(address, ""),
                None => ctx.net.host(HostOptions::new().players(2)),
            };
        })
        .run();
}
