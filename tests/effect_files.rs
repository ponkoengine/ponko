//! Effects from files, and what particles look like: drawn on a GPU without
//! a window, skipped where there is none.
#![cfg(all(feature = "embed", feature = "3d"))]

use ponko::assets::MemorySource;
use ponko::prelude::*;
use ponko::{d2, d3};

#[path = "common/picture.rs"]
mod picture;
#[path = "common/reload.rs"]
mod reload;

/// A flash and the smoke after it, ten pixels up.
const HIT: &str = r#"{
    "format": "ponko-prefab", "version": 2,
    "entities": [
        { "entity": 1, "components": {
            "Transform2D": { "position": [500, 500], "scale": [2, 2] },
            "ParticleEmitter2D": { "rate": 0, "burst": 4, "lifetime": [0.1, 0.1], "speed": [0, 0] } } },
        { "entity": 2, "components": {
            "Transform2D": {}, "Attached": { "to": 1, "offset": [0, -10], "rotation": 0 },
            "ParticleEmitter2D": { "rate": 0, "burst": 7, "delay": 0.1, "lifetime": [0.2, 0.2] } } }
    ]
}"#;

fn places(world: &mut World) -> Vec<(Vec2, usize)> {
    let mut all = Vec::new();
    world
        .query::<(&d2::Transform, &d2::ParticleEmitter)>()
        .for_each(|(t, e)| all.push((t.position, e.settings().burst)));
    all.sort_by_key(|(_, burst)| *burst);
    all
}

#[test]
fn an_effect_file_plays_all_its_emitters_and_goes() {
    let world = Game::new("t", 1, 1)
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 1 {
                ctx.assets.add_source(MemorySource::new("fx").with("hit.json", HIT));
                let hero = ctx.world.spawn((d2::Transform::at(vec2(100.0, 0.0)),));
                ctx.play_effect("hit.json", vec2(40.0, 30.0));
                // The file's size stays with a mere position.
                assert_eq!(places(&mut ctx.world), [(vec2(40.0, 30.0), 4), (vec2(40.0, 10.0), 7)]);
                let placed = d2::Transform::at(Vec2::ZERO);
                let turned = ctx.play_effect("hit.json", placed).facing(Vec2::X).attached_to(hero);
                let first = turned.entity();
                let at = ctx.world.get::<d2::Transform>(first).unwrap();
                assert_eq!(at.position, vec2(100.0, 0.0));
                let second = places(&mut ctx.world)[2..].to_vec();
                assert!(
                    second.iter().any(|(at, _)| at.distance(vec2(110.0, 0.0)) < 1e-3),
                    "{second:?}"
                );
                ctx.world.despawn(hero);
                // Nothing to play: said once, and the game goes on.
                assert_eq!(ctx.play_effect("no.json", Vec2::ZERO).entity(), Entity::NOBODY);
                assert_eq!(ctx.play_effect("hit.json", Vec3::ZERO).entity(), Entity::NOBODY);
            }
        })
        .run_headless(60);
    assert_eq!(world.len(), 0, "they are over");
}

#[test]
fn an_effect_file_is_played_as_it_is_now() {
    let dir = std::env::temp_dir().join(format!("ponko-effects-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("hit.json");
    std::fs::write(&path, HIT).unwrap();
    let name = path.to_str().unwrap().to_string();
    let bursts = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = bursts.clone();
    Game::new("t", 1, 1)
        .hot_reload(true)
        .headless_frame_duration(reload::FRAME)
        .sim_system(move |ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            if tick == 1 || tick == 4 {
                let e = ctx.play_effect(&*name, Vec2::ZERO).entity();
                let burst = ctx.world.get::<d2::ParticleEmitter>(e).unwrap().settings().burst;
                seen.lock().unwrap().push(burst);
            }
            if tick == 2 {
                reload::rewrite(&path, HIT.replace("\"burst\": 4", "\"burst\": 9"));
            }
        })
        .run_headless(5);
    assert_eq!(*bursts.lock().unwrap(), [4, 9]);
    let _ = std::fs::remove_dir_all(dir);
}

/// How wide and how high what is bright in the picture is.
fn extent(shot: &picture::Picture) -> UVec2 {
    let (mut low, mut high) = (shot.size, UVec2::ZERO);
    for y in 0..shot.size.y {
        for x in 0..shot.size.x {
            if shot.at(x, y)[0] > 90 {
                low = low.min(uvec2(x, y));
                high = high.max(uvec2(x + 1, y + 1));
            }
        }
    }
    high.saturating_sub(low)
}

/// One white particle in front of the camera that flies to the right,
/// `settings` in all else.
fn drawn(settings: d3::ParticleSettings, mesh: bool) -> Option<picture::Picture> {
    let (device, queue, gpu) = picture::gpu()?;
    let mut game = Game::new("Particles", 1, 1).embed(&gpu, 128, 128).unwrap();
    let ctx = game.ctx();
    let scene = &mut ctx.scene3d;
    scene.camera.position = vec3(0.0, 0.0, 6.0);
    scene.camera.look_at(Vec3::ZERO);
    scene.sky.atmosphere = false;
    scene.sky.sky_color = Color::BLACK;
    scene.sky.ground_color = Color::BLACK;
    scene.lighting.ambient_intensity = 3.0;
    let mesh = mesh.then(|| ctx.gfx.load_mesh("shape:cube"));
    let mut emitter = d3::ParticleEmitter::new(
        settings
            .with_rate(0.0)
            .with_gravity(Vec3::ZERO)
            .with_color_over_life(ponko::particles::ParticleGradient::new(vec![(0.0, Color::WHITE)]))
            .with_mesh(mesh),
    );
    let flies = ponko::particles::ParticleSpawn::at(Vec3::ZERO)
        .with_velocity(vec3(2.0, 0.0, 0.0))
        .with_size(0.4)
        .with_lifetime(9.0);
    assert!(emitter.emit(flies));
    ctx.world.spawn((d3::Transform::default(), emitter));
    game.frame(0.0);
    game.frame(0.0);
    Some(picture::picture(&game, &device, &queue))
}

#[test]
fn a_stretched_particle_is_long_the_way_it_flies() {
    let Some(plain) = drawn(d3::ParticleSettings::default(), false) else {
        return;
    };
    let plain = extent(&plain);
    assert!(plain.x > 4 && plain.x.abs_diff(plain.y) <= 1, "a square: {plain}");
    let long = extent(&drawn(d3::ParticleSettings::default().with_stretch(0.5), false).unwrap());
    // Its size and half of the two meters it covers in a second.
    assert!(
        long.x > plain.x * 3 && long.y.abs_diff(plain.y) <= 1,
        "{plain} and {long}"
    );
}

#[test]
fn a_particle_can_be_a_model() {
    let Some(shot) = drawn(d3::ParticleSettings::default().with_stretch(0.5), true) else {
        return;
    };
    let long = extent(&shot);
    assert!(long.x > long.y * 2 && long.y > 4, "a bar that lies: {long}");
}
