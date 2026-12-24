//! A walk with a lantern, out of a dark tunnel into a bright valley, which
//! shows five things of the 3D picture, each with a key that turns it off
//! and on again:
//!
//! - 1: auto exposure. The valley blinds for a moment, and the tunnel is
//!   black until the eyes get used to it.
//! - 2: motion blur. Look at the walls while the walk turns round.
//! - 3: contact shadows, under the stones and the crates beside the way.
//! - 4: the view model. Without it the lantern in the hand sticks through
//!   the crates it comes near.
//! - 5: far terrain, the hills behind the end of the meadow.
//!
//!   `cargo run --release --example tunnel_walk --features 3d`
//!
//! - Space: stop or go on walking.  Escape: quit.
//! - `SHOT=walk.png` saves the valley, seen from the tunnel's mouth, and quits.

use ponko::attach::Attached3D;
use ponko::d3::*;
use ponko::prelude::*;
use ponko::render::{Material, MaterialDesc, MeshData};
use ponko::terrain::{FarTerrain, TerrainMaterialDesc, TextureKind};
use ponko::ui::{UiId, UiLayout};

/// The walk goes from deep in the tunnel, which ends at 0, to far outside.
const INSIDE: f32 = 26.0;
const OUTSIDE: f32 = -34.0;
/// The meadow is one tile this wide, the hills behind it are far terrain.
const TILE: f32 = 256.0;
const VALLEY: f32 = 4096.0;

/// Where the hand is, seen from the eyes.
const HAND: Vec3 = vec3(0.3, -0.2, -0.6);

/// What the keys 1 to 5 turn on and off.
const NAMES: [&str; 5] = [
    "Auto exposure",
    "Motion blur",
    "Contact shadows",
    "View model",
    "Far terrain",
];

struct Walk {
    on: [bool; 5],
    walking: bool,
    /// Seconds on the way.
    clock: f32,
    list: UiId,
    hills: FarTerrain,
}

/// How high the ground is: the meadow is flat, the hills begin behind it.
fn height(x: f32, z: f32) -> f32 {
    let far = (vec2(x, z).length() - 180.0).max(0.0);
    let hills = (x * 0.006).sin() * (z * 0.005).cos() + 0.5 * (x * 0.017 + z * 0.011).sin();
    (hills + 1.0) * (far * 0.16).min(150.0)
}

/// `columns` times `columns` heights, `step` apart, the first at `corner`.
fn heights(columns: usize, step: f32, corner: f32) -> Vec<f32> {
    let at = |i: usize| corner + i as f32 * step;
    let cells = (0..columns * columns).map(|i| height(at(i % columns), at(i / columns)));
    cells.collect()
}

fn grass(ctx: &mut Ctx, corner: f32, size: f32) -> Material {
    let mut random = ponko::random::Rng::new(7);
    let shades: Vec<u8> = (0..32 * 32)
        .flat_map(|_| {
            let shade = random.range(195.0, 250.0) as u32;
            [
                (74 * shade / 255) as u8,
                (112 * shade / 255) as u8,
                (48 * shade / 255) as u8,
                255,
            ]
        })
        .collect();
    let layers = ctx.gfx.create_texture_array(32, 32, &[&shades], TextureKind::Color);
    let weights = ctx
        .gfx
        .create_texture_array(1, 1, &[&[255, 0, 0, 0]], TextureKind::Data);
    let desc = TerrainMaterialDesc::new(layers, weights, Vec2::splat(corner), Vec2::splat(size));
    ctx.gfx.create_terrain_material(&desc)
}

