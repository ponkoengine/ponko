//! The fight: crawlers that run after the player and bite, and the pulse that
//! throws them back.

// ANCHOR: crawlers
use ponko::anim::CharacterAnimator;
use ponko::d3::*;
use ponko::nav::NavBakeSettings;
use ponko::prelude::*;

use super::parts::{Crawler, Player};
use super::{Happened, Run, Screen};

/// How far the pulse reaches, in metres.
const PULSE_REACH: f32 = 3.5;

pub struct Enemies;

impl Plugin for Enemies {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::BeforePhysics, find_ways)
            .add(Phase::BeforePhysics, pulse.run_if(in_state(Screen::Playing)))
            .add(Phase::AfterPhysics, crawl.run_if(in_state(Screen::Playing)))
    }
}

/// Where they can walk: round everything in the level that is solid. Baked
/// when a level begins, so when there is a new player.
fn find_ways(ctx: &mut Ctx) {
    if ctx.world.query::<Entity>().filter::<Added<Player>>().is_empty() {
        return;
    }
    match NavMesh::bake_level(ctx, NavBakeSettings::default().with_agent_radius(0.5)) {
        Ok(mesh) => ctx.world.insert_resource(mesh),
        Err(e) => ponko::error!("the crawlers can't walk here: {e}"),
    }
}

/// The engine moves the agents; this says where to, and how it looks.
fn crawl(ctx: &mut Ctx) {
    let players = ctx.world.query::<&Transform>().filter::<With<Player>>().single();
    let Ok(target) = players.map(|t| t.position) else {
        return;
    };
    let dt = ctx.time.dt();
    let mut bitten = false;
    for (crawler, agent, t, anim) in ctx
        .world
        .query::<(&Crawler, &mut NavAgent, &mut Transform, &mut CharacterAnimator)>()
        .iter()
    {
        let far = t.position.distance(target);
        let stunned = crawler.hit.within(&ctx.time, 1.0);
        agent.destination = (far < crawler.notice && !stunned).then_some(target);
        t.turn_towards(agent.velocity(), 10.0 * dt);
        let walks = agent.velocity().length() > 0.3;
        anim.play(if stunned {
            "stunned"
        } else if walks {
            "crawl"
        } else {
            "idle"
        });
        bitten |= far < 1.4 && !stunned;
    }
    if bitten {
        hurt(ctx);
    }
}
// ANCHOR_END: crawlers

// ANCHOR: fight
/// The button: a pulse all around that throws the crawlers back.
fn pulse(ctx: &mut Ctx) {
    let pressed = ctx.input.action_pressed("pulse");
    let time = &ctx.time;
    let players = ctx.world.query::<(&mut Player, &mut CharacterAnimator, &Transform)>();
    let Ok((player, anim, t)) = players.single() else {
        return;
    };
    if !pressed || player.pulsed.within(time, 0.7) {
        return;
    }
    player.pulsed.mark(time);
    anim.play_once("pulse");
    let at = t.position;
    ctx.events.send(Happened::Pulse(at));
    strike(ctx, at);
}

/// One heart less, unless it lost one a moment ago.
fn hurt(ctx: &mut Ctx) {
    let time = &ctx.time;
    let players = ctx.world.query::<(&mut Player, &mut CharacterAnimator, &Transform)>();
    let Ok((player, anim, t)) = players.single() else {
        return;
    };
    if player.hurt.within(time, 1.2) {
        return;
    }
    player.hurt.mark(time);
    anim.play_once("hurt");
    ctx.events.send(Happened::Hurt(t.position));
    ctx.shake_camera(0.4);
    let run = ctx.world.resource_mut::<Run>();
    run.hearts = run.hearts.saturating_sub(1);
    if run.hearts == 0 {
        ctx.push_state(Screen::Lost);
    }
}

/// The pulse at `at`: who is near is thrown back, and gone the second time.
fn strike(ctx: &mut Ctx, at: Vec3) {
    let mut gone = Vec::new();
    for (e, crawler, t) in ctx.world.query::<(Entity, &mut Crawler, &mut Transform)>().iter() {
        let away = t.position - at;
        if away.length() > PULSE_REACH {
            continue;
        }
        crawler.health = crawler.health.saturating_sub(1);
        crawler.hit.mark(&ctx.time);
        ctx.events.send(Happened::Hit(t.position));
        t.position += away.with_y(0.0).normalize_or_zero() * 1.5;
        if crawler.health == 0 {
            gone.push(e);
        }
    }
    for e in gone {
        ctx.despawn_prefab(e);
    }
}
// ANCHOR_END: fight
