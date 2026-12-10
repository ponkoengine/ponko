//! A grid of city streets with 4,000 cars and 400 birds circling above, all of
//! them instances that follow paths: `cargo run --example path_instances
//! --features 3d`. Space pauses the cars, 1 to 3 set their speed, Escape
//! quits.
//!
//! Each block of the city is a closed path round it; a car drives round
//! one block in the right-hand lane, either way round, at its own speed.
//! The birds circle on smooth loops high up, bobbing and leaning into the
//! turns. The game sends their paths and motions once: from then on a
//! frame uploads the batches' clocks and nothing else, and the GPU places
//! every instance.
use ponko::d3::Transform;
use ponko::prelude::*;
use ponko::render::{InstanceBatch, InstanceBatchOptions, InstancePath, MaterialDesc, MeshData, Model, PathMotion};

/// Blocks along each side of the city.
pub const BLOCKS: usize = 12;
/// Metres from one street's middle to the next.
const BLOCK: f32 = 40.0;
/// Cars in the city.
pub const CARS: usize = 4_000;
/// Birds above it, on as many loops.
pub const BIRDS: usize = 400;
const FLOCKS: usize = 8;

/// The city's two batches.
pub struct City {
    pub cars: InstanceBatch,
    pub birds: InstanceBatch,
}

/// A small random number generator (xorshift), so the city is the same
/// every run.
struct Dice(u32);
impl Dice {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32
    }
}

// ANCHOR: path_streets
/// One closed path round each block, along the streets' middles: the
/// cars keep to their lanes either side of it.
fn streets() -> Vec<InstancePath> {
    let half = BLOCKS as f32 * BLOCK / 2.0;
    let mut paths = Vec::with_capacity(BLOCKS * BLOCKS);
    for z in 0..BLOCKS {
        for x in 0..BLOCKS {
            let (x0, z0) = (x as f32 * BLOCK - half, z as f32 * BLOCK - half);
            let (x1, z1) = (x0 + BLOCK, z0 + BLOCK);
            paths.push(
                InstancePath::polyline(vec![
                    vec3(x0, 0.0, z0),
                    vec3(x1, 0.0, z0),
                    vec3(x1, 0.0, z1),
                    vec3(x0, 0.0, z1),
                ])
                .with_closed(true),
            );
        }
    }
    paths
}

/// Each car round its block, in the right-hand lane: forwards round it or
/// backwards (a negative speed), 8 to 16 metres a second.
fn cars(dice: &mut Dice, blocks: usize) -> Vec<PathMotion> {
    (0..CARS)
        .map(|_| {
            let block = ((dice.next() * blocks as f32) as usize).min(blocks - 1);
            let way = if dice.next() < 0.5 { 1.0 } else { -1.0 };
            let speed = 8.0 + dice.next() * 8.0;
            PathMotion::new(block as u32, dice.next() * 4.0 * BLOCK, way * speed).with_lane(2.0)
        })
        .collect()
}
// ANCHOR_END: path_streets

// ANCHOR: path_birds
/// Smooth loops high over the city, and birds on them that bob and bank.
fn flocks(dice: &mut Dice) -> (Vec<InstancePath>, Vec<PathMotion>) {
    let loops = (0..FLOCKS)
        .map(|f| {
            let center = vec3(dice.next() - 0.5, 0.0, dice.next() - 0.5) * BLOCKS as f32 * BLOCK * 0.6;
            let (radius, height) = (40.0 + dice.next() * 60.0, 35.0 + f as f32 * 4.0);
            let points = (0..6)
                .map(|k| {
                    let a = k as f32 / 6.0 * std::f32::consts::TAU;
                    // A little out of round, so each loop has its own shape.
                    let r = radius * (0.8 + 0.4 * dice.next());
                    center + vec3(a.cos() * r, height + dice.next() * 6.0, a.sin() * r)
                })
                .collect::<Vec<_>>();
            InstancePath::smooth(points).with_closed(true)
        })
        .collect::<Vec<_>>();
    let birds = (0..BIRDS)
        .map(|i| {
            let speed = 14.0 + dice.next() * 6.0;
            PathMotion::new((i % FLOCKS) as u32, dice.next() * 500.0, speed)
                .with_lane(dice.next() * 8.0 - 4.0)
                .with_bob(1.5, 0.3 + dice.next() * 0.3)
                .with_bank(1.0)
        })
        .collect();
    (loops, birds)
}
// ANCHOR_END: path_birds

