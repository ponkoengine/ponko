//! The guards: they go their rounds, listen, and hunt whom they see. To make
//! another kind, copy `Guard`, its system, the line in `build` and the prefab
//! in `assets/prefabs`.

use ponko::anim::CharacterAnimator;
use ponko::d3::*;
use ponko::nav::NavBakeSettings;
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

use crate::effects::{self, Sounds};
use crate::{Level, Player, Screen, player, things};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, Describe)]
pub enum Mood {
    /// On its round.
    #[default]
    Walking,
    /// It heard something and goes to look.
    Searching,
    Hunting,
    /// After a blow: the player's moment to get away.
    Resting,
    /// Hit by a bottle.
    Down,
}

#[derive(Component, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Guard {
    /// A `Path` in the level; without one it stands where it is.
    pub round: Option<Entity>,
    /// How far it sees somebody with a torch. In the dark it is half as far.
    #[field(unit = "m", range = 1.0..=30.0, handle = "radius")]
    pub sees: f32,
    #[field(unit = "m/s", range = 0.0..=10.0)]
    pub walk_speed: f32,
    #[field(unit = "m/s", range = 0.0..=10.0)]
    pub run_speed: f32,
    pub mood: Mood,
    /// How sure it is that somebody is there: at 1 it hunts.
    pub noticed: f32,
    /// Seconds in this mood.
    clock: f32,
    /// How far along its round it is.
    walked: f32,
    /// Where it goes to look.
    place: Vec3,
    /// Seconds since it saw the player.
    unseen: f32,
    /// Metres since its last step.
    stepped: f32,
}

impl Default for Guard {
    fn default() -> Self {
        Self {
            round: None,
            sees: 10.0,
            walk_speed: 1.5,
            run_speed: 3.4,
            mood: Mood::Walking,
            noticed: 0.0,
            clock: 0.0,
            walked: 0.0,
            place: Vec3::ZERO,
            unseen: 0.0,
            stepped: 0.0,
        }
    }
}

const REACH: f32 = 1.8;
const STEP: f32 = 0.9;
const DOWN_SECONDS: f32 = 9.0;

pub struct Guards;

impl Plugin for Guards {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::BeforePhysics, find_ways)
            .add(Phase::AfterPhysics, think.run_if(in_state(Screen::Playing)))
            .system(show_noticed)
    }
}

/// Where the guards can walk: everything that stands still in a new level.
fn find_ways(ctx: &mut Ctx) {
    let new = ctx.world.query::<&Level>().filter::<Added<Level>>().iter().next().is_some();
    if !new {
        return;
    }
    let settings = NavBakeSettings::default().with_agent_radius(0.5);
    match NavMesh::bake_level(ctx, settings) {
        Ok(mesh) => ctx.world.insert_resource(mesh),
        Err(e) => ponko::error!("the guards can't walk here: {e}"),
    }
}

/// Every guard within `far` metres of a noise goes to look.
pub fn hear(ctx: &mut Ctx, at: Vec3, far: f32) {
    let mut heard = Vec::new();
    for (e, t, guard) in ctx.world.query::<(Entity, &Transform, &mut Guard)>().iter() {
        if t.position.distance(at) > far || !matches!(guard.mood, Mood::Walking | Mood::Searching) {
            continue;
        }
        if guard.mood == Mood::Walking {
            heard.push((e, t.position));
        }
        (guard.mood, guard.clock, guard.place) = (Mood::Searching, 0.0, at);
        guard.noticed = guard.noticed.max(0.4);
    }
    let sound = ctx.world.resource::<Sounds>().huh;
    for (guard, at) in heard {
        effects::mark(ctx, guard, "?");
        ctx.audio.play_at(sound, at, AudioSettings::default());
    }
}

/// Whether something thrown at `at` hits a guard: it lies down for a while.
pub fn knock_down(ctx: &mut Ctx, at: Vec3) -> bool {
    let mut hit = None;
    for (t, guard, anim) in ctx.world.query::<(&Transform, &mut Guard, &mut CharacterAnimator)>().iter() {
        let near = (at - t.position).with_y(0.0).length() < 0.6 && (0.0..2.2).contains(&(at.y - t.position.y));
        if near && guard.mood != Mood::Down {
            (guard.mood, guard.clock, guard.noticed) = (Mood::Down, 0.0, 0.0);
            anim.play_once("die").hold();
            hit = Some(t.position);
        }
    }
    let Some(at) = hit else { return false };
    effects::dust(ctx, at, 12);
    let sound = ctx.world.resource::<Sounds>().bones;
    ctx.audio.play_at(sound, at, AudioSettings::default());
    true
}

