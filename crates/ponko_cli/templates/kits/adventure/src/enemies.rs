//! The enemies. What all have is in `Enemy`; how the skeletons fight is
//! below it. To make another kind, copy `Skeleton`, its system, the line in
//! `build` and the prefab in `assets/prefabs`.

use ponko::anim::CharacterAnimator;
use ponko::d3::*;
use ponko::nav::NavBakeSettings;
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

use crate::effects::{self, Sounds};
use crate::{Level, Screen, boss, player, things};

/// What all enemies have.
#[derive(Component, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Enemy {
    #[field(range = 1..=200)]
    pub health: u32,
    pub coins: u32,
    /// How fast a hit throws it back.
    #[field(unit = "m/s", range = 0.0..=20.0)]
    pub pushed: f32,
    /// How far from its middle the sword reaches it.
    #[field(unit = "m", range = 0.1..=5.0)]
    pub size: f32,
    /// The push of the last hit, which gets weaker.
    push: Vec3,
    /// Seconds since it was beaten.
    pub beaten: Option<f32>,
}

impl Default for Enemy {
    fn default() -> Self {
        Self {
            health: 3,
            coins: 2,
            pushed: 6.0,
            size: 0.6,
            push: Vec3::ZERO,
            beaten: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, Describe)]
pub enum Mood {
    /// A heap of bones, until the player comes near.
    #[default]
    Asleep,
    Rising,
    Hunting,
    Striking,
    /// After a strike or a hit: the player's moment.
    Resting,
}

/// Lies there, gets up, hunts the player and strikes.
#[derive(Component, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Skeleton {
    /// How near the player has to come.
    #[field(unit = "m", range = 1.0..=30.0, handle = "radius")]
    pub notice: f32,
    #[field(unit = "m", range = 0.5..=5.0)]
    pub reach: f32,
    #[field(unit = "s", range = 0.0..=5.0)]
    pub rest: f32,
    pub mood: Mood,
    /// Seconds in this mood.
    pub clock: f32,
}

impl Default for Skeleton {
    fn default() -> Self {
        Self {
            notice: 7.0,
            reach: 1.7,
            rest: 0.8,
            mood: Mood::Asleep,
            clock: 0.0,
        }
    }
}

/// When in the clip `attack` the fist is where the player was.
const STRIKE_AT: f32 = 0.55;
const STRIKE_SECONDS: f32 = 1.1;

pub struct Enemies;

impl Plugin for Enemies {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::BeforePhysics, find_ways)
            .add(Phase::AfterPhysics, skeletons.run_if(in_state(Screen::Playing)))
            .add(Phase::AfterPhysics, fall_apart.run_if(in_state(Screen::Playing)))
    }
}

/// Where the enemies can walk: everything that stands still in a new level.
fn find_ways(ctx: &mut Ctx) {
    let new = !ctx.world.query::<&Level>().filter::<Added<Level>>().is_empty();
    if !new {
        return;
    }
    let settings = NavBakeSettings::default().with_agent_radius(0.6);
    match NavMesh::bake_level(ctx, settings) {
        Ok(mesh) => ctx.world.insert_resource(mesh),
        Err(e) => ponko::error!("the enemies can't walk here: {e}"),
    }
}

fn skeletons(ctx: &mut Ctx) {
    let Some((_, target)) = player::find(ctx) else { return };
    let dt = ctx.time.dt();
    let sound = ctx.world.resource::<Sounds>().bones;
    for (t, agent, anim, skeleton, enemy) in ctx
        .world
        .query::<(&mut Transform, &mut NavAgent, &mut CharacterAnimator, &mut Skeleton, &Enemy)>()
        .iter()
    {
        if enemy.beaten.is_some() {
            agent.destination = None;
            continue;
        }
        let to = (target - t.position).with_y(0.0);
        let far = to.length();
        skeleton.clock += dt;
        let clock = skeleton.clock;
        let next = match skeleton.mood {
            Mood::Asleep => {
                // The first picture of getting up.
                if !anim.is_playing("rise") {
                    anim.play_once("rise");
                }
                anim.match_speed("rise", 0.0, 1.0);
                (far < skeleton.notice).then_some(Mood::Rising)
            }
            Mood::Rising => {
                anim.match_speed("rise", 1.3, 1.0);
                (clock > 1.7).then_some(Mood::Hunting)
            }
            Mood::Hunting => (far < skeleton.reach).then_some(Mood::Striking),
            Mood::Striking => {
                if clock < STRIKE_AT * 0.7 {
                    t.turn_towards(to, 8.0 * dt);
                }
                if clock >= STRIKE_AT && clock - dt < STRIKE_AT {
                    let front = t.rotation * Vec3::Z;
                    if far < skeleton.reach + 0.4 && to.normalize_or_zero().dot(front) > 0.3 {
                        let at = t.position;
                        ctx.later.run(move |ctx| player::hurt(ctx, at, 1));
                    }
                }
                (clock > STRIKE_SECONDS).then_some(Mood::Resting)
            }
            Mood::Resting => (clock > skeleton.rest).then_some(Mood::Hunting),
        };
        if let Some(next) = next {
            (skeleton.mood, skeleton.clock) = (next, 0.0);
            match next {
                Mood::Rising => {
                    let at = t.position;
                    ctx.audio.play_at(sound, at, AudioSettings::default());
                    ctx.later.run(move |ctx| effects::dust(ctx, at, 8));
                }
                Mood::Striking => _ = anim.play_once("attack"),
                _ => {}
            }
        }
        let hunts = skeleton.mood == Mood::Hunting;
        agent.destination = hunts.then_some(target);
        walk(t, agent, anim, dt);
    }
}

