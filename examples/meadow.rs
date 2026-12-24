//! A meadow with one component: [`Grass`] on a terrain, with flowers in it,
//! a path that stays free, wind, and somebody who leaves a trail.
//!
//!   `cargo run --release --example meadow --features 3d`
//!
//! - W A S D or a stick: walk (until then the figure walks by itself);
//!   mouse: look around. Shift: run.
//! - 1: as it is in nature, 2: as in a drawn film.
//! - T: morning, noon, evening, night. G: calm, breeze, storm. Escape: quit.
//! - `STYLE=2`, `DAY=evening`, `WIND=storm` start with that;
//!   `QUALITY=low` with that quality; `VIEW=near|far|above|trail` with the camera
//!   there; `GRASS=0` without grass. `SHOT=path.png` saves frame 200 and
//!   quits.
//! - As a benchmark: `PONKO_BENCH=600 PONKO_BENCH_STEP=16.667` before the
//!   command, with `QUALITY=...` and `GRASS=0` to compare.

use ponko::attach::Attached3D;
use ponko::d3::{ThirdPersonCamera, Transform};
use ponko::prelude::*;
use ponko::render::{GraphicsQuality, MaterialDesc, MeshData, Model, Wind};
use ponko::terrain::{Grass, PushesGrass, TerrainFile};

/// The terrain is 128 m wide, its middle at zero.
const CORNER: Vec3 = vec3(-64.0, 0.0, -64.0);

struct Meadow {
    ground: Entity,
    flowers: Entity,
    walker: Entity,
    day: usize,
    wind: usize,
    /// Until a key is pressed the figure walks by itself.
    by_itself: bool,
    /// The camera stands still instead: from where it looks to where.
    view: Option<(Vec3, Vec3)>,
}

const DAYS: [(&str, Look); 4] = [
    ("morning", Look::Morning),
    ("noon", Look::SunnyDay),
    ("evening", Look::Evening),
    ("night", Look::Night),
];

const WINDS: [(&str, Vec2, f32); 3] = [
    ("calm", vec2(0.4, 0.1), 0.2),
    ("breeze", vec2(3.0, 1.2), 0.6),
    ("storm", vec2(13.0, 5.0), 0.9),
];

// ANCHOR: grass
/// Grass and flowers as they are in nature.
fn natural(ctx: &mut Ctx, ground: Entity, flowers: Entity) {
    ctx.world.insert(ground, Grass::default().on_layer("grass"));
    ctx.world.insert(
        flowers,
        Grass::default()
            .on_layer("grass")
            .picture("terrain/daisy.png")
            .blade(0.16, 0.42)
            .density(0.35),
    );
}

/// Large, bright blades as in a drawn film.
fn drawn(ctx: &mut Ctx, ground: Entity, flowers: Entity) {
    let mut grass = Grass::default()
        .on_layer("grass")
        .blade(0.09, 0.55)
        .colors(Color::hex(0x1E7A5A), Color::hex(0xB9F27C))
        .density(0.8);
    (grass.variation, grass.match_ground) = (0.25, 0.15);
    ctx.world.insert(ground, grass);
    ctx.world.remove::<Grass>(flowers);
}
// ANCHOR_END: grass

fn set_style(ctx: &mut Ctx, style: usize) {
    let (ground, flowers) = {
        let meadow = ctx.world.resource::<Meadow>();
        (meadow.ground, meadow.flowers)
    };
    if std::env::var("GRASS").is_ok_and(|v| v == "0") {
        return;
    }
    match style {
        2 => drawn(ctx, ground, flowers),
        _ => natural(ctx, ground, flowers),
    }
}

fn set_wind(ctx: &mut Ctx, wind: usize) {
    let (_, velocity, gusts) = WINDS[wind];
    ctx.scene3d.wind = Wind::new(velocity).with_gusts(gusts);
}

