//! Collision layers by name (features `physics` and `physics3d`): one table
//! for bodies, characters, queries, tiles and files, in 2D and 3D.
#![cfg(all(feature = "physics", feature = "physics3d"))]

use ponko::collision::{CollisionGroups, CollisionLayer};
use ponko::prelude::*;
use ponko::reflect::component_list;
use ponko::tilemap::LevelOptions;
use ponko::{d2, d3};

mod common;
use common::TempAsset;

/// Enemies walk through walls; bullets through each other; ghosts through
/// everything.
fn layers() -> CollisionLayers {
    let table = CollisionLayers::new(["player", "enemy", "bullet", "wall", "ghost"])
        .ignore("enemy", "wall")
        .ignore("bullet", "bullet");
    ["default", "player", "enemy", "bullet", "wall", "ghost"]
        .iter()
        .fold(table, |table, other| table.ignore("ghost", other))
}

fn game() -> Game {
    Game::new("layers", 1, 1)
        .physics(vec2(0.0, 980.0))
        .physics3d(vec3(0.0, -10.0, 0.0))
        .collision_layers(layers())
}

fn spawn_floors(ctx: &mut Ctx) {
    ctx.world.spawn((
        d2::Transform::at(vec2(0.0, 100.0)),
        d2::Collider::rect(vec2(800.0, 20.0)).layer("wall"),
    ));
    ctx.world.spawn((
        d3::Transform::at(vec3(0.0, -2.0, 0.0)),
        d3::Collider::cuboid(vec3(80.0, 1.0, 80.0)).layer("wall"),
    ));
}

fn ball2(ctx: &mut Ctx, x: f32, layer: impl Into<CollisionLayer>) -> Entity {
    let body = d2::RigidBody::dynamic();
    ctx.world.spawn((
        d2::Transform::at(vec2(x, 0.0)),
        body,
        d2::Collider::circle(5.0).layer(layer),
    ))
}

fn ball3(ctx: &mut Ctx, x: f32, layer: &str) -> Entity {
    let body = d3::RigidBody::dynamic();
    let at = d3::Transform::at(vec3(x, 0.0, 0.0));
    ctx.world.spawn((at, body, d3::Collider::sphere(0.5).layer(layer)))
}

/// Whether what started at height 0 went past the floor below it.
fn fell(world: &World, e: Entity) -> bool {
    match world.get::<d2::Transform>(e) {
        Some(flat) => flat.position.y > 150.0,
        None => world.get::<d3::Transform>(e).unwrap().position.y < -5.0,
    }
}

#[test]
fn names_decide_what_touches_in_2d_and_3d() {
    let mut held = Vec::new();
    let mut through = Vec::new();
    let world = game().run_headless_with(120, |ctx| {
        spawn_floors(ctx);
        held.push(ball2(ctx, 0.0, "player"));
        held.push(ball2(ctx, 40.0, "default"));
        held.push(ball2(ctx, 80.0, CollisionGroups::new(1, u32::MAX)));
        held.push(ball3(ctx, 0.0, "player"));
        through.push(ball2(ctx, 120.0, "enemy"));
        through.push(ball2(ctx, 160.0, "ghost"));
        through.push(ball2(ctx, 200.0, CollisionGroups::NONE));
        through.push(ball3(ctx, 5.0, "enemy"));
        for (x, layer, list) in [(10.0, "player", &mut held), (15.0, "enemy", &mut through)] {
            let walker = d3::Character::new(1.8, 0.3).layer(layer);
            list.push(ctx.world.spawn((d3::Transform::at(vec3(x, 0.0, 0.0)), walker)));
        }
    });
    for e in held {
        assert!(!fell(&world, e), "{e:?} stays on the floor");
    }
    for e in through {
        assert!(fell(&world, e), "{e:?} goes through the floor");
    }
}

#[test]
fn a_pair_changed_while_the_game_runs_wakes_what_rests_on_it() {
    let (mut flat, mut solid) = (None, None);
    let world = game()
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 300 {
                let layers = ctx.world.resource_mut::<CollisionLayers>();
                layers.set_touch("player", "wall", false).unwrap();
            }
        })
        .run_headless_with(420, |ctx| {
            spawn_floors(ctx);
            flat = Some(ball2(ctx, 0.0, "player"));
            solid = Some(ball3(ctx, 0.0, "player"));
        });
    assert!(fell(&world, flat.unwrap()) && fell(&world, solid.unwrap()));
}

