//! A save knows where the player looked: the 3D camera rigs come back with
//! the world.
#![cfg(feature = "3d")]
// A default and then the fields that differ: what reads best here.
#![allow(clippy::field_reassign_with_default)]

mod common;

use std::time::{Duration, Instant};

use common::TempAsset;
use ponko::camera::CameraTarget;
use ponko::d3::{Behind, FirstPersonCamera, OrbitCamera, ThirdPersonCamera};
use ponko::net::Lockstep;
use ponko::prelude::*;

/// Plays `save`, saves, and gives a new game that loaded it, after `load`.
fn saved_and_loaded(name: &str, save: fn(&mut Ctx), load: fn(&mut Ctx)) -> World {
    let dir = std::env::temp_dir().join(format!("ponko-rigs-{name}-{}", std::process::id()));
    let game = || Game::new("rigs", 320, 180).data_dir(&dir).headless_frames(true);
    let mut frame = 0;
    game()
        .setup(move |ctx: &mut Ctx| {
            ctx.world.spawn((d3::Transform::default(), CameraTarget));
            save(ctx);
        })
        .system(move |ctx: &mut Ctx| {
            frame += 1;
            if frame == 5 {
                ctx.save_world("slot").unwrap();
            }
        })
        .run_headless(6);
    let world = game().run_headless_with(5, move |ctx| {
        ctx.world.insert_resource(FirstPersonCamera::default());
        ctx.load_world("slot").unwrap();
        load(ctx);
    });
    let _ = std::fs::remove_dir_all(&dir);
    world
}

#[test]
fn the_player_looks_where_they_looked_when_they_saved() {
    let turned = |ctx: &mut Ctx| {
        let mut eyes = FirstPersonCamera::default();
        (eyes.yaw, eyes.pitch, eyes.height) = (2.0, -0.4, 1.1);
        ctx.world.insert_resource(eyes);
    };
    let world = saved_and_loaded("first", turned, |ctx| {
        let eyes = ctx.world.resource::<FirstPersonCamera>();
        assert_eq!((eyes.yaw, eyes.pitch, eyes.height), (2.0, -0.4, 1.1));
        assert!(!eyes.started && eyes.current == Vec2::ZERO, "it cuts there");
    });
    let eyes = world.resource::<FirstPersonCamera>();
    assert_eq!(eyes.current, vec2(2.0, -0.4), "and the camera follows");

    // A game that wants to can turn the player itself.
    let world = saved_and_loaded("own", turned, |ctx| {
        ctx.world.resource_mut::<FirstPersonCamera>().yaw = 0.5;
    });
    assert_eq!(world.resource::<FirstPersonCamera>().yaw, 0.5);
}

#[test]
fn the_other_rigs_come_back_whole_but_not_in_motion() {
    let world = saved_and_loaded(
        "third",
        |ctx| {
            let mut rig = ThirdPersonCamera::default();
            (rig.yaw, rig.distance) = (1.0, 3.0);
            rig.behind = Some(Behind::vehicle());
            #[cfg(feature = "physics3d")]
            {
                rig.walls = ["wall", "ground"].into();
            }
            rig.kick(0.3, 100.0);
            ctx.world.insert_resource(rig);
        },
        |ctx| {
            let rig = ctx.world.resource::<ThirdPersonCamera>();
            assert_eq!((rig.yaw, rig.distance), (1.0, 3.0));
            assert_eq!(rig.behind, Some(Behind::vehicle()));
            #[cfg(feature = "physics3d")]
            assert_eq!(rig.walls, ["wall", "ground"].into());
            assert_eq!(rig.look_state, Default::default(), "no kick to give back");
        },
    );
    assert!(
        world.get_resource::<FirstPersonCamera>().is_none(),
        "the rig of the save is the only one"
    );
    let orbit = |ctx: &mut Ctx| {
        let mut orbit = OrbitCamera::new(vec3(1.0, 2.0, 3.0), 7.0);
        orbit.yaw = -1.0;
        ctx.world.insert_resource(orbit);
    };
    let world = saved_and_loaded("orbit", orbit, |ctx| {
        let orbit = ctx.world.resource::<OrbitCamera>();
        assert_eq!((orbit.yaw, orbit.distance), (-1.0, 7.0));
    });
    assert!(world.get_resource::<OrbitCamera>().is_some());
}

#[test]
fn a_level_file_leaves_the_rig_alone() {
    let level = TempAsset::new("rigs.json");
    let name = level.name().to_string();
    Game::new("rigs", 1, 1).run_headless_with(0, move |ctx| {
        ctx.world.spawn((d3::Transform::default(),));
        let mut eyes = FirstPersonCamera::default();
        eyes.yaw = 1.0;
        ctx.world.insert_resource(eyes);
        ctx.save_scene(&name).unwrap();
        ctx.world.resource_mut::<FirstPersonCamera>().yaw = 2.0;
        ctx.load_scene(&name).unwrap();
        assert_eq!(ctx.world.resource::<FirstPersonCamera>().yaw, 2.0);
    });
    assert!(!level.read().contains("FirstPersonCamera"));
}

/// Plays along as one of two players who look another way each, and says
/// which way the player looked in their first tick and at the end, with the
/// hash of the world then, and how the levels of that machine began.
fn player_looking(yaw: f32, net: Lockstep) -> (f32, f32, u64, Vec<LevelWhy>) {
    const END: u64 = 400;
    let too_long = Instant::now() + Duration::from_secs(30);
    let mut joined = None;
    let (tell, told) = std::sync::mpsc::channel();
    let began = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = began.clone();
    Game::new("rigs", 1, 1)
        .lockstep(net)
        .on_level(move |_, level| log.borrow_mut().push(level.why))
        .sim_system(move |ctx: &mut Ctx| {
            assert!(Instant::now() < too_long, "the two never got to the end");
            ctx.net.lockstep.set_input(&0u8);
            let looks = ctx.world.resource::<FirstPersonCamera>().yaw;
            let joined = *joined.get_or_insert(looks);
            if ctx.time.sim_tick() == END {
                let hash = ponko::reflect::world_hash(&ctx.world);
                tell.send((joined, looks, hash, began.borrow().clone())).unwrap();
                ctx.quit();
            }
            // Slow enough for the second player to get in.
            std::thread::sleep(Duration::from_millis(1));
        })
        .run_headless_with(u64::MAX, move |ctx| {
            ctx.world.spawn((d3::Transform::default(),));
            let mut eyes = FirstPersonCamera::default();
            eyes.yaw = yaw;
            ctx.world.insert_resource(eyes);
        });
    told.try_recv().expect("the game got to its end")
}

/// A session refuses to load a save, so the world a player gets when they
/// join is the one that could turn them.
#[test]
fn who_joins_a_game_looks_their_own_way() {
    let mut nets = Lockstep::loopback(2);
    let joins = nets.pop().unwrap();
    let host = nets.pop().unwrap().start_with(1);
    let host = std::thread::spawn(move || player_looking(1.0, host));
    let joins = std::thread::spawn(move || player_looking(2.0, joins));
    let (host, joins) = (host.join().unwrap(), joins.join().unwrap());
    assert_eq!((host.0, joins.0), (1.0, 2.0), "the host's world came without its view");
    assert_eq!((host.1, joins.1), (1.0, 2.0));
    assert_eq!(host.2, joins.2, "where a player looks isn't part of the shared world");
    assert_eq!(host.3, [], "no level for who was there");
    assert_eq!(joins.3, [LevelWhy::Joined]);
}
