//! The player: running, jumping, climbing walls and dashing. The numbers are
//! in `assets/player.json`; save the file and the running game has them.

use ponko::attach::Attached;
use ponko::math::FloatExt;
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

use crate::effects::{self, Sounds};
use crate::{Run, Screen};

/// `assets/player.json`: pixels, pixels a second and seconds.
#[derive(Clone, Serialize, Deserialize)]
pub struct Numbers {
    pub run_speed: f32,
    pub ground_acceleration: f32,
    pub air_acceleration: f32,
    pub jump_speed: f32,
    /// How many more jumps it has in the air.
    pub air_jumps: u32,
    /// What is left of the way up when the jump button is let go.
    pub short_jump: f32,
    /// How much faster it falls than it rises.
    pub fall_gravity: f32,
    pub wall_slide_speed: f32,
    pub wall_jump_push: f32,
    pub dash_speed: f32,
    pub dash_seconds: f32,
    pub dash_again_seconds: f32,
    /// How high it hops off an enemy.
    pub bounce_speed: f32,
    /// For how long nothing hurts after a hit.
    pub safe_seconds: f32,
}

#[derive(Component, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Player {
    /// 1 looks right, -1 left.
    pub facing: f32,
    /// Where it comes back after a fall: the start, or the last checkpoint.
    pub home: Option<Vec2>,
    /// How fast it fell before this tick: who falls on an enemy defeats it.
    pub falling: f32,
    dash: Cooldown,
    pub dash_ready: bool,
    air_jumps: u32,
    dashed: Recent,
    on_wall: Recent,
    wall: f32,
    pushed_off: Recent,
    /// Rises from a jump, which is lower if the button is let go.
    pub rising: bool,
    safe: Cooldown,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            facing: 1.0,
            home: None,
            falling: 0.0,
            dash: Cooldown::new(0.4),
            dash_ready: true,
            air_jumps: 0,
            dashed: Recent::new(),
            on_wall: Recent::new(),
            wall: 0.0,
            pushed_off: Recent::new(),
            rising: false,
            safe: Cooldown::new(1.4),
        }
    }
}

impl Player {
    pub fn is_dashing(&self, time: &Time) -> bool {
        self.dashed.within(time, 0.2)
    }
}

pub struct Players;

impl Plugin for Players {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::BeforePhysics, control.run_if(in_state(Screen::Playing)))
            .add(Phase::AfterPhysics, land.run_if(in_state(Screen::Playing)))
            .sim_system(pose)
    }

    fn setup(&self, ctx: &mut Ctx) {
        ctx.assets.load_resource::<Numbers>(&mut ctx.world, "player.json");
        ctx.world.reflect_resource::<Numbers>();
    }
}

/// Before the physics step: what the buttons do to the body.
fn control(ctx: &mut Ctx) {
    if ctx.wipe_covers() {
        return;
    }
    let numbers = ctx.world.resource::<Numbers>().clone();
    let stick = ctx.input.action_axis2("move");
    let jump = ctx.input.action_pressed("jump");
    let hold = ctx.input.action_down("jump");
    let dash = ctx.input.action_pressed("dash");
    let steer = if stick.x.abs() > 0.3 { stick.x.signum() } else { 0.0 };

    let sounds = *ctx.world.resource::<Sounds>();
    let time = &ctx.time;
    let dt = time.dt();
    let mut players = ctx.world.query::<(Entity, &mut Player, &mut d2::Character, &d2::Transform)>();
    for (e, player, body, t) in players.iter() {
        // Down and jump: through a plank.
        if stick.y > 0.6 && jump && ctx.physics.drop_through(e) {
            continue;
        }
        let at = t.position;
        player.home.get_or_insert(at);
        if body.grounded {
            player.dash_ready = true;
            player.air_jumps = numbers.air_jumps;
        }

        // The dash goes straight on, without falling.
        player.dash.set_seconds(numbers.dash_again_seconds);
        if dash && player.dash_ready && player.dash.try_use(time) {
            player.dash_ready = false;
            player.dashed.mark(time);
            ctx.audio.play(sounds.dash);
            ctx.later.run(move |ctx| effects::dust(ctx, at, 6));
        }
        if player.dashed.within(time, numbers.dash_seconds) {
            body.velocity = vec2(player.facing * numbers.dash_speed, 0.0);
            body.gravity_scale = 0.0;
            continue;
        }

        // Running. After a jump off a wall the stick waits for a moment.
        if !player.pushed_off.within(time, 0.12) {
            let acceleration = if body.grounded { numbers.ground_acceleration } else { numbers.air_acceleration };
            body.velocity.x = body.velocity.x.move_towards(steer * numbers.run_speed, acceleration * dt);
            if steer != 0.0 {
                player.facing = steer;
            }
        }

        // Pressed against a wall it slides down slowly.
        if !body.grounded && body.wall != 0.0 && steer == body.wall && body.velocity.y > 0.0 {
            player.wall = body.wall;
            player.on_wall.mark(time);
            body.velocity.y = body.velocity.y.min(numbers.wall_slide_speed);
        }
        let mut puff = None;
        if jump && player.on_wall.within(time, 0.12) && !body.grounded {
            body.velocity = vec2(-player.wall * numbers.wall_jump_push, -numbers.jump_speed);
            player.facing = -player.wall;
            player.pushed_off.mark(time);
            player.on_wall.clear();
            player.rising = true;
            puff = Some(at + vec2(player.wall * 5.0, 4.0));
        } else if jump && !body.grounded && body.coyote_left <= 0.0 && player.air_jumps > 0 {
            player.air_jumps -= 1;
            body.velocity.y = -numbers.jump_speed;
            player.rising = true;
            puff = Some(at + vec2(0.0, 7.0));
        } else if jump {
            // Also just before it lands, and just after it left the ground.
            body.jump(numbers.jump_speed);
            player.rising = true;
        }
        // Letting go early makes a small jump.
        if player.rising && !hold && body.velocity.y < 0.0 {
            body.velocity.y *= numbers.short_jump;
            player.rising = false;
        }
        body.gravity_scale = if body.velocity.y > 0.0 { numbers.fall_gravity } else { 1.0 };
        player.falling = body.velocity.y;
        if let Some(at) = puff {
            ctx.audio.play(sounds.jump);
            ctx.later.run(move |ctx| effects::dust(ctx, at, 5));
        }
    }
}

