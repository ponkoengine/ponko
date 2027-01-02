//! What makes it feel good and changes no rule: particles, damage numbers,
//! fires, and all sounds.

use ponko::d3::*;
use ponko::particles::{ParticleCurve, ParticleGradient};
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

/// Every sound, loaded once.
#[derive(Resource, Clone, Copy)]
#[resource(no_reflect)]
pub struct Sounds {
    pub swing: Sound,
    pub hit: Sound,
    pub roll: Sound,
    pub hurt: Sound,
    pub coin: Sound,
    pub key: Sound,
    pub heart: Sound,
    pub door: Sound,
    pub locked: Sound,
    pub talk: Sound,
    pub bones: Sound,
    pub slam: Sound,
    pub roar: Sound,
    pub lose: Sound,
    pub win: Sound,
}

/// A fire burns here, and its light flickers.
#[derive(Component, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Fire {
    /// How bright its light is.
    #[field(range = 0.0..=100.0)]
    pub light: f32,
}

impl Default for Fire {
    fn default() -> Self {
        Self { light: 20.0 }
    }
}

pub struct Effects;

impl Plugin for Effects {
    fn build(&self, game: Game) -> Game {
        game.system(light_fires).system(flicker)
    }

    fn setup(&self, ctx: &mut Ctx) {
        ctx.world.track_changes::<Fire>();
        let mut load = |file: &str| ctx.audio.load_sound(&format!("sounds/{file}"));
        let sounds = Sounds {
            swing: load("swing.wav"),
            hit: load("hit.wav"),
            roll: load("roll.wav"),
            hurt: load("hurt.ogg"),
            coin: load("coin.ogg"),
            key: load("key.ogg"),
            heart: load("heart.ogg"),
            door: load("door.wav"),
            locked: load("locked.wav"),
            talk: load("talk.ogg"),
            bones: load("bones.wav"),
            slam: load("slam.wav"),
            roar: load("roar.wav"),
            lose: load("lose.ogg"),
            win: load("win.ogg"),
        };
        ctx.world.insert_resource(sounds);
    }
}

/// `count` soft dots that fly apart and fade.
fn puff(ctx: &mut Ctx, color: Color, count: usize) -> ParticleSettings {
    let fade = vec![(0.0, color), (0.5, color), (1.0, color.with_alpha(0.0))];
    ParticleSettings::default()
        .with_rate(0.0)
        .with_burst(count)
        .with_looping(false)
        .with_shape(ParticleShape::Sphere { radius: 0.2 })
        .with_drag(2.0)
        .with_size(0.1, 0.22)
        .with_size_over_life(ParticleCurve::new(vec![(0.0, 1.0), (1.0, 0.3)]))
        .with_color_over_life(ParticleGradient::new(fade))
        .with_texture(Some(ctx.gfx.load_texture("shape:glow")))
}

/// Under feet, and where somebody falls apart.
pub fn dust(ctx: &mut Ctx, at: Vec3, count: usize) {
    let dust = puff(ctx, Color::hex(0xd9cdb4).with_alpha(0.55), count)
        .with_speed(0.8, 2.6)
        .with_lifetime(0.3, 0.8)
        .with_size(0.35, 0.8);
    ctx.play_effect(&dust, at + Vec3::Y * 0.2);
}

/// Where something is hit or taken.
pub fn sparkle(ctx: &mut Ctx, at: Vec3, color: Color, count: usize) {
    let sparkle = puff(ctx, color, count)
        .with_speed(1.5, 5.0)
        .with_lifetime(0.2, 0.6)
        .with_gravity(Vec3::Y * -6.0)
        .with_blend(ParticleBlend::Additive);
    ctx.play_effect(&sparkle, at);
}

/// An arc of light where the sword cuts.
pub fn slash(ctx: &mut Ctx, at: Vec3, front: Vec3) {
    let side = front.cross(Vec3::Y);
    for i in -5..=5 {
        let turn = i as f32 / 5.0;
        let place = at + side * turn * 1.1 - front * turn * turn * 0.7 + Vec3::Y * turn * 0.35;
        let spark = puff(ctx, Color::hex(0xdff4ff).with_alpha(0.7), 2)
            .with_shape(ParticleShape::Sphere { radius: 0.05 })
            .with_speed(0.1, 0.5)
            .with_lifetime(0.08, 0.2)
            .with_size(0.16, 0.3)
            .with_blend(ParticleBlend::Additive);
        ctx.play_effect(&spark, place);
    }
}

/// A number that rises from who was hit.
pub fn number(ctx: &mut Ctx, over: Entity, number: u32) {
    let label = ctx.ui.label(ctx.ui.world_layer(), number.to_string()).style("number");
    let label = label.pin_to(over, Vec3::Y * 2.2).for_seconds(0.7).id();
    ctx.ui.animate(label, ponko::ui::UiTween::offset(vec2(0.0, -46.0)).seconds(0.7));
}

/// Lets a model light up for a moment.
pub fn flash(ctx: &mut Ctx, model: Entity) {
    let back = Tween::color(Color::WHITE).from(Color::rgb(3.0, 3.0, 3.0)).seconds(0.15);
    ctx.world.tween(model, back.named("flash"));
}

/// Every new `Fire` gets its flames.
fn light_fires(ctx: &mut Ctx) {
    let glow = ctx.gfx.load_texture("shape:glow");
    for fire in ctx.world.query::<Entity>().filter::<Added<Fire>>().iter() {
        let colors = ParticleGradient::new(vec![
            (0.0, Color::rgba(1.0, 0.75, 0.3, 1.0)),
            (0.4, Color::rgba(1.0, 0.35, 0.06, 0.9)),
            (1.0, Color::rgba(0.5, 0.06, 0.01, 0.0)),
        ]);
        let flames = ParticleSettings::default()
            .with_rate(30.0)
            .with_lifetime(0.35, 0.75)
            .with_speed(0.2, 0.6)
            // Fire rises.
            .with_gravity(Vec3::Y * 1.6)
            .with_shape(ParticleShape::Cone { angle: 0.25 })
            .with_size(0.28, 0.5)
            .with_size_over_life(ParticleCurve::new(vec![(0.0, 1.0), (1.0, 0.1)]))
            .with_color_over_life(colors)
            .with_texture(Some(glow))
            .with_blend(ParticleBlend::Additive);
        ctx.commands.insert(fire, ParticleEmitter::new(flames));
    }
}

fn flicker(ctx: &mut Ctx) {
    let now = ctx.time.elapsed() as f32;
    for (t, fire, light) in ctx.world.query::<(&Transform, &Fire, &mut PointLight)>().iter() {
        // Each fire at its own time.
        let own = now * 9.0 + t.position.x * 1.7 + t.position.z;
        light.intensity = fire.light * (1.0 + 0.09 * own.sin() + 0.06 * (own * 2.3).sin());
    }
}
