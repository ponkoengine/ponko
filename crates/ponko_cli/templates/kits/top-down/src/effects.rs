//! What makes it feel good and changes no rule: particles, squashing,
//! blinking, damage numbers, and all sounds.

use ponko::attach::Attached;
use ponko::particles::{ParticleCurve, ParticleGradient};
use ponko::prelude::*;
use ponko::ui::UiTween;

/// Every sound, loaded once.
#[derive(Resource, Clone, Copy)]
#[resource(no_reflect)]
pub struct Sounds {
    pub shoot: Sound,
    pub hit: Sound,
    pub dash: Sound,
    pub gem: Sound,
    pub heart: Sound,
    pub book: Sound,
    pub hurt: Sound,
    pub stomp: Sound,
    pub jump: Sound,
    pub spit: Sound,
    pub wave: Sound,
    pub gate: Sound,
    pub lose: Sound,
    pub win: Sound,
}

pub struct Effects;

impl Plugin for Effects {
    fn build(&self, game: Game) -> Game {
        game
    }

    fn setup(&self, ctx: &mut Ctx) {
        let mut load = |name: &str| ctx.audio.load_sound(&format!("sounds/{name}.ogg"));
        let sounds = Sounds {
            shoot: load("shoot"),
            hit: load("hit"),
            dash: load("dash"),
            gem: load("gem"),
            heart: load("heart"),
            book: load("book"),
            hurt: load("hurt"),
            stomp: load("stomp"),
            jump: load("jump"),
            spit: load("spit"),
            wave: load("wave"),
            gate: load("gate"),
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
        .with_speed(10.0, 45.0)
        .with_lifetime(0.2, 0.45);
    ctx.play_effect(&dust, at);
}

/// Where something is taken, hit or gone.
pub fn sparkle(ctx: &mut Ctx, at: Vec2, color: Color, count: usize) {
    let sparkle = puff(color, count).with_speed(25.0, 100.0).with_lifetime(0.2, 0.5);
    ctx.play_effect(&sparkle, at);
}

/// A number that rises from who was hit.
pub fn number(ctx: &mut Ctx, over: Entity, number: u32) {
    let label = ctx.ui.label(ctx.ui.world_layer(), number.to_string()).style("number");
    let label = label.pin_to(over, vec2(0.0, -10.0)).for_seconds(0.6).id();
    ctx.ui.animate(label, UiTween::offset(vec2(0.0, -36.0)).seconds(0.6));
}

/// The picture of `body`, which hangs on it.
fn picture(ctx: &mut Ctx, body: Entity) -> Option<Entity> {
    let mut pictures = ctx.world.query::<(Entity, &Attached)>().filter::<With<SpriteAnimator>>();
    pictures.iter().find(|(_, to)| to.to == body).map(|(e, _)| e)
}

/// Squashes or stretches the picture of `body`, which springs back.
pub fn squash(ctx: &mut Ctx, body: Entity, scale: Vec2) {
    if let Some(picture) = picture(ctx, body) {
        let back = Tween::scale(Vec2::ONE).from(scale).seconds(0.3).ease(Ease::BACK_OUT);
        ctx.world.tween(picture, back);
    }
}

/// Lets the picture of `body` light up for a moment.
pub fn flash(ctx: &mut Ctx, body: Entity) {
    if let Some(picture) = picture(ctx, body) {
        let back = Tween::color(Color::WHITE).from(Color::rgb(4.0, 4.0, 4.0)).seconds(0.12);
        ctx.world.tween(picture, back.named("flash"));
    }
}

/// Lets the picture of `body` blink for some seconds.
pub fn blink(ctx: &mut Ctx, body: Entity, seconds: f32) {
    if let Some(picture) = picture(ctx, body) {
        let off = Tween::alpha(0.2).seconds(0.07).then(Tween::alpha(1.0).seconds(0.07));
        ctx.world.tween(picture, off.times((seconds / 0.14) as u32).named("blink"));
    }
}
