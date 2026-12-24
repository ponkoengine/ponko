//! Gems and keys to take, doors to open, and the way out.

use ponko::attach::Attached3D;
use ponko::d3::*;
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

use crate::effects::{self, Sounds};
use crate::player::Numbers;
use crate::{Run, Screen, guards, level, player};

/// What the player is here for. It is taken by walking up to it.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
pub struct Gem {}

/// Opens one locked door.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
pub struct DoorKey {}

#[derive(Component, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Door {
    pub locked: bool,
    pub open: bool,
}

/// The part of a door that turns.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
pub struct Leaf {}

/// The way out: it opens when every gem of the level is taken.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Exit {
    /// The next level; without one the game is won.
    #[field(asset = "level")]
    pub to: String,
}

/// Text for whoever comes near, at the bottom of the screen.
/// `[action=jump]` in it shows the button.
#[derive(Component, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Hint {
    pub text: String,
    pub within: f32,
}

impl Default for Hint {
    fn default() -> Self {
        Self {
            text: String::new(),
            within: 2.0,
        }
    }
}

pub struct Things;

impl Plugin for Things {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::AfterPhysics, take.run_if(in_state(Screen::Playing)))
            .add(Phase::AfterPhysics, open.run_if(in_state(Screen::Playing)))
            .system(show_hint)
    }
}

fn take(ctx: &mut Ctx) {
    let sounds = *ctx.world.resource::<Sounds>();
    if let Some((e, at)) = within_reach::<Gem>(ctx) {
        ctx.despawn_prefab(e);
        ctx.world.resource_mut::<Run>().gems += 1;
        effects::sparkle(ctx, at + Vec3::Y, Color::hex(0x7fe0ff), 26);
        ctx.audio.play(sounds.gem);
        let left = gems_left(ctx);
        ctx.ui.toast(match left {
            0 => "That is all of them. Now to the gate!".to_string(),
            1 => "One gem is left".to_string(),
            n => format!("{n} gems are left"),
        });
    }
    if let Some((e, at)) = within_reach::<DoorKey>(ctx) {
        ctx.despawn_prefab(e);
        ctx.world.resource_mut::<Run>().keys += 1;
        effects::sparkle(ctx, at + Vec3::Y, Color::hex(0xffd35a), 14);
        ctx.audio.play(sounds.key);
        ctx.ui.toast("A key");
    }
}

/// One of these, right where the player stands.
fn within_reach<T: Component>(ctx: &mut Ctx) -> Option<(Entity, Vec3)> {
    let (_, player) = player::find(ctx)?;
    let mut things = ctx.world.query::<(Entity, &Transform)>().filter::<With<T>>();
    let near = |at: Vec3| at.with_y(0.0).distance(player.with_y(0.0)) < 1.2 && (at.y - player.y).abs() < 1.5;
    let found = things.iter().find(|(_, t)| near(t.position));
    found.map(|(e, t)| (e, t.position))
}

fn gems_left(ctx: &mut Ctx) -> usize {
    ctx.world.query::<Entity>().filter::<With<Gem>>().iter().count()
}

fn show_hint(ctx: &mut Ctx) {
    let Some(hud) = ctx.ui.file_screen("ui/hud.json") else { return };
    let mut text = String::new();
    if let Some((_, player)) = player::find(ctx) {
        let mut hints = ctx.world.query::<(&Transform, &Hint)>();
        let near = hints.iter().find(|(t, hint)| t.position.distance(player) < hint.within);
        text = near.map_or(String::new(), |(_, hint)| hint.text.clone());
    }
    ctx.ui.set(hud, "has_hint", !text.is_empty());
    ctx.ui.set(hud, "hint", text);
}

/// What the player opens with the button "use".
fn open(ctx: &mut Ctx) {
    let used = ctx.events.read::<Used>().to_vec();
    let sounds = *ctx.world.resource::<Sounds>();
    for Used { by, thing, .. } in used {
        if let Some(door) = ctx.world.get::<Door>(thing).cloned() {
            if door.locked && ctx.world.resource::<Run>().keys == 0 {
                ctx.ui.toast("Locked");
                ctx.audio.play(sounds.locked);
                continue;
            }
            if door.locked {
                ctx.world.resource_mut::<Run>().keys -= 1;
            }
            let from = ctx.world.get::<Transform>(by).map_or(Vec3::ZERO, |t| t.position);
            turn(ctx, thing, !door.open, from);
            // Doors are not quiet.
            let at = ctx.world.get::<Transform>(thing).map_or(Vec3::ZERO, |t| t.position);
            let heard = ctx.world.resource::<Numbers>().step_heard;
            guards::hear(ctx, at, heard);
        } else if let Some(exit) = ctx.world.get::<Exit>(thing).cloned() {
            match gems_left(ctx) {
                0 if exit.to.is_empty() => {
                    ctx.audio.play(sounds.win);
                    level::win(ctx);
                }
                0 => {
                    ctx.audio.play(sounds.door);
                    level::enter(ctx, &exit.to);
                }
                n => {
                    ctx.ui.toast(format!("Not without the gems: {n} to go"));
                    ctx.audio.play(sounds.locked);
                }
            }
        }
    }
}

/// Opens or closes a door for somebody who stands at `from`: it swings away
/// from them.
fn turn(ctx: &mut Ctx, door: Entity, open: bool, from: Vec3) {
    let Some(t) = ctx.world.get::<Transform>(door).copied() else { return };
    if let Some(d) = ctx.world.get_mut::<Door>(door) {
        (d.open, d.locked) = (open, false);
    }
    if let Some(usable) = ctx.world.get_mut::<Usable>(door) {
        usable.text = if open { "Close" } else { "Open" }.into();
    }
    let mut leaves = ctx.world.query::<(Entity, &Attached3D)>().filter::<With<Leaf>>();
    let leaf = leaves.iter().find(|(_, to)| to.to == door).map(|(e, _)| e);
    if let Some(leaf) = leaf {
        let before = (from - t.position).dot(t.rotation * Vec3::Z) > 0.0;
        let angle = match (open, before) {
            (false, _) => 0.0,
            (true, true) => 1.75,
            (true, false) => -1.75,
        };
        let swing = Tween::rotate_to(Quat::from_rotation_y(angle)).seconds(0.45).ease(Ease::BACK_OUT);
        ctx.world.tween(leaf, swing.named("door"));
    }
    let sound = ctx.world.resource::<Sounds>().door;
    ctx.audio.play_at(sound, t.position, AudioSettings::default());
}

/// A guard at `from` opens the door it walks to, unless that is locked.
pub fn open_for_guard(ctx: &mut Ctx, from: Vec3, at: Vec3) {
    let mut doors = ctx.world.query::<(Entity, &Transform, &Door)>();
    let closed = doors
        .iter()
        .find(|(_, t, door)| !door.open && !door.locked && t.position.distance(at) < 1.3)
        .map(|(e, ..)| e);
    if let Some(door) = closed {
        turn(ctx, door, true, from);
    }
}
