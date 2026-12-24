//! Isometric, staggered and hexagonal maps: where Tiled's maps lie, what is
//! next to what, what covers what, colliders and ways on them.

use ponko::assets::MemorySource;
use ponko::flow::{FlowField, NavGrid};
use ponko::prelude::*;
use ponko::tilemap::{LayerKind, Level, LevelObject, LevelOptions, LevelTile, ObjectShape, TileMap, TileShape};

const TILES: &str = r#"<tileset firstgid="1" name="t" tilewidth="32" tileheight="48" tilecount="2" columns="2">
    <image source="t.png" width="64" height="48"/></tileset>"#;

/// A Tiled map of `size` cells of 32 x 16 pixels.
fn tiled(about: &str, (w, h): (u32, u32), layers: &str) -> String {
    format!(r#"<map {about} width="{w}" height="{h}" tilewidth="32" tileheight="16">{TILES}{layers}</map>"#)
}

fn full((w, h): (u32, u32)) -> String {
    let csv = vec!["1"; (w * h) as usize].join(",");
    format!(r#"<layer id="1" name="Ground" width="{w}" height="{h}"><data encoding="csv">{csv}</data></layer>"#)
}

fn read(map: String) -> Level {
    let mut level = None;
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        ctx.assets.add_source(MemorySource::new("maps").with("map.tmx", map));
        level = Some(ctx.assets.load_level("map.tmx", &LevelOptions::default()).unwrap());
    });
    level.unwrap()
}

/// The top-left corner of a cell's box, computed as Tiled's own renderers do.
fn in_tiled(about: &str, (x, y): (i32, i32), map_height: i32) -> Vec2 {
    let (tw, th) = (32, 16);
    let has = |what: &str| about.contains(what);
    if has("isometric") {
        // The top corner, then half a cell to the left.
        let origin = map_height * tw / 2;
        return ivec2((x - y) * tw / 2 + origin - tw / 2, (x + y) * th / 2).as_vec2();
    }
    let side = if has("hexsidelength=\"6\"") { 6 } else { 0 };
    let (stagger_x, even) = (has("staggeraxis=\"x\""), has("staggerindex=\"even\""));
    let (side_x, side_y) = if stagger_x { (side, 0) } else { (0, side) };
    let (offset_x, offset_y) = ((tw - side_x) / 2, (th - side_y) / 2);
    let (column, row) = (offset_x + side_x, offset_y + side_y);
    let moved = |i: i32| (i & 1 == 1) != even;
    let at = if stagger_x {
        ivec2(x * column, y * (th + side_y) + if moved(x) { row } else { 0 })
    } else {
        ivec2(x * (tw + side_x) + if moved(y) { column } else { 0 }, y * row)
    };
    at.as_vec2()
}

const MAPS: [&str; 7] = [
    r#"orientation="isometric""#,
    r#"orientation="staggered" staggeraxis="y" staggerindex="odd""#,
    r#"orientation="staggered" staggeraxis="y" staggerindex="even""#,
    r#"orientation="staggered" staggeraxis="x" staggerindex="even""#,
    r#"orientation="hexagonal" hexsidelength="6" staggeraxis="y" staggerindex="odd""#,
    r#"orientation="hexagonal" hexsidelength="6" staggeraxis="y" staggerindex="even""#,
    r#"orientation="hexagonal" hexsidelength="6" staggeraxis="x" staggerindex="even""#,
];

#[test]
fn every_cell_of_a_tiled_map_lies_where_tiled_draws_it() {
    for about in MAPS {
        let level = read(tiled(about, (5, 4), &full((5, 4))));
        for y in 0..4 {
            for x in 0..5 {
                let at = level.layers[0].offset + level.shape.corner(ivec2(x, y), level.cell_size);
                assert_eq!(at, in_tiled(about, (x, y), 4), "{about}: {x}, {y}");
            }
        }
    }
}

