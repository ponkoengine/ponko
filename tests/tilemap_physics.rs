//! Colliders from tiles (feature `physics`): bodies land on a level's solid
//! tiles, on merged rectangles and on per-tile collision shapes.
#![cfg(feature = "physics")]

use std::cell::RefCell;
use std::rc::Rc;

use ponko::assets::MemorySource;
use ponko::d2::{Collider, QueryFilter, RigidBody, Transform as Transform2D};
use ponko::prelude::*;
use ponko::tilemap::{LevelOptions, TileMap};

fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/tilemaps/{name}", env!("CARGO_MANIFEST_DIR"))
}

/// Drops balls of radius 4 at each `x` from `y = 0` onto the level and
/// returns where they are after two seconds.
fn drop_on(name: &str, options: LevelOptions, xs: &[f32]) -> Vec<Vec2> {
    let path = fixture(name);
    let xs = xs.to_vec();
    let mut balls = Vec::new();
    let world = Game::new("drop", 1, 1)
        .physics(vec2(0.0, 980.0))
        .run_headless_with(120, |ctx| {
            ctx.spawn_level_with(&path, Vec2::ZERO, options).unwrap();
            for x in xs {
                balls.push(ctx.world.spawn((
                    Transform2D::at(vec2(x, 0.0)),
                    RigidBody::dynamic(),
                    Collider::circle(4.0),
                )));
            }
        });
    balls
        .iter()
        .map(|&e| world.get::<Transform2D>(e).unwrap().position)
        .collect()
}

#[test]
fn bodies_land_on_solid_tiles_and_on_partial_tile_shapes() {
    // x 40: the wall row (its top at y 80); x 72: the half block (top at 72).
    let at = drop_on("level.tmx", LevelOptions::default(), &[40.0, 72.0]);
    assert!((at[0].y - 76.0).abs() < 1.5, "on the wall row: {}", at[0]);
    assert!((at[1].y - 68.0).abs() < 1.5, "on the half block: {}", at[1]);
}

#[test]
fn a_level_spawned_without_colliders_lets_bodies_fall_through() {
    let at = drop_on("level.tmx", LevelOptions::default().without_colliders(), &[40.0]);
    assert!(at[0].y > 200.0, "{}", at[0]);
}

#[test]
fn ldtk_int_grid_walls_hold_bodies_and_spawn_few_colliders() {
    let at = drop_on("world.ldtk", LevelOptions::default().solid("wall"), &[40.0]);
    assert!((at[0].y - 76.0).abs() < 1.5, "{}", at[0]);
    let path = fixture("world.ldtk");
    let mut world = Game::new("count", 1, 1)
        .physics(Vec2::ZERO)
        .run_headless_with(0, move |ctx| {
            ctx.spawn_level_with(&path, Vec2::ZERO, LevelOptions::default().solid("wall"))
                .unwrap();
        });
    assert_eq!(
        world.query::<&RigidBody>().iter().count(),
        1,
        "eight wall cells, one rectangle"
    );
}

#[test]
fn tile_map_colliders_cover_the_solid_tiles() {
    Game::new("map", 1, 1).run_headless_with(0, |ctx| {
        let tex = ctx.gfx.create_texture(32, 16, &[255; 32 * 16 * 4]);
        let mut map = TileMap::new(SpriteSheet::new(tex, 16, 16), 6, 2);
        for x in 0..6 {
            map.set(x, 1, Some(1));
        }
        let bodies = map.colliders(vec2(10.0, 0.0), |t| t == 1);
        assert_eq!(bodies.len(), 1);
        let (t, body, collider) = bodies[0];
        assert_eq!(t.position, vec2(10.0 + 48.0, 24.0));
        assert_eq!(body.kind, BodyKind::Fixed);
        assert_eq!(collider.shape, ponko::d2::Shape::Rect { size: vec2(96.0, 16.0) });
    });
}

#[test]
fn the_example_level_holds_its_player_up() {
    let mut player = None;
    let world = Game::new("meadow", 1, 1)
        .physics(vec2(0.0, 700.0))
        .run_headless_with(120, |ctx| {
            ctx.spawn_level("levels/meadow.tmx", Vec2::ZERO).unwrap();
            player = Some(ctx.world.spawn((
                Transform2D::at(vec2(48.0, 120.0)),
                RigidBody::dynamic(),
                Collider::circle(4.0),
            )));
        });
    let y = world.get::<Transform2D>(player.unwrap()).unwrap().position.y;
    assert!((y - 172.0).abs() < 1.5, "on the grass (its top at 176): {y}");
}

/// Where rays straight down at each `x` hit the Tiled map `text`, rounded.
fn heights(text: &str, options: LevelOptions, xs: &[f32]) -> Vec<Option<f32>> {
    let files = MemorySource::new("maps").with("map.tmx", text).with("t.png", TILES);
    let xs = xs.to_vec();
    let answer = Rc::new(RefCell::new(Vec::new()));
    let slot = answer.clone();
    Game::new("rays", 1, 1)
        .physics(Vec2::ZERO)
        .sim_system(move |ctx: &mut Ctx| {
            let down = |&x: &f32| {
                let hit = (ctx.physics).cast_ray(vec2(x, -100.0), Vec2::Y, 1000.0, QueryFilter::default());
                hit.map(|h| h.point.y.round())
            };
            *slot.borrow_mut() = xs.iter().map(down).collect();
        })
        .run_headless_with(2, |ctx| {
            ctx.assets.add_source(files);
            ctx.spawn_level_with("map.tmx", Vec2::ZERO, options).unwrap();
        });
    answer.take()
}

