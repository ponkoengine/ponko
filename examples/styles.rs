//! One village in five styles, each switched on with one line: as it is,
//! with toon light, with outlines, with both as in a drawn film, and in
//! large pixels as on an old console.
//!
//!   `cargo run --release --example styles --features 3d`
//!
//! - 1 to 5: the styles. T: morning, noon, evening, night. Escape: quit.
//! - `STYLE=4`, `DAY=evening` start with that; `VIEW=near|far|lamp` with
//!   the camera there instead of going round. `SHOT=path.png` saves frame
//!   200 and quits.
//! - As a benchmark: `PONKO_BENCH=600 PONKO_BENCH_STEP=16.667` before the
//!   command.
//!
//! The models are those of the adventure starter kit
//! (`ponko new --kit adventure`), CC0 by Kay Lousberg; see `CREDITS.md` there.

use ponko::assets::AssetSource;
use ponko::d3::{PointLight, Transform};
use ponko::prelude::*;
use ponko::render::{Blend, MaterialDesc, MeshData, Model, Outline, Retro, Toon};
use ponko::terrain::TerrainFile;

/// The starter kit's files that the village needs, in the program: they lie
/// outside `assets/`, which is all a browser can fetch.
struct Kit;

macro_rules! kit {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_bytes!(concat!("../crates/ponko_cli/templates/kits/adventure/assets/", $name)))),*]
    };
}

const FILES: &[(&str, &[u8])] = kit![
    "models/barrel.glb",
    "models/building_church_blue.glb",
    "models/building_home_A_blue.glb",
    "models/building_home_B_red.glb",
    "models/building_well_blue.glb",
    "models/building_windmill_blue.glb",
    "models/cloud_big.glb",
    "models/crate_A_big.glb",
    "models/elder.glb",
    "models/hero.glb",
    "models/mountain_A_grass_trees.glb",
    "models/rock_single_C.glb",
    "models/rock_single_E.glb",
    "models/tree_single_A.glb",
    "models/tree_single_B.glb",
    "models/trees_A_medium.glb",
    "models/wheelbarrow.glb",
    "models/village.png",
    "terrain/grass.png",
    "terrain/path.png",
    "terrain/rock.png",
    "terrain/village-heights.png",
    "terrain/village-weights.png",
    "terrain/village.json",
];

impl AssetSource for Kit {
    fn id(&self) -> &str {
        "adventure kit"
    }

    fn read(&self, name: &str) -> Result<Vec<u8>, Error> {
        let file = FILES.iter().find(|file| file.0 == name);
        file.map(|file| file.1.to_vec())
            .ok_or_else(|| Error::new(ErrorKind::NotFound, format!("the village has no {name}")))
    }
}

const STYLES: [&str; 5] = ["As it is", "Toon light", "Outlines", "Drawn film", "Old console"];

const DAYS: [(&str, Look); 4] = [
    ("morning", Look::Morning),
    ("noon", Look::SunnyDay),
    ("evening", Look::Evening),
    ("night", Look::Night),
];

