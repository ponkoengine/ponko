//! The player: walking, dashing, aiming and shooting. The numbers are in
//! `assets/player.json`; save the file and the running game has them.

use ponko::attach::Attached;
use ponko::input::InputDevice;
use ponko::prelude::*;
use ponko::window::{Cursor, CursorIcon};
use serde::{Deserialize, Serialize};

use crate::effects::{self, Sounds};
use crate::{Run, Screen, shots};

/// `assets/player.json`: pixels, pixels a second and seconds.
#[derive(Clone, Serialize, Deserialize)]
pub struct Numbers {
    pub walk_speed: f32,
    pub acceleration: f32,
    pub dash_speed: f32,
    pub dash_seconds: f32,
    pub dash_again_seconds: f32,
    pub shot_speed: f32,
    pub shot_damage: u32,
    pub shots_a_second: f32,
    /// How much faster it shoots with the green book.
    pub rapid: f32,
    /// How long a book helps.
    pub book_seconds: f32,
    /// For how long nothing hurts after a hit.
    pub safe_seconds: f32,
}

#[derive(Component, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Player {
    /// Where it looks and shoots, one long.
    pub aim: Vec2,
    /// Seconds left of the two books.
    pub spread: f32,
    pub rapid: f32,
    dash: Cooldown,
    dashed: Recent,
    dash_way: Vec2,
    shot: Cooldown,
    safe: Cooldown,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            aim: Vec2::X,
            spread: 0.0,
            rapid: 0.0,
            dash: Cooldown::new(0.7),
            dashed: Recent::new(),
            dash_way: Vec2::X,
            shot: Cooldown::new(0.2),
            safe: Cooldown::new(1.2),
        }
    }
}

/// The staff in the player's hand, a part of its prefab.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
pub struct Staff {}

pub struct Players;

impl Plugin for Players {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::BeforePhysics, control.run_if(in_state(Screen::Playing)))
            .sim_system(pose)
            .system(pointer)
    }

    fn setup(&self, ctx: &mut Ctx) {
        ctx.assets.load_resource::<Numbers>(&mut ctx.world, "player.json");
        ctx.world.reflect_resource::<Numbers>();
    }
}

/// Where the player is, if there is one.
pub fn find(ctx: &mut Ctx) -> Option<(Entity, Vec2)> {
    let player = ctx.world.query::<(Entity, &d2::Transform)>().filter::<With<Player>>().single();
    player.ok().map(|(e, t)| (e, t.position))
}

/// Before the physics step: what the buttons do.
fn control(ctx: &mut Ctx) {
    if ctx.wipe_covers() {
        return;
    }
    let numbers = ctx.world.resource::<Numbers>().clone();
    let walk = ctx.input.action_axis2("move").clamp_length_max(1.0);
    let stick = ctx.input.action_axis2("aim");
    let mouse = ctx.input.last_device() == InputDevice::KeyboardMouse;
    let mouse = mouse.then(|| ctx.mouse_world());
    let shoot = ctx.input.action_down("shoot") || stick.length() > 0.3;
    let dash = ctx.input.action_pressed("dash");
    let (time, dt) = (&ctx.time, ctx.time.dt());
    let sounds = *ctx.world.resource::<Sounds>();

    let players = ctx.world.query::<(&mut Player, &mut d2::Velocity, &d2::Transform)>();
    let Ok((player, velocity, t)) = players.single() else {
        return;
    };
    let at = t.position;

    // Aiming: the stick or the arrow keys, else the mouse, else where it walks.
    if stick.length() > 0.3 {
        player.aim = stick.normalize();
    } else if let Some(mouse) = mouse {
        player.aim = (mouse - at).try_normalize().unwrap_or(player.aim);
    } else if walk.length() > 0.3 {
        player.aim = walk.normalize();
    }

    // Walking, and dashing where it walks.
    player.dash.set_seconds(numbers.dash_again_seconds);
    if dash && player.dash.try_use(time) {
        player.dash_way = walk.try_normalize().unwrap_or(player.aim);
        player.dashed.mark(time);
        ctx.audio.play(sounds.dash);
        ctx.later.run(move |ctx| effects::dust(ctx, at + vec2(0.0, 7.0), 8));
    }
    velocity.linear = if player.dashed.within(time, numbers.dash_seconds) {
        player.dash_way * numbers.dash_speed
    } else {
        velocity.linear.move_towards(walk * numbers.walk_speed, numbers.acceleration * dt)
    };

    // Shooting.
    player.spread = (player.spread - dt).max(0.0);
    player.rapid = (player.rapid - dt).max(0.0);
    let faster = if player.rapid > 0.0 { numbers.rapid } else { 1.0 };
    player.shot.set_seconds(1.0 / (numbers.shots_a_second * faster));
    if shoot && player.shot.try_use(time) {
        let angles: &[f32] = if player.spread > 0.0 { &[-0.22, 0.0, 0.22] } else { &[0.0] };
        for angle in angles {
            let way = Vec2::from_angle(*angle).rotate(player.aim);
            let (from, speed, damage) = (at + way * 12.0, way * numbers.shot_speed, numbers.shot_damage);
            ctx.later.run(move |ctx| shots::shoot(ctx, "prefabs/spark.json", from, speed, damage));
        }
        ctx.audio.play_ex(sounds.shoot, SoundParams::default().with_volume(0.35));
    }
}