const TILES: &[u8] = include_bytes!("fixtures/tilemaps/tiles.png");

#[test]
fn the_shapes_of_flipped_tiles_are_where_their_pictures_are() {
    let (x, y, diagonal) = (0x8000_0000u32, 0x4000_0000, 0x2000_0000);
    let cells = [0, x, y, diagonal, diagonal | x, diagonal | x | y].map(|flip| (flip | 1).to_string());
    // A slope that falls to the right, on the lower half of its tile.
    let map = format!(
        r#"<map width="6" height="2" tilewidth="16" tileheight="16">
        <tileset firstgid="1" name="slopes" tilewidth="16" tileheight="16" tilecount="8" columns="4">
        <image source="t.png" width="64" height="32"/>
        <tile id="0"><objectgroup><object id="1" x="0" y="8"><polygon points="0,0 16,8 0,8"/></object></objectgroup></tile>
        </tileset>
        <layer name="Ground" width="6" height="2"><data encoding="csv">0,0,0,0,0,0,{}</data></layer></map>"#,
        cells.join(",")
    );
    let xs: Vec<f32> = (0..6)
        .flat_map(|i| [i as f32 * 16.0 + 4.0, i as f32 * 16.0 + 12.0])
        .collect();
    let hit = heights(&map, LevelOptions::default(), &xs);
    let at = |i: usize| (hit[i * 2], hit[i * 2 + 1]);
    assert_eq!(at(0), (Some(26.0), Some(30.0)), "as drawn in the tileset");
    assert_eq!(at(1), (Some(30.0), Some(26.0)), "sideways");
    assert_eq!(at(2), (Some(16.0), Some(16.0)), "upside down");
    assert_eq!(at(3), (None, Some(16.0)), "x and y swapped");
    assert_eq!(at(4), (Some(16.0), None), "a quarter turn");
    assert_eq!(at(5), (Some(24.0), None), "swapped, then both ways");
}

#[test]
fn a_shape_on_a_tile_bigger_than_the_grid_is_as_big_as_its_picture() {
    let map = r#"<map width="2" height="3" tilewidth="16" tileheight="16">
        <tileset firstgid="1" name="trees" tilewidth="32" tileheight="32" tilecount="2" columns="2">
        <image source="t.png" width="64" height="32"/>
        <tile id="0"><objectgroup><object id="1" x="0" y="0" width="32" height="32"/></objectgroup></tile>
        </tileset>
        <layer name="Trees" width="2" height="3"><data encoding="csv">0,0,0,0,1,0</data></layer></map>"#;
    let hit = heights(map, LevelOptions::default(), &[8.0, 24.0, 40.0]);
    assert_eq!(hit, [Some(16.0), Some(16.0), None]);
}

#[test]
fn everything_drawn_on_a_solid_object_layer_collides() {
    let map = |properties: &str| {
        format!(
            r#"<map width="10" height="4" tilewidth="16" tileheight="16"><objectgroup name="Rocks">{properties}
            <object id="1" x="16" y="16" width="8" height="16" rotation="90"/>
            <object id="2" x="32" y="16" width="32" height="16"><ellipse/></object>
            <object id="3" x="80" y="32"><polygon points="0,0 0,-16 8,-16 8,-8 16,-8 16,-16 24,-16 24,0"/></object>
            <object id="4" x="112" y="16"><polyline points="0,0 16,16"/></object>
            <object id="5" x="140" y="16"><point/></object>
            <object id="6" x="144" y="16" width="16" height="16"/>
            </objectgroup></map>"#
        )
    };
    let property = r#"<properties><property name="solid" type="bool" value="true"/></properties>"#;
    let xs = [8.0, 36.0, 48.0, 84.0, 92.0, 100.0, 120.0, 140.0, 152.0];
    let wanted = [16.0, 19.0, 16.0, 16.0, 24.0, 16.0, 23.0, f32::NAN, 16.0].map(|y| (!y.is_nan()).then_some(y));
    assert_eq!(
        heights(&map(property), LevelOptions::default(), &xs),
        wanted,
        "by property"
    );
    assert_eq!(
        heights(&map(""), LevelOptions::default().solid("rocks"), &xs),
        wanted,
        "by name"
    );
    let rocks = LevelOptions::default().one_way("Rocks");
    assert_eq!(heights(&map(""), rocks, &xs), wanted, "as ledges");
    let nothing = heights(&map(""), LevelOptions::default().solid("Rock"), &xs);
    assert_eq!(
        nothing, [None; 9],
        "a layer that isn't solid, and a name that isn't there"
    );
}
