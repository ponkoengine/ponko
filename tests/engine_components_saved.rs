//! Components of the engine that hold settings of a level: what floats,
//! conveyors, nav agents and nav obstacles are in saves, prefabs and tools,
//! with nothing to register.
#![cfg(all(feature = "physics3d", feature = "navmesh"))]

mod common;

use common::TempAsset;
use ponko::d3::{Collider, ContactModifier, NavAgent, NavAgentStatus, NavMesh, NavObstacle, RigidBody, Transform};
use ponko::nav::{NavBakeSettings, NavSource};
use ponko::prelude::*;
use ponko::reflect::{SaveFormat, world_hash};
use ponko::render::MeshData;
use ponko::water::{Buoyancy, Water, WaterDesc, WaterPlugin, Waves};
use serde_json::json;

/// Saves the world and loads it as a file would.
fn save_and_load(ctx: &mut Ctx) {
    let bytes = SaveFormat::Binary.encode(&ctx.world.save().unwrap());
    ctx.world.load(&SaveFormat::decode(&bytes).unwrap()).unwrap();
}

/// The same, as for a player who joins a lockstep game: the loaded world
/// has the hash of the saved one.
fn save_and_join(ctx: &mut Ctx) {
    let hash = world_hash(&ctx.world);
    save_and_load(ctx);
    assert_eq!(world_hash(&ctx.world), hash);
}

/// A floor, with a wall across most of it if `wall`.
fn ground(wall: bool) -> NavMesh {
    let mut sources = vec![NavSource::from_mesh(&MeshData::plane(20.0), Transform::default())];
    if wall {
        let block = Transform {
            scale: vec3(1.0, 1.0, 6.0),
            ..Transform::at(vec3(0.0, 1.0, -2.0))
        };
        sources.push(NavSource::from_mesh(&MeshData::cube(2.0), block));
    }
    NavMesh::bake(&sources, NavBakeSettings::default()).unwrap()
}

/// Two guards that walk around a crate, the second sent back on the way.
/// `at`: when `then` happens. Where they were after each tick.
fn patrol(at: u64, then: fn(&mut Ctx)) -> Vec<Vec<Vec3>> {
    #[derive(Default)]
    struct Seen(Vec<Vec<Vec3>>);
    let world = Game::new("patrol", 1, 1)
        .sim_system(systems::step_navmesh3d)
        .sim_system(move |ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            if tick == 130 {
                let agent = ctx.world.query::<(Entity, &NavAgent)>().iter().map(|(e, _)| e).max();
                let agent = ctx.world.get_mut::<NavAgent>(agent.unwrap()).unwrap();
                agent.destination = Some(vec3(-7.0, 0.0, 1.0));
            }
            if tick == at {
                then(ctx);
            }
            let mut guards: Vec<(Entity, Vec3)> = Vec::new();
            for (e, t, _) in ctx.world.query::<(Entity, &Transform, &NavAgent)>().iter() {
                guards.push((e, t.position));
            }
            guards.sort_by_key(|g| g.0);
            let places = guards.into_iter().map(|g| g.1).collect();
            ctx.world.resource_mut::<Seen>().0.push(places);
        })
        .run_headless_with(500, |ctx| {
            ctx.world.insert_resource(Seen::default());
            ctx.world.insert_resource(ground(false));
            ctx.world
                .spawn((NavObstacle::cuboid(vec3(0.0, 0.5, 0.0), vec3(2.0, 2.0, 6.0)),));
            for z in [0.3, 1.0] {
                let agent = NavAgent {
                    destination: Some(vec3(7.0, 0.0, z)),
                    ..Default::default()
                };
                ctx.world.spawn((Transform::at(vec3(-7.0, 0.0, z)), agent));
            }
        });
    world.resource::<Seen>().0.clone()
}

#[test]
fn guards_walk_on_after_a_load_as_if_there_was_none() {
    let without = patrol(u64::MAX, |_| {});
    let end = without.last().unwrap();
    assert!(end[0].distance(vec3(7.0, 0.0, 0.3)) < 0.3, "{end:?}");
    assert!(end[1].distance(vec3(-7.0, 0.0, 1.0)) < 0.3, "{end:?}");
    // Around the crate: no closer to its middle than its corner.
    assert!(without.iter().flatten().all(|p| p.x.abs() > 0.9 || p.z.abs() > 2.9));
    for at in [0, 25, 120, 131, 390] {
        let with = patrol(at, save_and_join);
        let differ = without.iter().zip(&with).position(|(a, b)| a != b);
        assert_eq!(differ, None, "a load at tick {at}");
    }
}

