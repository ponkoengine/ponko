//! A strategy game's camera and orders, over a hilly map with 200 units.
//!
//!   `cargo run --release --example strategy --features navmesh`
//!
//! WASD, the arrow keys or the edges of the screen move over the map, the
//! wheel zooms to the pointer, Q and E turn, and the middle button holds the
//! map. On a trackpad scroll or pinch; on a touch screen drag with one
//! finger, and pinch and turn with two. A click or a box drawn with the left
//! button chooses units, the right button sends them: each gets a place of its
//! own, and they walk around the rocks and each other. Space flies to them, Escape
//! quits.
//!
//! The rest of the map is in the dark until they have been there, and what they
//! don't see now is as they left it: red camps, whose guards are drawn only while
//! somebody sees them. High ground sees further.

use ponko::d3::*;
use ponko::flow::Formation;
use ponko::fog::{FogOfWar, HiddenInFog, RememberedInFog, Sight, Team};
use ponko::nav::{NavBakeSettings, NavSource};
use ponko::prelude::*;
use ponko::render::{MaterialDesc, MeshData};
use ponko::terrain::{TerrainMaterialDesc, TextureKind};

/// The map is this long and wide, in metres.
const SIZE: f32 = 256.0;
/// Heights along each side of it.
const N: usize = 129;
/// Units in a row, and rows.
const ROWS: (usize, usize) = (20, 10);
/// A unit is this wide, in metres.
const WIDTH: f32 = 1.0;

/// How high the ground is at (x, z).
fn height(at: Vec2) -> f32 {
    (at.x * 0.045).sin() * 3.0 + (at.y * 0.06).cos() * 2.5 + (at.x * 0.013 + at.y * 0.021).sin() * 6.0
}

#[derive(Component)]
struct Unit {
    chosen: bool,
}

// ANCHOR: map_camera
/// The camera: the engine steers it with the player's input.
fn add_camera(ctx: &mut Ctx) {
    let map = Rect::new(-SIZE / 2.0, -SIZE / 2.0, SIZE, SIZE); // x and z
    ctx.world
        .insert_resource(MapCamera::new(Vec3::ZERO).with_bounds(map).with_ground(height));
}
// ANCHOR_END: map_camera

fn build_map(ctx: &mut Ctx) {
    let corner = vec2(-SIZE / 2.0, -SIZE / 2.0);
    let step = SIZE / (N - 1) as f32;
    let heights: Vec<f32> = (0..N * N)
        .map(|i| height(corner + vec2((i % N) as f32, (i / N) as f32) * step))
        .collect();
    // Grass everywhere, in patches so that the eye has something to hold on to.
    let mut random = ponko::random::Rng::new(7);
    let grass: Vec<u8> = (0..32 * 32)
        .flat_map(|_| {
            let shade = random.range(170.0, 230.0) as u8;
            [shade / 4, shade / 2, shade / 7, 255]
        })
        .collect();
    let layers = ctx.gfx.create_texture_array(32, 32, &[&grass], TextureKind::Color);
    let weights = ctx
        .gfx
        .create_texture_array(1, 1, &[&[255, 0, 0, 0]], TextureKind::Data);
    let look = ctx
        .gfx
        .create_terrain_material(&TerrainMaterialDesc::new(layers, weights, corner, vec2(SIZE, SIZE)));
    let tile = ctx.gfx.create_terrain_tile(&heights, SIZE, look);
    ctx.world.spawn((Transform::at(vec3(corner.x, 0.0, corner.y)), tile));

    let mut ground = vec![NavSource::from_mesh(
        &MeshData::heightfield(&heights, SIZE, 1),
        Transform::at(vec3(corner.x, 0.0, corner.y)),
    )];

    // Rocks to walk around.
    let stone = ctx
        .gfx
        .create_material(MaterialDesc::color(Color::hex(0x8A8478)).with_roughness(0.9));
    let rock = MeshData::sphere(1.0, 10);
    let rock_look = Model::new(ctx.gfx.create_mesh(&rock, stone));
    for i in 0..60 {
        let turn = i as f32 * 2.4; // around the middle, further out each time
        let at = Vec2::from_angle(turn) * (24.0 + i as f32 * 1.6);
        let wide = 2.0 + (i * 7 % 5) as f32 * 0.8;
        let at = Transform {
            scale: vec3(wide, wide * 0.9, wide * 1.3),
            rotation: Quat::from_rotation_y(turn),
            ..Transform::at(vec3(at.x, height(at), at.y))
        };
        ground.push(NavSource::from_mesh(&rock, at));
        ctx.world.spawn((at, rock_look));
    }
    let settings = NavBakeSettings::default()
        .with_agent_radius(WIDTH / 2.0)
        .with_step_height(0.6)
        .with_cell_size(0.4)
        .with_cell_height(0.2);
    let mesh = NavMesh::bake(&ground, settings).expect("a map to walk on");
    ctx.world.insert_resource(mesh);

    let paint = ctx.gfx.create_material(MaterialDesc::color(Color::WHITE));
    let mut body = MeshData::capsule(2.2, WIDTH / 2.0);
    for at in &mut body.positions {
        at.y += 1.1; // an agent's position is at its feet
    }
    let body = Model::new(ctx.gfx.create_mesh(&body, paint));
    let middle = vec2(ROWS.0 as f32 - 1.0, ROWS.1 as f32 - 1.0) / 2.0;
    for i in 0..ROWS.0 * ROWS.1 {
        let at = (vec2((i % ROWS.0) as f32, (i / ROWS.0) as f32) - middle) * 1.6;
        let walks = NavAgent {
            speed: 6.0,
            acceleration: 20.0,
            radius: WIDTH / 2.0,
            ..Default::default()
        };
        let at = Transform::at(vec3(at.x, height(at), at.y));
        let sees = Sight::new(30.0);
        ctx.world
            .spawn((at, body, walks, Unit { chosen: false }, Clickable::default(), sees));
    }
    add_fog(ctx, body);
}