fn said(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

fn main() {
    Game::new("Ponko: a meadow", 1280, 720).setup(setup).system(play).run();
}

fn setup(ctx: &mut Ctx) {
    let ground = match TerrainFile::spawn(ctx, "terrain/meadow.json", CORNER) {
        Ok(ground) => ground,
        Err(e) => {
            eprintln!("{e}");
            return ctx.quit();
        }
    };
    let flowers = ctx.world.spawn((Transform::default(), Attached3D::to(ground)));

    // Somebody to walk through it.
    let coat = ctx
        .gfx
        .create_material(MaterialDesc::color(Color::hex(0xC24B38)).with_roughness(0.8));
    let skin = ctx
        .gfx
        .create_material(MaterialDesc::color(Color::hex(0xE8B48C)).with_roughness(0.7));
    let body = ctx.gfx.create_mesh(&MeshData::cylinder(1.0, 0.27), coat);
    let head = ctx.gfx.create_mesh(&MeshData::sphere(0.2, 24), skin);
    let walker = ctx.world.spawn((
        Transform::at(vec3(-3.0, 0.0, 12.0)),
        Model::new(body),
        CameraTarget,
        PushesGrass::default(),
    ));
    let on_top = Transform::at(vec3(0.0, 0.85, 0.0));
    ctx.world.spawn((
        Transform::default(),
        Model::new(head),
        Attached3D::to(walker).offset(on_top),
    ));
    let named = |list: &[&str], name: &str, or: usize| list.iter().position(|n| *n == name).unwrap_or(or);
    let day = named(&DAYS.map(|d| d.0), &said("DAY"), 2);
    let wind = named(&WINDS.map(|w| w.0), &said("WIND"), 1);
    let view = match said("VIEW").as_str() {
        "near" => Some((vec3(-6.0, 0.7, 14.0), vec3(-2.0, 0.4, 8.0))),
        "far" => Some((vec3(4.0, 5.0, 40.0), vec3(0.0, 1.0, 0.0))),
        "trail" => Some((vec3(-1.0, 4.5, 16.0), vec3(0.5, 0.0, 11.0))),
        "above" => Some((vec3(6.0, 28.0, 30.0), vec3(0.0, 0.0, 6.0))),
        _ => None,
    };
    if view.is_none() {
        let mut rig = ThirdPersonCamera::default();
        (rig.distance, rig.height, rig.yaw, rig.pitch) = (5.5, 0.6, 0.35, -0.22);
        ctx.world.insert_resource(rig);
    }
    ctx.world.insert_resource(Meadow {
        ground,
        flowers,
        walker,
        day,
        wind,
        by_itself: true,
        view,
    });
    ctx.show_look(DAYS[day].1, 0.0);
    set_wind(ctx, wind);
    set_style(ctx, said("STYLE").parse().unwrap_or(1));
    let quality = match said("QUALITY").as_str() {
        "minimal" => Some(GraphicsQuality::Minimal),
        "low" => Some(GraphicsQuality::Low),
        "medium" => Some(GraphicsQuality::Medium),
        "high" => Some(GraphicsQuality::High),
        "ultra" => Some(GraphicsQuality::Ultra),
        _ => None,
    };
    if let Some(quality) = quality {
        ctx.scene3d.set_quality(quality);
    }
}

fn play(ctx: &mut Ctx) {
    if ctx.input.key_pressed(Key::Escape) {
        ctx.quit();
    }
    for (key, style) in [(Key::Num1, 1), (Key::Num2, 2)] {
        if ctx.input.key_pressed(key) {
            set_style(ctx, style);
        }
    }
    if ctx.input.key_pressed(Key::T) {
        let meadow = ctx.world.resource_mut::<Meadow>();
        meadow.day = (meadow.day + 1) % DAYS.len();
        let look = DAYS[meadow.day].1;
        ctx.show_look(look, 3.0);
    }
    if ctx.input.key_pressed(Key::G) {
        let meadow = ctx.world.resource_mut::<Meadow>();
        meadow.wind = (meadow.wind + 1) % WINDS.len();
        let wind = meadow.wind;
        set_wind(ctx, wind);
    }
    walk(ctx);
    if let Ok(path) = std::env::var("SHOT") {
        match ctx.time.frame() {
            200 => ctx.gfx.save_screenshot(&path),
            203 => ctx.quit(),
            _ => {}
        }
    }
}

/// Moves the figure over the ground, and the camera with it.
fn walk(ctx: &mut Ctx) {
    if let Some(rig) = ctx.world.get_resource_mut::<ThirdPersonCamera>() {
        rig.look_input(&ctx.input);
    }
    let input = &ctx.input;
    let held = |plus: Key, minus: Key| f32::from(i8::from(input.key_down(plus)) - i8::from(input.key_down(minus)));
    let keys = vec2(held(Key::D, Key::A), held(Key::W, Key::S));
    let speed = if input.key_down(Key::LeftShift) { 6.0 } else { 2.2 };
    let rig = ctx.world.get_resource::<ThirdPersonCamera>();
    let chosen = rig.map_or(Vec3::ZERO, |rig| rig.walk_direction(keys));
    let time = ctx.time.elapsed() as f32;
    let dt = ctx.time.frame_dt();
    let meadow = ctx.world.resource_mut::<Meadow>();
    meadow.by_itself &= keys == Vec2::ZERO;
    let wish = if meadow.by_itself {
        // Round and round, through the grass and over the path.
        vec3((time * 0.35).cos(), 0.0, -(time * 0.35).sin())
    } else {
        chosen
    };
    let (ground, walker, view) = (meadow.ground, meadow.walker, meadow.view);
    let Some(mut at) = ctx.world.get::<Transform>(walker).copied() else {
        return;
    };
    at.position += wish * speed * dt;
    let limit = vec3(60.0, 0.0, 60.0);
    at.position = at.position.clamp(-limit, limit + Vec3::Y * 100.0);
    let height = |x: f32, z: f32| {
        let map = ctx.terrain(ground)?;
        Some(map.height_at(x - CORNER.x, z - CORNER.z)? + CORNER.y)
    };
    at.position.y = height(at.position.x, at.position.z).unwrap_or(0.0) + 0.65;
    at.turn_towards(wish, 8.0 * dt);
    if let Some((eye, look_at)) = view {
        let on_ground = |p: Vec3| vec3(p.x, p.y + height(p.x, p.z).unwrap_or(0.0), p.z);
        let (eye, look_at) = (on_ground(eye), on_ground(look_at));
        ctx.scene3d.camera.position = eye;
        ctx.scene3d.camera.look_at(look_at);
    }
    ctx.world.insert(walker, at);
}