#[test]
fn a_guard_finds_another_way_when_the_ground_of_the_save_has_changed() {
    let walked = patrol(20, |ctx| {
        let save = ctx.world.save().unwrap();
        ctx.world.load(&save).unwrap();
        ctx.world.insert_resource(ground(true));
    });
    // The wall is in the way for z from -8 to 4.
    let crossed = walked.iter().flatten().filter(|p| p.x.abs() < 0.9);
    assert!(crossed.clone().count() > 0, "they got past it");
    for p in crossed {
        assert!(p.z > 3.9 || p.z < -7.9, "through the wall at {p}");
    }
    let end = walked.last().unwrap();
    assert!(end[0].distance(vec3(7.0, 0.0, 0.3)) < 0.3, "{end:?}");
}

#[test]
fn a_guard_in_a_crowd_arrives_after_a_load() {
    let there = vec3(6.0, 0.0, 0.0);
    let mut world = Game::new("crowd", 1, 1)
        .sim_system(systems::step_navmesh3d)
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 60 {
                save_and_load(ctx);
            }
        })
        .run_headless_with(500, |ctx| {
            ctx.world.insert_resource(ground(false));
            let agent = NavAgent {
                destination: Some(there),
                avoidance: true,
                ..Default::default()
            };
            ctx.world.spawn((Transform::at(vec3(-6.0, 0.0, 0.0)), agent));
        });
    let (at, status) = world
        .query::<(&Transform, &NavAgent)>()
        .iter()
        .map(|(t, a)| (t.position, a.status()))
        .next()
        .unwrap();
    assert_eq!(status, NavAgentStatus::Arrived);
    assert!(at.distance(there) < 0.5, "{at}");
}

#[test]
fn boats_float_and_conveyors_run_after_a_load() {
    fn pond(ctx: &mut Ctx) {
        let still = WaterDesc::lake(Vec2::ZERO, vec2(40.0, 40.0), 2.0).with_waves(Waves::none());
        Water::spawn(ctx, still);
    }
    #[derive(Component, serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Debug)]
    enum Thing {
        Boat,
        Parcel,
    }
    let mut world = Game::new("harbour", 64, 64)
        .physics3d(vec3(0.0, -9.81, 0.0))
        .plugin(WaterPlugin)
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 60 {
                save_and_load(ctx);
                pond(ctx); // the game's level makes the water
            }
        })
        .run_headless_with(400, |ctx| {
            pond(ctx);
            let size = vec3(1.0, 0.8, 1.0);
            ctx.world.spawn((
                Thing::Boat,
                Transform::at(vec3(0.0, 2.2, 0.0)),
                RigidBody::dynamic(),
                Collider::cuboid(size).density(500.0),
                Buoyancy::cuboid(size),
            ));
            ctx.world.spawn((
                Transform::at(vec3(0.0, 9.9, 100.0)),
                RigidBody::fixed(),
                Collider::cuboid(vec3(60.0, 0.2, 2.0)),
                ContactModifier::conveyor(vec3(1.0, 0.0, 0.0)),
            ));
            ctx.world.spawn((
                Thing::Parcel,
                Transform::at(vec3(-10.0, 10.3, 100.0)),
                RigidBody::dynamic(),
                Collider::cuboid(Vec3::splat(0.5)),
            ));
        });
    for (thing, t) in world.query::<(&Thing, &Transform)>().iter() {
        let p = t.position;
        match thing {
            // Half under, as its density says.
            Thing::Boat => assert!((p.y - 2.0).abs() < 0.05, "the boat is at {p}"),
            // A metre per second, most of 400 ticks.
            Thing::Parcel => assert!(p.x > -5.5 && p.y > 10.0, "the parcel is at {p}"),
        }
    }
}

