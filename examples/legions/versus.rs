//! Two players over the network: the host commands red, whoever joins
//! commands blue. Shared with `tests/legions.rs`.
//!
//! Every machine plays the whole battle and only the orders travel
//! (`exchange` in `game.rs`), so 100,000 units cost what two cost. The host
//! starts at once, against blue's own attack; a player who joins gets the
//! running battle ([`BattleState`]), and the first one a new round. If that
//! player's connection breaks, blue attacks on its own until somebody joins.

// The tests and the web build include this module but need only part of it.
#![allow(dead_code)]

use crate::game::{self, Arrow, Battle, Controls, Corpse, Kind, Legions, Look, Order, Orders, Score, Stance, Team};
use crate::game::{Unit, View};
use ponko::net::{JoinState, LinkQuality, Lockstep, LockstepState, PlayerChange, StateSections};
use ponko::prelude::*;
use std::time::Duration;

/// Ticks an order takes to happen, 0.1 s: long enough for it to reach the
/// other player over most connections, so that nobody waits.
pub const INPUT_DELAY: u32 = 6;
/// How long a player may be silent. The battle waits for them that long, then
/// their army fights on alone and somebody can take it over.
pub const PATIENCE: Duration = Duration::from_secs(5);

// ANCHOR: session
/// The host's session on `addr`: it plays from the start, and one player can
/// join at any time.
///
/// # Errors
/// If the port is taken.
pub fn host(addr: &str) -> Result<Lockstep, Error> {
    Ok(Lockstep::host(addr, 2)?.start_with(1).resyncs(3))
}

/// What both players' sessions share: the battle is compared by the game's
/// own hash and sent by its own copy, so sprites, the camera and the HUD can
/// differ from machine to machine.
pub fn session(net: Lockstep) -> Lockstep {
    net.input_delay(INPUT_DELAY)
        .timeout(PATIENCE)
        .state_hash(|world: &World, sections: &mut StateSections| {
            sections.hash("battle", game::world_hash(world));
            sections.hash("match", u64::from(world.resource::<Battle>().begun));
        })
        .join_state(BattleState)
        .game_state_only()
}
// ANCHOR_END: session

/// The game in a window, against another player.
pub fn build(units: usize, seed: u64, net: Lockstep) -> Game {
    Game::from_project(ponko::project!("assets/legions/project.json"))
        .seed(seed)
        .lockstep(session(net))
        .plugin(Legions { units, art: true })
        .plugin(Controls)
        .plugin(View)
        .add(Phase::Draw, banner())
}

/// The rules and the session without a window or controls, for a bot.
pub fn headless(units: usize, seed: u64, net: Lockstep) -> Game {
    Game::new("legions", 1, 1)
        .seed(seed)
        .lockstep(session(net))
        .plugin(Legions { units, art: true })
}

// ---- the battle as bytes ------------------------------------------------------------------

/// The whole battle, for a player who joins it: every unit, arrow and fallen
/// unit with its id and in its order in memory, since both decide what
/// happens next. The map isn't in it (both make it from the seed), nor are
/// the flow fields (they follow from the goals).
pub struct BattleState;

impl JoinState for BattleState {
    fn capture(&mut self, world: &World, out: &mut Vec<u8>) {
        let mut words = Words::write(std::mem::take(out));
        words.battle(&mut Parts::of(world));
        *out = words.bytes;
        world.save_arrangement(out);
    }

    fn restore(&mut self, world: &mut World, bytes: &[u8]) -> Result<(), Error> {
        let mut words = Words::read(bytes);
        let mut parts = Parts::default();
        words.battle(&mut parts);
        if words.short {
            return Err("the battle's state is cut off".into());
        }
        let here = world.resource::<Battle>().army;
        if parts.army != here {
            let (theirs, ours) = (parts.army * 2, here * 2);
            return Err(format!(
                "the host plays with {theirs} units and this game with {ours}: join with --units {theirs}"
            )
            .into());
        }
        let at = words.at;
        parts.put(world);
        world
            .restore_arrangement(&bytes[at..])
            .map_err(|e| format!("the battle's state doesn't fit: {e}").into())
    }
}

