//! The player: walking and looking around.

// ANCHOR: player
use ponko::anim::CharacterAnimator;
use ponko::d3::*;
use ponko::prelude::*;

use super::Screen;
use super::parts::Player;

/// Metres a second.
const SPEED: f32 = 5.0;

pub struct Players;

impl Plugin for Players {
    fn build(&self, game: Game) -> Game {
        game.on_level(look_ahead)
            .system(look)
            .add(Phase::BeforePhysics, walk.run_if(in_state(Screen::Playing)))
    }

    fn setup(&self, ctx: &mut Ctx) {
        ctx.world.insert_resource(ThirdPersonCamera {
            pitch: -0.3,
            distance: 7.0,
            // Behind the player again, for who has no hand for the mouse.
            behind: Some(Behind::default()),
            ..default()
        });
    }
}

/// A level begins with the camera behind the player, not on the way there.
fn look_ahead(ctx: &mut Ctx, _: &LevelBegan) {
    let players = ctx.world.query::<&Transform>().filter::<With<Player>>().single();
    let Ok(front) = players.map(|t| t.rotation * Vec3::Z) else {
        return;
    };
    let camera = ctx.world.resource_mut::<ThirdPersonCamera>();
    camera.yaw = (-front.x).atan2(-front.z);
    camera.snap();
}

/// The camera, turned by the mouse, the right stick or a finger. The engine
/// keeps it behind the `CameraTarget` and in front of walls.
fn look(ctx: &mut Ctx) {
    let playing = *ctx.state::<Screen>() == Screen::Playing;
    ctx.input.capture_mouse(playing);
    if playing {
        let camera = ctx.world.resource_mut::<ThirdPersonCamera>();
        camera.look_input(&ctx.input);
    }
}

fn walk(ctx: &mut Ctx) {
    let stick = ctx.input.action_axis2("move");
    let wish = ctx.world.resource::<ThirdPersonCamera>().walk_direction(stick);
    let dt = ctx.time.dt();
    let players = ctx
        .world
        .query::<(&mut Character, &mut Transform, &mut CharacterAnimator)>();
    let Ok((body, t, anim)) = players.filter::<With<Player>>().single() else {
        return;
    };
    body.velocity = (wish * SPEED).with_y(body.velocity.y); // falling stays as it is
    t.turn_towards(wish, 12.0 * dt);
    anim.play(if wish == Vec3::ZERO { "idle" } else { "walk" });
    anim.match_speed("walk", SPEED, 2.0);
}
// ANCHOR_END: player
