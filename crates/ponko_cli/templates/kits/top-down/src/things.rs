//! What lies around: gems, hearts and books, which fly to the player, and
//! the gates to the next level.

use ponko::prelude::*;
use serde::{Deserialize, Serialize};

use crate::effects::{self, Sounds};
use crate::player::{self, Numbers};
use crate::{Enemy, HEARTS, Player, Run, Screen, level};

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize, Describe)]
pub enum Kind {
    #[default]
    Gem,
    Heart,
    /// Three sparks at once.
    SpreadBook,
    /// Faster sparks.
    RapidBook,
}

/// Lies on the ground until the player comes near.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Pickup {
    pub kind: Kind,
}

/// Leads to another level, once it is open.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Gate {
    #[field(asset = "level")]
    pub to: String,
    pub open: bool,
}

pub struct Things;

impl Plugin for Things {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::AfterPhysics, pick_up.run_if(in_state(Screen::Playing)))
            .add(Phase::AfterPhysics, touch.run_if(in_state(Screen::Playing)))
    }
}

/// What a beaten enemy leaves: its gems, and with luck something better.
pub fn drop_from(ctx: &mut Ctx, enemy: Entity, at: Vec2, gems: u32) {
    let mut random = ctx.random().of(enemy);
    let mut what = vec!["prefabs/gem.json"; gems as usize];
    match random.below(100) {
        0..8 => what.push("prefabs/heart.json"),
        8..13 => what.push("prefabs/spread_book.json"),
        13..18 => what.push("prefabs/rapid_book.json"),
        _ => {}
    }
    for prefab in what {
        let to = at + random.unit_vec2() * random.range(4.0, 18.0);
        match ctx.spawn_prefab(prefab, at) {
            Ok(e) => ctx.world.tween(e, Tween::move_to(to).seconds(0.3).ease(Ease::BACK_OUT)),
            Err(e) => ponko::error!("{e}"),
        }
    }
}

fn pick_up(ctx: &mut Ctx) {
    let Some((player, at)) = player::find(ctx) else { return };
    let dt = ctx.time.dt();
    for (e, t, pickup) in ctx.world.query::<(Entity, &mut d2::Transform, &Pickup)>().iter() {
        let far = t.position.distance(at);
        if far < 12.0 {
            let kind = pickup.kind;
            ctx.commands.despawn(e);
            ctx.later.run(move |ctx| take(ctx, player, at, kind));
        } else if far < 44.0 {
            t.position = t.position.move_towards(at, 170.0 * dt);
        }
    }
}

/// What a thing is worth to the player at `at`.
fn take(ctx: &mut Ctx, player: Entity, at: Vec2, kind: Kind) {
    let sounds = *ctx.world.resource::<Sounds>();
    let seconds = ctx.world.resource::<Numbers>().book_seconds;
    let (sound, color) = match kind {
        Kind::Gem => (sounds.gem, 0x7ec4ee),
        Kind::Heart => (sounds.heart, 0xff7a8a),
        Kind::SpreadBook | Kind::RapidBook => (sounds.book, 0xffd35a),
    };
    effects::sparkle(ctx, at, Color::hex(color), 6);
    ctx.audio.play(sound);
    let run = ctx.world.resource_mut::<Run>();
    match kind {
        Kind::Gem => run.gems += 1,
        Kind::Heart => run.hearts = (run.hearts + 1).min(HEARTS),
        Kind::SpreadBook | Kind::RapidBook => {
            if let Some(player) = ctx.world.get_mut::<Player>(player) {
                let book = if kind == Kind::SpreadBook { &mut player.spread } else { &mut player.rapid };
                *book = seconds;
            }
            ctx.ui.toast(if kind == Kind::SpreadBook { "Three at once!" } else { "Faster!" });
        }
    }
}

/// Enemies hurt who touches them, and open gates lead on.
fn touch(ctx: &mut Ctx) {
    ctx.world.resource_mut::<Run>().seconds += ctx.time.dt();
    let Some((player, at)) = player::find(ctx).filter(|_| !ctx.wipe_covers()) else {
        return;
    };
    let mut near = Vec::new();
    let everything = d2::QueryFilter::default().with_sensors().exclude(player);
    ctx.physics.overlap_circle(at, 5.0, everything, &mut near);
    for thing in near {
        let there = ctx.world.get::<d2::Transform>(thing).map_or(at, |t| t.position);
        if ctx.world.has::<Enemy>(thing) {
            player::hurt(ctx, there);
        } else if let Some(gate) = ctx.world.get::<Gate>(thing).filter(|g| g.open).cloned() {
            level::enter(ctx, &gate.to);
            return;
        }
    }
}

pub fn open(ctx: &mut Ctx, gate: Entity) {
    if let Some(gate) = ctx.world.get_mut::<Gate>(gate) {
        gate.open = true;
    }
    if let Some(sprite) = ctx.world.get_mut::<d2::Sprite>(gate) {
        // The second picture of `art/gate.png`.
        sprite.region = Some(Rect::new(32.0, 0.0, 32.0, 32.0));
    }
    // Nothing solid is in the way any more.
    if let Some(body) = ctx.world.get_mut::<d2::Collider>(gate) {
        body.sensor = true;
    }
    if let Some(at) = ctx.world.get::<d2::Transform>(gate).map(|t| t.position) {
        effects::sparkle(ctx, at, Color::hex(0xffe9a0), 24);
    }
}
