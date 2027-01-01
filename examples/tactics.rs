//! A small tactics game on hexagons.
//!
//!   `cargo run --release --example tactics`
//!
//! - Click a blue unit: the cells it can still reach light up, and the way to
//!   the one under the mouse. Forest takes two steps.
//! - Click a cell to go there, or a red unit up to two cells away to hit it.
//! - Space: the red ones' turn.
//!
//! The island is a `TileMap` with a hexagonal `TileShape`: `tile_at`,
//! `tile_center`, `neighbours` and `cells_within` are all the maths there is,
//! and a `FlowField` knows the ways. With `TileShape::Isometric` it is the
//! same game on diamonds.

use ponko::flow::{FlowField, NavGrid};
use ponko::prelude::*;
use ponko::tilemap::{TileMap, TileShape};

const SHAPE: TileShape = TileShape::hexagon(true);
const CELL: Vec2 = vec2(64.0, 48.0);
/// The size of the tiles' pictures: there is room for a mountain above the
/// cell, and for earth below it.
const PICTURE: UVec2 = uvec2(64, 96);
const ABOVE: f32 = 36.0;

const SAND: u16 = 0;
const GRASS: u16 = 1;
const FOREST: u16 = 2;
const ROCK: u16 = 3;
/// What is marked on the cells.
const REACHED: u16 = 4;
const WAY: u16 = 5;
const TARGET: u16 = 6;

/// `.` is water.
const ISLAND: [&str; 9] = [
    "...sss.......",
    "..sggffs..ss.",
    ".sggfRRgggggs",
    ".sgggfRgfggs.",
    "ssggggggfRggs",
    ".sgRfggggfgs.",
    "..gRRfggsssss",
    "..sfffgs..s..",
    "....sss......",
];

const MOVES: f32 = 4.0;
const HITS_AT: u32 = 2;

#[derive(Component)]
struct Unit {
    cell: UVec2,
    red: bool,
    health: u32,
    /// What is left of this turn.
    moves: f32,
    can_hit: bool,
    /// The cells it is walking over, the last one first.
    way: Vec<UVec2>,
}

struct Board {
    /// What each cell is; the pictures are maps of their own.
    land: TileMap,
    marks: Entity,
    chosen: Option<Entity>,
    /// The ways from the chosen unit.
    ways: FlowField,
}

/// Pictures for the tiles, made here so that the example needs no files.
fn pictures(ctx: &mut Ctx) -> SpriteSheet {
    let count = 7;
    let mut rng = Rng::new(4);
    let mut rgba = vec![0; (PICTURE.x * PICTURE.y * count * 4) as usize];
    let on_cell = |p: Vec2| SHAPE.cell_at(p, CELL) == IVec2::ZERO;
    for tile in 0..count {
        for (x, y) in (0..PICTURE.y).flat_map(|y| (0..PICTURE.x).map(move |x| (x, y))) {
            let p = vec2(x as f32 + 0.5, y as f32 + 0.5 - ABOVE);
            let middle = CELL * 0.5;
            let inner = |by: f32| on_cell(middle + (p - middle) / by);
            let shade = rng.around(1.0, 0.04);
            // A cone with its foot at `at`, lit from the left.
            let cone = |at: Vec2, half: f32, high: f32| {
                let up = (at.y - p.y) / high;
                let across = (p.x - at.x) / (half * (1.0 - up));
                ((0.0..1.0).contains(&up) && across.abs() < 1.0).then_some(if across < 0.1 { 1.0 } else { 0.72 })
            };
            let color = match tile as u16 {
                SAND | GRASS => {
                    let top = if tile as u16 == SAND {
                        [226, 202, 140]
                    } else {
                        [118, 178, 86]
                    };
                    if on_cell(p) {
                        let edge = if inner(0.93) { 1.0 } else { 0.9 };
                        Some((top, shade * edge, 255))
                    } else {
                        // Earth, below the front edge.
                        on_cell(p - vec2(0.0, 12.0)).then_some(([150, 112, 78], shade, 255))
                    }
                }
                FOREST => [vec2(20.0, 26.0), vec2(43.0, 22.0), vec2(33.0, 39.0)]
                    .into_iter()
                    .rev()
                    .find_map(|at| cone(at, 11.0, 32.0))
                    .map(|light| ([52, 122, 68], shade * light, 255)),
                ROCK => cone(vec2(32.0, 40.0), 27.0, 66.0).map(|light| {
                    let snow = p.y < -4.0 + (x as f32 * 0.9).sin() * 3.0;
                    let color = if snow { [240, 244, 250] } else { [134, 132, 142] };
                    (color, shade * light, 255)
                }),
                WAY if p.distance(middle) < 8.0 => Some(([255, 255, 255], 1.0, 255)),
                REACHED | WAY => inner(0.9).then_some(([255, 255, 255], 1.0, if inner(0.82) { 70 } else { 190 })),
                _ => (inner(0.92) && !inner(0.76)).then_some(([238, 66, 60], 1.0, 255)),
            };
            if let Some((color, light, alpha)) = color {
                let i = ((y * PICTURE.x * count + tile * PICTURE.x + x) * 4) as usize;
                let lit = color.map(|c: u8| (f32::from(c) * light).min(255.0) as u8);
                rgba[i..i + 4].copy_from_slice(&[lit[0], lit[1], lit[2], alpha]);
            }
        }
    }
    let texture = ctx.gfx.create_texture(PICTURE.x * count, PICTURE.y, &rgba);
    SpriteSheet::new(texture, PICTURE.x, PICTURE.y)
}

