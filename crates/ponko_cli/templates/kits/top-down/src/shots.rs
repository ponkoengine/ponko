//! Things that fly and hit: the player's sparks and the spores of
//! mushrooms. How they look is in their prefabs.

use ponko::prelude::*;
use serde::{Deserialize, Serialize};

use crate::effects;
use crate::{Enemy, Player, Screen, enemies, player};

#[derive(Component, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Shot {
    /// Whether it hits the player, not the enemies.
    pub hits_player: bool,
    pub damage: u32,
    pub speed: Vec2,
}

pub struct Shots;

impl Plugin for Shots {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::AfterPhysics, fly.run_if(in_state(Screen::Playing)))
    }
}

pub fn shoot(ctx: &mut Ctx, prefab: &str, at: Vec2, speed: Vec2, damage: u32) {
    match ctx.spawn_prefab(prefab, at) {
        Ok(e) => {
            if let Some(shot) = ctx.world.get_mut::<Shot>(e) {
                (shot.speed, shot.damage) = (speed, damage);
            }
            ctx.world.insert(e, Lifetime::seconds(3.0));
        }
        Err(e) => ponko::error!("{e}"),
    }
}

/// A shot looks along the way of this tick, so a fast one jumps over nothing.
fn fly(ctx: &mut Ctx) {
    let dt = ctx.time.dt();
    let mut hits = Vec::new();
    for (e, t, shot) in ctx.world.query::<(Entity, &mut d2::Transform, &Shot)>().iter() {
        let target = if shot.hits_player { "player" } else { "enemy" };
        let filter = d2::QueryFilter::default().layers(["default", target]);
        let way = shot.speed * dt;
        match ctx.physics.cast_ray(t.position, way, way.length() + 3.0, filter) {
            Some(hit) => hits.push((e, hit.entity, hit.point, shot.clone())),
            None => t.position += way,
        }
    }
    for (e, thing, at, shot) in hits {
        ctx.world.despawn(e);
        let color = if shot.hits_player { 0xe4572e } else { 0x8fd3e8 };
        effects::sparkle(ctx, at, Color::hex(color), 5);
        if ctx.world.has::<Enemy>(thing) {
            enemies::hit(ctx, thing, shot.damage, shot.speed);
        } else if ctx.world.has::<Player>(thing) {
            player::hurt(ctx, at - shot.speed);
        }
    }
}