/// (model, where, turn in degrees, size)
const VILLAGE: [(&str, Vec3, f32, f32); 24] = [
    ("building_home_A_blue", vec3(-10.5, 0.0, 7.0), 115.0, 7.0),
    ("building_home_B_red", vec3(10.0, 0.0, 4.5), -100.0, 7.0),
    ("building_home_B_red", vec3(-11.5, 0.0, -6.0), 75.0, 7.0),
    ("building_home_A_blue", vec3(10.5, 0.0, -9.5), -60.0, 7.0),
    ("building_church_blue", vec3(-1.5, 0.0, -17.0), 5.0, 8.0),
    ("building_windmill_blue", vec3(22.0, 3.6, -20.0), -35.0, 8.0),
    ("building_well_blue", vec3(0.0, 0.0, 0.0), 20.0, 4.0),
    ("barrel", vec3(6.0, 0.0, 3.0), 20.0, 5.0),
    ("barrel", vec3(6.3, 0.0, 4.2), 70.0, 5.0),
    ("crate_A_big", vec3(5.9, 0.0, 1.8), 12.0, 5.0),
    ("wheelbarrow", vec3(-6.0, 0.0, 4.0), 140.0, 5.0),
    ("tree_single_A", vec3(-6.0, 0.0, 10.0), 0.0, 5.0),
    ("tree_single_B", vec3(6.5, 0.0, -14.0), 40.0, 5.0),
    ("tree_single_A", vec3(14.0, 0.0, -2.5), 80.0, 5.5),
    ("tree_single_B", vec3(-15.0, 0.0, 0.5), 200.0, 5.5),
    ("tree_single_A", vec3(-9.0, 0.0, -14.0), 300.0, 5.0),
    ("trees_A_medium", vec3(-20.0, 0.0, -18.0), 10.0, 7.0),
    ("trees_A_medium", vec3(12.0, 0.0, -24.0), 100.0, 7.0),
    ("mountain_A_grass_trees", vec3(-30.0, -1.0, -42.0), 0.0, 14.0),
    ("mountain_A_grass_trees", vec3(24.0, -1.0, -52.0), 130.0, 17.0),
    ("rock_single_C", vec3(-3.8, 0.0, 6.5), 40.0, 5.0),
    ("rock_single_E", vec3(4.2, 0.0, -5.5), 10.0, 5.0),
    ("cloud_big", vec3(-14.0, 17.0, -34.0), 0.0, 3.5),
    ("cloud_big", vec3(17.0, 20.0, -44.0), 60.0, 4.5),
];

struct Village {
    day: usize,
    style: usize,
    /// The camera stands still: from where it looks to where.
    view: Option<(Vec3, Vec3)>,
}

// ANCHOR: styles
fn set_style(ctx: &mut Ctx, style: usize) {
    (
        ctx.scene3d.lighting.toon,
        ctx.scene3d.post.outline,
        ctx.scene3d.post.retro,
    ) = (None, None, None);
    match style {
        2 => ctx.scene3d.lighting.toon = Some(Toon::default()),
        3 => ctx.scene3d.post.outline = Some(Outline::default()),
        4 => {
            ctx.scene3d.lighting.toon = Some(Toon::steps(2));
            ctx.scene3d.post.outline = Some(Outline::new(Color::hex(0x2A1830), 2.5));
        }
        5 => ctx.scene3d.post.retro = Some(Retro::default()),
        _ => {}
    }
}
// ANCHOR_END: styles