/// A pawn, to be given a color.
fn pawn(ctx: &mut Ctx) -> Texture {
    let (w, h) = (28, 44);
    let rgba: Vec<u8> = (0..h)
        .flat_map(|y| (0..w).map(move |x| vec2(x as f32 + 0.5, y as f32 + 0.5)))
        .flat_map(|p| {
            let head = p.distance(vec2(14.0, 11.0)) < 9.0;
            let body = p.y > 14.0 && ((p.x - 14.0) / (3.0 + (p.y - 14.0) * 0.32)).powi(2) < 1.0;
            let foot = ((p - vec2(14.0, 38.0)) / vec2(13.0, 5.5)).length() < 1.0;
            let light = if p.x < 16.0 { 255 } else { 205 };
            let there = head || body && p.y < 38.0 || foot;
            [light, light, light, if there { 255 } else { 0 }]
        })
        .collect();
    ctx.gfx.create_texture(w, h, &rgba)
}

// ANCHOR: island
fn setup(ctx: &mut Ctx) {
    ctx.gfx.clear(Color::rgb(0.2, 0.42, 0.62)); // the sea
    let sheet = pictures(ctx);
    let map = |z: f32| {
        let mut map = TileMap::new(sheet, ISLAND[0].len() as u32, ISLAND.len() as u32).with_shape(SHAPE);
        map.tile_size = CELL;
        // The pictures are higher than the cells.
        map.image_rect = Some(Rect::new(0.0, -ABOVE, PICTURE.x as f32, PICTURE.y as f32));
        map.z = z;
        map
    };
    let (mut land, mut ground, mut standing) = (map(0.0), map(-3.0), map(-1.0));
    for (y, row) in (0..).zip(ISLAND) {
        for (x, letter) in (0..).zip(row.chars()) {
            let tile = match letter {
                's' => SAND,
                'g' => GRASS,
                'f' => FOREST,
                'R' => ROCK,
                _ => continue,
            };
            land.set(x, y, Some(tile));
            if tile >= FOREST {
                ground.set(x, y, Some(GRASS));
                standing.set(x, y, Some(tile));
            } else {
                ground.set(x, y, Some(tile));
            }
        }
    }
    // Trees and units cover each other by where they stand.
    ctx.gfx.set_y_sort(-1.0, true);
    ctx.world.spawn((d2::Transform::default(), ground));
    ctx.world.spawn((d2::Transform::default(), standing));
    let marks = ctx.world.spawn((d2::Transform::default(), map(-2.0)));

    let pawn = pawn(ctx);
    let units = [
        (2, 4, false),
        (4, 4, false),
        (4, 3, false),
        (10, 2, true),
        (10, 5, true),
    ];
    for (x, y, red) in units {
        let cell = uvec2(x, y);
        let color = if red {
            Color::rgb(0.9, 0.35, 0.3)
        } else {
            Color::rgb(0.35, 0.6, 1.0)
        };
        let look = d2::Sprite::new(pawn)
            .with_color(color)
            .with_z(-1.0)
            .with_pivot(vec2(0.5, 0.88));
        let unit = Unit {
            cell,
            red,
            health: 3,
            moves: MOVES,
            can_hit: true,
            way: Vec::new(),
        };
        ctx.world
            .spawn((d2::Transform::at(land.tile_center(Vec2::ZERO, cell)), look, unit));
    }
    ctx.world.insert_resource(Board {
        land,
        marks,
        chosen: None,
        ways: FlowField::new(),
    });
}
// ANCHOR_END: island

