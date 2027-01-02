//! A small builder game: draw roads between three towns with the mouse, buy
//! buses, and watch them carry people for money. A map camera, ground that
//! gives way to the roads, a tool bar, a table and a chart, game speeds, undo,
//! saves, and rules that a test plays without a window.
//!
//!   `cargo run --example builder --features 3d`
//!
//! Click where a road starts and where it ends; the right mouse button ends
//! it, C switches between bent and straight, Z takes the last road back. Buy
//! buses once two towns are joined. WASD, the wheel, Q and E move the camera.
//! `SHOT=path.png` builds the roads itself, saves a picture and quits
//! (`EYE=x,z,height,yaw` and `HOUR=17.5` choose it).
//!
//! The guide's page "A game of building" goes through this file.

use std::f32::consts::{PI, TAU};

use ponko::d3::{MapCamera, Transform};
use ponko::prelude::*;
use ponko::random::Noise;
use ponko::reflect::NotSaved;
use ponko::render::{
    DayNight, InFront, InstanceBatchOptions, InstanceCell, MaterialDesc, Mesh, MeshData, Model, SkyKit,
};
use ponko::roads::*;
use ponko::smooth::SmoothMotion;
use ponko::terrain::{LargeTerrain, LargeTerrainDesc, TerrainRegion};
use ponko::text::TextAlign;
use ponko::ui::{ToastKind, UiChartOptions, UiColumn, UiWindowOptions};
use ponko::water::{Water, WaterDesc};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------- the map

const SIZE: f32 = 1024.0;
const TOWNS: [(&str, Vec2); 3] = [
    ("Millbrook", vec2(-250.0, -60.0)),
    ("Eastmoor", vec2(230.0, -170.0)),
    ("Highfield", vec2(170.0, 230.0)),
];
/// How deep the sea is.
const SEA_BED: f32 = -9.0;
/// Half of the block of streets in the middle of each town.
const BLOCK: Vec2 = vec2(55.0, 38.0);

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// ANCHOR: ground
/// The ground before anybody built on it: hills, a river, level places for
/// the towns, and the sea around. Everything asks this function; nothing of it is stored.
fn valley(at: Vec2) -> f32 {
    let noise = Noise::new(4);
    let mut height = 9.0 + noise.at(at / 240.0) * 16.0 + noise.at(at / 70.0) * 2.5;
    for (_, town) in TOWNS {
        height += (8.0 - height) * (1.0 - smooth(90.0, 190.0, at.distance(town)));
    }
    let river = (at.x - (at.y / 130.0).sin() * 45.0).abs();
    height += (-5.0 - height) * (1.0 - smooth(14.0, 75.0, river));
    // An island: at its rim the land goes down into the sea.
    let rim = at.abs().max_element() + noise.at(at / 80.0) * 25.0;
    height + (SEA_BED - height) * smooth(SIZE / 2.0 - 130.0, SIZE / 2.0 - 30.0, rim)
}

/// The houses of the towns: where each one stands and which way it looks.
fn houses() -> Vec<(Vec2, f32)> {
    let mut houses = Vec::new();
    for (_, town) in TOWNS {
        for side in [-1.0, 1.0] {
            let (out, back) = if side > 0.0 { (0.0, PI) } else { (PI, 0.0) };
            for i in -2..=2 {
                let along = i as f32 * 22.0;
                houses.push((town + vec2(along * 0.75, side * (BLOCK.y - 14.0)), back));
                // The middle outside stays free for a road into the town.
                if i != 0 {
                    houses.push((town + vec2(along, side * (BLOCK.y + 14.0)), out));
                }
            }
        }
    }
    houses
}

/// The map as roads see it: they cross the water on bridges and go around
/// the houses.
#[derive(Resource)]
#[resource(no_reflect)]
struct Valley(Vec<(Vec2, f32)>);

impl RoadGround for Valley {
    fn height(&self, at: Vec2) -> f32 {
        valley(at)
    }
    fn water(&self, _at: Vec2) -> Option<f32> {
        Some(0.0)
    }
    fn blocked(&self, at: Vec2, radius: f32) -> bool {
        at.abs().max_element() > SIZE / 2.0 - 20.0 || self.0.iter().any(|h| h.0.distance(at) < radius + 5.0)
    }
}
// ANCHOR_END: ground

// --------------------------------------------------------------- the rules

// ANCHOR: state
/// What the player has. Everything a save must keep is a resource like this
/// one or a component like the two below.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Company {
    money: i64,
    carried: u32,
    buses: u32,
    /// The money at the end of each month, for the chart.
    months: Vec<i64>,
}

#[derive(Component, Clone, Serialize, Deserialize)]
struct Town {
    number: usize,
    /// Where the buses stop.
    stop: JointId,
    waiting: f32,
    served: u32,
}