fn said(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

fn main() {
    Game::new("Ponko: styles", 1280, 720).setup(setup).system(play).run();
}

fn setup(ctx: &mut Ctx) {
    ctx.assets.add_source(Kit);
    if let Err(e) = TerrainFile::spawn(ctx, "terrain/village.json", vec3(-48.0, 0.0, -48.0)) {
        eprintln!("{e}");
        return ctx.quit();
    }
    for (name, at, turn, size) in VILLAGE {
        let mesh = ctx.gfx.load_mesh(&format!("models/{name}.glb"));
        let mut place = Transform::at(at);
        place.scale = Vec3::splat(size);
        place.rotation = Quat::from_rotation_y(turn.to_radians());
        ctx.world.spawn((place, Model::new(mesh)));
    }
    for (name, clip, at, turn) in [
        ("hero", "cheer", vec3(-1.6, 0.0, 4.4), 20.0),
        ("elder", "talk", vec3(1.7, 0.0, 3.6), -40.0),
    ] {
        let mut someone = ctx.gfx.load_character(&format!("models/{name}.glb"));
        someone.play(clip);
        let mut place = Transform::at(at);
        place.rotation = Quat::from_rotation_y(f32::to_radians(turn));
        ctx.world.spawn((place, someone));
    }
    // Lamps, and a glass ball to look through.
    let lamps = [vec3(3.4, 2.4, 5.6), vec3(-5.6, 2.4, 1.2), vec3(5.4, 2.4, -2.2)];
    let glow = ctx
        .gfx
        .create_material(MaterialDesc::color(Color::hex(0xFFD9A0)).with_emissive(Color::rgb(3.0, 2.4, 1.7)));
    let wood = ctx
        .gfx
        .create_material(MaterialDesc::color(Color::hex(0x5A3B28)).with_roughness(0.9));
    let bulb = ctx.gfx.create_mesh(&MeshData::sphere(0.2, 16), glow);
    let post = ctx.gfx.create_mesh(&MeshData::cylinder(2.3, 0.07), wood);
    for lamp in lamps {
        let light = PointLight {
            color: Color::hex(0xFFB868),
            range: 9.0,
            shadows: true,
            ..default()
        };
        ctx.world.spawn((Transform::at(lamp), Model::new(bulb), light));
        ctx.world.spawn((Transform::at(lamp.with_y(1.15)), Model::new(post)));
    }
    let glass = ctx.gfx.create_material(
        MaterialDesc::color(Color::rgba(0.55, 0.85, 1.0, 0.35))
            .with_roughness(0.08)
            .with_blend(Blend::Transparent),
    );
    let ball = ctx.gfx.create_mesh(&MeshData::sphere(0.75, 32), glass);
    ctx.world.spawn((Transform::at(vec3(0.2, 1.0, 6.2)), Model::new(ball)));

    let day = DAYS.iter().position(|d| d.0 == said("DAY")).unwrap_or(1);
    let style = said("STYLE").parse().unwrap_or(4);
    let view = match said("VIEW").as_str() {
        "near" => Some((vec3(0.9, 1.9, 9.4), vec3(0.0, 1.1, 3.0))),
        "far" => Some((vec3(16.0, 11.0, 30.0), vec3(0.0, 2.0, -4.0))),
        "lamp" => Some((vec3(6.6, 2.2, 9.0), vec3(1.0, 1.0, 3.6))),
        _ => None,
    };
    ctx.world.insert_resource(Village { day, style, view });
    ctx.show_look(DAYS[day].1, 0.0);
    set_style(ctx, style);
}

fn play(ctx: &mut Ctx) {
    if ctx.input.key_pressed(Key::Escape) {
        ctx.quit();
    }
    for (style, key) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5]
        .into_iter()
        .enumerate()
    {
        if ctx.input.key_pressed(key) {
            ctx.world.resource_mut::<Village>().style = style + 1;
            set_style(ctx, style + 1);
        }
    }
    if ctx.input.key_pressed(Key::T) {
        let village = ctx.world.resource_mut::<Village>();
        village.day = (village.day + 1) % DAYS.len();
        let look = DAYS[village.day].1;
        ctx.show_look(look, 2.0);
    }
    let village = ctx.world.resource::<Village>();
    let round = (ctx.time.elapsed() as f32 * 0.15).sin() * 0.6;
    let (eye, look_at) = village
        .view
        .unwrap_or((vec3(round.sin() * 15.0, 4.6, round.cos() * 15.0), vec3(0.0, 1.8, 0.0)));
    let dark = village.day >= 2;
    let style = STYLES[village.style.clamp(1, 5) - 1];
    let words = format!("{style}\n1 to 5: styles   T: {}", DAYS[village.day].0);
    ctx.scene3d.camera.position = eye;
    ctx.scene3d.camera.look_at(look_at);
    for lamp in ctx.world.query::<&mut PointLight>().iter() {
        lamp.intensity = if dark { 14.0 } else { 0.0 };
    }
    ctx.gfx.draw_text(&words, vec2(24.0, 24.0), 22.0, Color::WHITE);
    if let Ok(path) = std::env::var("SHOT") {
        match ctx.time.frame() {
            200 => ctx.gfx.save_screenshot(&path),
            203 => ctx.quit(),
            _ => {}
        }
    }
}