/// The whole island, with sea around it, whatever the window's shape.
fn look(ctx: &mut Ctx) {
    let (island, window) = (ctx.world.resource::<Board>().land.bounds(), ctx.window_size());
    let room = Rect {
        min: window * 0.08,
        max: window * 0.92,
    };
    ctx.camera.fit(island, room);
}

/// Who is on which cell.
fn units(ctx: &Ctx) -> Vec<(Entity, UVec2, bool)> {
    let all = ctx.world.query_ref::<(Entity, &Unit)>();
    all.iter().map(|(e, unit)| (e, unit.cell, unit.red)).collect()
}

// ANCHOR: ways
/// Every way from `cell`: nobody walks through others, water or mountains.
fn ways_from(board: &mut Board, cell: UVec2, others: &[(Entity, UVec2, bool)]) {
    let mut nav = NavGrid::of_map(&board.land, Vec2::ZERO, |tile| match tile {
        Some(SAND | GRASS) => 1,
        Some(FOREST) => 2,
        _ => NavGrid::WALL,
    });
    for (_, at, _) in others.iter().filter(|(_, at, _)| *at != cell) {
        nav.set_cost(at.x, at.y, NavGrid::WALL);
    }
    let from = board.land.tile_center(Vec2::ZERO, cell);
    board.ways.compute_exact(&nav, &[from]);
}

impl Board {
    /// The steps to `cell`, if there is a way.
    fn steps(&self, cell: UVec2) -> Option<f32> {
        self.ways.steps_at(self.land.tile_center(Vec2::ZERO, cell))
    }

    /// The cells on the way to `cell`, the last one first: each time the
    /// neighbour that is nearest to the start.
    fn way(&self, mut cell: UVec2) -> Vec<UVec2> {
        let mut way = Vec::new();
        while let Some(steps) = self.steps(cell).filter(|steps| *steps > 0.0) {
            way.push(cell);
            let back = self
                .land
                .neighbours(cell)
                .filter_map(|near| Some((near, self.steps(near)?)));
            match back.min_by(|a, b| a.1.total_cmp(&b.1)) {
                Some((near, less)) if less < steps => cell = near,
                _ => break,
            }
        }
        way
    }
}
// ANCHOR_END: ways

/// The player's turn: choosing, walking and hitting.
fn play(ctx: &mut Ctx) {
    if ctx.world.query_ref::<&Unit>().iter().any(|unit| !unit.way.is_empty()) {
        return;
    }
    let units = units(ctx);
    let mouse = ctx.mouse_world();
    let click = ctx.input.mouse_pressed(MouseButton::Left);
    let next = ctx.input.key_pressed(Key::Space);
    let Some(mut board) = ctx.world.remove_resource::<Board>() else {
        return;
    };
    board.chosen = board.chosen.filter(|e| ctx.world.is_alive(*e));
    if next {
        board.chosen = None;
        reds_turn(ctx, &mut board);
    }
    let under = board.land.tile_at(Vec2::ZERO, mouse);
    if let Some(cell) = under.filter(|_| click) {
        let there = units.iter().find(|(_, at, _)| *at == cell);
        match (there, board.chosen) {
            (Some((e, _, false)), _) => board.chosen = Some(*e),
            (Some((target, at, true)), Some(e)) => hit(ctx, e, *target, *at),
            (None, Some(e)) => walk(ctx, &mut board, e, cell),
            _ => {}
        }
    }
    show(ctx, &mut board, under);
    ctx.world.insert_resource(board);
}

/// Sends unit `e` to `cell`, if it can get there this turn.
fn walk(ctx: &mut Ctx, board: &mut Board, e: Entity, cell: UVec2) {
    let units = units(ctx);
    let Some(unit) = ctx.world.get_mut::<Unit>(e) else {
        return;
    };
    ways_from(board, unit.cell, &units);
    if let Some(steps) = board.steps(cell).filter(|steps| *steps <= unit.moves) {
        unit.moves -= steps;
        unit.way = board.way(cell);
        unit.cell = cell;
    }
}

/// Unit `e` hits the one at `at`, if that is near enough.
fn hit(ctx: &mut Ctx, e: Entity, target: Entity, at: UVec2) {
    let Some(unit) = ctx.world.get_mut::<Unit>(e) else {
        return;
    };
    let far = SHAPE.distance(unit.cell.as_ivec2(), at.as_ivec2());
    if far > HITS_AT || !std::mem::take(&mut unit.can_hit) {
        return;
    }
    if let Some(other) = ctx.world.get_mut::<Unit>(target) {
        other.health -= 1;
        if other.health == 0 {
            ctx.world.despawn(target);
        }
    }
}

