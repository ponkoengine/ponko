//! One-way 2D colliders (feature `physics`): jump up through them, stand on
//! them, drop down through them; from code, from tiles and from levels.
#![cfg(feature = "physics")]

use ponko::d2::{Collider, RigidBody, Transform, Velocity};
use ponko::prelude::*;
use ponko::tilemap::{LevelOptions, TileMap};

const GRAVITY: Vec2 = vec2(0.0, 980.0);

struct Hero(Entity);

/// The hero's height at every tick.
#[derive(Default)]
struct Heights(Vec<f32>);

fn record(ctx: &mut Ctx) {
    let hero = ctx.world.resource::<Hero>().0;
    let y = ctx.world.get::<Transform>(hero).unwrap().position.y;
    ctx.world.resource_mut::<Heights>().0.push(y);
}

/// A 10 x 10 body at `at`, moving at `velocity`.
fn spawn_hero(ctx: &mut Ctx, at: Vec2, velocity: Vec2) {
    let body = RigidBody {
        lock_rotation: true,
        ..RigidBody::dynamic()
    };
    let collider = Collider::rect(Vec2::splat(10.0)).friction(0.0);
    let hero = ctx
        .world
        .spawn((Transform::at(at), body, collider, Velocity::linear(velocity)));
    ctx.world.insert_resource(Hero(hero));
    ctx.world.insert_resource(Heights::default());
}

/// A solid floor with its top at y 200 and a ledge with its top at y 100.
fn floor_and_ledge(ctx: &mut Ctx) {
    ctx.world
        .spawn((Transform::at(vec2(0.0, 210.0)), Collider::rect(vec2(400.0, 20.0))));
    ctx.world.spawn((
        Transform::at(vec2(0.0, 104.0)),
        Collider::rect(vec2(400.0, 8.0)).one_way(Vec2::NEG_Y),
    ));
}

#[test]
fn a_body_jumps_up_through_a_ledge_stands_on_it_and_drops_down_when_asked() {
    let world = Game::new("ledge", 1, 1)
        .physics(GRAVITY)
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 120 {
                let hero = ctx.world.resource::<Hero>().0;
                assert!(ctx.physics.drop_through(hero), "it stands on the ledge");
            }
        })
        .sim_system(record)
        .run_headless_with(240, |ctx| {
            floor_and_ledge(ctx);
            spawn_hero(ctx, vec2(0.0, 195.0), vec2(0.0, -520.0));
        });
    let y = &world.resource::<Heights>().0;
    assert!(y.iter().any(|&y| y < 85.0), "it rose past the ledge");
    assert!((y[119] - 95.0).abs() < 1.0, "it stood on the ledge: {}", y[119]);
    assert!((y[239] - 195.0).abs() < 1.0, "it dropped to the floor: {}", y[239]);
}

#[test]
fn a_solid_floor_is_nothing_to_drop_through() {
    let world = Game::new("floor", 1, 1)
        .physics(GRAVITY)
        .sim_system(|ctx: &mut Ctx| {
            let hero = ctx.world.resource::<Hero>().0;
            assert!(!ctx.physics.drop_through(hero));
        })
        .sim_system(record)
        .run_headless_with(60, |ctx| {
            floor_and_ledge(ctx);
            spawn_hero(ctx, vec2(0.0, 195.0), Vec2::ZERO);
        });
    let y = *world.resource::<Heights>().0.last().unwrap();
    assert!((y - 195.0).abs() < 1.0, "{y}");
}

#[test]
fn a_ledge_catches_the_body_again_after_a_drop() {
    let world = Game::new("again", 1, 1)
        .physics(GRAVITY)
        .sim_system(|ctx: &mut Ctx| {
            let hero = ctx.world.resource::<Hero>().0;
            match ctx.time.sim_tick() {
                30 => assert!(ctx.physics.drop_through(hero)),
                // Back up from the floor.
                120 => ctx.world.get_mut::<Velocity>(hero).unwrap().linear.y = -520.0,
                _ => {}
            }
        })
        .sim_system(record)
        .run_headless_with(260, |ctx| {
            floor_and_ledge(ctx);
            spawn_hero(ctx, vec2(0.0, 90.0), Vec2::ZERO);
        });
    let y = &world.resource::<Heights>().0;
    assert!((y[119] - 195.0).abs() < 1.0, "on the floor: {}", y[119]);
    assert!((y[259] - 95.0).abs() < 1.0, "on the ledge again: {}", y[259]);
}

#[test]
fn a_body_slides_over_ledges_that_stand_side_by_side() {
    for speed in [60.0, 300.0] {
        let world = Game::new("row", 1, 1)
            .physics(GRAVITY)
            .sim_system(move |ctx: &mut Ctx| {
                let hero = ctx.world.resource::<Hero>().0;
                ctx.world.get_mut::<Velocity>(hero).unwrap().linear.x = speed;
            })
            .sim_system(record)
            .run_headless_with(120, |ctx| {
                for i in 0..80 {
                    ctx.world.spawn((
                        Transform::at(vec2(i as f32 * 16.0, 108.0)),
                        Collider::rect(Vec2::splat(16.0)).friction(0.0).one_way(Vec2::NEG_Y),
                    ));
                }
                spawn_hero(ctx, vec2(0.0, 95.0), Vec2::ZERO);
            });
        let low = world.resource::<Heights>().0.iter().fold(0.0f32, |a, &y| a.max(y));
        assert!((low - 95.0).abs() < 1.0, "at speed {speed} it sank to {low}");
        let hero = world.resource::<Hero>().0;
        let x = world.get::<Transform>(hero).unwrap().position.x;
        assert!((x - speed * 2.0).abs() < speed * 0.1, "at speed {speed} it got to {x}");
    }
}

