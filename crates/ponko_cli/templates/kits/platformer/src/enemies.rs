//! The enemies. Each kind is a component and one system that moves it, and a
//! prefab in `assets/prefabs`. To make another, copy the slug: the component,
//! its system, the line in `build`, the name in `is_enemy` and the prefab.

use ponko::camera::CameraShake;
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

use crate::effects::{self, Sounds};
use crate::{Player, Screen};

/// Crawls to and fro, and turns at walls and edges.
#[derive(Component, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Slug {
    #[field(unit = "px/s", range = 0.0..=200.0)]
    pub speed: f32,
    /// How far it goes from where it starts.
    #[field(unit = "px", range = 0.0..=400.0)]
    pub reach: f32,
    left: bool,
    home: Option<f32>,
}

impl Default for Slug {
    fn default() -> Self {
        Self {
            speed: 24.0,
            reach: 40.0,
            left: false,
            home: None,
        }
    }
}

/// Flutters where it is, and flies at a player who comes near.
#[derive(Component, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Bat {
    #[field(unit = "px/s", range = 0.0..=200.0)]
    pub speed: f32,
    /// How near the player must come.
    #[field(handle = "radius", unit = "px", range = 0.0..=400.0)]
    pub sees: f32,
    clock: f32,
    home: Option<Vec2>,
}

impl Default for Bat {
    fn default() -> Self {
        Self {
            speed: 46.0,
            sees: 88.0,
            clock: 0.0,
            home: None,
        }
    }
}

pub struct Enemies;

impl Plugin for Enemies {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::BeforePhysics, slugs.run_if(in_state(Screen::Playing)))
            .add(Phase::BeforePhysics, bats.run_if(in_state(Screen::Playing)))
    }
}

pub fn is_enemy(world: &World, e: Entity) -> bool {
    world.has::<Slug>(e) || world.has::<Bat>(e)
}

fn slugs(ctx: &mut Ctx) {
    // The ground and nothing else: no players, no sensors.
    let ground = d2::QueryFilter::default().layers(["default"]);
    let mut slugs = ctx.world.query::<(&d2::Transform, &mut d2::Velocity, &mut d2::Sprite, &mut Slug)>();
    for (t, velocity, sprite, slug) in slugs.iter() {
        let at = t.position;
        let home = *slug.home.get_or_insert(at.x);
        let way = if slug.left { -1.0 } else { 1.0 };
        let wall = ctx.physics.cast_ray(at + vec2(0.0, 4.0), vec2(way, 0.0), 8.0, ground).is_some();
        let floor = ctx.physics.cast_ray(at + vec2(way * 7.0, 4.0), Vec2::Y, 8.0, ground).is_some();
        if wall || !floor || (at.x - home) * way > slug.reach {
            slug.left = !slug.left;
        }
        velocity.linear.x = if slug.left { -slug.speed } else { slug.speed };
        sprite.flip_x = slug.left;
    }
}

fn bats(ctx: &mut Ctx) {
    let dt = ctx.time.dt();
    let player = ctx.world.query::<(&d2::Transform, &Player)>().iter().next().map(|(t, _)| t.position);
    let mut bats = ctx.world.query::<(&d2::Transform, &mut d2::Velocity, &mut d2::Sprite, &mut Bat)>();
    for (t, velocity, sprite, bat) in bats.iter() {
        let home = *bat.home.get_or_insert(t.position);
        bat.clock += dt;
        let prey = player.filter(|p| p.distance(home) < bat.sees);
        let flutter = vec2((bat.clock * 1.7).cos() * 18.0, (bat.clock * 3.4).sin() * 9.0 - 4.0);
        let way = prey.unwrap_or(home) + flutter - t.position;
        // Slower where it has arrived, so that it doesn't tremble.
        velocity.linear = (way * 4.0).clamp_length_max(bat.speed);
        sprite.flip_x = velocity.linear.x < 0.0;
    }
}

/// Somebody jumped on it, or dashed through it.
pub fn defeat(ctx: &mut Ctx, e: Entity) {
    let at = ctx.world.get::<d2::Transform>(e).map_or(Vec2::ZERO, |t| t.position);
    ctx.world.despawn(e);
    effects::sparkle(ctx, at, Color::hex(0xc89cf2), 18);
    ctx.world.resource_mut::<CameraShake>().add_trauma(0.25);
    let sound = ctx.world.resource::<Sounds>().stomp;
    ctx.audio.play(sound);
}