fn setup(ctx: &mut Ctx) {
    ctx.scene3d.camera.far = 5000.0;
    let light = &mut ctx.scene3d.lighting;
    light.sun_direction = vec3(-0.6, -0.4, 0.25).normalize();
    // Shadows that reach far are coarse: small stones hardly have one, until
    // the contact shadows add it.
    light.shadow_distance = 220.0;
    light.shadow_resolution = 1024;
    ctx.scene3d.sky.fog_density = 0.0004;
    ctx.scene3d.sky.land_color = Color::hex(0x46662c);

    // The meadow, and the hills all round it.
    let half = TILE / 2.0;
    let green = grass(ctx, -VALLEY / 2.0, VALLEY);
    let meadow = ctx
        .gfx
        .create_terrain_tile(&heights(129, TILE / 128.0, -half), TILE, green);
    ctx.world.spawn((Transform::at(vec3(-half, 0.0, -half)), meadow));
    let step = 32.0;
    let columns = (VALLEY / step) as usize + 1;
    let corner = -VALLEY / 2.0;
    let mut hills = FarTerrain::new(
        &heights(columns, step, corner),
        columns,
        Vec2::splat(corner),
        step,
        half,
        green,
    );
    // No hills where the meadow is: its four quarters.
    for cell in [(0, 0), (-1, 0), (0, -1), (-1, -1)] {
        hills.cut(cell);
    }

    // The tunnel: two walls, a roof, an end, and beams.
    let mut block = |at: Vec3, size: Vec3, color: u32| {
        let model = ctx.gfx.shape(MeshData::cube(1.0), Color::hex(color));
        ctx.world.spawn((
            Transform {
                scale: size,
                ..Transform::at(at)
            },
            model,
        ));
    };
    let middle = INSIDE / 2.0 + 3.0;
    let long = INSIDE + 6.0;
    block(vec3(-3.0, 2.0, middle), vec3(2.0, 4.4, long), 0x7a6f66);
    block(vec3(3.0, 2.0, middle), vec3(2.0, 4.4, long), 0x7a6f66);
    block(vec3(0.0, 4.6, middle), vec3(8.0, 1.2, long), 0x6d635b);
    block(vec3(0.0, 2.0, INSIDE + 6.0), vec3(8.0, 5.0, 1.0), 0x6d635b);
    block(vec3(0.0, 0.02, middle), vec3(4.4, 0.04, long), 0x5d5348);
    for i in 0..9 {
        let z = i as f32 * 3.2 + 0.2;
        for x in [-1.9, 1.9] {
            block(vec3(x, 1.95, z), vec3(0.24, 3.9, 0.24), 0x6b4a2c);
        }
        block(vec3(0.0, 3.9, z), vec3(4.0, 0.26, 0.26), 0x6b4a2c);
    }
    // Crates beside the way, one of them near enough for the lantern.
    for (x, z, size) in [
        (1.25, 17.0, 0.9),
        (-1.5, 9.0, 0.7),
        (1.45, 4.0, 0.6),
        (1.5, -9.0, 0.8),
        (-1.7, -16.0, 0.9),
    ] {
        block(vec3(x, size / 2.0, z), Vec3::splat(size), 0xa9773f);
    }
    // Stones in the grass, small ones too.
    let mut random = ponko::random::Rng::new(4);
    for _ in 0..260 {
        let side = if random.chance(0.5) { 1.0 } else { -1.0 };
        let at = vec3(side * random.range(1.1, 9.0), 0.0, random.range(-46.0, -1.5));
        let size = random.range(0.05, 0.3);
        let stone = ctx.gfx.shape(MeshData::sphere(1.0, 10), Color::hex(0x9a958b));
        let scale = vec3(size, size * 0.6, size * random.range(0.7, 1.2));
        ctx.world.spawn((
            Transform {
                scale,
                ..Transform::at(at + Vec3::Y * size * 0.25)
            },
            stone,
        ));
    }

    // The lantern in the hand, and its light.
    let glass = MaterialDesc::color(Color::hex(0xffb050)).with_emissive(Color::hex(0xff9a38));
    let glass = ctx.gfx.create_material(glass);
    let glass = ctx.gfx.create_mesh(&MeshData::sphere(0.035, 16), glass);
    let brass = ctx.gfx.shape(MeshData::cube(1.0), Color::hex(0x8a6a34));
    let lantern = ctx.world.spawn((
        Transform::default(),
        Model::new(glass),
        HeldItem::at(HAND),
        PointLight {
            color: Color::hex(0xffb060),
            intensity: 7.0,
            range: 11.0,
            ..Default::default()
        },
    ));
    let mut parts = vec![
        (vec3(0.0, -0.065, 0.0), vec3(0.12, 0.02, 0.12)),
        (vec3(0.0, 0.065, 0.0), vec3(0.12, 0.02, 0.12)),
        (vec3(0.0, 0.085, 0.0), vec3(0.07, 0.03, 0.07)),
        (vec3(0.0, 0.17, 0.0), vec3(0.08, 0.012, 0.02)),
    ];
    for (x, z) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        parts.push((vec3(x * 0.05, 0.0, z * 0.05), vec3(0.01, 0.12, 0.01)));
    }
    for x in [-0.035, 0.035] {
        parts.push((vec3(x, 0.135, 0.0), vec3(0.01, 0.08, 0.01)));
    }
    for (at, scale) in parts {
        let part = Attached3D::to(lantern).offset(Transform {
            scale,
            ..Transform::at(at)
        });
        ctx.world.spawn((Transform::default(), brass, part));
    }

    let root = ctx.ui.root().layout(UiLayout::auto().padding(14.0)).id();
    let list = ctx.ui.label(root, "").id();
    ctx.ui.show_hud(root);
    ctx.world.insert_resource(Walk {
        on: [true; 5],
        walking: true,
        clock: 0.0,
        list,
        hills,
    });
}