#[derive(Component, Clone, Default, Serialize, Deserialize)]
struct Bus {
    number: u32,
    way: RoadWay,
    driven: f32,
    speed: f32,
    /// Seconds it stands still for.
    stands: f32,
    /// The town it goes to, or stands in.
    town: usize,
    aboard: u32,
    /// How far they ride, for the fare.
    ride: f32,
}
// ANCHOR_END: state

const BUS_PRICE: i64 = 24_000;
/// What one passenger pays for a metre.
const FARE: f32 = 0.2;
const TICKS_A_MONTH: u64 = 60 * 30;

/// What the rules need: for the game and for the tests.
fn rules(game: Game) -> Game {
    game.sim_system(people).sim_system(drive).sim_system(month_end)
}

/// A new game: three towns with their streets, and some money.
fn found(world: &mut World) {
    let mut roads = RoadNetwork::new(RoadKind::country()).with_kind(RoadKind::street());
    world.insert_resource(Company {
        money: 400_000,
        carried: 0,
        buses: 0,
        months: vec![400_000],
    });
    for (number, (_, town)) in TOWNS.into_iter().enumerate() {
        let corner = |x: f32, y: f32| {
            let at = town + BLOCK * vec2(x, y);
            vec3(at.x, valley(at) + 0.15, at.y)
        };
        let corners = [
            corner(-1.0, -1.0),
            corner(1.0, -1.0),
            corner(1.0, 1.0),
            corner(-1.0, 1.0),
        ];
        for i in 0..4 {
            let (from, to) = (roads.snap(corners[i], 5.0), roads.snap(corners[(i + 1) % 4], 5.0));
            let plan = roads.plan(&valley, from, to, RoadOptions::kind(1).with_bend(Bend::Straight));
            roads.build(&plan).expect("the towns stand on level ground");
        }
        let (stop, _) = roads
            .split(roads.snap(corner(0.0, 1.0), 5.0))
            .expect("a street is there");
        let at = roads.place(stop.into()).expect("just made");
        world.spawn((
            Transform::at(at),
            Town {
                number,
                stop,
                waiting: 20.0,
                served: 0,
            },
        ));
    }
    world.insert_resource(roads);
}

/// Buys a bus; it starts in one town after the other.
fn buy_bus(world: &mut World) -> bool {
    let company = world.resource_mut::<Company>();
    if company.money < BUS_PRICE {
        return false;
    }
    company.money -= BUS_PRICE;
    company.buses += 1;
    let (number, town) = (company.buses, company.buses as usize % TOWNS.len());
    let mut at = Transform::default();
    world.query::<(&Town, &Transform)>().for_each(|(t, place)| {
        if t.number == town {
            at = *place;
        }
    });
    world.spawn((
        at,
        Bus {
            number,
            town,
            ..Bus::default()
        },
        SmoothMotion,
    ));
    true
}

/// People come to the stops.
fn people(ctx: &mut Ctx) {
    let dt = ctx.time.sim_dt();
    ctx.world
        .query::<&mut Town>()
        .for_each(|town| town.waiting = (town.waiting + dt * 0.8).min(120.0));
}

