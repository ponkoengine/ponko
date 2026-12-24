//! Snow doesn't lie, and rain doesn't wet, under a roof. Skipped where there
//! is no GPU.
#![cfg(all(feature = "embed", feature = "3d", feature = "physics3d"))]

use ponko::d3;
use ponko::embed::Embedded;
use ponko::look::Look;
use ponko::prelude::*;
use ponko::render::{MaterialDesc, MeshData, Precipitation, PrecipitationCover, Weather};

#[path = "common/picture.rs"]
mod picture;

const SIDE: u32 = 240;
/// How high the camera is, and half of what it sees there.
const HIGH: f32 = 14.0;

fn weather(wetness: f32, snow: f32) -> Weather {
    let mut weather = Weather::default();
    weather.wetness = wetness;
    weather.snow_cover = snow;
    weather
}

/// A game that looks straight down on what `setup` makes of cubes with
/// weathering: solid ones, and some that are only seen or only solid.
struct Seen {
    game: Embedded,
    device: ponko::embed::wgpu::Device,
    queue: ponko::embed::wgpu::Queue,
}

#[derive(Clone, Copy, PartialEq)]
enum Is {
    Both,
    OnlySeen,
    OnlySolid,
}

fn cubes(game: &mut Embedded, cubes: &[(Vec3, Vec3, Is)]) {
    let ctx = game.ctx();
    let brown = MaterialDesc::color(Color::rgb(0.35, 0.22, 0.12)).with_weathering(1.0);
    let brown = ctx.gfx.create_material(brown);
    let cube = ctx.gfx.create_mesh(&MeshData::cube(1.0), brown);
    for &(at, size, is) in cubes {
        let entity = ctx.world.spawn((d3::Transform {
            scale: size,
            ..d3::Transform::at(at)
        },));
        if is != Is::OnlySolid {
            ctx.world.insert(entity, Model::new(cube));
        }
        if is != Is::OnlySeen {
            ctx.world.insert(entity, d3::Collider::cuboid(Vec3::ONE));
        }
    }
}

impl Seen {
    fn new() -> Option<Self> {
        let (device, queue, gpu) = picture::gpu()?;
        let game = Game::new("Roofs", 1, 1).physics3d(Vec3::ZERO);
        let mut game = game.embed(&gpu, SIDE, SIDE).unwrap();
        let ctx = game.ctx();
        ctx.show_look(Look::Flat, 0.0);
        ctx.scene3d.lighting.shadows = false;
        let camera = &mut ctx.scene3d.camera;
        camera.position = vec3(0.0, HIGH, 0.0);
        camera.rotation = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
        camera.fov_y = 1.0;
        Some(Self { game, device, queue })
    }

    /// How bright it is under each of `points` (the ground is at 0).
    fn at<const N: usize>(&mut self, points: [Vec3; N]) -> [f32; N] {
        for _ in 0..12 {
            self.game.step(1.0 / 60.0, 1);
        }
        let shot = picture::picture(&self.game, &self.device, &self.queue);
        points.map(|p| {
            let metre = SIDE as f32 / (2.0 * (HIGH - p.y) * 0.5f32.tan());
            let pixel = (vec2(p.x, p.z) * metre + SIDE as f32 * 0.5).as_uvec2();
            let [r, g, b, _] = shot.at(pixel.x, pixel.y);
            (f32::from(r) + f32::from(g) + f32::from(b)) / 3.0
        })
    }
}

const GROUND: (Vec3, Vec3, Is) = (vec3(0.0, -0.5, 0.0), vec3(40.0, 1.0, 40.0), Is::Both);
const WALLS: [(Vec3, Vec3, Is); 3] = [
    (vec3(-3.0, 1.5, 0.0), vec3(0.2, 3.0, 6.0), Is::Both),
    (vec3(3.0, 1.5, 0.0), vec3(0.2, 3.0, 6.0), Is::Both),
    (vec3(0.0, 1.5, -3.0), vec3(6.0, 3.0, 0.2), Is::Both),
];
/// Over those, open to the front. Not seen, so that the camera sees below it.
const ROOF: (Vec3, Vec3, Is) = (vec3(0.0, 3.1, 0.0), vec3(6.4, 0.2, 6.4), Is::OnlySolid);

const OUTSIDE: Vec3 = vec3(5.0, 0.0, 1.0);
const INSIDE: [Vec3; 3] = [vec3(0.0, 0.0, 0.0), vec3(-2.75, 0.0, 1.0), vec3(1.0, 0.0, 2.7)];

#[test]
fn snow_and_wetness_stop_at_a_roof() {
    let Some(mut seen) = Seen::new() else { return };
    cubes(&mut seen.game, &[GROUND]);
    cubes(&mut seen.game, &WALLS);
    let points = [INSIDE[0], INSIDE[1], INSIDE[2], OUTSIDE];
    let dry = seen.at(points);
    seen.game.ctx().scene3d.weather = weather(0.0, 1.0);
    // The negative control: no roof, and it snows in.
    let open = seen.at(points);
    assert!(
        open.iter().zip(dry).all(|(o, d)| *o > d * 1.5),
        "open {open:?}, dry {dry:?}"
    );
    cubes(&mut seen.game, &[ROOF]);
    let roofed = seen.at(points);
    assert!(
        (0..3).all(|i| (roofed[i] - dry[i]).abs() < 2.0),
        "{roofed:?}, dry {dry:?}"
    );
    assert!((roofed[3] - open[3]).abs() < 2.0, "{roofed:?}, open {open:?}");
    // Rain darkens the street, not the floor.
    seen.game.ctx().scene3d.weather = weather(1.0, 0.0);
    let wet = seen.at(points);
    assert!((0..3).all(|i| (wet[i] - dry[i]).abs() < 2.0), "{wet:?}, dry {dry:?}");
    assert!((wet[3] - dry[3]).abs() > 4.0, "{wet:?}, dry {dry:?}");
    // What the game says itself counts instead: here that nothing is a roof.
    let nothing = PrecipitationCover::new(vec2(-9.0, -9.0), 18.0, 1, vec![f32::NEG_INFINITY]);
    let ctx = seen.game.ctx();
    ctx.scene3d.weather = weather(0.0, 1.0);
    ctx.scene3d.precipitation = Some(Precipitation::snow().with_intensity(0.0).with_cover(nothing));
    let own = seen.at(points);
    assert!(own.iter().zip(dry).all(|(o, d)| *o > d * 1.5), "{own:?}, dry {dry:?}");
}