#[test]
fn queries_see_the_layers_they_name() {
    let mut spawned = Vec::new();
    let mut world = game()
        .physics(Vec2::ZERO)
        .physics3d(Vec3::ZERO)
        .sim_system(|ctx: &mut Ctx| {
            type Names = &'static [&'static str];
            let asked: [Names; 4] = [&["wall"], &["wall", "ghost"], &["wal"], &[]];
            let mut seen = Vec::new();
            for names in asked {
                let (mut flat, mut solid) = (Vec::new(), Vec::new());
                let filter = d2::QueryFilter::default().layers(names);
                ctx.physics
                    .cast_ray_all(vec2(0.0, 0.0), Vec2::X, 1000.0, filter, &mut flat);
                let filter = d3::QueryFilter::default().layers(names);
                ctx.physics3d.overlap_sphere(Vec3::ZERO, 100.0, filter, &mut solid);
                solid.sort_unstable();
                seen.push(flat.iter().map(|hit| hit.entity).chain(solid).collect::<Vec<_>>());
            }
            let all = ctx
                .physics
                .cast_ray(Vec2::ZERO, Vec2::X, 1000.0, d2::QueryFilter::default());
            ctx.world.insert_resource((seen, all.map(|hit| hit.entity)));
        })
        .run_headless_with(2, |ctx| {
            for (i, layer) in ["ghost", "player", "wall"].into_iter().enumerate() {
                let x = i as f32 * 20.0 + 20.0;
                let flat = ctx
                    .world
                    .spawn((d2::Transform::at(vec2(x, 0.0)), d2::Collider::circle(5.0).layer(layer)));
                let solid = ctx.world.spawn((
                    d3::Transform::at(vec3(x, 0.0, 0.0)),
                    d3::Collider::sphere(1.0).layer(layer),
                ));
                spawned.push([flat, solid]);
            }
        });
    let [ghost, _, wall] = spawned[..] else { unreachable!() };
    let (seen, all) = world.remove_resource::<(Vec<Vec<Entity>>, Option<Entity>)>().unwrap();
    assert_eq!(seen[0], [wall[0], wall[1]], "only walls");
    assert_eq!(
        seen[1],
        [ghost[0], wall[0], ghost[1], wall[1]],
        "ghosts too, which touch nothing"
    );
    assert!(seen[2].is_empty() && seen[3].is_empty(), "no such layer, no layer");
    assert_eq!(all, Some(ghost[0]), "every layer by default");
}

