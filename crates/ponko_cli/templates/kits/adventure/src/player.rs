//! The player: walking, rolling, the sword and getting hurt. The numbers are
//! in `assets/player.json`; save the file and the running game has them.

use ponko::anim::CharacterAnimator;
use ponko::d3::*;
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

use crate::effects::{self, Sounds};
use crate::{HEARTS, Run, Screen, enemies};

/// `assets/player.json`: metres, metres a second and seconds.
#[derive(Clone, Serialize, Deserialize)]
pub struct Numbers {
    pub run_speed: f32,
    pub acceleration: f32,
    pub roll_speed: f32,
    pub roll_seconds: f32,
    pub roll_again_seconds: f32,
    /// How long one swing takes, and when in it the sword hits.
    pub swing_seconds: f32,
    pub hit_after: f32,
    pub reach: f32,
    pub damage: u32,
    pub step_forward: f32,
    /// What a potion gives.
    pub potion_hearts: u32,
    /// For how long nothing hurts after a hit.
    pub safe_seconds: f32,
    pub camera_distance: f32,
}

#[derive(Component, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Player {
    /// Seconds since the swing began; `None` when the sword rests.
    swing: Option<f32>,
    /// Which swing of a row it is: the second one hits harder.
    pub second: bool,
    /// The button was pressed again during the swing.
    again: bool,
    rolled: Recent,
    roll: Cooldown,
    way: Vec3,
    safe: Cooldown,
    thrown: Recent,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            swing: None,
            second: false,
            again: false,
            rolled: Recent::new(),
            roll: Cooldown::new(0.7),
            way: Vec3::Z,
            safe: Cooldown::new(1.0),
            thrown: Recent::new(),
        }
    }
}

pub struct Players;

impl Plugin for Players {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::BeforePhysics, control.run_if(in_state(Screen::Playing)))
            .add(Phase::AfterPhysics, swing.run_if(in_state(Screen::Playing)))
            .sim_system(pose)
            .on_level(look_ahead)
            .system(look)
    }

    fn setup(&self, ctx: &mut Ctx) {
        ctx.assets.load_resource::<Numbers>(&mut ctx.world, "player.json");
        ctx.world.reflect_resource::<Numbers>();
        ctx.world.insert_resource(ThirdPersonCamera {
            pitch: -0.32,
            // Keeps out of the leaves of trees. Smaller than the player, who
            // may stand at a wall.
            collision_radius: 0.3,
            // With a wall behind the player it rises over the big helmet.
            over_head: 2.0,
            // Under a low ceiling that helmet would fill the view: not drawn.
            hide_within: 1.4,
            // Behind the player again, for who has only a stick or the keys.
            behind: Some(Behind::default()),
            ..Default::default()
        });
    }
}

/// Where the player is, if there is one.
pub fn find(ctx: &mut Ctx) -> Option<(Entity, Vec3)> {
    let player = ctx.world.query::<(Entity, &Transform)>().filter::<With<Player>>().single();
    player.ok().map(|(e, t)| (e, t.position))
}

/// A level begins with the camera behind the player.
fn look_ahead(ctx: &mut Ctx, level: &LevelBegan) {
    if level.why == LevelWhy::Reloaded {
        return; // It was saved in the editor, and the game goes on.
    }
    let Ok(player) = ctx.world.query::<&Transform>().filter::<With<Player>>().single() else { return };
    let front = player.rotation * Vec3::Z;
    let camera = ctx.world.resource_mut::<ThirdPersonCamera>();
    camera.yaw = (-front.x).atan2(-front.z);
    camera.snap();
}

/// The camera: turned by the mouse, the right stick or a finger.
fn look(ctx: &mut Ctx) {
    let playing = *ctx.state::<Screen>() == Screen::Playing;
    ctx.input.capture_mouse(playing);
    let distance = ctx.world.resource::<Numbers>().camera_distance;
    let camera = ctx.world.resource_mut::<ThirdPersonCamera>();
    camera.distance = distance;
    if playing {
        camera.look_input(&ctx.input);
    }
}

/// Before the physics step: what the buttons do.
fn control(ctx: &mut Ctx) {
    if ctx.wipe_covers() {
        return;
    }
    if ctx.input.action_pressed("drink") {
        drink(ctx);
    }
    let numbers = ctx.world.resource::<Numbers>().clone();
    let stick = ctx.input.action_axis2("move");
    let (attack, roll) = (ctx.input.action_pressed("attack"), ctx.input.action_pressed("roll"));
    let wish = ctx.world.resource::<ThirdPersonCamera>().walk_direction(stick);
    let (time, dt) = (&ctx.time, ctx.time.dt());
    let sounds = *ctx.world.resource::<Sounds>();
    ctx.world.resource_mut::<Run>().seconds += dt;

    let players = ctx.world.query::<(&mut Player, &mut Character, &mut Transform)>();
    let Ok((player, body, t)) = players.single() else {
        return;
    };
    let front = t.rotation * Vec3::Z;

    player.roll.set_seconds(numbers.roll_again_seconds);
    if roll && body.grounded && player.roll.try_use(time) {
        player.rolled.mark(time);
        player.way = wish.try_normalize().unwrap_or(front);
        player.swing = None;
        let at = t.position;
        ctx.audio.play(sounds.roll);
        ctx.later.run(move |ctx| effects::dust(ctx, at, 10));
    }
    let rolling = player.rolled.within(time, numbers.roll_seconds);
    let swings = attack && !rolling && player.swing.is_none();
    if swings {
        (player.swing, player.second, player.again) = (Some(0.0), false, false);
        ctx.audio.play(sounds.swing);
    } else if attack && !rolling {
        player.again = true;
    }

    // Along the ground; falling stays as it is.
    let ground = body.velocity.with_y(0.0);
    let ground = if rolling {
        t.turn_towards(player.way, 25.0 * dt);
        player.way * numbers.roll_speed
    } else if player.thrown.within(time, 0.2) {
        ground
    } else if player.swing.is_some() {
        t.turn_towards(wish, 5.0 * dt);
        ground.move_towards(wish * numbers.run_speed * 0.25, 60.0 * dt)
    } else {
        t.turn_towards(wish, 14.0 * dt);
        ground.move_towards(wish * numbers.run_speed, numbers.acceleration * dt)
    };
    body.velocity = ground.with_y(body.velocity.y);
    if swings {
        body.velocity += front * numbers.step_forward;
    }
}