/// The simulation's state, as plain lists.
#[derive(Default)]
struct Parts {
    army: usize,
    begun: bool,
    units: Vec<(u64, Vec2, Unit)>,
    arrows: Vec<(u64, Vec2, Arrow)>,
    fallen: Vec<(u64, Vec2, Corpse)>,
    score: Score,
    goal: [Vec2; 2],
    stance: [Stance; 2],
}

impl Parts {
    fn of(world: &World) -> Parts {
        let battle = world.resource::<Battle>();
        let mut parts = Parts {
            army: battle.army,
            begun: world.resource::<Battle>().begun,
            score: world.resource::<Score>().clone(),
            goal: battle.goal,
            stance: battle.stance,
            ..Parts::default()
        };
        world
            .query_ref::<(Entity, &d2::Transform, &Unit)>()
            .for_each(|(e, t, unit)| parts.units.push((e.to_bits(), t.position, unit.clone())));
        world
            .query_ref::<(Entity, &d2::Transform, &Arrow)>()
            .for_each(|(e, t, arrow)| parts.arrows.push((e.to_bits(), t.position, arrow.clone())));
        world
            .query_ref::<(Entity, &d2::Transform, &Corpse)>()
            .for_each(|(e, t, corpse)| parts.fallen.push((e.to_bits(), t.position, corpse.clone())));
        parts
    }

    /// In place of the battle in `world`.
    fn put(self, world: &mut World) {
        // The ids start over too, so that the host's fit.
        world.reset();
        let art = world.resource::<Look>().0;
        for (e, at, unit) in self.units {
            let (e, at) = (Entity::from_bits(e), game::unit_transform(at));
            match art {
                Some(art) => world.spawn_at(e, (at, game::unit_sprite(art, unit.team, unit.kind), unit)),
                None => world.spawn_at(e, (at, unit)),
            };
        }
        for (e, at, arrow) in self.arrows {
            let (e, at) = (Entity::from_bits(e), game::arrow_transform(at, arrow.from, arrow.to));
            match art {
                Some(art) => world.spawn_at(e, (at, arrow, game::arrow_sprite(art))),
                None => world.spawn_at(e, (at, arrow)),
            };
        }
        for (e, at, corpse) in self.fallen {
            let (e, at) = (Entity::from_bits(e), game::unit_transform(at));
            match art {
                Some(art) => world.spawn_at(e, (at, game::corpse_sprite(art, corpse.team), corpse)),
                None => world.spawn_at(e, (at, corpse)),
            };
        }
        world.insert_resource(self.score);
        let battle = world.resource_mut::<Battle>();
        battle.begun = self.begun;
        battle.stance = self.stance;
        for team in Team::BOTH {
            battle.set_goal(team, self.goal[team.index()]);
        }
    }
}

/// Numbers to bytes and back: the same calls write a battle and read it, so
/// the two can't come apart.
struct Words {
    bytes: Vec<u8>,
    at: usize,
    reading: bool,
    /// The bytes ended too early.
    short: bool,
}

impl Words {
    fn write(bytes: Vec<u8>) -> Words {
        Words {
            bytes,
            at: 0,
            reading: false,
            short: false,
        }
    }

    fn read(bytes: &[u8]) -> Words {
        Words {
            bytes: bytes.to_vec(),
            at: 0,
            reading: true,
            short: false,
        }
    }

    fn u32(&mut self, v: &mut u32) {
        if !self.reading {
            self.bytes.extend_from_slice(&v.to_le_bytes());
        } else if let Some(word) = self.bytes[self.at..].first_chunk::<4>() {
            *v = u32::from_le_bytes(*word);
            self.at += 4;
        } else {
            self.short = true;
        }
    }

    fn u64(&mut self, v: &mut u64) {
        let (mut low, mut high) = (*v as u32, (*v >> 32) as u32);
        self.u32(&mut low);
        self.u32(&mut high);
        *v = u64::from(high) << 32 | u64::from(low);
    }

    fn count(&mut self, v: &mut usize) {
        let mut n = *v as u64;
        self.u64(&mut n);
        *v = n as usize;
    }

    fn u16(&mut self, v: &mut u16) {
        let mut word = u32::from(*v);
        self.u32(&mut word);
        *v = word as u16;
    }

    fn flag(&mut self, v: &mut bool) {
        let mut word = u32::from(*v);
        self.u32(&mut word);
        *v = word != 0;
    }