/// Each red unit goes as near to a blue one as it gets, and hits it.
fn reds_turn(ctx: &mut Ctx, board: &mut Board) {
    for (e, cell, _) in units(ctx).into_iter().filter(|(.., red)| *red) {
        let all = units(ctx);
        let far = |from: UVec2, to: UVec2| SHAPE.distance(from.as_ivec2(), to.as_ivec2());
        let blue = all
            .iter()
            .filter(|(.., red)| !red)
            .min_by_key(|(_, at, _)| far(cell, *at));
        let Some(&(target, at, _)) = blue else { break };
        ways_from(board, cell, &all);
        let reached = board.land.cells_within(cell, MOVES as u32);
        let near = reached.filter(|c| board.steps(*c).is_some_and(|steps| steps <= MOVES));
        // No nearer than it has to be.
        if let Some(to) = near.min_by_key(|c| (far(*c, at).max(HITS_AT), far(*c, cell))) {
            walk(ctx, board, e, to);
        }
        hit(ctx, e, target, at);
    }
    ctx.world
        .query::<&mut Unit>()
        .for_each(|unit| (unit.moves, unit.can_hit) = (MOVES, true));
}

// ANCHOR: marks
/// Marks what the chosen unit can do.
fn show(ctx: &mut Ctx, board: &mut Board, under: Option<UVec2>) {
    let units = units(ctx);
    let chosen = board.chosen.and_then(|e| ctx.world.get::<Unit>(e));
    let marked = chosen.map(|unit| (unit.cell, unit.moves, unit.can_hit));
    let mut marks: Vec<(UVec2, u16)> = Vec::new();
    if let Some((cell, moves, can_hit)) = marked {
        ways_from(board, cell, &units);
        let reached = |cell: &UVec2| board.steps(*cell).is_some_and(|steps| steps <= moves);
        let near = board.land.cells_within(cell, moves as u32);
        marks.extend(near.filter(reached).map(|cell| (cell, REACHED)));
        if let Some(to) = under.filter(reached) {
            marks.extend(board.way(to).into_iter().map(|cell| (cell, WAY)));
        }
        let near = board.land.cells_within(cell, HITS_AT).filter(|_| can_hit);
        let red = |cell: &UVec2| units.iter().any(|(_, at, red)| at == cell && *red);
        marks.extend(near.filter(red).map(|cell| (cell, TARGET)));
    }
    if let Some(map) = ctx.world.get_mut::<TileMap>(board.marks) {
        map.tiles.fill(TileMap::EMPTY);
        for (cell, mark) in marks {
            map.set(cell.x, cell.y, Some(mark));
        }
    }
}
// ANCHOR_END: marks

/// Units walk from the middle of one cell to that of the next.
fn step(ctx: &mut Ctx) {
    let by = 260.0 * ctx.time.frame_dt();
    let Some(board) = ctx.world.get_resource::<Board>() else {
        return;
    };
    let land = board.land.clone();
    ctx.world
        .query::<(&mut Unit, &mut d2::Transform)>()
        .for_each(|(unit, t)| {
            if let Some(next) = unit.way.last() {
                let to = land.tile_center(Vec2::ZERO, *next);
                t.position = t.position.move_towards(to, by);
                if t.position == to {
                    unit.way.pop();
                }
            }
        });
}

fn hud(ctx: &mut Ctx) {
    let units = ctx.world.query_ref::<(&Unit, &d2::Transform)>();
    let units: Vec<(u32, Vec2)> = units.iter().map(|(unit, t)| (unit.health, t.position)).collect();
    for (health, at) in units {
        for i in 0..health {
            let to_the_side = i as f32 * 9.0 - (health - 1) as f32 * 4.5;
            ctx.gfx.draw_circle(at + vec2(to_the_side, -46.0), 3.0, Color::WHITE);
        }
    }
    let text = "Click a blue unit, then where it goes or whom it hits.\nSpace: the red ones' turn.";
    ctx.gfx.draw_text(text, vec2(16.0, 16.0), 18.0, Color::WHITE);
}

fn main() {
    Game::new("Ponko: tactics", 1280, 720)
        .system(look)
        .system(play)
        .system(step)
        .system(hud)
        .setup(setup)
        .run();
}
