//! The player: walking, crouching, jumping, looking around and getting hurt.
//! The numbers are in `assets/player.json`; save the file and the running
//! game has them.

use ponko::camera::damp;
use ponko::d3::*;
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

use crate::effects::Sounds;
use crate::{Run, Screen};

/// `assets/player.json`: metres, metres a second and seconds.
#[derive(Clone, Serialize, Deserialize)]
pub struct Numbers {
    pub walk_speed: f32,
    pub crouch_speed: f32,
    pub acceleration: f32,
    pub jump_speed: f32,
    pub height: f32,
    pub crouch_height: f32,
    /// How far one step goes.
    pub step_length: f32,
    /// How far away a step is heard, on stone.
    pub step_heard: f32,
    pub crouch_step_heard: f32,
    pub throw_speed: f32,
    /// How far away something thrown is heard.
    pub throw_heard: f32,
    /// For how long nobody hurts the player again.
    pub safe_seconds: f32,
}

#[derive(Component, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Player {
    pub crouches: bool,
    pub torch: bool,
    safe: Cooldown,
    hurt: Recent,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            crouches: false,
            torch: true,
            safe: Cooldown::new(2.0),
            hurt: Recent::new(),
        }
    }
}

pub struct Players;

impl Plugin for Players {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::BeforePhysics, control.run_if(in_state(Screen::Playing)))
            .on_level(open_eyes)
            .system(look)
            .system(show_hurt)
    }

    fn setup(&self, ctx: &mut Ctx) {
        ctx.assets.load_resource::<Numbers>(&mut ctx.world, "player.json");
        ctx.world.reflect_resource::<Numbers>();
    }
}

/// Where the player's feet are, if there is one.
pub fn find(ctx: &mut Ctx) -> Option<(Entity, Vec3)> {
    let player = ctx.world.query::<(Entity, &Transform)>().filter::<With<Player>>().single();
    player.ok().map(|(e, t)| (e, t.position))
}

/// A level begins with a look where the player in it looks.
fn open_eyes(ctx: &mut Ctx, level: &LevelBegan) {
    if level.why == LevelWhy::Reloaded {
        return; // It was saved in the editor, and the game goes on.
    }
    let Ok(player) = ctx.world.query::<&Transform>().filter::<With<Player>>().single() else { return };
    let front = player.rotation * Vec3::Z;
    let yaw = (-front.x).atan2(-front.z);
    ctx.world.insert_resource(FirstPersonCamera { yaw, ..Default::default() });
}

/// The view: turned by the mouse, the right stick or a finger.
fn look(ctx: &mut Ctx) {
    let playing = *ctx.state::<Screen>() == Screen::Playing;
    ctx.input.capture_mouse(playing);
    let Ok(body) = ctx.world.query::<&Character>().filter::<With<Player>>().single() else {
        // The title's camera is in its level.
        ctx.world.remove_resource::<FirstPersonCamera>();
        return;
    };
    let height = body.height - 0.15;
    let dt = ctx.time.frame_dt();
    let eyes = ctx.world.resource_mut::<FirstPersonCamera>();
    eyes.height = damp(eyes.height, height, 0.05, dt);
    if playing {
        eyes.look_input(&ctx.input);
    }
}

/// Before the physics step: what the buttons do.
fn control(ctx: &mut Ctx) {
    if ctx.wipe_covers() {
        return;
    }
    let Some(eyes) = ctx.world.get_resource::<FirstPersonCamera>().copied() else { return };
    let numbers = ctx.world.resource::<Numbers>().clone();
    let wish = eyes.walk_direction(ctx.input.action_axis2("move"));
    let crouch = ctx.input.action_pressed("crouch");
    let jump = ctx.input.action_pressed("jump");
    let torch = ctx.input.action_pressed("torch");
    let dt = ctx.time.dt();

    let players = ctx.world.query::<(&mut Player, &mut Character, &mut Transform)>();
    let Ok((player, body, t)) = players.single() else {
        return;
    };
    if crouch {
        player.crouches = !player.crouches;
    }
    if torch {
        player.torch = !player.torch;
    }
    // Where there is no room to stand up, the engine keeps it low.
    body.height = if player.crouches { numbers.crouch_height } else { numbers.height };
    let low = player.crouches || body.cramped;
    let speed = if low { numbers.crouch_speed } else { numbers.walk_speed };
    let ground = body.velocity.with_y(0.0).move_towards(wish * speed, numbers.acceleration * dt);
    body.velocity = ground.with_y(body.velocity.y);
    if jump && body.grounded {
        // Out of a crouch it only stands up.
        if low {
            player.crouches = false;
        } else {
            body.velocity.y = numbers.jump_speed;
        }
    }
    t.rotation = Quat::from_rotation_y(eyes.yaw + std::f32::consts::PI);

    if torch {
        let sound = ctx.world.resource::<Sounds>().torch;
        ctx.audio.play(sound);
    }
    ctx.world.resource_mut::<Run>().seconds += dt;
}

/// One heart less, unless it was hurt a moment ago.
pub fn hurt(ctx: &mut Ctx, from: Vec3) {
    let safe_seconds = ctx.world.resource::<Numbers>().safe_seconds;
    let players = ctx.world.query::<(&mut Player, &mut Character, &Transform)>();
    let Ok((player, body, t)) = players.single() else {
        return;
    };
    player.safe.set_seconds(safe_seconds);
    if !player.safe.try_use(&ctx.time) {
        return;
    }
    player.hurt.mark(&ctx.time);
    let away = (t.position - from).with_y(0.0).normalize_or_zero();
    body.velocity = away * 9.0 + Vec3::Y * 2.5;

    let sounds = *ctx.world.resource::<Sounds>();
    let run = ctx.world.resource_mut::<Run>();
    run.hearts = run.hearts.saturating_sub(1);
    let lost = run.hearts == 0;
    ctx.shake_camera(0.7);
    ctx.audio.play(sounds.hurt);
    if lost {
        ctx.audio.play(sounds.lose);
        ctx.push_state(Screen::Lost);
    }
}

/// The screen is red for a moment.
fn show_hurt(ctx: &mut Ctx) {
    let Some(hud) = ctx.ui.file_screen("ui/hud.json") else { return };
    let playing = *ctx.state::<Screen>() == Screen::Playing;
    let player = ctx.world.query::<&Player>().single();
    let red = playing && player.is_ok_and(|player| player.hurt.within(&ctx.time, 0.15));
    ctx.ui.set(hud, "hurt", red);
}