// ANCHOR: drive
/// Every bus a step further. It knows no camera and no window.
fn drive(ctx: &mut Ctx) {
    let dt = ctx.time.sim_dt();
    ctx.world.resource_scope::<RoadNetwork, _>(|world, roads| {
        let mut towns: Vec<(usize, JointId, Entity)> = Vec::new();
        world
            .query::<(Entity, &Town)>()
            .for_each(|(e, town)| towns.push((town.number, town.stop, e)));
        towns.sort_unstable();
        // In the order they were bought, however the world keeps them: so it
        // is the same after a load.
        let mut buses: Vec<(u32, Entity)> = Vec::new();
        let mut places = Vec::new();
        world.query::<(Entity, &Bus)>().for_each(|(e, bus)| {
            buses.push((bus.number, e));
            if let Some(on) = roads.on(&bus.way, bus.driven) {
                places.push((bus.number, on.lane, on.distance));
            }
        });
        buses.sort_unstable();
        for (number, e) in buses {
            let at = *world.get::<Transform>(e).expect("spawned with one");
            let mut bus = std::mem::take(world.get_mut::<Bus>(e).expect("found above"));
            if bus.stands > 0.0 {
                bus.stands -= dt;
            } else if bus.way.length() == 0.0 || !roads.still_goes(&bus.way) {
                // The next town there is a way to. It waits where there is none.
                let next = (0..TOWNS.len())
                    .map(|i| (bus.town + 1 + i) % TOWNS.len())
                    .filter(|i| *i != bus.town || bus.way.length() > 0.0)
                    .find_map(|i| Some((i, roads.way_from(at.position, at.forward(), towns[i].1)?)));
                match next {
                    Some((town, way)) => {
                        let waiting = &mut world.get_mut::<Town>(towns[bus.town].2).expect("found above").waiting;
                        if bus.way.length() == 0.0 {
                            bus.aboard = waiting.min(30.0) as u32;
                            *waiting -= bus.aboard as f32;
                            bus.ride = way.length();
                        }
                        (bus.town, bus.way, bus.driven) = (town, way, 0.0);
                    }
                    None => bus.stands = 1.0,
                }
            } else {
                let brakes = |far: f32, to: f32| (to * to + 5.0 * far.max(0.0)).sqrt();
                let left = bus.way.length() - bus.driven;
                let mut top = brakes(left, 0.3).min(14.0);
                if let Some(turn) = roads.turns(&bus.way, bus.driven).next() {
                    top = top.min(brakes(turn.begins - bus.driven, 7.0));
                }
                // Behind the one in front.
                if let Some(on) = roads.on(&bus.way, bus.driven) {
                    let gap = |p: &(u32, RoadLaneId, f32)| p.2 - on.distance;
                    let ahead = places
                        .iter()
                        .filter(|p| p.0 != number && p.1 == on.lane && gap(p) > 0.0)
                        .map(gap);
                    top = top.min(brakes(ahead.fold(f32::MAX, f32::min) - 14.0, 0.0));
                }
                bus.speed = (bus.speed + 2.0 * dt).min(top);
                bus.driven += bus.speed * dt;
                if left < 0.2 {
                    let company = world.resource_mut::<Company>();
                    company.money += (bus.aboard as f32 * bus.ride * FARE) as i64;
                    company.carried += bus.aboard;
                    world.get_mut::<Town>(towns[bus.town].2).expect("found above").served += bus.aboard;
                    (bus.aboard, bus.speed, bus.stands, bus.way) = (0, 0.0, 3.0, RoadWay::default());
                } else if let Some(on) = roads.on(&bus.way, bus.driven) {
                    *world.get_mut::<Transform>(e).expect("found above") = on.spot.transform();
                }
            }
            *world.get_mut::<Bus>(e).expect("found above") = bus;
        }
    });
}
// ANCHOR_END: drive

/// Once a month: what buses and roads cost.
fn month_end(ctx: &mut Ctx) {
    if ctx.time.sim_tick() == 0 || !ctx.time.sim_tick().is_multiple_of(TICKS_A_MONTH) {
        return;
    }
    let metres: f32 = ctx
        .world
        .resource::<RoadNetwork>()
        .pieces()
        .map(|(_, p)| p.length())
        .sum();
    let company = ctx.world.resource_mut::<Company>();
    company.money -= i64::from(company.buses) * 300 + metres as i64 / 4;
    company.months.push(company.money);
}

// ------------------------------------------------------- the tool in hand

/// What the player is doing. It isn't saved.
#[derive(Resource)]
#[resource(no_reflect)]
struct Tool {
    from: Option<RoadSnap>,
    straight: bool,
    preview: Mesh,
    says: UiId,
    /// What shows the mesh, and where the price stands.
    ghost: Entity,
    end: Entity,
    built: Vec<(RoadChange, i64)>,
}

// ANCHOR: tool
/// The road under the mouse, and the click that builds it.
fn draw_road(ctx: &mut Ctx) {
    let mut tool = ctx.world.remove_resource::<Tool>().expect("set up");
    // Over a button or a window there is no ground.
    let mouse = if ctx.ui.wants_pointer() {
        None
    } else {
        ctx.world.resource::<MapCamera>().ground_under(ctx.input.mouse_pos())
    };
    if ctx.input.mouse_pressed(MouseButton::Right) {
        tool.from = None;
    }
    if ctx.input.key_pressed(Key::C) {
        tool.straight = !tool.straight;
    }
    let (mut strip, mut says, mut color) = (MeshData::default(), String::new(), Color::WHITE);
    if let Some(mouse) = mouse {
        let (roads, money) = (
            ctx.world.resource::<RoadNetwork>(),
            ctx.world.resource::<Company>().money,
        );
        let here = roads.snap(mouse, 9.0);
        let bend = if tool.straight { Bend::Straight } else { Bend::Smooth };
        let plan = roads.plan(ctx.world.resource::<Valley>(), tool.from.unwrap_or(here), here, bend);
        let problem = match plan.problem {
            Some(problem) => Some(problem.to_string()),
            None => (plan.cost > money).then(|| "Not enough money".to_string()),
        };
        let click = ctx.input.mouse_pressed(MouseButton::Left);
        match (tool.from, &problem) {
            (None, _) => {
                says = "Click where a road starts".into();
                tool.from = click.then_some(here);
            }
            (Some(_), Some(problem)) => {
                (strip, says, color) = (plan.mesh(), problem.clone(), Color::hex(0xFF7A5C));
            }
            (Some(_), None) => {
                (strip, says, color) = (
                    plan.mesh(),
                    format!("{:.0} m   ${}", plan.length, plan.cost),
                    Color::hex(0x7CF0A0),
                );
                if click && let Some(change) = ctx.world.resource_mut::<RoadNetwork>().build(&plan) {
                    ctx.world.resource_mut::<Company>().money -= plan.cost;
                    // The next one goes on from here.
                    tool.from = change.ends.map(|ends| ends[1].into());
                    tool.built.push((change, plan.cost));
                }
            }
        }
        ctx.world.insert(tool.end, Transform::at(plan.end()));
    }
    // One mesh that changes, not a new one in every frame.
    ctx.gfx.update_mesh(tool.preview, &strip);
    ctx.world.insert(tool.ghost, Model::new(tool.preview).with_color(color));
    ctx.ui.set_text(tool.says, &says);
    ctx.world.insert_resource(tool);
}

