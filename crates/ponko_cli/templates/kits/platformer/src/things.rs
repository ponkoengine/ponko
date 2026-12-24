//! Everything a player can touch: coins, hearts, springs, spikes,
//! checkpoints, doors and signs. Each has a prefab in `assets/prefabs`.

use ponko::prelude::*;
use serde::{Deserialize, Serialize};

use crate::effects::{self, Sounds};
use crate::player::{self, Numbers};
use crate::{HEARTS, Player, Run, Screen, boss, enemies, level, saves};

#[derive(Component, Clone, Serialize, Deserialize)]
pub struct Coin {
    pub value: u32,
}

#[derive(Component, Clone, Default, Serialize, Deserialize)]
pub struct Heart {}

/// Throws up who lands on it.
#[derive(Component, Clone, Serialize, Deserialize)]
pub struct Spring {
    #[field(unit = "px/s", range = 0.0..=1000.0)]
    pub speed: f32,
}

/// Costs a heart: spikes, and what the toad spits.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
pub struct Hurts {}

/// Saves the run, and is where the player comes back.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Checkpoint {
    pub reached: bool,
}

/// Leads to another level.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Door {
    #[field(asset = "level")]
    pub to: String,
}

/// Says something to who stands near. `{jump}` in the text becomes the key
/// or button of the action `jump`.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Hint {
    pub text: String,
}

pub struct Things;

impl Plugin for Things {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::AfterPhysics, touch.run_if(in_state(Screen::Playing)))
            .system(show_hint)
    }
}

/// The size of what touches: a little less than the player looks.
const REACH: Vec2 = vec2(10.0, 14.0);

fn near(ctx: &Ctx, player: Entity, at: Vec2) -> Vec<Entity> {
    let mut found = Vec::new();
    let everything = d2::QueryFilter::default().with_sensors().exclude(player);
    ctx.physics.overlap_box(at + vec2(0.0, 1.0), REACH, 0.0, everything, &mut found);
    found
}

/// What each player touches, once a tick.
fn touch(ctx: &mut Ctx) {
    if ctx.wipe_covers() {
        return;
    }
    let players: Vec<(Entity, Vec2, bool)> = ctx
        .world
        .query::<(Entity, &d2::Transform, &Player)>()
        .iter()
        .map(|(e, t, p)| (e, t.position, p.is_dashing(&ctx.time)))
        .collect();
    let sounds = *ctx.world.resource::<Sounds>();
    for (player, at, dashing) in players {
        for thing in near(ctx, player, at) {
            if !ctx.world.is_alive(thing) {
                continue;
            }
            let there = ctx.world.get::<d2::Transform>(thing).map_or(at, |t| t.position);
            let falling = ctx.world.get::<Player>(player).map_or(0.0, |p| p.falling);
            let from_above = falling > 30.0 && at.y < there.y - 2.0;

            if let Some(coin) = ctx.world.get::<Coin>(thing).cloned() {
                ctx.world.resource_mut::<Run>().coins += coin.value;
                take(ctx, thing, there, Color::hex(0xffd35a), sounds.coin);
            } else if ctx.world.has::<Heart>(thing) {
                let run = ctx.world.resource_mut::<Run>();
                if run.hearts < HEARTS {
                    run.hearts += 1;
                    take(ctx, thing, there, Color::hex(0xff7a8a), sounds.heart);
                }
            } else if let Some(spring) = ctx.world.get::<Spring>(thing).cloned() {
                if falling > 0.0 {
                    bounce(ctx, player, spring.speed);
                    let up = Tween::scale(vec2(1.0, 1.0)).from(vec2(0.8, 1.8)).seconds(0.4);
                    ctx.world.tween(thing, up.ease(Ease::ELASTIC_OUT));
                    ctx.audio.play(sounds.spring);
                }
            } else if ctx.world.get::<Checkpoint>(thing).is_some_and(|c| !c.reached) {
                checkpoint(ctx, player, thing, there);
            } else if let Some(door) = ctx.world.get::<Door>(thing).cloned() {
                ctx.audio.play(sounds.door);
                level::enter(ctx, &door.to);
                return;
            } else if ctx.world.has::<Hurts>(thing) {
                player::hurt(ctx, player, there);
            } else if enemies::is_enemy(&ctx.world, thing) {
                if from_above || dashing {
                    enemies::defeat(ctx, thing);
                    if from_above {
                        let speed = ctx.world.resource::<Numbers>().bounce_speed;
                        bounce(ctx, player, speed);
                    }
                } else {
                    player::hurt(ctx, player, there);
                }
            } else if ctx.world.has::<boss::Toad>(thing) {
                if falling > 30.0 && at.y < there.y - 12.0 {
                    boss::hit(ctx, thing);
                    bounce(ctx, player, 300.0);
                } else {
                    player::hurt(ctx, player, there);
                }
            }
        }
    }
}

/// Takes something: it goes, with sparks and a sound.
fn take(ctx: &mut Ctx, thing: Entity, at: Vec2, color: Color, sound: Sound) {
    ctx.world.despawn(thing);
    effects::sparkle(ctx, at, color, 8);
    ctx.audio.play(sound);
}

fn bounce(ctx: &mut Ctx, player: Entity, speed: f32) {
    if let Some(body) = ctx.world.get_mut::<d2::Character>(player) {
        body.velocity.y = -speed;
    }
    if let Some(player) = ctx.world.get_mut::<Player>(player) {
        player.falling = 0.0;
        player.dash_ready = true;
        player.rising = false; // letting go of jump doesn't shorten this
    }
    effects::squash(ctx, player, vec2(0.7, 1.3));
}

fn checkpoint(ctx: &mut Ctx, player: Entity, flag: Entity, at: Vec2) {
    ctx.world.insert(flag, Checkpoint { reached: true });
    if let Some(sprite) = ctx.world.get_mut::<d2::Sprite>(flag) {
        // The second picture of `art/flag.png`: the flag is up.
        sprite.region = Some(Rect::new(16.0, 0.0, 16.0, 16.0));
    }
    if let Some(player) = ctx.world.get_mut::<Player>(player) {
        player.home = Some(at);
    }
    ctx.world.resource_mut::<Run>().hearts = HEARTS;
    effects::sparkle(ctx, at, Color::hex(0xff8a4a), 14);
    let sound = ctx.world.resource::<Sounds>().checkpoint;
    ctx.audio.play(sound);
    saves::save(ctx);
    ctx.ui.toast("Saved");
}

/// The text of the sign the player stands at, at the bottom of the HUD.
fn show_hint(ctx: &mut Ctx) {
    let Some(hud) = ctx.ui.file_screen("ui/hud.json") else { return };
    let player = ctx.world.query::<(Entity, &d2::Transform)>().filter::<With<Player>>().single();
    let player = player.ok().map(|(e, t)| (e, t.position));
    let mut text = String::new();
    if let Some((player, at)) = player {
        let sign = near(ctx, player, at).into_iter().find_map(|e| ctx.world.get::<Hint>(e).cloned());
        text = sign.map_or(String::new(), |s| s.text);
    }
    for action in ["move", "jump", "dash"] {
        let key = ctx.input.action_glyphs(action).to_string();
        text = text.replace(&["{", action, "}"].concat(), &key);
    }
    ctx.ui.set(hud, "has_hint", !text.is_empty());
    ctx.ui.set(hud, "hint", text);
}
