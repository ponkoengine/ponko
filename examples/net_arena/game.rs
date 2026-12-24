//! Orb Arena's rules: everything but the window, so `tests/net_arena.rs`
//! plays it headless (a dedicated server and two bots in one test).
//!
//! Players run around a walled square collecting orbs. The server owns
//! the world: it spawns a player for every client that joins, moves the
//! orbs, decides who collected what and keeps the scores. Clients send
//! only their controls; their own player is predicted, everything else is
//! replicated. Events go both ways: the server announces every collection,
//! a client can wave and the server tells everyone.

use ponko::d2::Transform;
use ponko::net::{
    InterestConfig, InterestTier, NetEvent, NetId, PeerId, Replicate, Replicated, Replication, SpawnPlayer, on_server,
};
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

/// Ticks per second, on every side.
pub const HZ: u32 = 60;
/// Half the arena's width: it spans -HALF..HALF on both axes.
pub const HALF: f32 = 300.0;
/// Orbs on the field at any time.
pub const ORBS: usize = 24;
/// How close a player must come to collect an orb.
pub const REACH: f32 = 14.0;

// ANCHOR: declare
/// A player: where it is and how fast it goes. Predicted on its owner's
/// machine, so all of its movement is in [`run`].
#[derive(Component, Replicate, Clone, Copy, Default, PartialEq, Debug)]
pub struct Player {
    #[replicate(min = -300.0, max = 300.0, step = 0.01)]
    pub at: Vec2,
    #[replicate(min = -8.0, max = 8.0, step = 0.01)]
    pub vel: Vec2,
}

/// A player's score.
#[derive(Component, Replicate, Clone, Copy, Default, PartialEq, Debug)]
pub struct Score(#[replicate(bits = 16)] pub u16);

/// An orb, drifting: shown between updates on clients.
#[derive(Component, Replicate, Clone, Copy, Default, PartialEq, Debug)]
pub struct Orb {
    #[replicate(min = -300.0, max = 300.0, step = 0.05)]
    pub at: Vec2,
}

/// The round: what belongs to the game, not to a thing in it.
#[derive(Replicate, Clone, Copy, Debug)]
pub struct Round {
    #[replicate(bits = 8)]
    pub number: u8,
    #[replicate(min = 0.0, max = 120.0, step = 0.1)]
    pub seconds_left: f32,
}

impl Default for Round {
    fn default() -> Self {
        Self {
            number: 1,
            seconds_left: 60.0,
        }
    }
}

/// Where the game is, for everyone in it.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub enum Match {
    Playing,
    /// The scores stay up for a while.
    Over,
}

/// What a player presses each tick.
#[derive(Replicate, Clone, Copy, Default, PartialEq, Debug)]
pub struct Controls {
    #[replicate(min = -1.0, max = 1.0, step = 0.01)]
    pub stick: Vec2,
    pub dash: bool,
}

/// Server to clients: a player collected an orb.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Collected {
    pub by: NetId,
    pub score: u16,
}

/// Client to server: "hello!".
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Wave;

/// Server to clients: someone waved.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Waved {
    pub by: NetId,
}

/// One input's worth of movement: the server simulates it, the owner
/// predicts it, and they agree to the bit.
pub fn run(p: &mut Player, c: &Controls) {
    let top = if c.dash { 7.5 } else { 4.0 };
    p.vel += (c.stick.clamp_length_max(1.0) * top - p.vel) * 0.25;
    if c.stick == Vec2::ZERO && p.vel.length_squared() < 0.01 {
        p.vel = Vec2::ZERO; // come to rest instead of creeping
    }
    p.at += p.vel;
    for axis in 0..2 {
        if p.at[axis].abs() > HALF - 8.0 {
            p.at[axis] = p.at[axis].clamp(-(HALF - 8.0), HALF - 8.0);
            p.vel[axis] = 0.0;
        }
    }
}

/// What a player and an orb look like, the same for everyone.
pub const PLAYER: &str = "net_arena/player.json";
pub const ORB: &str = "net_arena/orb.json";