#[test]
fn tiles_of_a_map_are_ledges_row_by_row() {
    let world = Game::new("map", 1, 1)
        .physics(GRAVITY)
        .sim_system(record)
        .run_headless_with(120, |ctx| {
            let texture = ctx.gfx.create_texture(16, 16, &[255; 16 * 16 * 4]);
            let mut map = TileMap::new(SpriteSheet::new(texture, 16, 16), 6, 8);
            for x in 0..6 {
                map.set(x, 3, Some(0));
                map.set(x, 4, Some(0));
            }
            let ledges = map.one_way_colliders(Vec2::ZERO, |tile| tile == 0);
            assert_eq!(ledges.len(), 2, "one for each row");
            ctx.world.spawn_batch(ledges);
            // From below: through both rows, then onto the upper one.
            spawn_hero(ctx, vec2(48.0, 100.0), vec2(0.0, -460.0));
        });
    let y = *world.resource::<Heights>().0.last().unwrap();
    assert!((y - 43.0).abs() < 1.0, "on the upper row (its top at 48): {y}");
}

/// A Tiled map of 8 x 6 tiles of 16 px: a row of planks (tile 1, whose shape
/// is its top quarter) at row 2 on layer Planks, a row of plain tiles at row
/// 4 on layer Ledges.
fn level(property: &str) -> String {
    let row = |tile: u32, y: usize| {
        let rows: Vec<String> = (0..6)
            .map(|r| vec![if r == y { tile } else { 0 }.to_string(); 8].join(","))
            .collect();
        rows.join(",\n")
    };
    format!(
        r#"<map version="1.10" orientation="orthogonal" renderorder="right-down" width="8" height="6" tilewidth="16" tileheight="16" infinite="0">
 <tileset firstgid="1" name="t" tilewidth="16" tileheight="16" tilecount="2" columns="2">
  <image source="tiles.png" width="32" height="16"/>
  <tile id="0">
   <properties><property name="one_way" type="bool" value="true"/></properties>
   <objectgroup><object id="1" x="0" y="0" width="16" height="4"/></objectgroup>
  </tile>
 </tileset>
 <layer id="1" name="Planks" width="8" height="6"><data encoding="csv">{}</data></layer>
 <layer id="2" name="Ledges" width="8" height="6">{property}<data encoding="csv">{}</data></layer>
</map>"#,
        row(1, 2),
        row(2, 4)
    )
}

/// The bodies' colliders in a level made of `text`, highest first.
fn ledges_of(name: &str, text: String, options: LevelOptions) -> Vec<(Vec2, Collider)> {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(&folder).unwrap();
    let tiles = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tilemaps/tiles.png");
    std::fs::copy(tiles, folder.join("tiles.png")).unwrap();
    let path = folder.join("level.tmx");
    std::fs::write(&path, text).unwrap();
    let path = path.to_string_lossy().into_owned();
    let mut world = Game::new("level", 1, 1)
        .physics(GRAVITY)
        .run_headless_with(1, move |ctx| {
            ctx.spawn_level_with(&path, Vec2::ZERO, options).unwrap();
        });
    let mut found: Vec<_> = world
        .query::<(&Transform, &Collider)>()
        .iter()
        .map(|(t, c)| (t.position, *c))
        .collect();
    found.sort_by(|a, b| a.0.y.total_cmp(&b.0.y));
    found
}

#[test]
fn a_tiled_level_has_ledges_from_tiles_layers_and_options() {
    let plank = (vec2(64.0, 34.0), Collider::rect(vec2(128.0, 4.0)).one_way(Vec2::NEG_Y));
    let ledge = (vec2(64.0, 72.0), Collider::rect(vec2(128.0, 16.0)).one_way(Vec2::NEG_Y));

    let property = r#"<properties><property name="one_way" type="bool" value="true"/></properties>"#;
    let found = ledges_of("one-way-layer", level(property), LevelOptions::default());
    assert_eq!(found, [plank, ledge], "a tile's shape, joined, and a layer");

    let named = LevelOptions::default().solid("Ledges").one_way("ledges");
    assert_eq!(ledges_of("one-way-named", level(""), named), [plank, ledge], "by name");

    let found = ledges_of("one-way-solid", level(""), LevelOptions::default().solid("Ledges"));
    assert_eq!(found[1].1, Collider::rect(vec2(128.0, 16.0)), "solid stays solid");
}

#[test]
fn a_thin_ledge_catches_a_fast_fall_and_lets_a_fast_jump_by() {
    for (from, velocity, to) in [(0.0, 3000.0, 94.0), (150.0, -3000.0, -1000.0)] {
        let world = Game::new("fast", 1, 1)
            .physics(Vec2::ZERO)
            .sim_system(record)
            .run_headless_with(30, |ctx| {
                ctx.world.spawn((
                    Transform::at(vec2(0.0, 100.0)),
                    Collider::rect(vec2(100.0, 2.0)).one_way(Vec2::NEG_Y),
                ));
                spawn_hero(ctx, vec2(0.0, from), vec2(0.0, velocity));
            });
        let heights = &world.resource::<Heights>().0;
        if velocity > 0.0 {
            assert!((heights[29] - to).abs() < 1.0, "it stopped at {}", heights[29]);
        } else {
            let step = velocity / 60.0;
            for pair in heights.windows(2) {
                assert!((pair[1] - pair[0] - step).abs() < 1.0, "held up at {}", pair[0]);
            }
        }
    }
}
