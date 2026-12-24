//! What the player holds: the torch in the left hand, and in the right one a
//! bottle to throw.

use ponko::camera::damp;
use ponko::d3::*;
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

use crate::effects::{self, Fire, Sounds};
use crate::player::Numbers;
use crate::{Player, Screen, guards};

/// The torch, which sways as the player walks.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
pub struct Torch {}

/// Can be taken and thrown. It breaks where it lands, and everybody near
/// hears it.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Bottle {
    /// It is on its way.
    pub flies: bool,
}

/// Where the hands are, seen from the eyes.
const LEFT: Vec3 = vec3(-0.4, -0.34, -0.72);
const RIGHT: Vec3 = vec3(0.34, -0.42, -0.62);

pub struct Hands;

impl Plugin for Hands {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::AfterPhysics, take.run_if(in_state(Screen::Playing)))
            .add(Phase::BeforePhysics, throw.run_if(in_state(Screen::Playing)))
            .add(Phase::AfterPhysics, fly.run_if(in_state(Screen::Playing)))
            .sim_system(torch)
            .system(sway)
    }
}

/// The bottle in the hand.
fn held(ctx: &mut Ctx) -> Option<Entity> {
    let bottles = ctx.world.query::<Entity>().filter::<(With<Bottle>, With<HeldItem>)>().iter().next();
    bottles
}

fn take(ctx: &mut Ctx) {
    let used: Vec<Entity> = ctx.events.read::<Used>().iter().map(|used| used.thing).collect();
    for thing in used {
        if !ctx.world.has::<Bottle>(thing) {
            continue;
        }
        if held(ctx).is_some() {
            ctx.ui.toast("One bottle is enough");
            continue;
        }
        // In the hand it is no body, and there is nothing to use.
        ctx.world.remove::<RigidBody>(thing);
        ctx.world.remove::<Collider>(thing);
        let mut item = HeldItem::at(RIGHT);
        item.offset.scale = Vec3::splat(0.4);
        ctx.world.insert(thing, item);
        if let Some(usable) = ctx.world.get_mut::<Usable>(thing) {
            usable.enabled = false;
        }
        let sound = ctx.world.resource::<Sounds>().take;
        ctx.audio.play(sound);
    }
}

fn throw(ctx: &mut Ctx) {
    if !ctx.input.action_pressed("throw") {
        return;
    }
    let Some(bottle) = held(ctx) else { return };
    let speed = ctx.world.resource::<Numbers>().throw_speed;
    let camera = &ctx.scene3d.camera;
    let (from, way) = (camera.position + camera.forward() * 0.5, camera.forward());
    ctx.world.remove::<HeldItem>(bottle);
    let mut start = Transform::at(from);
    start.scale = Vec3::splat(0.55);
    ctx.world.insert(bottle, start);
    ctx.world.insert(bottle, RigidBody::dynamic());
    ctx.world.insert(bottle, Collider::sphere(0.2));
    let mut velocity = Velocity::linear(way * speed + Vec3::Y * 1.5);
    velocity.angular = vec3(7.0, 3.0, 0.0);
    ctx.world.insert(bottle, velocity);
    ctx.world.insert(bottle, Bottle { flies: true });
    let sound = ctx.world.resource::<Sounds>().throw;
    ctx.audio.play(sound);
}

/// A bottle that touches something breaks; a guard it hits falls down.
fn fly(ctx: &mut Ctx) {
    let touches: Vec<CollisionStarted> = ctx.events.read::<CollisionStarted>().to_vec();
    let mut flying = Vec::new();
    for (e, t, bottle) in ctx.world.query::<(Entity, &Transform, &Bottle)>().iter() {
        if bottle.flies {
            let lands = touches.iter().filter_map(|touch| touch.other(e));
            flying.push((e, t.position, lands.collect::<Vec<_>>()));
        }
    }
    for (e, at, lands) in flying {
        let lands = lands.into_iter().any(|on| !ctx.world.has::<Player>(on));
        if !guards::knock_down(ctx, at) && !lands {
            continue;
        }
        ctx.despawn_prefab(e);
        effects::sparkle(ctx, at, Color::hex(0x9ff0b8), 22);
        let sound = ctx.world.resource::<Sounds>().shatter;
        ctx.audio.play_at(sound, at, AudioSettings::default());
        let heard = ctx.world.resource::<Numbers>().throw_heard;
        guards::hear(ctx, at, heard);
    }
}

/// Its light goes out with it.
fn torch(ctx: &mut Ctx) {
    let Ok(player) = ctx.world.query::<&Player>().single() else { return };
    let on = player.torch;
    let torches = ctx.world.query::<(Entity, &mut Fire)>().filter::<With<Torch>>();
    let Ok((e, fire)) = torches.single() else { return };
    fire.light = damp(fire.light, if on { 9.0 } else { 0.0 }, 0.08, ctx.time.dt());
    if let Some(flames) = ctx.world.get_mut::<ParticleEmitter>(e) {
        flames.settings.rate = if on { 30.0 } else { 0.0 };
    }
}

/// The hands swing with the steps and breathe while standing.
fn sway(ctx: &mut Ctx) {
    let (now, dt) = (ctx.time.elapsed() as f32, ctx.time.frame_dt());
    // The flames are part of the world: the hands are seen just as wide.
    let fov_y = ctx.scene3d.camera.fov_y;
    ctx.scene3d.view_model = Some(ViewModel::default().with_fov(fov_y));
    let Ok(body) = ctx.world.query::<&Character>().filter::<With<Player>>().single() else { return };
    let walks = (body.velocity.with_y(0.0).length() / 4.0).min(1.0) * if body.grounded { 1.0 } else { 0.0 };
    let step = now * 7.5;
    let by = vec3(step.sin() * 0.018, -(step * 2.0).sin().abs() * 0.016, 0.0) * walks;
    let by = by + Vec3::Y * (now * 1.6).sin() * 0.004;
    for (item, bottle) in ctx.world.query::<(&mut HeldItem, Option<&Bottle>)>().iter() {
        let hand = if bottle.is_some() { RIGHT } else { LEFT };
        item.offset.position = damp(item.offset.position, hand + by, 0.03, dt);
    }
}