/// Takes the last road back: the roads and what they cost, not the whole
/// world. The buses go on meanwhile.
fn undo(ctx: &mut Ctx) {
    if let Some((change, cost)) = ctx.world.resource_mut::<Tool>().built.pop()
        && change.undo(ctx.world.resource_mut::<RoadNetwork>()).is_some()
    {
        ctx.world.resource_mut::<Company>().money += cost;
    }
    ctx.world.resource_mut::<Tool>().from = None;
}
// ANCHOR_END: tool

// ----------------------------------------------------------- what one sees

/// What draws the map. It isn't saved either: it follows from the rules'
/// world, so after a load there is nothing to do.
#[derive(Resource)]
#[resource(no_reflect)]
struct Look {
    terrain: std::sync::Mutex<LargeTerrain>,
    earth: RoadEarth,
    roads: RoadView,
    cells: Vec<InstanceCell>,
    bus: Mesh,
    day: DayNight,
}

/// Trees stand in squares this wide.
const CELL: f32 = 128.0;
const CELLS: usize = (SIZE / CELL) as usize;

/// The trees of one square, none on a road, in a town or in the water.
fn plant(roads: &RoadNetwork, cell: usize) -> (Vec<Mat4>, Vec<Color>) {
    let (noise, mut rng) = (Noise::new(12), Rng::new(cell as u64));
    let corner = vec2((cell % CELLS) as f32, (cell / CELLS) as f32) * CELL - Vec2::splat(SIZE / 2.0);
    let (mut places, mut colors) = (Vec::new(), Vec::new());
    for _ in 0..260 {
        let at = corner + vec2(rng.range(0.0, CELL), rng.range(0.0, CELL));
        let (size, turn, shade) = (rng.range(0.8, 1.5), rng.range(0.0, TAU), rng.range(0.75, 1.1));
        let ground = roads.shape(at, valley(at));
        let town = TOWNS
            .iter()
            .any(|(_, town)| ((at - *town).abs() - BLOCK).max_element() < 34.0);
        if noise.at(at / 90.0) < 0.05 || ground < 1.2 || roads.beside(at) < 5.0 || town {
            continue;
        }
        let place = vec3(at.x, ground - 0.2, at.y);
        places.push(Mat4::from_scale_rotation_translation(
            Vec3::splat(size),
            Quat::from_rotation_y(turn),
            place,
        ));
        colors.push(Color::rgb(shade * 0.95, shade, shade * 0.9));
    }
    (places, colors)
}

/// A part of a model: `mesh` at `at`, in one colour.
fn part(all: &mut MeshData, mut mesh: MeshData, at: Vec3, color: u32) {
    mesh.positions.iter_mut().for_each(|p| *p += at);
    mesh.colors = vec![Color::hex(color); mesh.positions.len()];
    all.append(&mesh).expect("small meshes");
}