/// The sword on its way: it hits once, and a second swing may follow.
fn swing(ctx: &mut Ctx) {
    let numbers = ctx.world.resource::<Numbers>().clone();
    let sound = ctx.world.resource::<Sounds>().swing;
    let dt = ctx.time.dt();
    let Ok((player, body, t)) = ctx.world.query::<(&mut Player, &mut Character, &Transform)>().single() else {
        return;
    };
    let Some(before) = player.swing else { return };
    let now = before + dt;
    player.swing = Some(now);
    let front = t.rotation * Vec3::Z;
    let (at, second) = (t.position, player.second);
    let hits = before < numbers.hit_after && now >= numbers.hit_after;
    if now >= numbers.swing_seconds {
        let again = player.again && !second;
        (player.swing, player.second, player.again) = (again.then_some(0.0), again, false);
        if again {
            body.velocity += front * numbers.step_forward;
            ctx.audio.play(sound);
        }
    }
    if hits {
        effects::slash(ctx, at + Vec3::Y * 1.1 + front * 1.1, front);
        let damage = if second { numbers.damage * 2 } else { numbers.damage };
        enemies::strike(ctx, at, front, numbers.reach, damage);
    }
}

/// Some hearts less, unless it was hurt a moment ago or rolls just now.
pub fn hurt(ctx: &mut Ctx, from: Vec3, hearts: u32) {
    let numbers = ctx.world.resource::<Numbers>().clone();
    let left = ctx.world.resource::<Run>().hearts.saturating_sub(hearts);
    let players = ctx.world.query::<(&mut Player, &mut Character, &Transform, &mut CharacterAnimator)>();
    let Ok((player, body, t, anim)) = players.single() else {
        return;
    };
    player.safe.set_seconds(numbers.safe_seconds);
    if player.rolled.within(&ctx.time, numbers.roll_seconds) || !player.safe.try_use(&ctx.time) {
        return;
    }
    player.thrown.mark(&ctx.time);
    player.swing = None;
    let away = (t.position - from).with_y(0.0).normalize_or_zero();
    body.velocity = away * 7.0 + Vec3::Y * 2.0;
    let at = t.position + Vec3::Y * 1.2;
    if left == 0 {
        anim.play_once("die").hold();
    } else {
        anim.play_once("hurt");
    }

    ctx.world.resource_mut::<Run>().hearts = left;
    let sounds = *ctx.world.resource::<Sounds>();
    if left == 0 {
        ctx.audio.play(sounds.lose);
        ctx.push_state(Screen::Lost);
    }
    effects::sparkle(ctx, at, Color::hex(0xff5a4a), 18);
    ctx.shake_camera(0.5);
    ctx.audio.play(sounds.hurt);
}

fn drink(ctx: &mut Ctx) {
    let heals = ctx.world.resource::<Numbers>().potion_hearts;
    let run = ctx.world.resource_mut::<Run>();
    if run.potions == 0 || run.hearts == HEARTS {
        return;
    }
    run.potions -= 1;
    run.hearts = (run.hearts + heals).min(HEARTS);
    let sound = ctx.world.resource::<Sounds>().heart;
    ctx.audio.play(sound);
    if let Some((_, at)) = find(ctx) {
        effects::sparkle(ctx, at + Vec3::Y, Color::hex(0x7ee08a), 24);
    }
}

/// Which clip it plays.
fn pose(ctx: &mut Ctx) {
    let numbers = ctx.world.resource::<Numbers>().clone();
    let time = &ctx.time;
    let Ok((player, body, anim)) = ctx.world.query::<(&Player, &Character, &mut CharacterAnimator)>().single() else {
        return;
    };
    let speed = body.velocity.with_y(0.0).length();
    anim.play(if !body.grounded && body.velocity.y < -4.0 {
        "fall"
    } else if speed > numbers.run_speed * 0.55 {
        "run"
    } else if speed > 0.3 {
        "walk"
    } else {
        "idle"
    });
    anim.match_speed("run", speed, 5.6);
    anim.match_speed("walk", speed, 2.2);
    // The sword is faster than the clips were made.
    anim.match_speed("attack", 2.0, 1.0);
    anim.match_speed("attack_2", 2.0, 1.0);
    if player.swing == Some(0.0) {
        let clip = if player.second { "attack_2" } else { "attack" };
        anim.play_once(clip);
    }
    if player.rolled.within(time, 0.01) {
        anim.play_once("dodge");
    }
}
