//! Things to take and to use: keys, potions, hearts and coins, chests and
//! doors.

use ponko::attach::Attached3D;
use ponko::d3::*;
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

use crate::effects::{self, Sounds};
use crate::{HEARTS, KEYS, Level, Run, Screen, level, player};

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize, Describe)]
pub enum Kind {
    #[default]
    Coin,
    Key,
    Potion,
    Heart,
}

/// Is taken by walking over it.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Pickup {
    pub kind: Kind,
}

/// Leads to another level, for who has this many keys.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Door {
    #[field(asset = "level")]
    pub to: String,
    pub keys: u32,
}

/// Opens once, and what is in it jumps out.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Chest {
    #[field(asset = "prefab")]
    pub holds: Vec<String>,
}

/// The lid of a chest, a part of its prefab.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
pub struct Lid {}

pub struct Things;

impl Plugin for Things {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::AfterPhysics, take.run_if(in_state(Screen::Playing)))
            .add(Phase::AfterPhysics, open.run_if(in_state(Screen::Playing)))
    }
}

/// Spawns `prefab` at `from` and lets it jump to the ground beside it.
fn jump_out(ctx: &mut Ctx, prefab: &str, from: Vec3, way: Vec3) {
    match ctx.spawn_prefab(prefab, from) {
        Ok(e) => {
            // It lies there until somebody takes it, also when the player
            // goes away and comes back.
            let level = ctx.world.query::<&BelongsToLevel>().filter::<With<Level>>().single().ok().copied();
            if let Some(level) = level {
                ctx.world.insert(e, level);
            }
            let up = Tween::move_by(way * 0.6 + Vec3::Y * 1.1).seconds(0.22);
            let down = Tween::move_by(way * 0.6 - Vec3::Y * 1.1).seconds(0.3).ease(Ease::BOUNCE_OUT);
            ctx.world.tween(e, up.then(down));
        }
        Err(e) => ponko::error!("{e}"),
    }
}

pub fn drop_coins(ctx: &mut Ctx, enemy: Entity, at: Vec3, count: u32) {
    let mut random = ctx.random().of(enemy);
    for _ in 0..count {
        let way = random.unit_vec2() * random.range(0.6, 1.4);
        jump_out(ctx, "prefabs/coin.json", at, vec3(way.x, 0.0, way.y));
    }
}

fn take(ctx: &mut Ctx) {
    let Some((_, player)) = player::find(ctx) else { return };
    let dt = ctx.time.dt();
    let healthy = ctx.world.resource::<Run>().hearts == HEARTS;
    for (e, t, pickup) in ctx.world.query::<(Entity, &mut Transform, &Pickup)>().iter() {
        let far = t.position.distance(player);
        // Coins come by themselves.
        if pickup.kind == Kind::Coin && far < 3.0 {
            t.position = t.position.move_towards(player, 7.0 * dt);
        }
        let full = pickup.kind == Kind::Heart && healthy;
        if far < 1.1 && !full {
            let (at, kind) = (t.position, pickup.kind);
            ctx.later.despawn_prefab(e);
            ctx.later.run(move |ctx| took(ctx, at, kind));
        }
    }
}

/// What a thing that lay at `at` is worth.
fn took(ctx: &mut Ctx, at: Vec3, kind: Kind) {
    let sounds = *ctx.world.resource::<Sounds>();
    let run = ctx.world.resource_mut::<Run>();
    let (sound, color) = match kind {
        Kind::Coin => {
            run.coins += 1;
            (sounds.coin, 0xffd35a)
        }
        Kind::Key => {
            run.keys += 1;
            let left = KEYS.saturating_sub(run.keys);
            ctx.ui.toast(if left == 0 { "That was the last key!" } else { "A key!" });
            (sounds.key, 0xffd35a)
        }
        Kind::Potion => {
            run.potions += 1;
            (sounds.key, 0x7ee08a)
        }
        Kind::Heart => {
            run.hearts = (run.hearts + 1).min(HEARTS);
            (sounds.heart, 0xff7a8a)
        }
    };
    effects::sparkle(ctx, at + Vec3::Y * 0.5, Color::hex(color), 10);
    ctx.audio.play(sound);
}

/// What the player opens with the button "use".
fn open(ctx: &mut Ctx) {
    let sounds = *ctx.world.resource::<Sounds>();
    for &Used { thing, .. } in ctx.events.read::<Used>() {
        if let Some(door) = ctx.world.get::<Door>(thing).cloned() {
            let run = ctx.world.resource_mut::<Run>();
            let keys = run.keys;
            run.opened |= door.keys > 0 && keys >= door.keys;
            if keys < door.keys {
                ctx.ui.toast(format!("Locked. It wants {} keys, you have {keys}.", door.keys));
                ctx.audio.play(sounds.locked);
            } else {
                ctx.audio.play(sounds.door);
                ctx.later.run(move |ctx| level::enter(ctx, &door.to));
            }
        } else if let Some(chest) = ctx.world.get::<Chest>(thing).cloned() {
            ctx.audio.play(sounds.door);
            ctx.later.run(move |ctx| open_chest(ctx, thing, &chest));
        }
    }
}

fn open_chest(ctx: &mut Ctx, chest: Entity, holds: &Chest) {
    if let Some(usable) = ctx.world.get_mut::<Usable>(chest) {
        usable.enabled = false;
    }
    let Some(t) = ctx.world.get::<Transform>(chest).copied() else { return };
    let mut lids = ctx.world.query::<(Entity, &Attached3D)>().filter::<With<Lid>>();
    let lid = lids.iter().find(|(_, to)| to.to == chest).map(|(e, _)| e);
    if let Some(lid) = lid {
        let up = Tween::rotate_to(Quat::from_rotation_x(-1.7)).seconds(0.5).ease(Ease::BACK_OUT);
        ctx.world.tween(lid, up);
    }
    for (i, prefab) in holds.holds.iter().enumerate() {
        let side = i as f32 - (holds.holds.len() - 1) as f32 / 2.0;
        let way = t.rotation * vec3(side * 0.9, 0.0, 1.3);
        jump_out(ctx, prefab, t.position + Vec3::Y * 0.4, way);
    }
    effects::sparkle(ctx, t.position + Vec3::Y, Color::hex(0xffd35a), 20);
}