/// The ground, the light and the camera.
fn show_map(ctx: &mut Ctx) {
    let earth = RoadEarth::default();
    let (shape, paint) = (earth.clone(), earth.clone());
    let grass = ctx
        .gfx
        .create_material(MaterialDesc::color(Color::WHITE).with_roughness(0.95));
    // ANCHOR: terrain
    let levels = LargeTerrainDesc::levels_for(SIZE, 65, 2.0);
    let desc = LargeTerrainDesc::new(Vec2::splat(-SIZE / 2.0), SIZE, levels);
    let terrain = LargeTerrain::new(desc, grass, move |region: &TerrainRegion, out: &mut [f32]| {
        let n = region.count();
        for (k, height) in out.iter_mut().enumerate() {
            *height = valley(region.point(k % n, k / n));
        }
        // Then the roads in it.
        shape.shape_region(region, out);
    })
    // ANCHOR_END: terrain
    .with_colors(128, move |region: &TerrainRegion, out: &mut [u8]| {
        let (n, roads, noise) = (region.count(), paint.roads(), Noise::new(9));
        for (k, pixel) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let at = region.point(k % n, k / n);
            let patch = noise.at(at / 30.0) * 0.6 + noise.at(at / 7.0) * 0.4;
            let grass = Color::rgb(0.37 + 0.09 * patch, 0.48 + 0.06 * patch, 0.21 + 0.04 * patch);
            let gravel = 1.0 - (roads.beside(at) / 3.0).clamp(0.0, 1.0);
            let sand = 1.0 - smooth(0.4, 2.0, valley(at));
            let c = grass
                .lerp(Color::rgb(0.52, 0.46, 0.34), gravel * 0.8)
                .lerp(Color::rgb(0.66, 0.60, 0.44), sand);
            pixel.copy_from_slice(&[c.r, c.g, c.b, 1.0].map(|v| (v * 255.0) as u8));
        }
    });

    let paint = ctx
        .gfx
        .create_material(MaterialDesc::color(Color::WHITE).with_roughness(0.8));
    let mut house = MeshData::default();
    part(
        &mut house,
        MeshData::cuboid(vec3(9.0, 5.5, 8.0)),
        Vec3::Y * 2.0,
        0xE6D9C2,
    );
    part(
        &mut house,
        MeshData::cuboid(vec3(9.8, 0.5, 8.8)),
        Vec3::Y * 4.9,
        0x8C4A38,
    );
    part(
        &mut house,
        MeshData::cuboid(vec3(6.0, 1.6, 5.2)),
        Vec3::Y * 5.8,
        0x9C5642,
    );
    part(
        &mut house,
        MeshData::cuboid(vec3(1.3, 2.4, 0.2)),
        vec3(0.0, 1.2, -4.0),
        0x5A4433,
    );
    for x in [-2.8, 2.8] {
        part(
            &mut house,
            MeshData::cuboid(vec3(1.6, 1.4, 0.2)),
            vec3(x, 2.4, -4.0),
            0x5B7388,
        );
    }
    let house = ctx.gfx.create_mesh(&house, paint);
    let stand = |(at, turn): (Vec2, f32)| {
        Mat4::from_rotation_translation(Quat::from_rotation_y(turn), vec3(at.x, valley(at), at.y))
    };
    let places: Vec<Mat4> = houses().into_iter().map(stand).collect();
    ctx.gfx
        .create_instance_batch(house, &places, InstanceBatchOptions::default());

    let mut tree = MeshData::default();
    part(&mut tree, MeshData::cylinder(2.0, 0.3), Vec3::Y, 0x6B5038);
    for (y, wide) in [(3.2, 2.1), (4.9, 1.6), (6.3, 1.1)] {
        part(&mut tree, MeshData::cone(3.0, wide), Vec3::Y * y, 0x3F6B35);
    }
    let tree = ctx.gfx.create_mesh(&tree, paint);
    let options = InstanceBatchOptions::default().with_cell_size(CELL);
    let trees = ctx.gfx.create_instance_batch(tree, &[], options);
    let cells = (0..CELLS * CELLS)
        .map(|cell| {
            let (places, colors) = plant(ctx.world.resource::<RoadNetwork>(), cell);
            ctx.gfx.add_instance_cell(trees, &places, &colors)
        })
        .collect();

    let mut bus = MeshData::default();
    part(&mut bus, MeshData::cuboid(vec3(2.4, 2.2, 9.0)), Vec3::Y * 1.6, 0xD8502F);
    part(
        &mut bus,
        MeshData::cuboid(vec3(2.45, 0.8, 8.4)),
        Vec3::Y * 2.0,
        0x22303C,
    );
    part(
        &mut bus,
        MeshData::cuboid(vec3(2.2, 0.15, 8.6)),
        Vec3::Y * 2.75,
        0xF1EDE4,
    );
    for (x, z) in [(-1.0, -2.8), (1.0, -2.8), (-1.0, 2.8), (1.0, 2.8)] {
        part(
            &mut bus,
            MeshData::cuboid(vec3(0.5, 0.9, 0.9)),
            vec3(x, 0.45, z),
            0x1B1B1D,
        );
    }
    let bus = ctx.gfx.create_mesh(&bus, paint);

    let scene = &mut ctx.scene3d;
    scene.sky.kit = Some(SkyKit::default());
    scene.lighting.shadows = true;
    scene.lighting.shadow_distance = 400.0;
    scene.lighting.shadow_sun_step = 0.02;
    scene.camera.far = 4000.0;
    let mut day = DayNight::new(9.5);
    day.hours_per_second = 0.02;

    // ANCHOR: camera
    let map = Rect::new(-SIZE / 2.0, -SIZE / 2.0, SIZE, SIZE);
    // A camera on a hill stays above it.
    let mut camera = MapCamera::new(Vec3::ZERO)
        .with_bounds(map)
        .with_ground(|at| valley(at).max(0.0));
    (camera.min_height, camera.height, camera.max_height) = (12.0, 330.0, 700.0);
    ctx.world.insert_resource(camera);
    // ANCHOR_END: camera

    let roads = RoadView::new(ctx);
    let terrain = std::sync::Mutex::new(terrain);
    ctx.world.insert_resource(Look {
        terrain,
        earth,
        roads,
        cells,
        bus,
        day,
    });
}

