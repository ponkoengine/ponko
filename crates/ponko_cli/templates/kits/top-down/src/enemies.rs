//! The enemies. Each kind is a component and one system that moves it, and a
//! prefab in `assets/prefabs` with an `Enemy` in it. To make another, copy
//! the slime: the component, its system, the line in `build` and the prefab.

use ponko::prelude::*;
use serde::{Deserialize, Serialize};

use crate::effects::{self, Sounds};
use crate::{Screen, boss, player, shots};

/// What all enemies have. Who touches one is hurt.
#[derive(Component, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Enemy {
    #[field(range = 1..=200)]
    pub health: u32,
    /// What it drops when it is beaten.
    pub gems: u32,
    /// How far a hit pushes it.
    pub pushed: f32,
}

impl Default for Enemy {
    fn default() -> Self {
        Self {
            health: 3,
            gems: 1,
            pushed: 60.0,
        }
    }
}

/// Hops at the player, and rests after each hop.
#[derive(Component, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Slime {
    #[field(unit = "px/s", range = 0.0..=300.0)]
    pub speed: f32,
    #[field(unit = "s", range = 0.1..=5.0)]
    pub rest: f32,
    /// Seconds to the next hop, or of the hop when it is below zero.
    clock: f32,
}

impl Default for Slime {
    fn default() -> Self {
        Self {
            speed: 95.0,
            rest: 0.7,
            clock: 0.5,
        }
    }
}

/// Flies at the player in curves.
#[derive(Component, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Wasp {
    #[field(unit = "px/s", range = 0.0..=300.0)]
    pub speed: f32,
    clock: f32,
}

impl Default for Wasp {
    fn default() -> Self {
        Self { speed: 66.0, clock: 0.0 }
    }
}

/// Stands still and spits at the player.
#[derive(Component, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Mushroom {
    #[field(unit = "s", range = 0.2..=10.0)]
    pub every: f32,
    #[field(unit = "px/s", range = 0.0..=300.0)]
    pub spore_speed: f32,
    clock: f32,
}

impl Default for Mushroom {
    fn default() -> Self {
        Self {
            every: 2.0,
            spore_speed: 85.0,
            clock: 1.0,
        }
    }
}

pub struct Enemies;

impl Plugin for Enemies {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::BeforePhysics, slimes.run_if(in_state(Screen::Playing)))
            .add(Phase::BeforePhysics, wasps.run_if(in_state(Screen::Playing)))
            .add(Phase::BeforePhysics, mushrooms.run_if(in_state(Screen::Playing)))
    }
}

fn slimes(ctx: &mut Ctx) {
    let Some((_, target)) = player::find(ctx) else { return };
    let dt = ctx.time.dt();
    let mut hopped = Vec::new();
    for (e, t, velocity, slime) in ctx
        .world
        .query::<(Entity, &d2::Transform, &mut d2::Velocity, &mut Slime)>()
        .iter()
    {
        slime.clock -= dt;
        if slime.clock <= 0.0 && slime.clock + dt > 0.0 {
            velocity.linear = (target - t.position).normalize_or_zero() * slime.speed;
            hopped.push(e);
        } else if slime.clock < -0.4 {
            slime.clock = slime.rest;
        } else if slime.clock > 0.0 {
            velocity.linear = velocity.linear.move_towards(Vec2::ZERO, 500.0 * dt);
        }
    }
    for e in hopped {
        effects::squash(ctx, e, vec2(0.7, 1.4));
    }
}

fn wasps(ctx: &mut Ctx) {
    let Some((_, target)) = player::find(ctx) else { return };
    let dt = ctx.time.dt();
    for (t, velocity, wasp) in ctx.world.query::<(&d2::Transform, &mut d2::Velocity, &mut Wasp)>().iter() {
        wasp.clock += dt;
        let way = (target - t.position).normalize_or_zero();
        let curve = way.perp() * (wasp.clock * 4.0).sin() * 0.8;
        let wish = (way + curve).normalize_or_zero() * wasp.speed;
        velocity.linear = velocity.linear.move_towards(wish, 260.0 * dt);
    }
}

fn mushrooms(ctx: &mut Ctx) {
    let Some((_, target)) = player::find(ctx) else { return };
    let dt = ctx.time.dt();
    let mut spits = Vec::new();
    for (e, t, velocity, mushroom) in ctx
        .world
        .query::<(Entity, &d2::Transform, &mut d2::Velocity, &mut Mushroom)>()
        .iter()
    {
        velocity.linear = velocity.linear.move_towards(Vec2::ZERO, 400.0 * dt);
        mushroom.clock -= dt;
        if mushroom.clock <= 0.0 {
            mushroom.clock = mushroom.every;
            let way = (target - t.position).normalize_or_zero();
            spits.push((e, t.position + way * 8.0, way * mushroom.spore_speed));
        }
    }
    for (e, at, speed) in spits {
        effects::squash(ctx, e, vec2(1.3, 0.7));
        shots::shoot(ctx, "prefabs/spore.json", at, speed, 1);
        let sound = ctx.world.resource::<Sounds>().spit;
        ctx.audio.play(sound);
    }
}

/// A spark hit it: a number, a push, and the end when nothing is left.
pub fn hit(ctx: &mut Ctx, e: Entity, damage: u32, way: Vec2) {
    let mut enemies = ctx.world.query::<(&mut Enemy, &mut d2::Velocity, &d2::Transform)>();
    let Some((enemy, velocity, t)) = enemies.get(e) else {
        return;
    };
    enemy.health = enemy.health.saturating_sub(damage);
    velocity.linear += way.normalize_or_zero() * enemy.pushed;
    let (enemy, at) = (enemy.clone(), t.position);
    effects::number(ctx, e, damage);
    effects::flash(ctx, e);
    let sounds = *ctx.world.resource::<Sounds>();
    if enemy.health > 0 {
        ctx.audio.play_ex(sounds.hit, SoundParams::default().with_volume(0.5));
        return;
    }
    effects::sparkle(ctx, at, Color::hex(0xb5e68a), 18);
    ctx.shake_camera(0.25);
    ctx.audio.play(sounds.stomp);
    crate::things::drop_from(ctx, e, at, enemy.gems);
    if ctx.world.has::<boss::BigSlime>(e) {
        boss::beaten(ctx, at);
    }
    ctx.world.despawn(e);
}
