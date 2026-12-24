//! Text, lines and particles on something held in first person are drawn with
//! it, by the view model's camera. Skipped where there is no GPU.
#![cfg(all(feature = "embed", feature = "3d"))]

use ponko::attach::Attached3D;
use ponko::d3::{self, HeldItem, ViewModel};
use ponko::look::Look;
use ponko::prelude::*;
use ponko::render::{MaterialDesc, MeshData};

#[path = "common/picture.rs"]
mod picture;

/// How many pixels are mostly red, green and blue, with a dark box held half
/// a metre ahead and the nose 0.3 m from a grey wall: a red ball of
/// particles (`models`: a red cube), a green text and a blue line are attached
/// to the box.
fn colors(view_model: Option<ViewModel>, models: bool) -> Option<[usize; 3]> {
    let (device, queue, gpu) = picture::gpu()?;
    let mut game = Game::new("Held", 1, 1).embed(&gpu, 160, 160).unwrap();
    let ctx = game.ctx();
    ctx.show_look(Look::Flat, 0.0);
    ctx.scene3d.view_model = view_model;
    ctx.scene3d.camera.position = Vec3::ZERO;
    ctx.scene3d.camera.rotation = Quat::IDENTITY;
    let mut block = |size: f32, grey: f32, at: Vec3| {
        let color = ctx
            .gfx
            .create_material(MaterialDesc::color(Color::rgb(grey, grey, grey)));
        let cube = ctx.gfx.create_mesh(&MeshData::cube(size), color);
        ctx.world.spawn((Model::new(cube), d3::Transform::at(at)))
    };
    block(4.0, 0.4, vec3(0.0, 0.0, -2.3));
    let held = block(0.1, 0.1, Vec3::ZERO);
    ctx.world.insert(held, HeldItem::at(vec3(0.0, 0.0, -0.5)));
    let red = ctx.gfx.create_material(MaterialDesc::color(Color::RED));
    let cube = models.then(|| ctx.gfx.create_mesh(&MeshData::cube(1.0), red));
    let text = d3::Text {
        size: 0.09,
        color: Color::GREEN,
        ..d3::Text::new("MM")
    };
    let line = d3::Line::new(vec![vec3(-0.1, 0.0, 0.0), vec3(0.1, 0.0, 0.0)], 0.02, Color::BLUE);
    let sparks = d3::ParticleSettings {
        burst: 1,
        rate: 0.0,
        speed: (0.0, 0.0),
        lifetime: (100.0, 100.0),
        size: (0.05, 0.05),
        color_over_life: ponko::particles::ParticleGradient::new(vec![(0.0, Color::RED)]),
        mesh: cube,
        space: ponko::particles::ParticleSpace::Local,
        ..Default::default()
    };
    // On its front, and above and below it.
    let on = |at: Vec3| Attached3D::to(held).offset(d3::Transform::at(at));
    let anywhere = d3::Transform::default();
    ctx.world.spawn((anywhere, on(vec3(0.0, 0.0, 0.06)), text));
    ctx.world.spawn((anywhere, on(vec3(0.0, 0.1, 0.0)), line));
    let sparks = d3::ParticleEmitter::new(sparks);
    ctx.world.spawn((anywhere, on(vec3(0.0, -0.1, 0.0)), sparks));
    // Ticks too: what is attached is placed by the simulation.
    for _ in 0..3 {
        game.step(1.0 / 60.0, 1);
    }
    let shot = picture::picture(&game, &device, &queue);
    let mostly = |c: usize| {
        let others = |p: &[u8; 4]| p[(c + 1) % 3].max(p[(c + 2) % 3]);
        shot.pixels
            .iter()
            .filter(|p| p[c] > others(p).saturating_add(60))
            .count()
    };
    Some([mostly(0), mostly(1), mostly(2)])
}

#[test]
fn what_is_on_a_held_item_is_drawn_with_it_over_a_wall() {
    // Particles, then particles that are models.
    for models in [false, true] {
        // Without a view model all of it is inside the wall.
        let Some(hidden) = colors(None, models) else { return };
        assert_eq!(hidden, [0; 3]);
        let shown = colors(Some(ViewModel::default()), models).unwrap();
        assert!(
            shown.iter().all(|&n| n > 60),
            "models: {models}; red, green, blue: {shown:?}"
        );
        // It is the view model's lens that shows them.
        let near = colors(Some(ViewModel::default().with_fov(28f32.to_radians())), models).unwrap();
        for (near, shown) in near.iter().zip(shown) {
            assert!(
                *near > shown * 2,
                "models: {models}; {near} from closer, {shown} before"
            );
        }
    }
}