// ANCHOR: follow
/// The picture follows the rules: after a click, an undo and a load alike.
fn follow(ctx: &mut Ctx) {
    let mut look = ctx.world.remove_resource::<Look>().expect("set up");
    let roads = ctx.world.remove_resource::<RoadNetwork>().expect("founded");
    let terrain = look.terrain.get_mut().expect("nobody panicked with it");
    for area in look.earth.follow(&roads) {
        terrain.refresh_region(ctx, area.min, area.max);
        // The trees where the ground is another now.
        for (cell, square) in look.cells.iter().enumerate() {
            let corner = vec2((cell % CELLS) as f32, (cell / CELLS) as f32) * CELL - Vec2::splat(SIZE / 2.0);
            if corner.cmplt(area.max).all() && (corner + CELL).cmpgt(area.min).all() {
                let (places, colors) = plant(&roads, cell);
                ctx.gfx.replace_instance_cell(*square, &places, &colors);
            }
        }
    }
    terrain.update(ctx);
    look.roads.update(ctx, &roads, &Valley(Vec::new()));
    look.day.update(ctx);
    ctx.world.insert_resource(roads);
    // A bus that has no model yet: bought, or loaded.
    let mut bare = Vec::new();
    ctx.world
        .query::<Entity>()
        .filter::<(With<Bus>, Without<Model>)>()
        .for_each(|e| bare.push(e));
    for e in bare {
        ctx.world.insert(e, Model::new(look.bus));
    }
    ctx.world.insert_resource(look);
}
// ANCHOR_END: follow

// ------------------------------------------------------------- the screens

#[derive(Resource)]
#[resource(no_reflect)]
struct Screens {
    money: UiId,
    speeds: [(UiId, f32); 4],
    buy: UiId,
    undo: UiId,
    save: UiId,
    load: UiId,
    table: UiId,
    chart: UiId,
    months: usize,
    text: String,
}

// ANCHOR: screens
fn show_screens(ctx: &mut Ctx) {
    let ui = &mut ctx.ui;
    // Buttons go on the desk. What `show_hud` shows takes no clicks.
    let desk = ui.desk();
    let page = ui
        .panel(desk)
        .layout(UiLayout::fill().padding(8.0))
        .background(Color::TRANSPARENT);
    // The empty rest of the page lets clicks through to the map.
    let page = page.pointer_events(false).id();
    let bar = ui.panel(page).layout(UiLayout::row(42.0).gap(6.0).padding(5.0)).id();
    let money = ui
        .label(bar, "")
        .layout(UiLayout::auto().width(130.0))
        .label_vertical_center(true)
        .id();
    let button = |ui: &mut Ui, text: &str, wide: f32| ui.button(bar, text).layout(UiLayout::auto().width(wide)).id();
    let speeds =
        [("II", 0.0), (">", 1.0), (">>", 4.0), (">>>", 16.0)].map(|(text, speed)| (button(ui, text, 44.0), speed));
    let buy = button(ui, "Buy a bus", 100.0);
    let undo = button(ui, "Undo", 70.0);
    let save = button(ui, "Save", 70.0);
    let load = button(ui, "Load", 70.0);

    let options = UiWindowOptions::default()
        .with_position(vec2(12.0, 64.0))
        .with_size(vec2(330.0, 370.0));
    let window = ui.window(desk, "Towns", options).id();
    let content = ui.window_content(window).expect("a window has one");
    let columns = [
        UiColumn::new("Town").with_flex(1.0),
        UiColumn::new("Waiting").with_width(80.0).with_align(TextAlign::End),
        UiColumn::new("Arrived").with_width(80.0).with_align(TextAlign::End),
    ];
    let table = ui.table(content, columns).layout(UiLayout::auto().height(118.0)).id();
    ui.set_table_len(table, TOWNS.len());
    ui.label(content, "Money, month by month");
    let chart = ui
        .line_chart(content)
        .chart_options(UiChartOptions::default().with_capacity(120).with_fill(true));
    let chart = chart.layout(UiLayout::auto().height(150.0)).id();
    ui.add_series(chart, "Money");

    // A name over each town, also over those of a loaded game.
    let _ = ui.pin_each::<Town>(|ui, e, town| {
        ui.label(ui.world_layer(), TOWNS[town.number].0)
            .background(Color::hex(0x14181E).with_alpha(0.8))
            .radius(5.0)
            .pin_to(e, vec3(0.0, 26.0, 0.0))
            // A label goes 40 units from the camera, unless told otherwise.
            .max_distance(3000.0)
    });
    ctx.world.insert_resource(Screens {
        money,
        speeds,
        buy,
        undo,
        save,
        load,
        table,
        chart,
        months: 0,
        text: String::new(),
    });
}