#[test]
fn a_box_around_a_house_is_no_roof() {
    let Some(mut seen) = Seen::new() else { return };
    // The house is lower at its sides than the one box it is solid as.
    let low = (vec3(0.0, 1.0, 0.0), vec3(6.0, 2.0, 6.0), Is::OnlySeen);
    let solid = (vec3(0.0, 2.0, 0.0), vec3(6.0, 4.0, 6.0), Is::OnlySolid);
    cubes(&mut seen.game, &[GROUND, low, solid]);
    let points = [vec3(1.0, 2.0, 1.0), OUTSIDE];
    let dry = seen.at(points);
    seen.game.ctx().scene3d.weather = weather(0.0, 1.0);
    let snowy = seen.at(points);
    assert!(
        snowy.iter().zip(dry).all(|(s, d)| *s > d * 1.5),
        "{snowy:?}, dry {dry:?}"
    );
}

/// A house with an open door on hilly ground, seen from the front.
#[test]
fn snow_ends_at_the_door_of_a_house_on_hilly_ground() {
    use ponko::terrain::{TerrainMaterialDesc, TextureKind};
    let Some(mut seen) = Seen::new() else { return };
    let ctx = seen.game.ctx();
    // Hills up to as steep as 45 degrees around a flat place.
    const N: usize = 81;
    let height = |x: f32, z: f32| {
        let hill = (vec2(x, z).length() - 8.0).clamp(0.0, 6.0);
        hill * (0.75 + 0.25 * (x * 0.9).sin())
    };
    let at = |i: usize| i as f32 * 0.5 - 20.0;
    let heights: Vec<f32> = (0..N * N).map(|i| height(at(i % N), at(i / N))).collect();
    let layers = ctx
        .gfx
        .create_texture_array(1, 1, &[&[90, 56, 30, 255]], TextureKind::Color);
    let weights = ctx
        .gfx
        .create_texture_array(1, 1, &[&[255, 0, 0, 0]], TextureKind::Data);
    let ground = TerrainMaterialDesc::new(layers, weights, Vec2::splat(-20.0), Vec2::splat(40.0)).with_weathering(1.0);
    let ground = ctx.gfx.create_terrain_material(&ground);
    let tile = ctx.gfx.create_terrain_tile(&heights, 40.0, ground);
    let solid = ctx.physics3d.heightfield(&heights, 40.0);
    ctx.world.spawn((
        d3::Transform::at(vec3(-20.0, 0.0, -20.0)),
        tile,
        d3::Collider::mesh(solid),
    ));
    let camera = &mut ctx.scene3d.camera;
    camera.position = vec3(0.0, 4.5, 13.0);
    camera.look_at(vec3(0.0, 1.0, 0.0));
    cubes(&mut seen.game, &WALLS);
    cubes(
        &mut seen.game,
        &[
            (vec3(-2.0, 1.5, 3.0), vec3(2.2, 3.0, 0.2), Is::Both),
            (vec3(2.0, 1.5, 3.0), vec3(2.2, 3.0, 0.2), Is::Both),
            (ROOF.0, ROOF.1, Is::Both),
        ],
    );
    let mut shot = |snow: f32, falls: Option<Precipitation>| {
        let ctx = seen.game.ctx();
        ctx.scene3d.weather = weather(0.0, snow);
        ctx.scene3d.precipitation = falls;
        for _ in 0..12 {
            seen.game.step(1.0 / 60.0, 1);
        }
        picture::picture(&seen.game, &seen.device, &seen.queue)
    };
    let nothing = PrecipitationCover::new(vec2(-20.0, -20.0), 40.0, 1, vec![f32::NEG_INFINITY]);
    let nothing = Precipitation::snow().with_intensity(0.0).with_cover(nothing);
    let (dry, open, roofed) = (shot(0.0, None), shot(1.0, Some(nothing)), shot(1.0, None));
    let off = |a: [u8; 4], b: [u8; 4]| (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap();
    let at = |x: f32, y: f32| ((x * SIDE as f32) as u32, (y * SIDE as f32) as u32);
    // The floor behind the door, and the ground before it.
    let (floor, ground) = (at(0.5, 0.62), at(0.5, 0.7));
    assert!(off(open.at(floor.0, floor.1), dry.at(floor.0, floor.1)) > 60);
    assert!(off(roofed.at(floor.0, floor.1), dry.at(floor.0, floor.1)) < 3);
    assert!(off(roofed.at(ground.0, ground.1), dry.at(ground.0, ground.1)) > 60);
    // The hills, however steep, are under no roof.
    let hills = (0..SIDE * 3 / 10).flat_map(|y| (0..SIDE).map(move |x| (x, y)));
    let bare = hills.filter(|&(x, y)| off(roofed.at(x, y), open.at(x, y)) > 8).count();
    assert_eq!(bare, 0, "pixels of the hills that lost their snow");
}