#[test]
fn prefabs_and_tools_hold_them_and_a_file_names_only_what_it_changes() {
    let file = TempAsset::with_contents(
        "harbour_parts.json",
        &json!({
            "format": "ponko-prefab",
            "version": 1,
            "components": {
                "Transform3D": {},
                "Buoyancy": { "points": [[0.0, 0.0, 0.0]], "volume": 2.0, "height": 1.0 },
                "ContactModifier3D": { "surface_velocity": [0.0, 0.0, 3.0] },
                "NavAgent3D": { "speed": 2.0 },
                "NavObstacle3D": { "center": [1.0, 0.0, 0.0], "size": [2.0, 2.0, 2.0] },
            },
        })
        .to_string(),
    );
    Game::new("parts", 1, 1)
        .physics3d(Vec3::ZERO)
        .run_headless_with(0, move |ctx| {
            let e = ctx.spawn_prefab(file.name(), vec3(4.0, 0.0, 0.0)).unwrap();
            let floats = Buoyancy::points(vec![Vec3::ZERO], 2.0, 1.0);
            assert_eq!(ctx.world.get::<Buoyancy>(e), Some(&floats));
            let belt = ContactModifier::conveyor(vec3(0.0, 0.0, 3.0));
            assert_eq!(ctx.world.get::<ContactModifier>(e), Some(&belt));
            let agent = ctx.world.get::<NavAgent>(e).unwrap();
            assert_eq!(
                (agent.speed, agent.radius, agent.status()),
                (2.0, 0.3, NavAgentStatus::Idle)
            );
            let block = NavObstacle::cuboid(Vec3::X, Vec3::splat(2.0));
            assert_eq!(ctx.world.get::<NavObstacle>(e), Some(&block));

            save_and_join(ctx);
            assert_eq!(ctx.world.get::<Buoyancy>(e), Some(&floats));
            assert_eq!(ctx.world.get::<ContactModifier>(e), Some(&belt));
            assert_eq!(ctx.world.get::<NavObstacle>(e), Some(&block));

            // As the inspector edits them. An agent that no step saw has no
            // route to show.
            let mut agent = ctx.world.get_json(e, "NavAgent3D").unwrap();
            assert!(agent.get("state").is_none(), "{agent}");
            agent["destination"] = json!([5.0, 0.0, 5.0]);
            ctx.world.set_json(e, "NavAgent3D", agent).unwrap();
            let agent = ctx.world.get::<NavAgent>(e).unwrap();
            assert_eq!(agent.destination, Some(vec3(5.0, 0.0, 5.0)));
            let mut wedge = ctx.world.get_json(e, "NavObstacle3D").unwrap();
            wedge["shape"] = json!({ "Convex": [[-1.0, 0.0], [1.0, 0.0], [0.0, 2.0]] });
            ctx.world.set_json(e, "NavObstacle3D", wedge.clone()).unwrap();
            assert_eq!(ctx.world.get_json(e, "NavObstacle3D").unwrap(), wedge);
            wedge["shape"] = json!({ "Convex": [[-1.0, 0.0], [1.0, 0.0]] });
            let error = ctx.world.set_json(e, "NavObstacle3D", wedge).unwrap_err();
            assert!(error.to_string().contains("3 to 8 points"), "{error}");
        });
}

/// Hangs a cup in the character's hand, as a game does after a load.
fn hand_over(ctx: &mut Ctx, who: Entity) {
    let skeleton = ctx
        .world
        .get::<ponko::anim::Skeleton>(who)
        .expect("a skeleton right after the load");
    let hand = skeleton.find("Wrist.R").unwrap();
    ctx.world
        .spawn((Transform::default(), ponko::anim::AttachToJoint::new(who, hand)));
}

#[test]
fn a_loaded_character_has_its_skeleton_at_once_and_the_save_says_nothing_is_missing() {
    let dir = std::env::temp_dir().join(format!("ponko-saved-character-{}", std::process::id()));
    Game::new("hero", 1, 1).data_dir(&dir).run_headless_with(0, |ctx| {
        let look = ctx.gfx.load_character("shard_grove/warden.glb");
        let who = ctx.world.spawn((Transform::default(), look));
        hand_over(ctx, who);
        assert_eq!(ctx.world.save().unwrap()["not_saved"], json!({}));
        ctx.save_world("run").unwrap();
        ctx.world.despawn(who);
        ctx.load_world("run").unwrap();
        hand_over(ctx, who);
    });
    let _ = std::fs::remove_dir_all(dir);
}
