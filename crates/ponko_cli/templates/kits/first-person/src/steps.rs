//! Footsteps: each ground sounds in its own way and carries another
//! distance. What a floor is made of is the `Surface` in its prefab.

use ponko::d3::*;
use ponko::prelude::*;

use crate::effects::Sounds;
use crate::player::Numbers;
use crate::{Player, Screen, guards};

/// How far the player has walked since the last step, and which foot is next.
#[derive(Clone, Default)]
struct Walked {
    metres: f32,
    left: bool,
    in_the_air: bool,
}

pub struct Steps;

impl Plugin for Steps {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::AfterPhysics, steps.run_if(in_state(Screen::Playing)))
    }

    fn setup(&self, ctx: &mut Ctx) {
        ctx.world.insert_resource(Walked::default());
        ctx.world.snapshot_resource::<Walked>();
    }
}

fn steps(ctx: &mut Ctx) {
    let numbers = ctx.world.resource::<Numbers>().clone();
    let dt = ctx.time.dt();
    let Ok((player, body, t)) = ctx.world.query::<(&Player, &Character, &Transform)>().single() else {
        return;
    };
    let (at, speed, crouches) = (t.position, body.velocity.with_y(0.0).length(), player.crouches);
    let (grounded, ground) = (body.grounded, body.ground);
    let walked = ctx.world.resource_mut::<Walked>();
    let lands = grounded && walked.in_the_air;
    walked.in_the_air = !grounded;
    if grounded {
        walked.metres += speed * dt;
    }
    // Coming down from a jump is a step too, a loud one.
    if !lands && walked.metres < numbers.step_length {
        return;
    }
    walked.metres = 0.0;
    walked.left = !walked.left;
    let foot = usize::from(walked.left);

    let sounds = ctx.world.resource::<Sounds>();
    // Which sound, and how far it carries against a step on stone. A ground
    // of your own is a line more.
    let (sound, carries) = match ground.map_or("", |g| g.surface.as_str()) {
        // Old boards: everybody hears them.
        "wood" => (sounds.wood[foot], 1.7),
        // Swallows nearly every sound.
        "earth" => (sounds.earth[foot], 0.35),
        _ => (sounds.stone[foot], 1.0),
    };
    let (heard, volume) = match (lands, crouches) {
        (true, _) => (numbers.step_heard * 1.4, 1.0),
        (false, true) => (numbers.crouch_step_heard, 0.25),
        (false, false) => (numbers.step_heard, 0.7),
    };
    ctx.audio.play_ex(sound, SoundParams::default().with_volume(volume));
    guards::hear(ctx, at, heard * carries);
}
