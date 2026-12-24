//! Waves of enemies. A level says in its `Waves` who comes, and has a few
//! `Spawner`s where they come from. When the last wave is beaten the gates
//! open; a level without a gate is the last one, and the game is won.

use ponko::prelude::*;
use serde::{Deserialize, Serialize};

use crate::effects::{self, Sounds};
use crate::things::Gate;
use crate::{Enemy, Screen, level, player};

/// So many enemies of one kind.
#[derive(Clone, Default, Serialize, Deserialize, Describe)]
#[serde(default)]
pub struct Group {
    #[field(asset = "prefab")]
    pub prefab: String,
    pub count: u32,
}

#[derive(Clone, Default, Serialize, Deserialize, Describe)]
#[serde(default)]
pub struct Wave {
    pub groups: Vec<Group>,
}

#[derive(Component, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Waves {
    pub waves: Vec<Wave>,
    /// How many have come so far.
    pub come: u32,
    pub done: bool,
    /// Seconds without an enemy.
    calm: f32,
}

/// Where enemies come from.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
pub struct Spawner {}

/// A ring on the ground: here somebody comes in a moment.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Arriving {
    pub prefab: String,
    pub left: f32,
}

pub struct WavesPlugin;

impl Plugin for WavesPlugin {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::AfterPhysics, come.run_if(in_state(Screen::Playing)))
            .add(Phase::AfterPhysics, arrive_now.run_if(in_state(Screen::Playing)))
            .system(show_wave)
    }
}

fn come(ctx: &mut Ctx) {
    if ctx.wipe_covers() {
        return;
    }
    let enemies = ctx.world.query::<&Enemy>().count() + ctx.world.query::<&Arriving>().count();
    let dt = ctx.time.dt();
    let Ok(waves) = ctx.world.query::<&mut Waves>().single() else {
        return;
    };
    waves.calm = if enemies == 0 { waves.calm + dt } else { 0.0 };
    if waves.done || waves.calm < 1.5 {
        return;
    }
    waves.calm = 0.0;
    let Some(wave) = waves.waves.get(waves.come as usize).cloned() else {
        waves.done = true;
        finished(ctx);
        return;
    };
    waves.come += 1;
    let number = waves.come;
    ctx.ui.toast(format!("Wave {number}"));
    let sound = ctx.world.resource::<Sounds>().wave;
    ctx.audio.play(sound);

    // Not right beside the player.
    let near = player::find(ctx).map_or(Vec2::ZERO, |(_, at)| at);
    let mut places: Vec<Vec2> = Vec::new();
    for t in ctx.world.query::<&d2::Transform>().filter::<With<Spawner>>().iter() {
        places.push(t.position);
    }
    places.sort_by(|a, b| b.distance(near).total_cmp(&a.distance(near)));
    places.truncate(places.len().div_ceil(2).max(1));
    let mut random = ctx.random().stream(u64::from(number));
    for group in wave.groups {
        for _ in 0..group.count {
            let Some(place) = random.pick(&places) else { return };
            let beside = random.in_circle(28.0);
            arrive(ctx, &group.prefab, *place, beside);
        }
    }
}

/// Shows a ring `beside` a place, or before the wall that is in between; what
/// `prefab` holds stands there a moment later.
pub fn arrive(ctx: &mut Ctx, prefab: &str, place: Vec2, beside: Vec2) {
    let walls = d2::QueryFilter::default().layers(["default"]);
    let wall = ctx.physics.cast_circle(place, 8.0, beside, beside.length(), walls);
    let at = place + beside.clamp_length_max(wall.map_or(f32::MAX, |wall| wall.distance));
    match ctx.spawn_prefab("prefabs/ring.json", at) {
        Ok(ring) => {
            let prefab = prefab.to_string();
            ctx.world.insert(ring, Arriving { prefab, left: 0.8 });
            let grow = Tween::scale(Vec2::ONE).from(Vec2::splat(0.1)).seconds(0.8);
            ctx.world.tween(ring, grow);
        }
        Err(e) => ponko::error!("{e}"),
    }
}

fn arrive_now(ctx: &mut Ctx) {
    let dt = ctx.time.dt();
    let mut now = Vec::new();
    for (e, t, ring) in ctx.world.query::<(Entity, &d2::Transform, &mut Arriving)>().iter() {
        ring.left -= dt;
        if ring.left <= 0.0 {
            now.push((e, t.position, ring.prefab.clone()));
        }
    }
    for (ring, at, prefab) in now {
        ctx.world.despawn(ring);
        effects::dust(ctx, at, 8);
        if let Err(e) = ctx.spawn_prefab(&prefab, at) {
            ponko::error!("{e}");
        }
    }
}

fn finished(ctx: &mut Ctx) {
    let gates: Vec<Entity> = ctx.world.query::<(Entity, &Gate)>().iter().map(|(e, _)| e).collect();
    let sounds = *ctx.world.resource::<Sounds>();
    if gates.is_empty() {
        ctx.audio.play(sounds.win);
        level::win(ctx);
        return;
    }
    for gate in gates {
        crate::things::open(ctx, gate);
    }
    ctx.audio.play(sounds.gate);
    ctx.ui.toast("The gate is open");
}

fn show_wave(ctx: &mut Ctx) {
    let Some(hud) = ctx.ui.file_screen("ui/hud.json") else { return };
    let waves = ctx.world.query::<&Waves>().single().ok();
    let text = waves.filter(|w| w.come > 0).map(|w| format!("Wave {} of {}", w.come, w.waves.len()));
    ctx.ui.set(hud, "wave", text.unwrap_or_default());
}