#[test]
fn chunks_of_endless_maps_lie_there_too_also_from_an_odd_cell() {
    for about in MAPS {
        let layer = r#"<layer id="1" name="Ground" width="2" height="1"><data encoding="csv">
            <chunk x="-3" y="-5" width="2" height="1">1,2</chunk></data></layer>"#;
        let level = read(tiled(&format!(r#"{about} infinite="1""#), (5, 4), layer));
        let LayerKind::Tiles(tiles) = &level.layers[0].kind else {
            panic!("a tile layer");
        };
        for (tile, x) in tiles.tiles.iter().zip([-3, -2]) {
            assert_eq!(tiles.origin + tile.cell.as_ivec2(), ivec2(x, -5));
            let at = level.layers[0].offset + level.shape.corner(tile.cell.as_ivec2(), level.cell_size);
            assert_eq!(at, in_tiled(about, (x, -5), 4), "{about}");
        }
    }
}

#[test]
fn objects_of_an_isometric_map_lie_on_its_cells() {
    // A cell is 16 x 16 in the file, whatever its width on the screen.
    let objects = r#"<objectgroup name="Things">
        <object id="1" name="spot" x="24" y="40"><point/></object>
        <object id="2" name="cell" x="32" y="16" width="16" height="16"/>
        <object id="3" name="pond" x="32" y="16" width="16" height="16"><ellipse/></object>
        <object id="4" name="way" x="16" y="16"><polyline points="0,0 16,0 16,16"/></object>
        <object id="5" name="tree" gid="1" x="24" y="24" width="32" height="48"/></objectgroup>"#;
    let level = read(tiled(MAPS[0], (5, 4), &(full((5, 4)) + objects)));
    let LayerKind::Objects(all) = &level.layers[1].kind else {
        panic!("an object layer");
    };
    let named = |name: &str| -> &LevelObject { all.iter().find(|o| o.name == name).unwrap() };
    let ground = level.layers[0].offset;
    let middle = |x, y| ground + level.shape.center(ivec2(x, y), level.cell_size);

    assert_eq!(named("spot").position, middle(1, 2), "the middle of cell 1, 2");
    let cell = named("cell");
    assert_eq!((cell.position, cell.size), (middle(2, 1), vec2(32.0, 16.0)));
    let diamond = [vec2(0.0, -8.0), vec2(16.0, 0.0), vec2(0.0, 8.0), vec2(-16.0, 0.0)];
    assert_eq!(cell.shape, ObjectShape::Polygon(diamond.into()));
    let ObjectShape::Polygon(pond) = &named("pond").shape else {
        panic!("a round polygon");
    };
    assert_eq!(named("pond").position, middle(2, 1));
    assert!(
        pond.iter()
            .all(|p| (p.x / 16.0).abs() + (p.y / 8.0).abs() <= 1.001 && p.y.abs() < 5.7)
    );
    let way = named("way");
    assert_eq!(
        way.position,
        middle(1, 1) - vec2(0.0, 8.0),
        "the top corner of its cell"
    );
    assert_eq!(
        way.shape,
        ObjectShape::Polyline(vec![Vec2::ZERO, vec2(16.0, 8.0), vec2(0.0, 16.0)])
    );
    // Tiles stand on the middle of their lower edge there.
    assert_eq!(named("tree").position, middle(1, 1) - vec2(0.0, 24.0));
    assert_eq!(named("tree").shape, ObjectShape::Rect);
}

fn map(shape: TileShape, size: u32) -> TileMap {
    let sheet = SpriteSheet::new(Texture::new(1, 32, 16), 32, 16);
    let mut map = TileMap::new(sheet, size, size).with_shape(shape);
    map.tiles.fill(0);
    map
}

const SHAPES: [TileShape; 5] = [
    TileShape::Square,
    TileShape::Isometric,
    TileShape::staggered(),
    TileShape::hexagon(true),
    TileShape::hexagon(false),
];

#[test]
fn a_map_knows_the_cell_under_the_mouse_and_those_around_it() {
    let origin = vec2(100.0, -30.0);
    for shape in SHAPES {
        let map = map(shape, 6);
        for (x, y) in (0..6).flat_map(|y| (0..6).map(move |x| (x, y))) {
            let cell = uvec2(x, y);
            assert_eq!(
                map.tile_at(origin, map.tile_center(origin, cell)),
                Some(cell),
                "{shape:?}"
            );
            assert!(map.neighbours(cell).all(|near| near.x < 6 && near.y < 6));
            assert!(map.cells_within(cell, 40).count() == 36, "the whole map, {shape:?}");
        }
        let sides = if matches!(shape, TileShape::Hexagon { .. }) {
            6
        } else {
            4
        };
        assert_eq!(map.neighbours(uvec2(2, 3)).count(), sides);
        assert_eq!(map.cells_within(uvec2(2, 3), 1).count(), sides + 1);
        assert_eq!(map.cells_within(uvec2(2, 3), u32::MAX).count(), 36);
        let bounds = map.bounds();
        assert_eq!(map.tile_at(Vec2::ZERO, bounds.max + 1.0), None);
        assert_eq!(map.tile_at(Vec2::ZERO, bounds.min - 1.0), None);
    }
}

#[test]
fn ways_lead_over_the_sides_of_the_cells_and_around_walls() {
    for shape in SHAPES {
        let mut map = map(shape, 9);
        let at = |cell| map.tile_center(vec2(7.0, 5.0), cell);
        let home = uvec2(4, 4);
        let mut field = FlowField::new();
        let nav = NavGrid::of_map(&map, vec2(7.0, 5.0), |_| 1);
        field.compute_exact(&nav, &[at(home)]);
        let hexagons = matches!(shape, TileShape::Hexagon { .. });
        for cell in map.cells_within(home, 20) {
            assert_eq!(nav.cell_at(nav.center_of(cell)), Some(cell));
            let steps = shape.distance(cell.as_ivec2(), home.as_ivec2()) as f32;
            let walked = field.steps_at(at(cell)).unwrap();
            // Around corners it is shorter, except on hexagons.
            assert!(
                if hexagons { walked == steps } else { walked <= steps },
                "{shape:?} {cell}"
            );
            if cell != home {
                // Half a cell on, it is nearer.
                let to = at(cell) + field.direction_at(at(cell)) * 17.0;
                let next = field.steps_at(to).unwrap_or(f32::MAX);
                assert!(next <= walked, "{shape:?} {cell}: {walked}, then {next}");
            }
        }
        // Walled in, there is no way.
        let around: Vec<UVec2> = map.cells_within(home, 2).filter(|c| *c != home).collect();
        for cell in around {
            map.set(cell.x, cell.y, None);
        }
        let nav = NavGrid::of_map(&map, Vec2::ZERO, |tile| tile.map_or(NavGrid::WALL, |_| 1));
        let far = map.tile_center(Vec2::ZERO, uvec2(0, 0));
        field.compute_exact(&nav, &[map.tile_center(Vec2::ZERO, home)]);
        assert_eq!(field.steps_at(far), None, "{shape:?}");
        // Whoever is on a wall is led out of it.
        field.compute(&nav, &[far]);
        let wall = map.tile_center(Vec2::ZERO, uvec2(4, 3));
        assert_ne!(field.direction_at(wall), Vec2::ZERO, "{shape:?}");
    }
}

#[test]
fn an_endless_isometric_level_grows_and_stays_where_it_was() {
    let layer = r#"<layer id="1" name="Ground" width="2" height="1"><data encoding="csv">
        <chunk x="0" y="0" width="2" height="1">1,2</chunk></data></layer>"#;
    for about in MAPS {
        let map = tiled(&format!(r#"{about} infinite="1""#), (5, 4), layer);
        Game::new("t", 1, 1).run_headless_with(1, |ctx| {
            let files = MemorySource::new("maps").with("map.tmx", map).with("t.png", png());
            ctx.assets.add_source(files);
            let root = ctx.spawn_level("map.tmx", vec2(3.0, 4.0)).unwrap();
            let center = |ctx: &Ctx, cell| ctx.level_cell_center(root, 0, cell).unwrap();
            let (was, far) = (center(ctx, ivec2(1, 0)), center(ctx, ivec2(-20, -7)));
            assert_eq!(ctx.level_cell_at(root, 0, far), Some(ivec2(-20, -7)), "{about}");
            assert!(ctx.set_level_tile(root, 0, ivec2(-20, -7), Some(LevelTile::new(0, 1))));
            assert_eq!(center(ctx, ivec2(1, 0)), was, "{about}");
            assert_eq!(center(ctx, ivec2(-20, -7)), far, "{about}");
            // And its map is drawn there.
            for (t, map) in ctx.world.query::<(&d2::Transform, &TileMap)>().iter() {
                let cell = map.tile_at(t.position, was).unwrap();
                assert_eq!(map.get(cell.x, cell.y), Some(1), "{about}");
                let cell = map.tile_at(t.position, far).unwrap();
                assert_eq!(map.get(cell.x, cell.y), Some(1), "{about}");
            }
        });
    }
}

/// Two pictures of 32 x 48: a wall that fills its 16 pixels high diamond and
/// stands 32 pixels up from it, and a flat red one.
fn png() -> Vec<u8> {
    let picture = image::RgbaImage::from_fn(64, 48, |x, y| {
        let (left, x) = (x < 32, x % 32);
        // How far down from the diamond's middle its lower and upper sides are.
        let half = (16.0 - (x as f32 + 0.5 - 16.0).abs()) * 0.5;
        let y = y as f32 + 0.5 - 40.0;
        let inside = y < half && y > -half - if left { 32.0 } else { 0.0 };
        match (inside, left) {
            (true, true) => image::Rgba([0, 255, 0, 255]),
            (true, false) => image::Rgba([255, 0, 0, 255]),
            _ => image::Rgba([0; 4]),
        }
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

#[cfg(feature = "physics")]
#[test]
fn solid_cells_are_solid_in_their_own_shape() {
    use ponko::d2::QueryFilter;
    for about in MAPS {
        let solid = r#"><properties><property name="solid" type="bool" value="true"/></properties><data"#;
        let layer = full((4, 4))
            .replacen("1,1,1,1,1,1", "0,1,0,0,1,1", 1)
            .replace("><data", solid);
        let level = tiled(about, (4, 4), &layer);
        let mut ground = None;
        let mut wrong = 0;
        let out = std::rc::Rc::new(std::cell::Cell::new(0));
        let seen = std::rc::Rc::clone(&out);
        Game::new("t", 1, 1)
            .physics(Vec2::ZERO)
            .sim_system(move |ctx: &mut Ctx| {
                let Some(root) = ground else {
                    let files = MemorySource::new("maps")
                        .with("map.tmx", level.clone())
                        .with("t.png", png());
                    ctx.assets.add_source(files);
                    ground = Some(ctx.spawn_level("map.tmx", Vec2::ZERO).unwrap());
                    return;
                };
                let shape = ctx.level_shape(root).unwrap();
                for (x, y) in (0..4).flat_map(|y| (0..4).map(move |x| (x, y))) {
                    let filled = ctx.level_tile(root, 0, ivec2(x, y)).is_some();
                    let middle = ctx.level_cell_center(root, 0, ivec2(x, y)).unwrap();
                    let size = vec2(32.0, 16.0);
                    for corner in shape.outline(size).chain([size * 0.5]) {
                        let mut hit = Vec::new();
                        let at = middle + (corner - size * 0.5) * 0.9;
                        ctx.physics.overlap_point(at, QueryFilter::default(), &mut hit);
                        wrong += u32::from(hit.is_empty() == filled);
                    }
                }
                seen.set(wrong + 1);
            })
            .run_headless_with(3, |_| {});
        assert_eq!(out.get(), 1, "{about}");
    }
}

/// What `setup` makes, in a window of 128 x 96 that is never shown. `None`
/// where there is no GPU.
#[cfg(feature = "window")]
fn draw(name: &str, setup: impl FnOnce(&mut Ctx) + 'static) -> Option<image::RgbaImage> {
    let path = std::env::temp_dir().join(format!("ponko-shapes-{}-{name}.png", std::process::id()));
    let to = path.clone();
    let ran = Game::new("Shapes", 128, 96)
        .draw_offscreen(true)
        .setup(move |ctx| {
            ctx.gfx.clear(Color::BLACK);
            setup(ctx);
        })
        .system(move |ctx: &mut Ctx| {
            if ctx.time.frame() == 2 {
                ctx.gfx.save_screenshot(&to);
            }
        })
        .try_run_headless(6);
    if let Err(why) = ran {
        let required = std::env::var("PONKO_REQUIRE_GPU").is_ok_and(|v| !v.is_empty() && v != "0");
        assert!(!required, "no GPU, and PONKO_REQUIRE_GPU is set");
        eprintln!("render test SKIPPED: {why}");
        return None;
    }
    let picture = image::open(&path).unwrap().to_rgba8();
    std::fs::remove_file(path).unwrap();
    Some(picture)
}

#[cfg(feature = "window")]
#[test]
fn a_unit_walks_behind_tall_isometric_tiles_and_in_front_of_them() {
    let sorted = r#"><properties><property name="y_sort" type="bool" value="true"/></properties><data"#;
    // One wall, in the middle of 3 x 3 cells.
    let layer = full((3, 3))
        .replace("1,1,1,1,1,1,1,1,1", "0,0,0,0,1,0,0,0,0")
        .replace("><data", sorted);
    let unit = |name: &str, cell: IVec2| {
        let map = tiled(MAPS[0], (3, 3), &layer);
        let shown = draw(name, move |ctx| {
            ctx.assets
                .add_source(MemorySource::new("maps").with("map.tmx", map).with("t.png", png()));
            let root = ctx.spawn_level("map.tmx", vec2(16.0, 32.0)).unwrap();
            let at = ctx.level_cell_center(root, 0, cell).unwrap();
            let white = ctx.gfx.create_texture(1, 1, &[255; 4]);
            // Its feet are at its place.
            let body = d2::Sprite::new(white)
                .with_color(Color::BLUE)
                .with_pivot(vec2(0.5, 1.0));
            ctx.world
                .spawn((d2::Transform::at(at).stretched(vec2(8.0, 30.0)), body));
        })?;
        // The middle of the wall, a little above its cell.
        Some((shown.get_pixel(64, 46).0, shown.get_pixel(64, 60).0))
    };
    let (Some(behind), Some(before)) = (unit("behind", ivec2(0, 0)), unit("before", ivec2(2, 2))) else {
        return;
    };
    let (green, blue) = ([0, 255, 0, 255], [0, 0, 255, 255]);
    assert_eq!(behind.0, green, "the wall covers whoever is behind it");
    assert_eq!(before, (blue, blue), "and is covered by one in front");
}

#[cfg(feature = "window")]
#[test]
fn hexagonal_tiles_turn_by_60_degrees() {
    let turned = |flip: u8| {
        draw(&format!("turned-{flip}"), move |ctx| {
            // Blue in its upper left, the middle row being at y 24.
            let mut pixels = Vec::new();
            for y in 0..48 {
                for x in 0..48 {
                    let blue = x < 24 && y < 24;
                    pixels.extend(if blue { [0, 0, 255, 255] } else { [255, 0, 0, 255] });
                }
            }
            let texture = ctx.gfx.create_texture(48, 48, &pixels);
            let sheet = SpriteSheet::new(texture, 48, 48);
            let mut map = TileMap::new(sheet, 1, 1).with_shape(TileShape::hexagon(true));
            map.set_flipped(0, 0, Some(0), flip);
            ctx.world.spawn((d2::Transform::at(vec2(40.0, 24.0)), map));
        })
    };
    // Where the middle of the blue quarter is: 45 degrees up to the left, and
    // turned clockwise from there.
    for (flip, degrees) in [
        (0, 225.0_f32),
        (TileMap::TURN_60, 285.0),
        (TileMap::TURN_120, 345.0),
        (TileMap::TURN_60 | TileMap::TURN_120, 45.0),
        (TileMap::FLIP_X, 315.0),
        (TileMap::FLIP_X | TileMap::TURN_60, 15.0),
    ] {
        let Some(shown) = turned(flip) else { return };
        for by in [0.0_f32, 35.0, -35.0, 55.0, -55.0, 180.0] {
            let at = vec2(64.0, 48.0) + Vec2::from_angle((degrees + by).to_radians()) * 16.0;
            let blue = shown.get_pixel(at.x as u32, at.y as u32).0 == [0, 0, 255, 255];
            assert_eq!(blue, by.abs() < 45.0, "flip {flip}, {by} degrees off");
        }
    }
}