// ANCHOR: fog
/// Darkness over the hills, and in it camps of others with their guards.
fn add_fog(ctx: &mut Ctx, body: Model) {
    let cells = UVec2::splat(SIZE as u32 / 2);
    let mut fog = FogOfWar::on_ground(cells, 2.0).with_origin(Vec2::splat(-SIZE / 2.0));
    fog.levels_from(5.0, height);
    ctx.world.insert_resource(fog);

    let red = ctx.gfx.create_material(MaterialDesc::color(Color::hex(0xB8402F)));
    let hut = Model::new(ctx.gfx.create_mesh(&MeshData::cube(5.0), red));
    let guard = Model {
        color: Color::hex(0xD8503A),
        ..body
    };
    for camp in [
        vec2(-52.0, -30.0),
        vec2(48.0, -44.0),
        vec2(60.0, 38.0),
        vec2(-40.0, 62.0),
    ] {
        let on_ground = |at: Vec2| Transform::at(vec3(at.x, height(at), at.y));
        ctx.world
            .spawn((on_ground(camp), hut, Team(1), RememberedInFog::new(4.0)));
        for i in 0..6 {
            let at = on_ground(camp + Vec2::from_angle(i as f32) * 7.0);
            ctx.world.spawn((at, guard, Team(1), HiddenInFog));
        }
    }
}
// ANCHOR_END: fog

// ANCHOR: choose_units
/// A click chooses one unit, a box all in it, and empty ground none.
fn choose(ctx: &mut Ctx) {
    let mut chosen = ctx.pointer.clicked::<Unit>();
    if let Some(b) = ctx.pointer.selection_box(MouseButton::Left) {
        b.draw(&mut ctx.gfx, Color::WHITE);
        if !b.done {
            return;
        }
        chosen = ctx.inside_box::<Unit>(b.rect);
    } else if chosen.is_empty() {
        return;
    }
    ctx.world
        .query::<(Entity, &mut Unit)>()
        .for_each(|(e, unit)| unit.chosen = chosen.contains(&e));
}
// ANCHOR_END: choose_units

/// The chosen units are bright.
fn show_chosen(ctx: &mut Ctx) {
    ctx.world.query::<(&mut Model, &Unit)>().for_each(|(model, unit)| {
        model.color = if unit.chosen {
            Color::WHITE
        } else {
            Color::hex(0x3B6FB5)
        };
    });
}

// ANCHOR: map_orders
/// The right button sends the chosen units, Space flies to them.
fn orders(ctx: &mut Ctx) {
    let map = ctx.world.resource_mut::<MapCamera>();
    if ctx.input.mouse_pressed(MouseButton::Right)
        && !ctx.ui.wants_pointer()
        && let Some(goal) = map.ground_under(ctx.input.mouse_pos())
    {
        let mut units = ctx.world.query::<(Entity, &Unit)>();
        let chosen: Vec<Entity> = units.iter().filter(|(_, unit)| unit.chosen).map(|(e, _)| e).collect();
        ctx.order_move(&chosen, goal, Formation::Loose); // `None` for a click on a rock
    }
    if ctx.input.key_pressed(Key::Space)
        && let Some(unit) = ctx
            .world
            .query::<(&Transform, &Unit)>()
            .iter()
            .find(|(_, unit)| unit.chosen)
            .map(|(t, _)| t.position)
    {
        ctx.world.resource_mut::<MapCamera>().go_to(unit, 0.6);
    }
    if ctx.input.key_pressed(Key::Escape) {
        ctx.quit();
    }
}
// ANCHOR_END: map_orders

fn main() {
    Game::new("Ponko: strategy", 1280, 720)
        .system(choose)
        .system(orders)
        .system(show_chosen)
        .setup(|ctx| {
            build_map(ctx);
            add_camera(ctx);
        })
        .run();
}
