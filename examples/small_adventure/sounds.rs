//! What makes it feel good and changes no rule: sounds and sparks.

// ANCHOR: sounds
use ponko::audio::{Quantize, Song};
use ponko::d3::*;
use ponko::particles::ParticleGradient;
use ponko::prelude::*;

use super::Happened;

/// Every sound, loaded once.
#[derive(Resource, Clone, Copy)]
#[resource(no_reflect)] // no save needs it
struct Loaded {
    pulse: Sound,
    took: Sound,
    gate: Sound,
    locked: Sound,
    hit: Sound,
    hurt: Sound,
}

pub struct Sounds;

impl Plugin for Sounds {
    fn build(&self, game: Game) -> Game {
        game.sim_system(play)
    }

    fn setup(&self, ctx: &mut Ctx) {
        let mut load = |name: &str| ctx.audio.load_sound(&format!("shard_grove/sounds/{name}.ogg"));
        let loaded = Loaded {
            pulse: load("pulse"),
            took: load("shard"),
            gate: load("gate"),
            locked: load("select"),
            hit: load("crawler"),
            hurt: load("hurt"),
        };
        ctx.world.insert_resource(loaded);
        let wind = ctx.audio.load_stream("shard_grove/sounds/wind.ogg");
        ctx.audio.play_music(Song::new(wind).volume(0.4), 1.0, Quantize::Now);
    }
}

fn play(ctx: &mut Ctx) {
    let sounds = *ctx.world.resource::<Loaded>();
    let glow = ctx.gfx.load_texture("shape:glow");
    for happened in ctx.events.read::<Happened>() {
        let (sound, at, color) = match *happened {
            Happened::Pulse(at) => (sounds.pulse, at, 0x8fe8ff),
            Happened::Took(at) => (sounds.took, at, 0xffd35a),
            Happened::Opened(at) => (sounds.gate, at, 0xffffff),
            Happened::Locked(at) => (sounds.locked, at, 0x888888),
            Happened::Hit(at) => (sounds.hit, at, 0xffa05a),
            Happened::Hurt(at) => (sounds.hurt, at, 0xff5a4a),
        };
        ctx.audio.play_at(sound, at, AudioSettings::default());
        let sparks = sparks(Color::hex(color)).with_texture(Some(glow));
        ctx.later.play_effect(&sparks, at + Vec3::Y);
    }
}

fn sparks(color: Color) -> ParticleSettings {
    ParticleSettings::default()
        .with_rate(0.0)
        .with_burst(24)
        .with_looping(false)
        .with_shape(ParticleShape::Sphere { radius: 0.3 })
        .with_speed(1.5, 5.0)
        .with_lifetime(0.3, 0.7)
        .with_gravity(Vec3::Y * -6.0)
        .with_size(0.15, 0.35)
        .with_blend(ParticleBlend::Additive)
        .with_color_over_life(ParticleGradient::new(vec![(0.0, color), (1.0, color.with_alpha(0.0))]))
}
// ANCHOR_END: sounds
