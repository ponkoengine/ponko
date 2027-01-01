//! Fog of war in a cave: a crab looks around corners, and a map fills in.
//!
//!   `cargo run --release --example fog`
//!
//! WASD or the arrow keys walk. The red crabs are drawn only while they are
//! seen; a chest stays as it was seen last. Doors open for whoever stands at
//! them. M shows everything.

use ponko::camera::{CameraTarget, Viewport};
use ponko::d2::{FollowCamera, NavAgent, Transform, View};
use ponko::flow::NavGrid;
use ponko::fog::{FogOfWar, FogPicture, HiddenInFog, RememberedInFog, Sight, Team};
use ponko::prelude::*;
use ponko::tilemap::TileMap;

const CELL: f32 = 32.0;
const SIZE: UVec2 = uvec2(60, 34);
/// The rooms, in cells. Each has a passage to the next.
const ROOMS: [[u32; 4]; 7] = [
    [2, 2, 12, 9],
    [20, 3, 14, 8],
    [40, 2, 17, 11],
    [42, 18, 15, 13],
    [22, 15, 13, 9],
    [3, 16, 13, 14],
    [20, 27, 15, 5],
];
/// Doors in the passages, two cells each.
const DOORS: [[UVec2; 2]; 3] = [
    [uvec2(17, 6), uvec2(17, 7)],
    [uvec2(37, 7), uvec2(37, 8)],
    [uvec2(18, 19), uvec2(18, 20)],
];
const FLOOR: [u16; 2] = [0, 1];
const WALL: u16 = 2;
const DOOR: u16 = 3;

#[derive(Component)]
struct Hero;
#[derive(Component)]
struct Prowler;

/// The cave: rock with rooms, pillars and passages in it.
fn dig(map: &mut TileMap) {
    let floor = |x: u32, y: u32| Some(FLOOR[usize::from((x * 7 + y * 13 + x * y).is_multiple_of(5))]);
    for i in 0..SIZE.element_product() {
        map.set(i % SIZE.x, i / SIZE.x, Some(WALL));
    }
    let middle = |room: [u32; 4]| uvec2(room[0] + room[2] / 2, room[1] + room[3] / 2);
    for (room, next) in ROOMS.iter().zip(ROOMS.iter().skip(1)) {
        let (a, b) = (middle(*room), middle(*next));
        for x in a.x.min(b.x)..=a.x.max(b.x) + 1 {
            (a.y..a.y + 2).for_each(|y| map.set(x, y, floor(x, y)));
        }
        for y in a.y.min(b.y)..=a.y.max(b.y) + 1 {
            (b.x..b.x + 2).for_each(|x| map.set(x, y, floor(x, y)));
        }
    }
    for [x0, y0, w, h] in ROOMS {
        for (x, y) in (x0..x0 + w).flat_map(|x| (y0..y0 + h).map(move |y| (x, y))) {
            let pillar = (x - x0) % 5 == 2 && (y - y0) % 4 == 2;
            map.set(x, y, if pillar { Some(WALL) } else { floor(x, y) });
        }
    }
    for cell in DOORS.concat() {
        map.set(cell.x, cell.y, Some(DOOR));
    }
}

/// Four tiles beside each other: two floors, rock, and a door.
fn tiles(ctx: &mut Ctx) -> SpriteSheet {
    let side = CELL as u32;
    let mut pixels = Vec::new();
    for (y, x) in (0..side).flat_map(|y| (0..side * 4).map(move |x| (y, x))) {
        let grain = ((x * 37 + y * 91 + x * y * 17) % 13) as f32 / 13.0;
        let color = match (x / side, x % side) {
            (0, _) => Color::hex(0x5D5648),
            (1, _) => Color::hex(0x6A624F),
            (2, _) => Color::hex(0x2F3440),
            (_, x) if x % 8 == 0 => Color::hex(0x5A3518),
            _ => Color::hex(0xA0662E),
        };
        let light = 0.9 + grain * 0.1;
        pixels.extend([color.r, color.g, color.b].map(|v| (v * light * 255.0) as u8));
        pixels.push(255);
    }
    let texture = ctx.gfx.create_texture(side * 4, side, &pixels);
    SpriteSheet::new(texture, side, side)
}

fn at(cell: UVec2) -> Transform {
    Transform::at((cell.as_vec2() + 0.5) * CELL)
}