fn think(ctx: &mut Ctx) {
    let Some((body, feet)) = player::find(ctx) else { return };
    let (height, torch, low) = {
        let Some(player) = ctx.world.get::<Player>(body) else { return };
        let Some(shape) = ctx.world.get::<Character>(body) else { return };
        (shape.height, player.torch, player.crouches)
    };
    let dt = ctx.time.dt();
    let mut strikes = Vec::new();
    let mut sees_now = Vec::new();
    let mut at_doors = Vec::new();
    let mut steps = Vec::new();
    let physics = &ctx.physics3d;
    for (e, t, agent, anim, guard) in ctx
        .world
        .query::<(Entity, &mut Transform, &mut NavAgent, &mut CharacterAnimator, &mut Guard)>()
        .iter()
    {
        guard.clock += dt;
        let to = feet - t.position;
        let far = to.length();

        // Seeing: before it, near enough, and nothing in between.
        let reach = guard.sees * if torch { 1.0 } else { 0.5 } * if low { 0.8 } else { 1.0 };
        let ahead = to.with_y(0.0).normalize_or_zero().dot(t.rotation * Vec3::Z) > 0.45;
        let eyes = t.position + Vec3::Y * 1.7;
        let head = feet + Vec3::Y * height * 0.9;
        let clear = || physics.cast_ray(eyes, head - eyes, eyes.distance(head), QueryFilter::default().exclude(body)).is_none();
        let sees = guard.mood != Mood::Down && far < reach && (ahead || far < 1.6) && clear();
        if sees {
            guard.unseen = 0.0;
            guard.place = feet;
            guard.noticed += dt * (2.4 - 1.8 * far / reach);
        } else {
            guard.unseen += dt;
            guard.noticed -= dt * 0.35;
        }
        guard.noticed = guard.noticed.clamp(0.0, 1.0);

        let clock = guard.clock;
        let next = match guard.mood {
            Mood::Walking | Mood::Searching if guard.noticed >= 1.0 => Some(Mood::Hunting),
            Mood::Walking => None,
            // It has looked around long enough.
            Mood::Searching => {
                let there = t.position.distance(guard.place) < 1.2 || !agent.velocity().is_finite();
                if !there {
                    guard.clock = guard.clock.min(1.0);
                }
                (clock > 4.0).then_some(Mood::Walking)
            }
            Mood::Hunting if far < REACH && sees => Some(Mood::Resting),
            Mood::Hunting => (guard.unseen > 3.0).then_some(Mood::Searching),
            Mood::Resting => (clock > 2.2).then_some(Mood::Hunting),
            Mood::Down => {
                let up = clock > DOWN_SECONDS && !anim.is_playing("rise");
                if up {
                    anim.play_once("rise");
                }
                (clock > DOWN_SECONDS + 2.0).then_some(Mood::Searching)
            }
        };
        if let Some(next) = next {
            match next {
                Mood::Hunting if guard.mood != Mood::Resting => sees_now.push((e, t.position)),
                Mood::Resting => {
                    anim.play_once("attack");
                    strikes.push(t.position);
                }
                _ => {}
            }
            (guard.mood, guard.clock) = (next, 0.0);
        }

        agent.speed = if guard.mood == Mood::Hunting { guard.run_speed } else { guard.walk_speed };
        agent.destination = match guard.mood {
            Mood::Walking => guard.round.map(|_| guard.place),
            Mood::Searching => (clock > 0.7).then_some(guard.place),
            Mood::Hunting => Some(guard.place),
            Mood::Resting | Mood::Down => None,
        };
        let velocity = agent.velocity().with_y(0.0);
        if guard.mood == Mood::Searching && clock <= 0.7 {
            t.turn_towards((guard.place - t.position).with_y(0.0), 5.0 * dt);
        } else {
            t.turn_towards(velocity, 7.0 * dt);
        }
        let speed = velocity.length();
        anim.play(if speed > 0.2 { "walk" } else { "idle" });
        anim.match_speed("walk", speed, 1.7);
        guard.stepped += speed * dt;
        if guard.stepped > STEP {
            guard.stepped = 0.0;
            steps.push(t.position);
        }
        if speed > 0.2 {
            at_doors.push((t.position, t.position + velocity.normalize() * 0.8));
        }
    }
    walk_rounds(ctx);
    for (from, at) in at_doors {
        things::open_for_guard(ctx, from, at);
    }
    let sounds = *ctx.world.resource::<Sounds>();
    // Listen at a door: walls muffle them, and an open door doesn't.
    for at in steps {
        ctx.audio.play_at(sounds.stone[0], at, AudioSettings::default());
    }
    for (guard, at) in sees_now {
        effects::mark(ctx, guard, "!");
        ctx.audio.play_at(sounds.alarm, at, AudioSettings::default());
    }
    for at in strikes {
        player::hurt(ctx, at);
    }
}

/// Puts the place of a guard on its round a little ahead of it.
fn walk_rounds(ctx: &mut Ctx) {
    let mut guards: Vec<(Entity, Entity, Vec3, f32)> = Vec::new();
    for (e, t, guard) in ctx.world.query::<(Entity, &Transform, &Guard)>().iter() {
        if let (Mood::Walking, Some(round)) = (guard.mood, guard.round) {
            guards.push((e, round, t.position, guard.walked));
        }
    }
    for (e, round, at, mut walked) in guards {
        let Some(path) = ctx.world.get::<Path>(round) else { continue };
        let start = ctx.world.get::<Transform>(round).copied().unwrap_or_default();
        let mut place = start.position + path.at(walked).position;
        if place.distance(at) < 1.0 {
            walked += 1.0;
            place = start.position + path.at(walked).position;
        }
        if let Some(guard) = ctx.world.get_mut::<Guard>(e) {
            (guard.walked, guard.place) = (walked, place);
        }
    }
}

/// The eye at the top of the HUD: how sure the guard is that knows most.
fn show_noticed(ctx: &mut Ctx) {
    let Some(hud) = ctx.ui.file_screen("ui/hud.json") else { return };
    let mut most = 0.0f32;
    let mut hunted = false;
    for guard in ctx.world.query::<&Guard>().iter() {
        most = most.max(guard.noticed);
        hunted |= matches!(guard.mood, Mood::Hunting | Mood::Resting);
    }
    ctx.ui.set(hud, "noticed", if hunted { 1.0 } else { most });
    ctx.ui.set(hud, "watched", hunted || most > 0.02);
}
