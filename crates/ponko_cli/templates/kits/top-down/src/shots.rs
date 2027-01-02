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
    /// Whether it flies on through the enemies it hits.
    pub goes_through: bool,
    /// Whom it has hit so far, so that it hits everybody once.
    through: Vec<Entity>,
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
    for (e, t, shot) in ctx.world.query::<(Entity, &mut d2::Transform, &mut Shot)>().iter() {
        let target = if shot.hits_player { "player" } else { "enemy" };
        let mut filter = d2::QueryFilter::default().layers(["default", target]);
        if let Some(last) = shot.through.last() {
            filter = filter.exclude(*last);
        }
        let way = shot.speed * dt;
        let hit = ctx.physics.cast_ray(t.position, way, way.length() + 3.0, filter);
        let hit = hit.filter(|hit| !shot.through.contains(&hit.entity));
        if hit.is_none() || shot.goes_through {
            t.position += way;
        }
        if let Some(hit) = hit {
            shot.through.push(hit.entity);
            let shot = shot.clone();
            ctx.later.run(move |ctx| strike(ctx, e, &shot, hit.entity, hit.point));
        }
    }
}

/// The shot `e` has reached `thing` at `at`.
fn strike(ctx: &mut Ctx, e: Entity, shot: &Shot, thing: Entity, at: Vec2) {
    // Walls stop them all.
    if !(shot.goes_through && ctx.world.has::<Enemy>(thing)) {
        ctx.world.despawn(e);
    }
    let color = if shot.hits_player { 0xe4572e } else { 0x8fd3e8 };
    effects::sparkle(ctx, at, Color::hex(color), 5);
    if ctx.world.has::<Enemy>(thing) {
        enemies::hit(ctx, thing, shot.damage, shot.speed);
    } else if ctx.world.has::<Player>(thing) {
        player::hurt(ctx, at - shot.speed);
    }
}