#[test]
fn files_name_the_layer() {
    let prefab = TempAsset::with_contents(
        "shot.json",
        r#"{ "format": "ponko-prefab", "version": 1, "components": {
            "Transform2D": {},
            "Collider": { "shape": { "Circle": { "radius": 4.0 } }, "layer": "bullet" }
        } }"#,
    );
    let mut shot = None;
    let mut world = game().run_headless_with(1, |ctx| {
        shot = Some(ctx.spawn_prefab(prefab.name(), d2::Transform::default()).unwrap());
    });
    let collider = world.get::<d2::Collider>(shot.unwrap()).unwrap();
    assert_eq!(collider.layer.name(), Some("bullet"));
    let saved = world.save().unwrap().to_string();
    assert!(saved.contains(r#""layer":"bullet""#), "{saved}");

    // What an editor offers: the game's own names.
    let list = component_list(&mut world).to_string();
    let names = r#""enum":["default","player","enemy","bullet","wall","ghost"]"#;
    assert!(list.contains(names), "{list}");
}

#[test]
fn a_tiled_property_names_the_layer_of_solid_tiles() {
    let tiles = TempAsset::new("tiles.png");
    std::fs::write(tiles.path(), include_bytes!("fixtures/tilemaps/tiles.png")).unwrap();
    let image = tiles.name();
    let map = TempAsset::with_contents(
        "layers.tmx",
        &format!(
            r#"<map version="1.10" orientation="orthogonal" width="3" height="1" tilewidth="16" tileheight="16">
 <tileset firstgid="1" name="t" tilewidth="16" tileheight="16" tilecount="4" columns="4">
  <image source="{image}" width="64" height="16"/>
  <tile id="1"><properties><property name="collision_layer" value="enemy"/></properties></tile>
 </tileset>
 <layer id="1" name="ground" width="3" height="1">
  <properties><property name="solid" type="bool" value="true"/><property name="collision_layer" value="wall"/></properties>
  <data encoding="csv">1,1,2</data>
 </layer>
</map>"#
        ),
    );
    let mut world = game().run_headless_with(1, |ctx| {
        ctx.spawn_level_with(map.name(), Vec2::ZERO, LevelOptions::default())
            .unwrap();
    });
    let mut found: Vec<(f32, Option<&str>)> = world
        .query::<(&d2::Transform, &d2::Collider)>()
        .iter()
        .map(|(t, c)| (t.position.x, c.layer.name()))
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(
        found,
        [(16.0, Some("wall")), (40.0, Some("enemy"))],
        "a tile's own name wins"
    );
}

/// What `why_no_contact` says of the two that `spawn` makes.
fn why(spawn: impl Fn(&mut Ctx) -> [Entity; 2] + 'static) -> String {
    let world = game()
        .physics(Vec2::ZERO)
        .physics3d(Vec3::ZERO)
        .sim_system(|ctx: &mut Ctx| {
            let [a, b] = *ctx.world.resource::<[Entity; 2]>();
            let reasons = ctx.why_no_contact(a, b);
            assert_eq!(reasons.len(), ctx.why_no_contact(b, a).len());
            ctx.world.insert_resource(reasons);
        })
        .run_headless_with(2, move |ctx| {
            let pair = spawn(ctx);
            ctx.world.insert_resource(pair);
        });
    world.resource::<Vec<String>>().join("\n")
}

#[test]
fn it_says_why_two_things_dont_touch() {
    let wall = |ctx: &mut Ctx, x: f32| {
        let shape = d2::Collider::circle(5.0).layer("wall");
        ctx.world.spawn((d2::Transform::at(vec2(x, 0.0)), shape))
    };
    let says = |text: &str, wanted: &str| assert!(text.contains(wanted), "{wanted:?} in:\n{text}");

    says(
        &why(move |ctx| [ball2(ctx, 0.0, "enemy"), wall(ctx, 0.0)]),
        "the layers \"enemy\" and \"wall\" pass through each other",
    );
    says(
        &why(move |ctx| [ball3(ctx, 0.0, "bullet"), ball3(ctx, 0.2, "bullet")]),
        "colliders on the layer \"bullet\" pass through each other",
    );
    let groups = CollisionGroups::new(1 << 9, 1 << 9);
    says(
        &why(move |ctx| [ball2(ctx, 0.0, groups), wall(ctx, 0.0)]),
        "has none of the groups",
    );
    says(
        &why(move |ctx| [ball2(ctx, 0.0, "playr"), wall(ctx, 40.0)]),
        "did you mean \"player\"?",
    );
    says(
        &why(move |ctx| [ball2(ctx, 0.0, "player"), wall(ctx, 40.0)]),
        "30.0 px apart",
    );
    says(
        &why(move |ctx| [wall(ctx, 0.0), wall(ctx, 0.0)]),
        "both are fixed bodies",
    );
    says(
        &why(move |ctx| [ball2(ctx, 0.0, "player"), wall(ctx, 0.0)]),
        "they touch now",
    );
    says(
        &why(move |ctx| [ball2(ctx, 0.0, "player"), ball3(ctx, 0.0, "player")]),
        "the two physics worlds don't meet",
    );
    says(
        &why(move |ctx| [wall(ctx, 0.0), ctx.world.spawn((d2::Transform::default(),))]),
        "has no Collider",
    );
    says(
        &why(move |ctx| {
            let gone = wall(ctx, 0.0);
            ctx.world.despawn(gone);
            [gone, wall(ctx, 0.0)]
        }),
        "is despawned",
    );
    says(
        &why(move |ctx| {
            let coin = d2::Collider::circle(5.0).sensor();
            let coin = ctx.world.spawn((d2::Transform::default(), coin));
            [coin, ball2(ctx, 0.0, "player")]
        }),
        "is a sensor",
    );
}