    fn vec2(&mut self, v: &mut Vec2) {
        for v in [&mut v.x, &mut v.y] {
            self.f32(v);
        }
    }

    fn f32(&mut self, v: &mut f32) {
        let mut bits = v.to_bits();
        self.u32(&mut bits);
        *v = f32::from_bits(bits);
    }

    fn team(&mut self, v: &mut Team) {
        let mut blue = *v == Team::Blue;
        self.flag(&mut blue);
        *v = Team::BOTH[usize::from(blue)];
    }

    fn kind(&mut self, v: &mut Kind) {
        let mut archer = *v == Kind::Archer;
        self.flag(&mut archer);
        *v = if archer { Kind::Archer } else { Kind::Soldier };
    }

    fn list<T>(&mut self, list: &mut Vec<(u64, Vec2, T)>, blank: impl Fn() -> T, each: impl Fn(&mut Words, &mut T)) {
        let mut len = list.len();
        self.count(&mut len);
        if self.reading {
            // No longer than the bytes that are left, whatever they say.
            len = len.min(self.bytes.len() - self.at);
            list.clear();
        }
        for i in 0..len {
            if self.reading {
                list.push((0, Vec2::ZERO, blank()));
            }
            let (entity, at, thing) = &mut list[i];
            self.u64(entity);
            self.vec2(at);
            each(self, thing);
            if self.short {
                return;
            }
        }
    }

    fn battle(&mut self, parts: &mut Parts) {
        self.count(&mut parts.army);
        self.flag(&mut parts.begun);
        self.list(
            &mut parts.units,
            || game::new_unit(Team::Red, Kind::Soldier),
            Words::unit,
        );
        self.list(&mut parts.arrows, Arrow::default, Words::arrow);
        self.list(&mut parts.fallen, Corpse::default, Words::corpse);
        self.score(&mut parts.score);
        for team in 0..2 {
            self.vec2(&mut parts.goal[team]);
            let all = [Stance::Attack, Stance::Rally, Stance::Hold];
            let mut stance = parts.stance[team] as u32;
            self.u32(&mut stance);
            parts.stance[team] = all[stance as usize % all.len()];
        }
    }

    fn unit(&mut self, unit: &mut Unit) {
        self.team(&mut unit.team);
        self.kind(&mut unit.kind);
        self.f32(&mut unit.hp);
        self.vec2(&mut unit.vel);
        self.u16(&mut unit.cooldown);
        let mut swing = u16::from(unit.swing);
        self.u16(&mut swing);
        unit.swing = swing as u8;
        self.flag(&mut unit.engaged);
        self.vec2(&mut unit.push);
    }

    fn arrow(&mut self, arrow: &mut Arrow) {
        self.team(&mut arrow.team);
        self.vec2(&mut arrow.from);
        self.vec2(&mut arrow.to);
        self.u16(&mut arrow.tick);
        self.u16(&mut arrow.flight);
    }

    fn corpse(&mut self, corpse: &mut Corpse) {
        self.team(&mut corpse.team);
        self.kind(&mut corpse.kind);
        self.u16(&mut corpse.ttl);
    }

    fn score(&mut self, s: &mut Score) {
        for team in 0..2 {
            self.count(&mut s.alive[team]);
            self.u32(&mut s.fallen[team]);
            self.vec2(&mut s.center[team]);
            self.u32(&mut s.rounds_won[team]);
        }
        self.count(&mut s.arrows);
        self.u32(&mut s.arrow_hits);
        self.u32(&mut s.round);
        self.u64(&mut s.round_tick);
        let results = [None, Some(None), Some(Some(Team::Red)), Some(Some(Team::Blue))];
        let mut result = results.iter().position(|r| *r == s.outcome).unwrap_or(0) as u32;
        self.u32(&mut result);
        s.outcome = results[result as usize % results.len()];
        self.u16(&mut s.restart_in);
    }
}

// ---- a player that isn't one ------------------------------------------------------------------