/// One heart less, unless it was hurt a moment ago or dashes just now.
pub fn hurt(ctx: &mut Ctx, from: Vec2) {
    let numbers = ctx.world.resource::<Numbers>().clone();
    let players = ctx.world.query::<(Entity, &mut Player, &mut d2::Velocity, &d2::Transform)>();
    let Ok((e, player, velocity, t)) = players.single() else {
        return;
    };
    let at = t.position;
    player.safe.set_seconds(numbers.safe_seconds);
    if player.dashed.within(&ctx.time, numbers.dash_seconds + 0.05) || !player.safe.try_use(&ctx.time) {
        return;
    }
    velocity.linear = (at - from).normalize_or_zero() * 190.0;

    effects::blink(ctx, e, numbers.safe_seconds);
    effects::sparkle(ctx, at, Color::hex(0xff6a6a), 14);
    ctx.shake_camera(0.6);
    let sounds = *ctx.world.resource::<Sounds>();
    ctx.audio.play(sounds.hurt);
    let run = ctx.world.resource_mut::<Run>();
    run.hearts = run.hearts.saturating_sub(1);
    if run.hearts == 0 {
        ctx.audio.play(sounds.lose);
        ctx.push_state(Screen::Lost);
    }
}

/// Which clip its picture plays, and where the staff points.
fn pose(ctx: &mut Ctx) {
    let Ok((e, player, velocity)) = ctx.world.query::<(Entity, &Player, &d2::Velocity)>().single() else {
        return;
    };
    let (player, speed) = (player.clone(), velocity.linear.length());
    let mut parts = ctx
        .world
        .query::<(&mut Attached, &mut d2::Sprite, Option<&mut SpriteAnimator>, Option<&Staff>)>();
    for (hang, sprite, animator, staff) in parts.iter() {
        if hang.to != e {
            continue;
        }
        if staff.is_some() {
            hang.offset = player.aim * 6.0 + vec2(0.0, 3.0);
            hang.rotation = player.aim.to_angle();
        } else if let Some(animator) = animator {
            sprite.flip_x = player.aim.x < 0.0;
            animator.play(if player.dashed.within(&ctx.time, 0.15) {
                "dash"
            } else if speed > 10.0 {
                "walk"
            } else {
                "idle"
            });
        }
    }
}

/// A cross for the mouse while playing.
fn pointer(ctx: &mut Ctx) {
    let icon = if *ctx.state::<Screen>() == Screen::Playing { CursorIcon::Crosshair } else { CursorIcon::Default };
    // A phone has none.
    let _ = ctx.window.set_cursor(Cursor::System(icon));
}
