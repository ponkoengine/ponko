//! What makes it feel good and changes no rule: particles, squashing,
//! blinking, the shaking camera, and all sounds.

use ponko::attach::Attached;
use ponko::camera::CameraShake;
use ponko::particles::{ParticleCurve, ParticleGradient};
use ponko::prelude::*;

/// Every sound, loaded once.
#[derive(Clone, Copy)]
pub struct Sounds {
    pub jump: Sound,
    pub dash: Sound,
    pub coin: Sound,
    pub heart: Sound,
    pub hurt: Sound,
    pub stomp: Sound,
    pub spring: Sound,
    pub checkpoint: Sound,
    pub door: Sound,
    pub spit: Sound,
    pub lose: Sound,
    pub win: Sound,
}

pub struct Effects;

impl Plugin for Effects {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::Late, shake)
    }

    fn setup(&self, ctx: &mut Ctx) {
        let mut load = |name: &str| ctx.audio.load_sound(&format!("sounds/{name}.ogg"));
        let sounds = Sounds {
            jump: load("jump"),
            dash: load("dash"),
            coin: load("coin"),
            heart: load("heart"),
            hurt: load("hurt"),
            stomp: load("stomp"),
            spring: load("spring"),
            checkpoint: load("checkpoint"),
            door: load("door"),
            spit: load("spit"),
            lose: load("lose"),
            win: load("win"),
        };
        ctx.world.insert_resource(sounds);
    }
}

/// `count` dots that fly apart and get smaller.
fn puff(color: Color, count: usize) -> d2::ParticleSettings {
    let fade = vec![(0.0, color), (0.7, color), (1.0, color.with_alpha(0.0))];
    d2::ParticleSettings::default()
        .with_rate(0.0)
        .with_burst(count)
        .with_looping(false)
        .with_size(1.0, 3.0)
        .with_size_over_life(ParticleCurve::new(vec![(0.0, 1.0), (1.0, 0.3)]))
        .with_color_over_life(ParticleGradient::new(fade))
        .with_z(0.8)
}

/// Under feet.
pub fn dust(ctx: &mut Ctx, at: Vec2, count: usize) {
    let dust = puff(Color::hex(0xe4dcec).with_alpha(0.8), count)
        .with_speed(8.0, 34.0)
        .with_lifetime(0.2, 0.45)
        .with_gravity(vec2(0.0, -30.0));
    ctx.play_effect(&dust, at);
}

/// Where something is taken, hit or gone.
pub fn sparkle(ctx: &mut Ctx, at: Vec2, color: Color, count: usize) {
    let sparkle = puff(color, count)
        .with_speed(30.0, 110.0)
        .with_lifetime(0.25, 0.6)
        .with_gravity(vec2(0.0, 220.0));
    ctx.play_effect(&sparkle, at);
}

/// The picture of `body`, which hangs on it.
fn picture(ctx: &mut Ctx, body: Entity) -> Option<Entity> {
    let mut pictures = ctx.world.query::<(Entity, &Attached)>();
    pictures.iter().find(|(_, to)| to.to == body).map(|(e, _)| e)
}

/// Squashes or stretches the picture of `body`, which springs back.
pub fn squash(ctx: &mut Ctx, body: Entity, scale: Vec2) {
    if let Some(picture) = picture(ctx, body) {
        let back = Tween::scale(Vec2::ONE).from(scale).seconds(0.25).ease(Ease::BACK_OUT);
        ctx.world.tween(picture, back);
    }
}

/// Lets the picture of `body` blink for some seconds.
pub fn blink(ctx: &mut Ctx, body: Entity, seconds: f32) {
    if let Some(picture) = picture(ctx, body) {
        let off = Tween::alpha(0.2).seconds(0.07).then(Tween::alpha(1.0).seconds(0.07));
        ctx.world.tween(picture, off.times((seconds / 0.14) as u32).named("blink"));
    }
}

fn shake(ctx: &mut Ctx) {
    let dt = ctx.time.game_dt();
    let shake = ctx.world.resource_mut::<CameraShake>();
    shake.update(dt);
    shake.apply_2d(&mut ctx.camera);
}