fn use_screens(ctx: &mut Ctx) {
    use std::fmt::Write;
    let mut s = ctx.world.remove_resource::<Screens>().expect("set up");
    for (button, speed) in s.speeds {
        if ctx.ui.clicked(button) {
            // More ticks in a frame, each as long as ever: the same result.
            ctx.time.set_speed(speed);
        }
    }
    if ctx.ui.clicked(s.buy) && !buy_bus(&mut ctx.world) {
        ctx.ui
            .toast(format!("A bus costs ${BUS_PRICE}"))
            .kind(ToastKind::Warning);
    }
    if ctx.ui.clicked(s.undo) || ctx.input.key_pressed(Key::Z) {
        undo(ctx);
    }
    if ctx.ui.clicked(s.save) {
        // The game goes on while the file is written.
        match ctx.save_world("valley") {
            Ok(()) => ctx.ui.toast("Saved").kind(ToastKind::Success),
            Err(e) => ctx.ui.toast(e.to_string()).kind(ToastKind::Error),
        };
    }
    if ctx.ui.clicked(s.load) {
        match ctx.load_world("valley") {
            // What can be taken back was done to the other world.
            Ok(()) => {
                let preview = ctx.world.resource::<Tool>().preview;
                take_tool(ctx, preview);
                s.months = 0;
                ctx.ui.set_series(s.chart, 0, &[]);
            }
            Err(e) => {
                ctx.ui.toast(e.to_string()).kind(ToastKind::Error);
            }
        }
    }

    let company = ctx.world.resource::<Company>();
    s.text.clear();
    let _ = write!(s.text, "${}", company.money);
    ctx.ui.set_text(s.money, &s.text);
    for month in &company.months[s.months..] {
        ctx.ui.push_series(s.chart, 0, *month as f64);
    }
    s.months = company.months.len();
    let (ui, text, table) = (&mut ctx.ui, &mut s.text, s.table);
    ctx.world.query::<&Town>().for_each(|town| {
        let (waiting, served) = (town.waiting as u32, town.served);
        for column in 0..3 {
            text.clear();
            let _ = match column {
                0 => write!(text, "{}", TOWNS[town.number].0),
                1 => write!(text, "{waiting}"),
                _ => write!(text, "{served}"),
            };
            if let Some(cell) = ui.table_cell(table, town.number, column) {
                ui.set_text(cell, &*text);
            }
        }
    });
    ctx.world.insert_resource(s);
}
// ANCHOR_END: screens

fn setup(ctx: &mut Ctx) {
    prepare(ctx);
    ctx.world.insert_resource(Valley(houses()));
    // The river and the sea, whose bed goes on where the terrain ends.
    Water::spawn(ctx, WaterDesc::lake(Vec2::ZERO, Vec2::splat(8000.0), 0.0));
    let sand = ctx
        .gfx
        .create_material(MaterialDesc::color(Color::hex(0x8A7D5C)).with_roughness(1.0));
    let bed = ctx.gfx.create_mesh(&MeshData::cuboid(vec3(8000.0, 1.0, 8000.0)), sand);
    let place = Mat4::from_translation(Vec3::Y * (SEA_BED - 0.7));
    ctx.gfx
        .create_instance_batch(bed, &[place], InstanceBatchOptions::default());
    show_map(ctx);
    show_screens(ctx);
    // ANCHOR: preview
    // Seen through the trees and houses before it, but fainter there.
    let look = MaterialDesc::color(Color::WHITE.with_alpha(0.65))
        .with_unlit(true)
        .with_in_front(InFront::Faint(0.35));
    let look = ctx.gfx.create_material(look);
    let preview = ctx.gfx.create_mesh(&MeshData::default(), look);
    // ANCHOR_END: preview
    take_tool(ctx, preview);
}

/// The tool in the hand, at the start and in a loaded game.
fn take_tool(ctx: &mut Ctx, preview: Mesh) {
    let ghost = ctx.world.spawn((Transform::default(), NotSaved));
    let end = ctx.world.spawn((Transform::default(), NotSaved));
    let world_layer = ctx.ui.world_layer();
    let says = ctx
        .ui
        .label(world_layer, "")
        .background(Color::hex(0x14181E).with_alpha(0.85))
        .radius(5.0);
    let says = says.pin_to(end, vec3(0.0, 6.0, 0.0)).max_distance(3000.0).id();
    ctx.world.insert_resource(Tool {
        from: None,
        straight: false,
        preview,
        says,
        ghost,
        end,
        built: Vec::new(),
    });
}

/// What the rules need in the world, and what a save keeps of it.
fn prepare(ctx: &mut Ctx) {
    found(&mut ctx.world);
}