/// What replicates, the same on the server and every client.
pub fn replication() -> Replication {
    Replication::new()
        .prefab(PLAYER)
        .prefab(ORB)
        .input::<Controls>()
        .interpolated::<Player>() // the others
        .predicted::<Player, Controls>(run) // my own, at once
        .smooth_corrections::<Player>(0.15, 80.0)
        .component::<Score>()
        .interpolated::<Orb>()
        .resource::<Round>()
        .state::<Match>()
        .event::<Collected>()
        .event::<Wave>()
        .event::<Waved>()
        // 32 KB/s a client; near orbs every tick, far ones every 3rd.
        .budget(32_000)
        .interest(InterestConfig::default().with_tiers(vec![
            InterestTier {
                radius: 220.0,
                every: 1,
            },
            InterestTier {
                radius: 900.0,
                every: 3,
            },
        ]))
        .position(|world, e| {
            let at = world
                .get::<Player>(e)
                .map(|p| p.at)
                .or_else(|| world.get::<Orb>(e).map(|o| o.at));
            at.map(|at| at.extend(0.0))
        })
}
// ANCHOR_END: declare

/// The game, on either side: the rules marked `on_server` run on the host,
/// on a dedicated server and in a game played alone. A client's world holds
/// what the server sends it.
pub fn build(title: &str) -> Game {
    Game::new(title, 960, 640)
        .fixed_hz(HZ)
        .state(Match::Playing)
        .replication(replication())
        .add(Phase::AfterPhysics, rounds.run_if(on_server))
        .add(Phase::AfterPhysics, spawn_orbs.run_if(on_server))
        .add(Phase::AfterPhysics, spawn_players.run_if(on_server))
        .add(Phase::AfterPhysics, drift.run_if(on_server))
        .add(
            Phase::AfterPhysics,
            collect.run_if(on_server).run_if(in_state(Match::Playing)),
        )
        .add(Phase::AfterPhysics, push.run_if(on_server))
        .add(Phase::AfterPhysics, relay_waves.run_if(on_server))
        .system(place)
}

/// The orbs' place in their circle: orb `n`'s spot on the field, moving
/// slowly with the ticks.
fn orb_at(n: u32, tick: u64) -> Vec2 {
    let seed = n as f32 * 2.399_963; // the golden angle: spread evenly
    let r = 40.0 + (n.wrapping_mul(37) % 230) as f32;
    let a = seed + tick as f32 * 0.004 * if n.is_multiple_of(2) { 1.0 } else { -1.0 };
    vec2(a.cos(), a.sin()) * r.min(HALF - 20.0)
}

/// Each orb remembers which spot it follows.
#[derive(Component, Clone, Copy)]
pub struct Spot(pub u32);

/// The next spot for a new orb.
#[derive(Default)]
pub struct NextSpot(pub u32);

/// Server: orb `n`, for every player.
fn spawn_orb(ctx: &mut Ctx, n: u32, tick: u64) {
    let at = orb_at(n, tick);
    let orb = ctx
        .spawn_replicated(ORB, at, Replicated::new())
        .expect("the orb's prefab");
    ctx.world.insert(orb, Orb { at });
    ctx.world.insert(orb, Spot(n));
}

/// Everything stands where its replicated state says.
fn place(ctx: &mut Ctx) {
    ctx.world
        .query::<(&Player, &mut Transform)>()
        .for_each(|(p, t)| t.position = p.at);
    ctx.world
        .query::<(&Orb, &mut Transform)>()
        .for_each(|(o, t)| t.position = o.at);
}

/// The orbs, on a game's first tick (the last game took its own with it).
fn spawn_orbs(ctx: &mut Ctx) {
    if ctx.world.query::<&Orb>().iter().next().is_some() {
        return;
    }
    ctx.world.insert_resource(NextSpot(ORBS as u32));
    for n in 0..ORBS as u32 {
        spawn_orb(ctx, n, 0);
    }
}

// ANCHOR: server
/// A round lasts a minute, and the scores stay up for five seconds.
fn rounds(ctx: &mut Ctx) {
    let round = *ctx.world.resource::<Round>();
    match ctx.state::<Match>() {
        Match::Playing if round.seconds_left <= 0.0 => ctx.set_state(Match::Over),
        Match::Playing => ctx.world.resource_mut::<Round>().seconds_left -= ctx.time.fixed_dt(),
        Match::Over if ctx.seconds_in_state::<Match>() >= 5.0 => {
            ctx.world.insert_resource(Round {
                number: round.number.wrapping_add(1),
                ..Round::default()
            });
            ctx.world.query::<&mut Score>().for_each(|score| score.0 = 0);
            ctx.set_state(Match::Playing);
        }
        Match::Over => {}
    }
}

