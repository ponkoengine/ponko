//! Offscreen particles that aren't still squares: stretched along their
//! way, drawn as meshes, slowed down over their life, and given one by one.
use super::render_test_support as support;
use super::static_batch_render_test::{BatchRig, RigSetup};
use crate::d3::{
    ParticleEmitter as ParticleEmitter3D, ParticleSettings as ParticleSettings3D, Transform as Transform3D,
};
use crate::particles::{ParticleCurve, ParticleSpawn};
use crate::prelude::*;
use crate::render::{MaterialDesc, MeshData};

/// A rig with no sky, sun or effects that looks along -Z.
fn rig() -> Option<BatchRig> {
    let mut rig = BatchRig::new(RigSetup::default())?;
    rig.ctx.scene3d.post.bloom = 0.0;
    rig.ctx.scene3d.lighting.sun_intensity = 0.0;
    rig.ctx.scene3d.camera.position = Vec3::ZERO;
    rig.ctx.scene3d.camera.look_at(Vec3::NEG_Z);
    Some(rig)
}

/// The picture with one emitter of `settings` that gave off `particle` and
/// ran for `seconds`.
fn picture(
    rig: &mut BatchRig,
    settings: ParticleSettings3D,
    particle: ParticleSpawn<Vec3>,
    seconds: f32,
) -> support::Image {
    let mut emitter = ParticleEmitter3D::new(literal!(ParticleSettings3D {
        rate: 0.0,
        gravity: Vec3::ZERO,
        ..settings
    }));
    assert!(emitter.emit(particle), "there is room for one");
    emitter.update(seconds, &Transform3D::default());
    let e = rig.ctx.world.spawn((Transform3D::default(), emitter));
    let ctx = &mut rig.ctx;
    let camera = ctx.scene3d.camera;
    ctx.effects.models.follow(&ctx.world, &mut ctx.gfx, &camera);
    // What a game's `Graphics` does by itself when it has a renderer.
    for (id, batch) in ctx.gfx.assets3d.instance_batches.iter().enumerate() {
        let (device, queue) = (&rig.gpu.device, &rig.gpu.queue);
        rig.renderer
            .set_instance_batch(device, queue, id as u32, batch.as_ref());
    }
    let image = rig.image();
    rig.ctx.world.despawn(e);
    image
}

/// The box around every pixel where `channel` stands out: left, top, right,
/// bottom.
fn lit(image: &support::Image, channel: usize) -> Option<[u32; 4]> {
    let other = (channel + 1) % 3;
    let mut all: Option<[u32; 4]> = None;
    for y in 0..image.height {
        for x in 0..image.width {
            let p = image.pixel(x, y);
            if p[channel] > p[other].saturating_add(60) {
                let [l, t, r, b] = all.unwrap_or([x, y, x, y]);
                all = Some([l.min(x), t.min(y), r.max(x), b.max(y)]);
            }
        }
    }
    all
}

fn size([l, t, r, b]: [u32; 4]) -> (u32, u32) {
    (r - l + 1, b - t + 1)
}

fn red(at: Vec3) -> ParticleSpawn<Vec3> {
    ParticleSpawn::at(at)
        .with_lifetime(100.0)
        .with_size(0.4)
        .with_color(Color::RED)
}

#[test]
fn a_stretched_particle_is_long_along_its_way() {
    let Some(mut rig) = rig() else { return };
    let ahead = vec3(0.0, 0.0, -5.0);
    let flies = red(ahead).with_velocity(vec3(4.0, 0.0, 0.0));
    let long = picture(&mut rig, ParticleSettings3D::default().with_stretch(0.25), flies, 0.0);
    let (wide, high) = size(lit(&long, 0).expect("it is seen"));
    assert!(wide > high * 2, "it is drawn along x: {wide} x {high}");
    let up = red(ahead).with_velocity(vec3(0.0, 4.0, 0.0));
    let long = picture(&mut rig, ParticleSettings3D::default().with_stretch(0.25), up, 0.0);
    let (wide, high) = size(lit(&long, 0).expect("it is seen"));
    assert!(high > wide * 2, "it is drawn along y: {wide} x {high}");
    // Negative control: without it, the same particle is a square.
    let square = picture(&mut rig, ParticleSettings3D::default(), flies, 0.0);
    let (wide, high) = size(lit(&square, 0).expect("it is seen"));
    assert!(wide.abs_diff(high) <= 2, "it is a square: {wide} x {high}");
}

#[test]
fn a_mesh_particle_is_drawn_as_its_mesh() {
    let Some(mut rig) = rig() else { return };
    let desc = literal!(MaterialDesc {
        emissive: Color::RED,
        ..Default::default()
    });
    // Three times as high as wide: no quad of a particle is.
    let mesh = rig.mesh(&MeshData::cuboid(vec3(0.5, 1.5, 0.5)), desc);
    let settings = ParticleSettings3D::default().with_mesh(Some(mesh));
    let stands = ParticleSpawn::at(vec3(0.0, 0.0, -5.0))
        .with_lifetime(100.0)
        .with_size(1.0);
    let bars = picture(&mut rig, settings, stands, 0.0);
    let (wide, high) = size(lit(&bars, 0).expect("the mesh is seen"));
    assert!(wide > 4 && high > 4, "{wide} x {high}");
    // Negative control: without a mesh nothing red is left.
    let plain = picture(&mut rig, ParticleSettings3D::default(), stands, 0.0);
    assert_eq!(lit(&plain, 0), None);
}

#[test]
fn speed_over_life_holds_a_particle_back() {
    let Some(mut rig) = rig() else { return };
    let flies = red(vec3(0.0, 0.0, -5.0)).with_velocity(vec3(2.0, 0.0, 0.0));
    let middle = |image: &support::Image| {
        let [l, _, r, _] = lit(image, 0).expect("it is seen");
        (l + r) as f32 / 2.0 / image.width as f32
    };
    let still = ParticleSettings3D::default().with_speed_over_life(ParticleCurve::new(vec![(0.0, 0.0)]));
    let held = middle(&picture(&mut rig, still, flies, 0.5));
    assert!((held - 0.5).abs() < 0.03, "it stayed where it was: {held}");
    // Negative control: at full speed it is well to the right.
    let free = middle(&picture(&mut rig, ParticleSettings3D::default(), flies, 0.5));
    assert!(free > held + 0.05, "it flew on: {free}");
}

#[test]
fn a_single_particle_has_its_own_place_size_and_color() {
    let Some(mut rig) = rig() else { return };
    let green = |x: f32, size: f32| {
        let at = ParticleSpawn::at(vec3(x, 0.0, -5.0));
        at.with_lifetime(100.0).with_size(size).with_color(Color::GREEN)
    };
    let small = picture(&mut rig, ParticleSettings3D::default(), green(1.0, 0.3), 0.0);
    let big = picture(&mut rig, ParticleSettings3D::default(), green(-1.0, 0.6), 0.0);
    let (a, b) = (lit(&small, 1).expect("it is seen"), lit(&big, 1).expect("it is seen"));
    assert!(
        a[0] > small.width / 2 && b[2] < big.width / 2,
        "right and left: {a:?} {b:?}"
    );
    assert!(size(b).0 > size(a).0 * 3 / 2, "twice as big: {a:?} {b:?}");
    assert_eq!(lit(&small, 0), None, "nothing red");
}
