//! The captain of the skeletons at the end: it chops, spins, is tired
//! afterwards, and calls for help once. Without a boss in your game, delete
//! this file and what the compiler then asks about.

use ponko::anim::CharacterAnimator;
use ponko::d3::*;
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

use crate::effects::{self, Sounds};
use crate::enemies::{self, Enemy};
use crate::{Screen, level, player};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, Describe)]
pub enum Mood {
    #[default]
    Waiting,
    Roaring,
    Hunting,
    Chopping,
    Spinning,
    /// Open to the sword.
    Tired,
}

#[derive(Component, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Captain {
    #[field(unit = "m", range = 1.0..=40.0, handle = "radius")]
    pub notice: f32,
    /// Who comes when it has lost half its health.
    #[field(asset = "prefab")]
    pub calls: String,
    pub mood: Mood,
    clock: f32,
    /// How much health it began with, for the bar.
    full: u32,
    strikes: u32,
    called: bool,
}

impl Default for Captain {
    fn default() -> Self {
        Self {
            notice: 9.0,
            calls: "prefabs/skeleton.json".into(),
            mood: Mood::Waiting,
            clock: 0.0,
            full: 0,
            strikes: 0,
            called: false,
        }
    }
}

const CHOP_AT: f32 = 0.75;
const CHOP_SECONDS: f32 = 1.3;
const SPIN_SECONDS: f32 = 2.2;

pub struct Bosses;

impl Plugin for Bosses {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::AfterPhysics, think.run_if(in_state(Screen::Playing)))
            .system(show_health)
    }
}

fn think(ctx: &mut Ctx) {
    let Some((_, target)) = player::find(ctx) else { return };
    let dt = ctx.time.dt();
    let sounds = *ctx.world.resource::<Sounds>();
    let captains = ctx
        .world
        .query::<(&mut Transform, &mut NavAgent, &mut CharacterAnimator, &mut Captain, &Enemy)>();
    let Ok((t, agent, anim, captain, enemy)) = captains.single() else {
        return;
    };
    if enemy.beaten.is_some() {
        agent.destination = None;
        return;
    }
    captain.full = captain.full.max(enemy.health);
    let to = (target - t.position).with_y(0.0);
    let far = to.length();
    let at = t.position;
    captain.clock += dt;
    let clock = captain.clock;
    let next = match captain.mood {
        Mood::Waiting => (far < captain.notice).then_some(Mood::Roaring),
        Mood::Roaring => {
            t.turn_towards(to, 5.0 * dt);
            (clock > 1.1).then_some(Mood::Hunting)
        }
        Mood::Hunting if far < 2.6 => Some(Mood::Chopping),
        // Far away, or every third time: it spins.
        Mood::Hunting => (clock > 3.5).then_some(Mood::Spinning),
        Mood::Chopping => {
            if clock < CHOP_AT * 0.7 {
                t.turn_towards(to, 6.0 * dt);
            }
            if clock >= CHOP_AT && clock - dt < CHOP_AT {
                let way = to.normalize_or_zero();
                ctx.audio.play(sounds.slam);
                ctx.later.shake_camera(0.45);
                ctx.later.run(move |ctx| effects::dust(ctx, at + way * 1.8, 24));
                if far < 3.3 && way.dot(t.rotation * Vec3::Z) > 0.2 {
                    ctx.later.run(move |ctx| player::hurt(ctx, at, 1));
                }
            }
            let tired = captain.strikes % 3 == 0;
            (clock > CHOP_SECONDS).then_some(if tired { Mood::Spinning } else { Mood::Hunting })
        }
        Mood::Spinning => {
            if clock > 0.5 && far < 2.2 {
                ctx.later.run(move |ctx| player::hurt(ctx, at, 1));
            }
            (clock > SPIN_SECONDS).then_some(Mood::Tired)
        }
        Mood::Tired => (clock > 2.0).then_some(Mood::Hunting),
    };
    if let Some(next) = next {
        (captain.mood, captain.clock) = (next, 0.0);
        match next {
            Mood::Roaring => _ = anim.play_once("taunt"),
            Mood::Chopping => {
                captain.strikes += 1;
                anim.play_once("attack");
            }
            Mood::Spinning => _ = anim.play_once("spin"),
            _ => {}
        }
    }
    let half = enemy.health * 2 < captain.full;
    let calls = half && !captain.called;
    captain.called |= half;
    let mood = captain.mood;
    let help = captain.calls.clone();
    agent.speed = match mood {
        Mood::Spinning => 3.6,
        Mood::Hunting if half => 3.4,
        _ => 2.6,
    };
    let walks = matches!(mood, Mood::Hunting | Mood::Spinning);
    agent.destination = walks.then_some(target);
    enemies::walk(t, agent, anim, dt);

    if next == Some(Mood::Roaring) || calls {
        ctx.shake_camera(0.3);
        ctx.audio.play(sounds.roar);
    }
    if calls {
        for side in [-3.0, 3.0] {
            let place = at + vec3(side, 0.0, 0.0);
            effects::dust(ctx, place, 12);
            if let Err(e) = ctx.spawn_prefab(&help, place) {
                ponko::error!("{e}");
            }
        }
    }
}

pub fn beaten(ctx: &mut Ctx, at: Vec3) {
    effects::sparkle(ctx, at + Vec3::Y, Color::hex(0xffd35a), 60);
    let sound = ctx.world.resource::<Sounds>().win;
    ctx.audio.play(sound);
    level::win(ctx);
}

/// The bar at the bottom of the HUD, while they fight.
fn show_health(ctx: &mut Ctx) {
    let Some(hud) = ctx.ui.file_screen("ui/hud.json") else { return };
    let left = ctx.world.query::<(&Captain, &Enemy)>().single().ok();
    let left = left.filter(|(captain, _)| captain.mood != Mood::Waiting);
    let left = left.map(|(captain, enemy)| enemy.health as f32 / captain.full.max(1) as f32);
    ctx.ui.set(hud, "boss", left.is_some());
    ctx.ui.set(hud, "boss_health", left.unwrap_or(0.0));
}
