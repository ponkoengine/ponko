//! The toad at the end: it hops at the player, spits, then rests, and that
//! is the time to jump on it. Without a boss in your game, delete this file
//! and what the compiler then asks about.

use ponko::attach::Attached;
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

use crate::effects::{self, Sounds};
use crate::{Player, Screen, level};

#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
enum Mood {
    #[default]
    Asleep,
    Ready,
    Hopping,
    Spitting,
    Tired,
}

#[derive(Component, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Toad {
    #[field(range = 1..=20)]
    pub health: u32,
    /// How near the player must come to wake it.
    #[field(handle = "radius", unit = "px", range = 0.0..=400.0)]
    pub wakes: f32,
    mood: Mood,
    /// Seconds until the mood changes.
    left: f32,
    hops: u32,
    /// How much health it began with, for the bar.
    full: u32,
}

impl Default for Toad {
    fn default() -> Self {
        Self {
            health: 4,
            wakes: 130.0,
            mood: Mood::Asleep,
            left: 0.0,
            hops: 0,
            full: 0,
        }
    }
}

/// What it spits. Its prefab hurts, too.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
pub struct Seed {}

pub struct Bosses;

impl Plugin for Bosses {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::BeforePhysics, think.run_if(in_state(Screen::Playing)))
            .add(Phase::BeforePhysics, seeds.run_if(in_state(Screen::Playing)))
            .sim_system(pose)
            .system(show_health)
    }
}

fn think(ctx: &mut Ctx) {
    let player = ctx.world.query::<&d2::Transform>().filter::<With<Player>>().single();
    let Ok(player) = player.map(|t| t.position) else { return };
    if ctx.wipe_covers() {
        return;
    }
    let dt = ctx.time.dt();
    let mut landed = Vec::new();
    let mut hopped = Vec::new();
    let mut spits = Vec::new();
    let mut toads = ctx.world.query::<(Entity, &d2::Transform, &mut d2::Character, &mut Toad)>();
    for (e, t, body, toad) in toads.iter() {
        let at = t.position;
        let way = player.x - at.x;
        toad.full = toad.full.max(toad.health);
        toad.left -= dt;
        let over = toad.left <= 0.0;
        let (mood, seconds) = match toad.mood {
            Mood::Asleep if way.abs() < toad.wakes => (Mood::Ready, 0.9),
            Mood::Ready if over => {
                body.velocity = vec2((way * 1.1).clamp(-95.0, 95.0), -330.0);
                toad.hops += 1;
                hopped.push(e);
                (Mood::Hopping, 0.2)
            }
            // It is too heavy for planks and falls through them.
            Mood::Hopping if over && body.grounded && !ctx.physics.drop_through(e) => {
                body.velocity.x = 0.0;
                landed.push((e, at));
                if toad.hops >= 3 { (Mood::Spitting, 0.7) } else { (Mood::Ready, 0.5) }
            }
            Mood::Spitting if over => {
                toad.hops = 0;
                spits.push((at, way.signum()));
                (Mood::Tired, 1.8)
            }
            Mood::Tired if over => (Mood::Ready, 0.6),
            same => (same, toad.left),
        };
        (toad.mood, toad.left) = (mood, seconds);
    }
    for e in hopped {
        effects::squash(ctx, e, vec2(0.8, 1.2));
    }
    for (e, at) in landed {
        effects::squash(ctx, e, vec2(1.25, 0.75));
        effects::dust(ctx, at + vec2(0.0, 20.0), 14);
        ctx.shake_camera(0.4);
        let sound = ctx.world.resource::<Sounds>().stomp;
        ctx.audio.play(sound);
    }
    for (at, way) in spits {
        for i in 0..3 {
            let speed = vec2(way * (45.0 + 40.0 * i as f32), -150.0);
            spit(ctx, at + vec2(way * 18.0, -8.0), speed);
        }
    }
}

