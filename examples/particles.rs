//! CPU billboards and models: `cargo run --features 3d --example particles`.
//! A fountain of fire, sparks stretched along their way, bricks that tumble
//! down and slow, and shells thrown out one by one.
#[allow(unused_imports)]
#[cfg(feature = "3d")]
use ponko::d3::*;
use ponko::prelude::*;

// ANCHOR: particles
fn setup(ctx: &mut Ctx) {
    ctx.scene3d.camera.position = vec3(0.0, 2.0, 7.0);
    ctx.scene3d.camera.look_at(vec3(0.0, 1.0, 0.0));
    ctx.scene3d.sky.atmosphere = false;
    let emitter = ParticleEmitter::new(
        ParticleSettings::default()
            .with_rate(120.0)
            .with_burst(40)
            .with_lifetime(0.7, 1.4)
            .with_speed(2.0, 4.0)
            .with_shape(ParticleShape::Cone { angle: 0.45 })
            .with_gravity(vec3(0.0, -3.0, 0.0))
            .with_drag(0.2)
            .with_size(0.05, 0.13)
            .with_rotation(0.0, std::f32::consts::TAU)
            .with_size_over_life(ponko::particles::ParticleCurve::new(vec![
                (0.0, 0.5),
                (0.2, 1.0),
                (1.0, 0.0),
            ]))
            .with_color_over_life(ponko::particles::ParticleGradient::new(vec![
                (0.0, Color::rgba(1.0, 0.7, 0.2, 1.0)),
                (1.0, Color::rgba(1.0, 0.1, 0.0, 0.0)),
            ]))
            .with_blend(ParticleBlend::Additive)
            .with_max_particles(512)
            .with_seed(42),
    );
    ctx.world.spawn((Transform::default(), emitter));
}
// ANCHOR_END: particles

// ANCHOR: particle_kinds
/// Sparks drawn long along their way, bricks that are models and lose their
/// speed, and an emitter for single shells.
fn more(ctx: &mut Ctx) {
    use ponko::particles::ParticleCurve;
    let spark = ctx.gfx.load_texture("shape:spark");
    let sparks = ParticleSettings::default()
        .with_rate(60.0)
        .with_lifetime(0.4, 0.9)
        .with_speed(3.0, 6.0)
        .with_shape(ParticleShape::Cone { angle: 0.8 })
        .with_size(0.03, 0.05)
        .with_stretch(0.06)
        .with_texture(Some(spark))
        .with_blend(ParticleBlend::Additive)
        .with_colors([Color::rgb(1.0, 0.8, 0.3), Color::rgb(1.0, 0.5, 0.1)]);
    ctx.world
        .spawn((Transform::at(vec3(-2.5, 0.0, 0.0)), ParticleEmitter::new(sparks)));

    let bricks = ParticleSettings::default()
        .with_rate(0.0)
        .with_burst(24)
        .with_burst_every(2.0)
        .with_lifetime(1.5, 2.0)
        .with_speed(2.0, 5.0)
        .with_speed_over_life(ParticleCurve::new(vec![(0.0, 1.0), (1.0, 0.3)]))
        .with_shape(ParticleShape::Cone { angle: 0.6 })
        .with_size(0.1, 0.25)
        .with_spin(-6.0, 6.0)
        .with_mesh(Some(ctx.gfx.load_mesh("shape:cube")))
        .with_colors([Color::rgb(0.7, 0.3, 0.2), Color::rgb(0.5, 0.25, 0.2)]);
    ctx.world
        .spawn((Transform::at(vec3(2.5, 0.0, 0.0)), ParticleEmitter::new(bricks)));

    let shells = ParticleSettings::default()
        .with_rate(0.0)
        .with_mesh(Some(ctx.gfx.load_mesh("shape:cylinder")));
    ctx.world
        .spawn((Transform::default(), ParticleEmitter::new(shells), Shells));
}

#[derive(Component)]
struct Shells;

/// Throws out a shell four times a second.
fn eject(ctx: &mut Ctx) {
    use ponko::particles::ParticleSpawn;
    if !ctx.time.sim_tick().is_multiple_of(15) {
        return;
    }
    let side = Rng::new(ctx.time.sim_tick()).range(1.0, 2.0);
    let shell = ParticleSpawn::at(vec3(0.0, 1.5, 1.0))
        .with_velocity(vec3(side, 2.5, 0.5))
        .with_size(0.08)
        .with_spin(9.0)
        .with_color(Color::rgb(0.9, 0.7, 0.2));
    for (emitter, _) in ctx.world.query::<(&mut ParticleEmitter, &Shells)>().iter() {
        emitter.emit(shell);
    }
}
// ANCHOR_END: particle_kinds

fn main() {
    Game::new("Particles", 960, 640)
        .setup(setup)
        .setup(more)
        .sim_system(eject)
        .run();
}