fn setup(ctx: &mut Ctx) {
    let mut map = TileMap::new(tiles(ctx), SIZE.x, SIZE.y);
    dig(&mut map);
    let solid = |tile: Option<u16>| matches!(tile, Some(WALL | DOOR));
    let ground = NavGrid::of_map(&map, Vec2::ZERO, |tile| if solid(tile) { NavGrid::WALL } else { 1 });
    // ANCHOR: fog
    let fog = FogOfWar::of_map(&map, Vec2::ZERO, solid);
    ctx.world.insert_resource(fog);
    ctx.world.insert_resource(ground);
    ctx.world.spawn((Transform::default(), map));

    let crab = Sprite::new(ctx.gfx.load_texture("crab.png"));
    let chest = Sprite::new(ctx.gfx.create_texture(26, 20, &[0xE8, 0xB3, 0x39, 255].repeat(26 * 20)));
    ctx.world
        .spawn((at(uvec2(6, 6)), crab, Hero, CameraTarget, Sight::new(10.0 * CELL)));
    for room in &ROOMS[1..] {
        let red = crab.with_color(Color::hex(0xFF5040));
        let home = at(uvec2(room[0] + 4, room[1] + 2));
        ctx.world
            .spawn((home, red, Prowler, NavAgent::default(), Team(1), HiddenInFog));
        let place = at(uvec2(room[0] + room[2] - 2, room[1] + 1));
        ctx.world.spawn((place, chest, RememberedInFog::default()));
    }
    // ANCHOR_END: fog

    // The whole cave in a corner, under the same fog.
    ctx.views2d.push(View::new(ctx.camera).with_clear(Color::BLACK));
    ctx.world.insert_resource(FollowCamera::default());
    let dot = ctx.gfx.create_texture(1, 1, &[0x8A, 0x80, 0x6C, 255]);
    ctx.world.insert_resource(Dot(dot));
}

/// One pixel, drawn larger for the frame around the small map.
#[derive(Clone, Copy)]
struct Dot(Texture);

/// The small map shows the whole cave, in a window of any shape.
fn small_map(ctx: &mut Ctx) {
    let window = ctx.window_size();
    let small = &mut ctx.views2d[0].camera;
    let wide = (window.min_element() * 0.43).min(window.x * 0.5);
    let size = vec2(wide, wide * SIZE.y as f32 / SIZE.x as f32).round();
    let corner = vec2(window.x - size.x - 20.0, 20.0);
    let (at, part) = (corner / window, size / window);
    small.rect = Viewport::new(at.x, at.y, part.x, part.y);
    let cave = SIZE.as_vec2() * CELL;
    small.fit(Rect::new(0.0, 0.0, cave.x, cave.y), small.screen_rect());

    let Dot(dot) = *ctx.world.resource::<Dot>();
    for side in [Vec2::X, Vec2::NEG_X, Vec2::Y, Vec2::NEG_Y] {
        let at = corner + size / 2.0 + side * (size / 2.0 + 1.0);
        let long = (Vec2::ONE - side.abs()) * (size + 4.0) + side.abs() * 2.0;
        let params = DrawParams::default().with_space(DrawSpace::Screen).with_scale(long);
        ctx.gfx.draw_ex(dot, at, params);
    }
}

fn walk(ctx: &mut Ctx) {
    let down = |a, b| ctx.input.key_down(a) || ctx.input.key_down(b);
    let one = |less: bool, more: bool| f32::from(u8::from(more)) - f32::from(u8::from(less));
    let way = vec2(
        one(down(Key::A, Key::Left), down(Key::D, Key::Right)),
        one(down(Key::W, Key::Up), down(Key::S, Key::Down)),
    );
    let step = way.normalize_or_zero() * 190.0 * ctx.time.dt();
    let ground = ctx.world.resource::<NavGrid>().clone();
    let mut hero = Vec2::ZERO;
    ctx.world.query::<(&mut Transform, &Hero)>().for_each(|(t, _)| {
        t.position = ground.slide(t.position, t.position + step);
        hero = t.position;
    });
    // ANCHOR: doors
    for cell in DOORS.concat() {
        let fog = ctx.world.resource_mut::<FogOfWar>();
        if fog.is_blocked(cell) && hero.distance(fog.center_of(cell)) < 1.6 * CELL {
            fog.set_blocked(cell, false);
            ctx.world.resource_mut::<NavGrid>().set_cost(cell.x, cell.y, 1);
            ctx.world
                .query::<&mut TileMap>()
                .for_each(|map| map.set(cell.x, cell.y, Some(FLOOR[0])));
        }
    }
    // ANCHOR_END: doors
}

/// The red crabs wander about their cave.
fn prowl(ctx: &mut Ctx) {
    let tick = ctx.time.sim_tick();
    ctx.world
        .query::<(Entity, &mut NavAgent, &Prowler)>()
        .for_each(|(e, agent, _)| {
            let turn = tick / 240 + u64::from(e.index()) * 3;
            let room = ROOMS[(turn % 7) as usize];
            agent.destination = Some(at(uvec2(room[0] + 1, room[1] + room[3] / 2)).position);
        });
}

fn main() {
    Game::new("Ponko: fog of war", 1280, 720)
        .sim_system(walk)
        .sim_system(prowl)
        .system(small_map)
        .system(|ctx: &mut Ctx| {
            if ctx.input.key_pressed(Key::M)
                && let Some(picture) = ctx.world.get_resource_mut::<FogPicture>()
            {
                picture.on = !picture.on;
            }
        })
        .setup(setup)
        .run();
}