/// A player for everyone who plays, the host included. It goes by
/// itself when its player leaves.
fn spawn_players(ctx: &mut Ctx) {
    let new: Vec<PeerId> = ctx.events.read::<SpawnPlayer>().iter().map(|s| s.player).collect();
    for id in new {
        let corner = (id.to_bits() % 4) as f32 * std::f32::consts::FRAC_PI_2;
        let at = vec2(corner.cos(), corner.sin()) * (HALF - 40.0);
        // Players matter more than orbs when the budget is tight.
        let mark = Replicated::owned_by(id).with_priority(4.0);
        let player = ctx.spawn_replicated(PLAYER, at, mark).expect("the player's prefab");
        ctx.world.insert(player, Player { at, vel: Vec2::ZERO });
        ctx.world.insert(player, Score(0));
    }
}

/// Orbs drift around their circles.
fn drift(ctx: &mut Ctx) {
    let tick = ctx.time.sim_tick();
    ctx.world
        .query::<(&mut Orb, &Spot)>()
        .for_each(|(orb, spot)| orb.at = orb_at(spot.0, tick));
}

/// A player touching an orb collects it; a new one appears
/// elsewhere, and everyone hears about it.
fn collect(ctx: &mut Ctx) {
    let mut orbs = Vec::new();
    ctx.world
        .query::<(Entity, &Orb)>()
        .for_each(|(e, o)| orbs.push((e, o.at)));
    let mut taken = Vec::new();
    ctx.world
        .query::<(&Player, &mut Score, &Replicated)>()
        .for_each(|(p, score, r)| {
            for &(orb, at) in &orbs {
                if !taken.contains(&orb) && p.at.distance(at) < REACH {
                    taken.push(orb);
                    score.0 += 1;
                    if let Some(by) = r.net_id() {
                        ctx.net.replication.to_clients(&Collected { by, score: score.0 });
                    }
                }
            }
        });
    let tick = ctx.time.sim_tick();
    for orb in taken {
        ctx.despawn_prefab(orb);
        let n = {
            let next = ctx.world.resource_mut::<NextSpot>();
            next.0 += 1;
            next.0
        };
        spawn_orb(ctx, n, tick);
    }
}

/// Who dashes into someone pushes them away. The one pushed didn't
/// predict it: their machine is corrected, and shows it as a slide.
fn push(ctx: &mut Ctx) {
    let mut dashing = Vec::new();
    ctx.world.query::<(Entity, &Player)>().for_each(|(e, p)| {
        if p.vel.length() > 5.0 {
            dashing.push((e, p.at));
        }
    });
    ctx.world.query::<(Entity, &mut Player)>().for_each(|(e, p)| {
        for &(by, at) in &dashing {
            if by != e && p.at.distance(at) < 18.0 {
                p.vel = (p.at - at).normalize_or(Vec2::X) * 8.0;
            }
        }
    });
}
// ANCHOR_END: server

/// Tells everyone who waved (by their player's id: a client that
/// waves before its player is replicated isn't heard).
fn relay_waves(ctx: &mut Ctx) {
    let waves: Vec<PeerId> = ctx.events.read::<NetEvent<Wave>>().iter().map(|w| w.from).collect();
    for from in waves {
        let mut by = None;
        ctx.world.query::<(&Player, &Replicated)>().for_each(|(_, r)| {
            if r.owner() == Some(from) {
                by = r.net_id();
            }
        });
        if let Some(by) = by {
            ctx.net.replication.to_clients(&Waved { by });
        }
    }
}

// ANCHOR: bot
/// A player that plays by itself: heads for the nearest orb, dashing when
/// it is far. It steers this machine's player, on a client and on the host.
pub fn bot(ctx: &mut Ctx) {
    let mine = ctx
        .net
        .my_player()
        .and_then(|e| ctx.world.get::<Player>(e))
        .map(|p| p.at);
    let mut orbs = Vec::new();
    ctx.world.query::<&Orb>().for_each(|o| orbs.push(o.at));
    let controls = match mine {
        Some(at) => {
            let target = orbs
                .iter()
                .copied()
                .min_by(|a, b| a.distance(at).total_cmp(&b.distance(at)));
            match target {
                Some(t) => Controls {
                    stick: (t - at).normalize_or_zero(),
                    dash: t.distance(at) > 120.0,
                },
                None => Controls::default(),
            }
        }
        None => Controls::default(),
    };
    ctx.net.replication.set_input(controls);
}
// ANCHOR_END: bot