/// Plays without a window or a person, to try a connection: a bot gives an
/// order every two seconds, and every ten seconds a line says how the battle
/// stands and how close to real time it ran (less means that somebody waited).
/// Both machines must print the same hash for the same tick. `link` is a worse
/// connection to play on purpose.
pub fn play_bot(units: usize, seed: u64, net: Lockstep, ticks: u64, link: Option<LinkQuality>) {
    let clock = ponko::perf::Instant::now();
    // The tick and the time that real time is counted from.
    let mut since = None;
    headless(units, seed, net)
        .add(Phase::SimLast, bot)
        .add(Phase::SimLast, move |ctx: &mut Ctx| {
            let net = &ctx.net.lockstep;
            let tick = ctx.time.sim_tick() + 1;
            for desync in net.desyncs() {
                println!("legions: {desync}");
            }
            for change in net.player_changes() {
                println!("legions: tick {tick}: {change:?}");
                if let (PlayerChange::Joined(_), Some(join)) = (change, net.join_stats()) {
                    println!("legions: the battle was sent in {} KB: {join:?}", join.bytes / 1000);
                }
            }
            if net.catching_up() {
                since = None;
                return;
            }
            let (from, at) = *since.get_or_insert((tick, clock.elapsed()));
            let due = (tick - from) as f32 * ctx.time.dt();
            let took = (clock.elapsed() - at).as_secs_f32();
            if tick.is_multiple_of(600) {
                let s = ctx.world.resource::<Score>();
                println!(
                    "legions: tick {tick}, hash {}, round {}, red {} blue {}, {} here, {} KB sent, {:.0}% speed",
                    game::hash_hex(game::world_hash(&ctx.world)),
                    s.round,
                    s.alive[0],
                    s.alive[1],
                    net.present_players(),
                    net.stats().bytes_sent / 1000,
                    100.0 * due / took.max(due),
                );
                since = None;
            }
            if tick >= ticks {
                ctx.quit();
            }
            std::thread::sleep(Duration::from_secs_f32((due - took).max(0.0)));
        })
        .run_headless_with(u64::MAX, |ctx| ctx.net.simulate_link(link));
}

/// March to the middle, hold, attack, in turn: each player at other times.
fn bot(ctx: &mut Ctx) {
    let me = ctx.net.lockstep.player();
    let turn = ctx.time.sim_tick() + 40 * me as u64;
    if !turn.is_multiple_of(120) {
        return;
    }
    let middle = ctx.world.resource::<Battle>().world_size() / 2.0;
    let order = match turn / 120 % 3 {
        0 => Order::Rally {
            x: middle.x,
            y: middle.y,
        },
        1 => Order::Hold,
        _ => Order::Attack,
    };
    ctx.world
        .resource_mut::<Orders>()
        .pending
        .push((game::team_of(me), order));
}

// ---- what the player sees of it --------------------------------------------------------------

/// Draw system: who is who, and how the connection is.
pub fn banner() -> impl FnMut(&mut Ctx) {
    // The last tick, and how long it has been the last one.
    let mut still = (0, 0.0);
    move |ctx: &mut Ctx| {
        let tick = ctx.time.sim_tick();
        still = if still.0 == tick {
            (tick, still.1 + ctx.time.frame_dt())
        } else {
            (tick, 0.0)
        };
        draw_banner(ctx, still.1 > 0.5);
    }
}

fn draw_banner(ctx: &mut Ctx, waiting: bool) {
    let net = &ctx.net.lockstep;
    let me = game::team_of(net.player());
    let (text, color) = if let Some(desync) = net.desync() {
        (format!("The two battles differ: {desync}"), Color::WHITE)
    } else {
        match net.state() {
            LockstepState::Connecting => (joining(net), Color::WHITE),
            LockstepState::Lost => (
                format!("The game is over: {}", net.error().unwrap_or("the connection is lost")),
                Color::WHITE,
            ),
            _ if waiting => (format!("Waiting for {:?}...", me.enemy()), Color::WHITE),
            _ if net.present_players() < 2 => (
                format!(
                    "You command {me:?}. {:?} attacks on its own until somebody joins",
                    me.enemy()
                ),
                me.color(),
            ),
            _ => (format!("You command {me:?}"), me.color()),
        }
    };
    let size = ctx.gfx.measure_text(&text, 20.0);
    let at = vec2((ctx.window_size().x - size.x) / 2.0, 16.0);
    ctx.gfx.draw_text(&text, at, 20.0, color);
}

fn joining(net: &Lockstep) -> String {
    match net.join_progress() {
        Some(p) if p.total > 0 => format!("Joining the battle: {}%", p.received * 100 / p.total),
        _ => "Looking for the other player...".into(),
    }
}