/// After the step: dust and sounds of jumping and landing, and falls out of
/// the level.
fn land(ctx: &mut Ctx) {
    ctx.world.resource_mut::<Run>().seconds += ctx.time.dt();
    let level = ctx.world.get_resource::<LevelLook>().and_then(|look| look.camera_2d.bounds);
    let bottom = level.map_or(f32::MAX, |b| b.max.y);
    let sounds = *ctx.world.resource::<Sounds>();
    ctx.world
        .query::<(Entity, &d2::Transform, &d2::Character, &Player)>()
        .for_each(|(e, t, body, player)| {
            // Dust under the feet needs all of `ctx`, which the query has.
            let feet = t.position + vec2(0.0, 7.0);
            if body.jumped {
                ctx.audio.play(sounds.jump);
                ctx.later.run(move |ctx| {
                    effects::squash(ctx, e, vec2(0.75, 1.25));
                    effects::dust(ctx, feet, 4);
                });
            }
            if body.landed && player.falling > 80.0 {
                ctx.later.run(move |ctx| {
                    effects::squash(ctx, e, vec2(1.3, 0.7));
                    effects::dust(ctx, feet, 7);
                });
            }
            if t.position.y > bottom + 24.0 {
                let home = player.home.unwrap_or(t.position);
                ctx.later.run(move |ctx| fall_out(ctx, e, home));
            }
        });
}

/// Hurt and back where it was safe.
fn fall_out(ctx: &mut Ctx, e: Entity, home: Vec2) {
    if let Some(player) = ctx.world.get_mut::<Player>(e) {
        player.safe.reset();
    }
    hurt(ctx, e, home);
    if let Some(t) = ctx.world.get_mut::<d2::Transform>(e) {
        t.position = home;
    }
    if let Some(body) = ctx.world.get_mut::<d2::Character>(e) {
        body.velocity = Vec2::ZERO;
    }
}

/// One heart less, unless it was hurt a moment ago. It is thrown away from
/// `from`.
pub fn hurt(ctx: &mut Ctx, e: Entity, from: Vec2) {
    let safe_seconds = ctx.world.resource::<Numbers>().safe_seconds;
    let mut found = ctx.world.query::<(&mut Player, &mut d2::Character, &d2::Transform)>();
    let Some((player, body, t)) = found.get(e) else { return };
    player.safe.set_seconds(safe_seconds);
    if !player.safe.try_use(&ctx.time) {
        return;
    }
    let at = t.position;
    let away = if at.x < from.x { -1.0 } else { 1.0 };
    body.velocity = vec2(away * 130.0, -190.0);
    body.gravity_scale = 1.0;
    player.rising = false;
    player.pushed_off.mark(&ctx.time);

    effects::blink(ctx, e, safe_seconds);
    effects::sparkle(ctx, at, Color::hex(0xff6a6a), 12);
    ctx.shake_camera(0.5);
    let sounds = *ctx.world.resource::<Sounds>();
    ctx.audio.play(sounds.hurt);
    let run = ctx.world.resource_mut::<Run>();
    run.hearts = run.hearts.saturating_sub(1);
    if run.hearts == 0 {
        ctx.audio.play(sounds.lose);
        ctx.push_state(Screen::Lost);
    }
}

/// Which clip its picture plays, and which way it looks. The picture is an
/// entity of its own, so squashing it doesn't change the body.
fn pose(ctx: &mut Ctx) {
    let time = &ctx.time;
    let mut poses = Vec::new();
    for (e, player, body) in ctx.world.query::<(Entity, &Player, &d2::Character)>().iter() {
        let clip = if player.dashed.within(time, 0.16) {
            "dash"
        } else if player.on_wall.within(time, 0.05) {
            "slide"
        } else if !body.grounded {
            if body.velocity.y < 0.0 { "jump" } else { "fall" }
        } else if body.velocity.x.abs() > 12.0 {
            "run"
        } else {
            "idle"
        };
        poses.push((e, player.facing < 0.0, clip));
    }
    let mut pictures = ctx.world.query::<(&Attached, &mut d2::Sprite, &mut SpriteAnimator)>();
    for (hangs, sprite, animator) in pictures.iter() {
        if let Some((_, left, clip)) = poses.iter().find(|(e, ..)| *e == hangs.to) {
            sprite.flip_x = *left;
            animator.play(clip);
        }
    }
}