/// Looks where it walks, with its feet on the ground.
pub fn walk(t: &mut Transform, agent: &NavAgent, anim: &mut CharacterAnimator, dt: f32) {
    let velocity = agent.velocity().with_y(0.0);
    let speed = velocity.length();
    t.turn_towards(velocity, 8.0 * dt);
    anim.play(if speed > 0.3 { "walk" } else { "idle" });
    anim.match_speed("walk", speed, 1.7);
}

/// The player's sword: everybody in front of `at` within `reach`.
pub fn strike(ctx: &mut Ctx, at: Vec3, front: Vec3, reach: f32, damage: u32) {
    let sounds = *ctx.world.resource::<Sounds>();
    for (e, t, anim, enemy, skeleton) in ctx
        .world
        .query::<(Entity, &Transform, &mut CharacterAnimator, &mut Enemy, Option<&mut Skeleton>)>()
        .iter()
    {
        let to = (t.position - at).with_y(0.0);
        let far = to.length() - enemy.size;
        // Who is very near is hit from any side but behind.
        let wide = if far < 0.6 { -0.2 } else { 0.35 };
        let ahead = to.normalize_or_zero().dot(front) > wide;
        if enemy.beaten.is_some() || far > reach || !ahead {
            continue;
        }
        enemy.health = enemy.health.saturating_sub(damage);
        enemy.push = to.normalize_or_zero() * enemy.pushed;
        if enemy.health == 0 {
            enemy.beaten = Some(0.0);
            anim.play_once("die").hold();
        } else if let Some(skeleton) = skeleton {
            (skeleton.mood, skeleton.clock) = (Mood::Resting, 0.3);
            anim.play_once("hurt");
        }
        let (at, beaten) = (t.position + Vec3::Y * 1.3 * t.scale.y, enemy.health == 0);
        ctx.audio.play(if beaten { sounds.bones } else { sounds.hit });
        ctx.later.shake_camera(0.2);
        ctx.later.run(move |ctx| {
            effects::number(ctx, e, damage);
            effects::sparkle(ctx, at, Color::hex(0xfff0c0), if beaten { 26 } else { 12 });
            effects::flash(ctx, e);
        });
    }
}

/// Pushes who was hit, and takes away who is beaten.
fn fall_apart(ctx: &mut Ctx) {
    let dt = ctx.time.dt();
    ctx.world.resource_scope(|world, ways: &mut NavMesh| {
        for (e, t, enemy) in world.query::<(Entity, &mut Transform, &mut Enemy)>().iter() {
            if enemy.push != Vec3::ZERO {
                // Only where it could walk, so nobody ends up in a wall.
                if let Some(place) = ways.sample_position(t.position + enemy.push * dt, 0.5) {
                    t.position = place;
                }
                enemy.push = enemy.push.move_towards(Vec3::ZERO, 30.0 * dt);
            }
            let Some(beaten) = &mut enemy.beaten else { continue };
            *beaten += dt;
            if *beaten > 2.4 {
                let (at, coins) = (t.position, enemy.coins);
                ctx.later.run(move |ctx| {
                    effects::dust(ctx, at, 14);
                    things::drop_coins(ctx, e, at, coins);
                    if ctx.world.has::<boss::Captain>(e) {
                        boss::beaten(ctx, at);
                    }
                    ctx.despawn_prefab(e);
                });
            }
        }
    });
}
