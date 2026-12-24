//! The big slime at the end: it jumps at the player and a ring of spores
//! flies out where it lands. Without a boss in your game, delete this file
//! and what the compiler then asks about.

use ponko::prelude::*;
use serde::{Deserialize, Serialize};

use crate::effects::{self, Sounds};
use crate::{Enemy, Screen, player, shots, waves};

const JUMP: f32 = 0.7;

#[derive(Component, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BigSlime {
    #[field(unit = "s", range = 0.2..=5.0)]
    pub rest: f32,
    /// How many spores fly out when it lands.
    #[field(range = 0..=40)]
    pub spores: u32,
    /// How much health it started with, for the bar.
    pub full: u32,
    /// Seconds to the next jump, or of the jump when it is below zero.
    clock: f32,
    landed: u32,
}

impl Default for BigSlime {
    fn default() -> Self {
        Self {
            rest: 1.3,
            spores: 10,
            full: 0,
            clock: 1.5,
            landed: 0,
        }
    }
}

pub struct Bosses;

impl Plugin for Bosses {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::BeforePhysics, think.run_if(in_state(Screen::Playing)))
            .system(show_health)
    }
}

fn think(ctx: &mut Ctx) {
    let Some((_, target)) = player::find(ctx) else { return };
    let dt = ctx.time.dt();
    let Ok((e, t, velocity, slime, enemy)) = ctx
        .world
        .query::<(Entity, &d2::Transform, &mut d2::Velocity, &mut BigSlime, &Enemy)>()
        .single()
    else {
        return;
    };
    let at = t.position;
    slime.full = slime.full.max(enemy.health);
    // Angrier when it has lost half.
    let angry = enemy.health * 2 < slime.full;
    let before = slime.clock;
    slime.clock -= dt;
    if slime.clock <= 0.0 && before > 0.0 {
        velocity.linear = (target - at).clamp_length_max(150.0) / JUMP;
        effects::squash(ctx, e, vec2(0.7, 1.4));
        let sound = ctx.world.resource::<Sounds>().jump;
        ctx.audio.play(sound);
    } else if slime.clock < -JUMP {
        velocity.linear = Vec2::ZERO;
        slime.clock = if angry { slime.rest * 0.6 } else { slime.rest };
        slime.landed += 1;
        let (spores, landed) = (slime.spores, slime.landed);
        land(ctx, e, at, spores, landed);
        if angry && landed % 2 == 0 {
            waves::arrive(ctx, "prefabs/slime.json", at + vec2(40.0, 20.0));
            waves::arrive(ctx, "prefabs/slime.json", at + vec2(-40.0, 20.0));
        }
    } else if slime.clock > 0.0 {
        velocity.linear = Vec2::ZERO;
    }
}

fn land(ctx: &mut Ctx, e: Entity, at: Vec2, spores: u32, landed: u32) {
    effects::squash(ctx, e, vec2(1.4, 0.6));
    effects::dust(ctx, at + vec2(0.0, 14.0), 20);
    ctx.shake_camera(0.5);
    let sound = ctx.world.resource::<Sounds>().stomp;
    ctx.audio.play(sound);
    for i in 0..spores {
        // Every other ring is turned by half a gap.
        let turn = (i as f32 + (landed % 2) as f32 * 0.5) / spores as f32;
        let way = Vec2::from_angle(turn * std::f32::consts::TAU);
        shots::shoot(ctx, "prefabs/spore.json", at + way * 20.0, way * 75.0, 1);
    }
}

pub fn beaten(ctx: &mut Ctx, at: Vec2) {
    for i in 0..6 {
        let way = Vec2::from_angle(i as f32) * 16.0;
        effects::sparkle(ctx, at + way, Color::hex(0xd99cff), 20);
    }
    ctx.shake_camera(1.0);
}

/// The bar at the bottom of the HUD.
fn show_health(ctx: &mut Ctx) {
    let Some(hud) = ctx.ui.file_screen("ui/hud.json") else { return };
    let left = ctx.world.query::<(&BigSlime, &Enemy)>().single().ok();
    let left = left.map(|(slime, enemy)| enemy.health as f32 / slime.full.max(1) as f32);
    ctx.ui.set(hud, "boss", left.is_some());
    ctx.ui.set(hud, "boss_health", left.unwrap_or(0.0));
}