fn main() {
    rules(Game::new("Three towns", 1280, 720))
        // Whose folder the saves are in.
        .app_id("ponko-builder-example")
        .setup(setup)
        .system(use_screens)
        .system(draw_road)
        .system(follow)
        .system(shot)
        .run();
}

/// Joins the towns and buys six buses, for pictures and tests.
fn play(world: &mut World) {
    let corners = [
        (0, vec2(1.0, 0.0)),
        (1, vec2(-1.0, 0.0)),
        (1, vec2(0.0, 1.0)),
        (2, vec2(0.0, -1.0)),
    ];
    let edge = |(town, side): (usize, Vec2)| {
        let at = TOWNS[town].1 + BLOCK * side;
        vec3(at.x, valley(at), at.y)
    };
    let valley = Valley(houses());
    for pair in corners.chunks(2) {
        let roads = world.resource_mut::<RoadNetwork>();
        let (from, to) = (roads.snap(edge(pair[0]), 9.0), roads.snap(edge(pair[1]), 9.0));
        let plan = roads.plan(&valley, from, to, Bend::Smooth);
        assert!(plan.problem.is_none(), "{:?}", plan.problem);
        roads.build(&plan).expect("nothing is wrong with it");
        world.resource_mut::<Company>().money -= plan.cost;
    }
    for _ in 0..6 {
        buy_bus(world);
    }
}

/// `SHOT=path.png`: plays by itself, saves a picture and quits.
fn shot(ctx: &mut Ctx) {
    let Ok(path) = std::env::var("SHOT") else { return };
    let numbers = |name: &str| -> Vec<f32> {
        std::env::var(name)
            .unwrap_or_default()
            .split(',')
            .filter_map(|v| v.trim().parse().ok())
            .collect()
    };
    match ctx.time.frame() {
        2 => {
            play(&mut ctx.world);
            if let [x, z, height, yaw] = numbers("EYE")[..] {
                let camera = ctx.world.resource_mut::<MapCamera>();
                (camera.target, camera.height, camera.yaw) = (vec2(x, z), height, yaw);
                camera.snap();
            }
            if let [hour] = numbers("HOUR")[..] {
                ctx.world.resource_mut::<Look>().day.hour = hour;
            }
        }
        900 => ctx.gfx.save_screenshot(&path),
        903 => ctx.quit(),
        _ => {}
    }
}

// ANCHOR: tests
#[cfg(test)]
mod tests {
    use super::*;

    /// Six months in a few seconds: the rules need no window.
    fn six_months(each_tick: impl FnMut(&mut Ctx) + 'static) -> World {
        let dir = std::env::temp_dir().join(format!("ponko-builder-{}", std::process::id()));
        rules(Game::new("Three towns", 1280, 720))
            .data_dir(dir)
            .sim_system(each_tick)
            .run_headless_with(TICKS_A_MONTH * 6 + 1, |ctx| {
                prepare(ctx);
                play(&mut ctx.world);
            })
    }

    #[test]
    fn buses_earn_money() {
        let mut world = six_months(|_| {});
        let company = world.resource::<Company>();
        assert_eq!(company.months.len(), 7);
        assert!(company.carried > 200, "{company:?}");
        assert!(company.months[6] > company.months[1], "{company:?}");
        let mut served = 0;
        world
            .query::<&Town>()
            .for_each(|town| served += u32::from(town.served > 0));
        assert_eq!(served, 3, "every town has a line");
    }

    #[test]
    fn a_loaded_game_goes_on_as_if_nothing_had_happened() {
        let straight = six_months(|_| {});
        let loaded = six_months(|ctx| {
            if ctx.time.sim_tick() == 4000 {
                ctx.save_world("way").expect("saves");
                ctx.load_world("way").expect("loads");
            }
        });
        assert_eq!(straight.resource::<Company>(), loaded.resource::<Company>());
    }

    #[test]
    fn undo_gives_the_ground_back() {
        let mut world = World::new();
        found(&mut world);
        let before = world.resource::<RoadNetwork>().clone();
        let over = |roads: &RoadNetwork| {
            (0..400)
                .map(|i| roads.shape(vec2(i as f32 - 200.0, 60.0), 9.0))
                .collect::<Vec<_>>()
        };
        let valley = Valley(houses());
        let roads = world.resource_mut::<RoadNetwork>();
        let plan = roads.plan(&valley, vec3(-150.0, 9.0, 60.0), vec3(-60.0, 9.0, 60.0), Bend::Straight);
        let change = roads.build(&plan).expect("a road over free ground");
        assert_ne!(over(roads), over(&before));
        change.undo(roads).expect("nothing was built on it");
        assert_eq!(over(roads), over(&before));
        assert_eq!(*roads, before);
    }
}
// ANCHOR_END: tests