/// A box `size` long and wide (-Z is its front), standing on y = 0.
fn body(size: Vec3) -> MeshData {
    let mut mesh = MeshData::cube(1.0);
    for p in &mut mesh.positions {
        *p = *p * size + Vec3::Y * size.y / 2.0;
    }
    mesh
}

fn setup(ctx: &mut Ctx) {
    ctx.scene3d.camera.position = vec3(0.0, 140.0, 260.0);
    ctx.scene3d.camera.look_at(Vec3::ZERO);
    ctx.scene3d.camera.far = 1200.0;
    ctx.scene3d.lighting.shadows = true;
    let asphalt = ctx.gfx.create_material(MaterialDesc::color(Color::hex(0x55565A)));
    let ground = ctx.gfx.create_mesh(&MeshData::plane(1200.0), asphalt);
    ctx.world.spawn((Transform::default(), Model::new(ground)));
    // A building on each block.
    let wall = ctx.gfx.create_material(MaterialDesc::color(Color::hex(0xC9BFAE)));
    let mut dice = Dice(0x9E37_79B9);
    let half = BLOCKS as f32 * BLOCK / 2.0;
    let houses: Vec<Mat4> = (0..BLOCKS * BLOCKS)
        .map(|i| {
            let at = vec3(
                (i % BLOCKS) as f32 * BLOCK - half + BLOCK / 2.0,
                0.0,
                (i / BLOCKS) as f32 * BLOCK - half + BLOCK / 2.0,
            );
            Mat4::from_translation(at) * Mat4::from_scale(vec3(28.0, 6.0 + dice.next() * 20.0, 28.0))
        })
        .collect();
    let house = ctx.gfx.create_mesh(&body(Vec3::ONE), wall);
    ctx.gfx
        .create_instance_batch(house, &houses, InstanceBatchOptions::default());

    // ANCHOR: path_create
    let paint = ctx.gfx.create_material(MaterialDesc::color(Color::WHITE));
    let car = ctx.gfx.create_mesh(&body(vec3(1.8, 1.4, 4.2)), paint);
    let streets = streets();
    let motion = cars(&mut dice, streets.len());
    let colors = [0xC0392B, 0x2E86C1, 0xF1C40F, 0xECF0F1, 0x27AE60, 0x1C1C1C];
    let tints: Vec<Color> = (0..CARS).map(|i| Color::hex(colors[i * 7 % colors.len()])).collect();
    let cars = ctx
        .gfx
        .create_path_batch(car, &streets, &motion, &tints, InstanceBatchOptions::default());
    // ANCHOR_END: path_create

    let feathers = ctx.gfx.create_material(MaterialDesc::color(Color::hex(0x30302C)));
    let bird = ctx.gfx.create_mesh(&body(vec3(1.6, 0.2, 0.7)), feathers);
    let (loops, flying) = flocks(&mut dice);
    let birds = ctx
        .gfx
        .create_path_batch(bird, &loops, &flying, &[], InstanceBatchOptions::default());
    ctx.world.insert_resource(City { cars, birds });
}

// ANCHOR: path_controls
/// Space pauses the cars (the birds fly on), 1 to 3 set how fast they go.
fn controls(ctx: &mut Ctx) {
    let cars = ctx.world.resource::<City>().cars;
    if ctx.input.key_pressed(Key::Space) {
        let paused = ctx.world.resource::<Paused>().0;
        ctx.gfx.set_instance_paths_paused(cars, !paused);
        ctx.world.resource_mut::<Paused>().0 = !paused;
    }
    for (key, scale) in [(Key::Num1, 1.0), (Key::Num2, 2.0), (Key::Num3, 4.0)] {
        if ctx.input.key_pressed(key) {
            ctx.gfx.set_instance_path_time_scale(cars, scale);
        }
    }
    if ctx.input.key_pressed(Key::Escape) {
        ctx.quit();
    }
}
// ANCHOR_END: path_controls

/// Whether the cars are paused.
#[derive(Default)]
pub struct Paused(pub bool);

/// Slowly circles the city.
fn orbit(ctx: &mut Ctx) {
    let angle = ctx.time.elapsed() as f32 * 0.04;
    ctx.scene3d.camera.position = vec3(angle.sin() * 260.0, 140.0, angle.cos() * 260.0);
    ctx.scene3d.camera.look_at(Vec3::ZERO);
}

pub fn game() -> ConfiguredGame {
    Game::new("Ponko: path instances", 1280, 720)
        .setup(|ctx| ctx.world.insert_resource(Paused::default()))
        .setup(setup)
        .system(controls)
        .system(orbit)
}

fn main() {
    game().run();
}
