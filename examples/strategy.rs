//! The camera of a strategy game, over a hilly map with 200 units.
//!
//!   `cargo run --release --example strategy --features 3d`
//!
//! WASD, the arrow keys or the edges of the screen move over the map, the
//! wheel zooms to the pointer, Q and E turn, and the middle button holds the
//! map. On a trackpad scroll or pinch; on a touch screen drag with one
//! finger, and pinch and turn with two. A click or a box drawn with the left
//! button chooses units, the right button sends them, Space flies to them,
//! Escape quits.

use ponko::d3::*;
use ponko::prelude::*;
use ponko::render::{MaterialDesc, MeshData};
use ponko::terrain::{TerrainMaterialDesc, TextureKind};

/// The map is this long and wide, in metres.
const SIZE: f32 = 256.0;
/// Heights along each side of it.
const N: usize = 129;
/// Units in a row, and rows.
const ROWS: (usize, usize) = (20, 10);
/// Metres per second.
const MARCH: f32 = 6.0;

/// How high the ground is at (x, z).
fn height(at: Vec2) -> f32 {
    (at.x * 0.045).sin() * 3.0 + (at.y * 0.06).cos() * 2.5 + (at.x * 0.013 + at.y * 0.021).sin() * 6.0
}

/// A unit on its way to `goal`.
#[derive(Component)]
struct Unit {
    goal: Vec2,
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
    let grass: Vec<u8> = (0..32 * 32)
        .flat_map(|i| {
            let shade = 170 + (i * 73 % 61) as u8;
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

    let paint = ctx.gfx.create_material(MaterialDesc::color(Color::WHITE));
    let body = Model::new(ctx.gfx.create_mesh(&MeshData::sphere(0.5, 12), paint));
    for i in 0..ROWS.0 * ROWS.1 {
        let goal = place_in_line(i, Vec2::ZERO);
        let at = Transform {
            scale: vec3(1.0, 2.2, 1.0),
            ..Transform::at(vec3(goal.x, height(goal), goal.y))
        };
        let unit = Unit { goal, chosen: false };
        ctx.world.spawn((at, body, unit, Clickable::default()));
    }
}

/// Where the `i`-th unit stands when they are sent to `goal`.
fn place_in_line(i: usize, goal: Vec2) -> Vec2 {
    let (across, back) = ((i % ROWS.0) as f32, (i / ROWS.0) as f32);
    let middle = vec2(ROWS.0 as f32 - 1.0, ROWS.1 as f32 - 1.0) / 2.0;
    goal + (vec2(across, back) - middle) * 1.6
}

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
        let mut i = 0;
        ctx.world.query::<&mut Unit>().for_each(|unit| {
            if !unit.chosen {
                return;
            }
            unit.goal = place_in_line(i, vec2(goal.x, goal.z));
            i += 1;
        });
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

/// A simulation system: the units walk over the ground to their goals.
fn march(ctx: &mut Ctx) {
    let step = MARCH * ctx.time.dt();
    ctx.world.query::<(&mut Transform, &Unit)>().for_each(|(t, unit)| {
        let at = vec2(t.position.x, t.position.z).move_towards(unit.goal, step);
        t.position = vec3(at.x, height(at) + 1.0, at.y);
    });
}

fn main() {
    Game::new("Ponko: strategy camera", 1280, 720)
        .sim_system(march)
        .system(choose)
        .system(orders)
        .system(show_chosen)
        .setup(|ctx| {
            build_map(ctx);
            add_camera(ctx);
        })
        .run();
}