fn spit(ctx: &mut Ctx, at: Vec2, speed: Vec2) {
    match ctx.spawn_prefab("prefabs/seed.json", at) {
        Ok(seed) => {
            ctx.world.insert(seed, d2::Velocity::linear(speed));
            ctx.world.insert(seed, Lifetime::seconds(4.0));
            let sound = ctx.world.resource::<Sounds>().spit;
            ctx.audio.play(sound);
        }
        Err(e) => ponko::error!("{e}"),
    }
}

/// Seeds fall, and burst on the ground.
fn seeds(ctx: &mut Ctx) {
    let dt = ctx.time.dt();
    let ground = d2::QueryFilter::default().layers(["default"]);
    let mut burst = Vec::new();
    let mut seeds = ctx.world.query::<(Entity, &d2::Transform, &mut d2::Velocity, &Seed)>();
    for (e, t, velocity, _) in seeds.iter() {
        velocity.linear.y += 260.0 * dt;
        if ctx.physics.cast_ray(t.position, velocity.linear, 4.0, ground).is_some() {
            burst.push((e, t.position));
        }
    }
    for (e, at) in burst {
        ctx.world.despawn(e);
        effects::sparkle(ctx, at, Color::hex(0xb5d667), 5);
    }
}

/// Somebody jumped on it, from `from`: it leaps away, so nobody can stay up
/// there.
pub fn hit(ctx: &mut Ctx, e: Entity, from: Vec2) {
    let mut toads = ctx.world.query::<(&mut Toad, &mut d2::Character, &d2::Transform)>();
    let Some((toad, body, t)) = toads.get(e) else { return };
    let at = t.position;
    toad.health = toad.health.saturating_sub(1);
    (toad.mood, toad.left, toad.hops) = (Mood::Hopping, 0.2, 0);
    body.velocity = vec2(if from.x < at.x { 170.0 } else { -170.0 }, -200.0);
    let beaten = toad.health == 0;
    effects::squash(ctx, e, vec2(1.4, 0.6));
    effects::blink(ctx, e, 0.5);
    effects::sparkle(ctx, at + vec2(0.0, -14.0), Color::hex(0x9ad06a), 20);
    ctx.shake_camera(0.5);
    let sounds = *ctx.world.resource::<Sounds>();
    ctx.audio.play(sounds.stomp);
    if beaten {
        for i in 0..5 {
            effects::sparkle(ctx, at + vec2(i as f32 * 9.0 - 18.0, -6.0), Color::hex(0xffd35a), 18);
        }
        ctx.world.despawn(e);
        ctx.audio.play(sounds.win);
        level::win(ctx);
    }
}

fn pose(ctx: &mut Ctx) {
    let player = ctx.world.query::<&d2::Transform>().filter::<With<Player>>().single();
    let player = player.map_or(0.0, |t| t.position.x);
    let mut poses = Vec::new();
    for (e, t, toad) in ctx.world.query::<(Entity, &d2::Transform, &Toad)>().iter() {
        let clip = match toad.mood {
            Mood::Ready => "squash",
            Mood::Spitting => "spit",
            Mood::Asleep | Mood::Tired => "tired",
            Mood::Hopping => "sit",
        };
        poses.push((e, player > t.position.x, clip));
    }
    let mut pictures = ctx.world.query::<(&Attached, &mut d2::Sprite, &mut SpriteAnimator)>();
    for (hangs, sprite, animator) in pictures.iter() {
        if let Some((_, right, clip)) = poses.iter().find(|(e, ..)| *e == hangs.to) {
            sprite.flip_x = *right;
            animator.play(clip);
        }
    }
}

/// The bar at the bottom of the HUD, once it is awake.
fn show_health(ctx: &mut Ctx) {
    let Some(hud) = ctx.ui.file_screen("ui/hud.json") else { return };
    let mut toads = ctx.world.query::<&Toad>();
    let awake = toads.iter().find(|t| t.mood != Mood::Asleep);
    let left = awake.map(|toad| toad.health as f32 / toad.full.max(1) as f32);
    ctx.ui.set(hud, "boss", left.is_some());
    ctx.ui.set(hud, "boss_health", left.unwrap_or(0.0));
}