/// The keys, and what they do.
fn switches(ctx: &mut Ctx) {
    if ctx.input.key_pressed(Key::Escape) {
        ctx.quit();
    }
    let Some(mut walk) = ctx.world.remove_resource::<Walk>() else {
        return;
    };
    walk.walking ^= ctx.input.key_pressed(Key::Space);
    let keys = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5];
    for (on, key) in walk.on.iter_mut().zip(keys) {
        *on ^= ctx.input.key_pressed(key);
    }
    let [exposure, blur, contact, held, far] = walk.on;

    // ANCHOR: looks
    let post = &mut ctx.scene3d.post;
    post.auto_exposure.enabled = exposure;
    post.auto_exposure.max = 3.0; // stops: the tunnel gets eight times brighter
    post.motion_blur = if blur { 0.6 } else { 0.0 };
    post.contact_shadows = if contact { 0.35 } else { 0.0 };
    ctx.scene3d.view_model = held.then(ViewModel::default);
    if far {
        walk.hills.update(ctx); // makes what isn't there yet
    } else {
        walk.hills.clear(ctx);
    }
    // ANCHOR_END: looks

    let lines = (1..).zip(NAMES).zip(walk.on);
    let lines = lines.map(|((key, name), on)| format!("{key}  {name}: {}", if on { "on" } else { "off" }));
    ctx.ui.set_text(walk.list, &lines.collect::<Vec<_>>().join("\n"));
    ctx.world.insert_resource(walk);
}

/// Out of the tunnel, round, and back in again, for ever.
fn walk(ctx: &mut Ctx) {
    let dt = ctx.time.frame_dt();
    let walk = ctx.world.resource_mut::<Walk>();
    if walk.walking {
        walk.clock += dt;
    }
    let speed = 2.6;
    let turn = 1.1; // seconds
    let way = (INSIDE - OUTSIDE) / speed;
    let round = walk.clock % (2.0 * (way + turn));
    let (back, clock) = if round < way + turn {
        (false, round)
    } else {
        (true, round - way - turn)
    };
    let along = (clock / way).min(1.0);
    let turned = ((clock - way) / turn).clamp(0.0, 1.0);
    let (from, to) = if back { (OUTSIDE, INSIDE) } else { (INSIDE, OUTSIDE) };
    let step = walk.clock * 7.0;

    let z = from + (to - from) * along;
    // The sky's light doesn't reach far into a tunnel.
    let inside = ((z + 1.0) / 8.0).clamp(0.0, 1.0);
    ctx.scene3d.lighting.ambient_intensity = 1.5 - 1.42 * inside;

    let camera = &mut ctx.scene3d.camera;
    camera.position = vec3(0.0, 1.65 + step.sin().abs() * 0.04, z);
    let ahead = if back { std::f32::consts::PI } else { 0.0 };
    let yaw = ahead + std::f32::consts::PI * turned * turned * (3.0 - 2.0 * turned);
    camera.rotation = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(-0.06);
    for item in ctx.world.query::<&mut HeldItem>().iter() {
        item.offset.position.y = HAND.y + step.sin() * 0.008;
    }
}

fn main() {
    let shot = std::env::var("SHOT").ok();
    Game::new("Ponko: a walk through a tunnel", 1280, 720)
        .setup(setup)
        .add(Phase::Animate, walk)
        .system(switches)
        .system(move |ctx: &mut Ctx| {
            let Some(path) = &shot else { return };
            if ctx.time.frame() == 660 {
                ctx.gfx.save_screenshot(path);
            }
            if ctx.time.frame() > 665 {
                ctx.quit();
            }
        })
        .run();
}
