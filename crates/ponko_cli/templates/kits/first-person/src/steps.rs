//! Footsteps: each ground sounds in its own way and carries another
//! distance. What a floor is made of is in its prefab.

use ponko::d3::*;
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

use crate::effects::Sounds;
use crate::player::Numbers;
use crate::{Player, Screen, guards};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, Describe)]
pub enum Material {
    #[default]
    Stone,
    /// Old boards: everybody hears it.
    Wood,
    /// Swallows nearly every sound.
    Earth,
}

impl Material {
    /// How far a step carries, against one on stone.
    fn carries(self) -> f32 {
        match self {
            Self::Stone => 1.0,
            Self::Wood => 1.7,
            Self::Earth => 0.35,
        }
    }
}

/// On a floor.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Ground {
    pub of: Material,
}

/// How far the player has walked since the last step, and which foot is next.
#[derive(Default)]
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

    let ground = ground.and_then(|e| ctx.world.get::<Ground>(e)).cloned().unwrap_or_default();
    let sounds = ctx.world.resource::<Sounds>();
    let sound = match ground.of {
        Material::Stone => sounds.stone[foot],
        Material::Wood => sounds.wood[foot],
        Material::Earth => sounds.earth[foot],
    };
    let (heard, volume) = match (lands, crouches) {
        (true, _) => (numbers.step_heard * 1.4, 1.0),
        (false, true) => (numbers.crouch_step_heard, 0.25),
        (false, false) => (numbers.step_heard, 0.7),
    };
    ctx.audio.play_ex(sound, SoundParams::default().with_volume(volume));
    guards::hear(ctx, at, heard * ground.of.carries());
}
