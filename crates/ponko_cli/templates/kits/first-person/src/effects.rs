//! What makes it feel good and changes no rule: particles, fires, marks
//! over heads, and all sounds.

use ponko::d3::*;
use ponko::particles::{ParticleCurve, ParticleGradient, ParticleSpace};
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

/// Every sound, loaded once.
#[derive(Clone, Copy)]
pub struct Sounds {
    /// Steps, one for each foot.
    pub stone: [Sound; 2],
    pub wood: [Sound; 2],
    pub earth: [Sound; 2],
    pub gem: Sound,
    pub key: Sound,
    pub door: Sound,
    pub locked: Sound,
    pub take: Sound,
    pub throw: Sound,
    pub shatter: Sound,
    pub torch: Sound,
    pub huh: Sound,
    pub alarm: Sound,
    pub bones: Sound,
    pub hurt: Sound,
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
    /// How big the flames are, against those of a torch on a wall.
    #[field(range = 0.1..=4.0)]
    pub size: f32,
}

impl Default for Fire {
    fn default() -> Self {
        Self { light: 20.0, size: 1.0 }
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
            stone: [load("step_stone_1.wav"), load("step_stone_2.wav")],
            wood: [load("step_wood_1.wav"), load("step_wood_2.wav")],
            earth: [load("step_earth_1.wav"), load("step_earth_2.wav")],
            gem: load("gem.ogg"),
            key: load("key.ogg"),
            door: load("door.wav"),
            locked: load("locked.wav"),
            take: load("take.ogg"),
            throw: load("throw.wav"),
            shatter: load("shatter.wav"),
            torch: load("torch.wav"),
            huh: load("huh.wav"),
            alarm: load("alarm.wav"),
            bones: load("bones.wav"),
            hurt: load("hurt.ogg"),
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
        .with_size(0.06, 0.14)
        .with_size_over_life(ParticleCurve::new(vec![(0.0, 1.0), (1.0, 0.3)]))
        .with_color_over_life(ParticleGradient::new(fade))
        .with_texture(Some(ctx.gfx.load_texture("shape:glow")))
}

/// Where a guard falls down.
pub fn dust(ctx: &mut Ctx, at: Vec3, count: usize) {
    let dust = puff(ctx, Color::hex(0xd9cdb4).with_alpha(0.55), count)
        .with_speed(0.8, 2.6)
        .with_lifetime(0.3, 0.8)
        .with_size(0.35, 0.8);
    ctx.play_effect(&dust, at + Vec3::Y * 0.2);
}

/// Where something is taken, or breaks.
pub fn sparkle(ctx: &mut Ctx, at: Vec3, color: Color, count: usize) {
    let sparkle = puff(ctx, color, count)
        .with_speed(1.5, 5.0)
        .with_lifetime(0.2, 0.6)
        .with_gravity(Vec3::Y * -6.0)
        .with_blend(ParticleBlend::Additive);
    ctx.play_effect(&sparkle, at);
}

/// A sign over a guard's head: "?" or "!".
pub fn mark(ctx: &mut Ctx, guard: Entity, sign: &str) {
    let label = ctx.ui.label(ctx.ui.world_layer(), sign).style("hud");
    let label = label.pin_to(guard, Vec3::Y * 2.4).for_seconds(1.2).id();
    ctx.ui.animate(label, ponko::ui::UiTween::offset(vec2(0.0, -30.0)).seconds(0.4));
}

/// Every new `Fire` gets its flames.
fn light_fires(ctx: &mut Ctx) {
    let new = ctx.world.query::<(Entity, &Fire)>().filter::<Added<Fire>>();
    let mut new = new;
    let new: Vec<(Entity, f32)> = new.iter().map(|(e, fire)| (e, fire.size)).collect();
    for (fire, size) in new {
        let colors = ParticleGradient::new(vec![
            (0.0, Color::rgba(1.0, 0.75, 0.3, 1.0)),
            (0.4, Color::rgba(1.0, 0.35, 0.06, 0.9)),
            (1.0, Color::rgba(0.5, 0.06, 0.01, 0.0)),
        ]);
        let flames = ParticleSettings::default()
            .with_rate(30.0)
            .with_lifetime(0.35, 0.75)
            .with_speed(0.2 * size, 0.6 * size)
            // Fire rises.
            .with_gravity(Vec3::Y * 1.6 * size)
            .with_shape(ParticleShape::Cone { angle: 0.25 })
            .with_size(0.28 * size, 0.5 * size)
            .with_size_over_life(ParticleCurve::new(vec![(0.0, 1.0), (1.0, 0.1)]))
            .with_color_over_life(colors)
            .with_texture(Some(ctx.gfx.load_texture("shape:glow")))
            .with_blend(ParticleBlend::Additive)
            // The flames go where the torch goes.
            .with_space(ParticleSpace::Local);
        ctx.world.insert(fire, ParticleEmitter::new(flames));
    }
}

fn flicker(ctx: &mut Ctx) {
    let now = ctx.time.elapsed() as f32;
    for (t, fire, light) in ctx.world.query::<(&Transform, &Fire, &mut PointLight)>().iter() {
        // Each fire at its own time.
        let own = now * 9.0 + t.position.x.floor() * 1.7 + t.position.z.floor();
        light.intensity = fire.light * (1.0 + 0.09 * own.sin() + 0.06 * (own * 2.3).sin());
    }
}
