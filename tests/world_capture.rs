//! World captures (`WorldCapture`): the save, hash and arrangement made
//! later, on another thread, from a capture are those of the world at the
//! capture, while the game goes on changing the world; background saves
//! made this way load back as that state.

use ponko::prelude::*;
use ponko::reflect::{SaveFormat, SaveMigrations, WorldCapture, WorldHashParts, world_hash};
use ponko::sheet::SpriteSheet;
use serde::{Deserialize, Serialize};

#[derive(Component, Clone, Serialize, Deserialize, Debug, PartialEq)]
struct Health(i32);

#[derive(Component, Clone, Serialize, Deserialize)]
struct Name(String);

#[derive(Component, Clone, Serialize, Deserialize)]
enum Mind {
    Idle,
    Walk { to: [f32; 2] },
}

/// Not reflected and not `Clone`: the capture leaves it out.
#[derive(Component)]
struct Socket(#[allow(dead_code)] Box<u32>);

#[derive(Clone, Serialize, Deserialize)]
struct Clock {
    day: u32,
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ponko-capture-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// Reflects the test's types in `world`.
fn reflect(world: &mut World) {
    world.reflect::<Health>();
    world.reflect::<Name>();
    world.reflect::<Mind>();
    world.reflect_resource::<Clock>();
}

/// What a capture must reproduce: the save, the hash parts and the arrangement.
fn state(world: &World) -> (serde_json::Value, WorldHashParts, Vec<u8>) {
    let mut arrangement = Vec::new();
    world.save_arrangement(&mut arrangement);
    (world.save().unwrap(), WorldHashParts::of(world), arrangement)
}

fn captured(capture: &WorldCapture) -> (serde_json::Value, WorldHashParts, Vec<u8>) {
    let mut arrangement = Vec::new();
    capture.save_arrangement(&mut arrangement);
    (capture.save().unwrap(), capture.hash_parts(), arrangement)
}

#[test]
fn a_capture_saves_hashes_and_arranges_like_the_world_at_the_capture() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let world = &mut ctx.world;
        reflect(world);
        world.insert_resource(SaveMigrations::new(2));
        world.insert_resource(Clock { day: 3 });
        // Sprites and animations name their texture through a table the
        // capture shares.
        let sheet = SpriteSheet::new(ctx.gfx.load_texture("crab.png"), 16, 16);
        let mut ids = Vec::new();
        for i in 0..300 {
            let e = world.spawn((ponko::d2::Transform::at(vec2(i as f32, 0.0)), Health(i)));
            match i % 5 {
                0 => drop(world.insert(e, Name(format!("n{i}")))),
                1 => drop(world.insert(e, Mind::Walk { to: [1.0, i as f32] })),
                2 => drop(world.insert(e, Socket(Box::new(i as u32)))),
                3 => {
                    world.insert(e, sheet.sprite(1));
                    world.insert(e, ponko::sheet::Animation::new(sheet, 0..4, 10.0));
                }
                _ => drop(world.insert(e, ponko::reflect::NotSaved)),
            }
            if i % 7 == 0 {
                world.insert(e, Mind::Idle);
            }
            ids.push(e);
        }
        for e in ids.iter().step_by(11) {
            world.despawn(*e);
        }
        let then = state(world);
        assert!(
            then.0["not_saved"]["Socket"].as_u64().unwrap() > 0,
            "{}",
            then.0["not_saved"]
        );
        let mut capture = WorldCapture::new();
        capture.capture(world);
        assert_eq!(capture.uncopied(), None);

        // The game goes on.
        world.query::<&mut Health>().for_each(|h| h.0 += 1);
        world.resource_mut::<Clock>().day = 9;
        world.spawn((Health(-1),));
        world.despawn(ids[1]);
        assert_ne!(state(world).1, then.1);

        let later = std::thread::spawn(move || captured(&capture)).join().unwrap();
        assert!(
            later.0 == then.0,
            "the capture's save differs from the world's at the capture"
        );
        assert_eq!(later.1, then.1);
        assert!(later.2 == then.2, "the capture's arrangement differs");
    });
}

#[test]
fn a_capture_taken_again_follows_the_world() {
    let mut world = World::new();
    reflect(&mut world);
    let mut capture = WorldCapture::new();
    for round in 0..5 {
        for i in 0..50 {
            world.spawn((Health(i + round), Name(format!("{round}"))));
        }
        let gone: Vec<Entity> = world.query::<Entity>().iter().step_by(3).collect();
        for e in gone {
            world.despawn(e);
        }
        if round == 3 {
            world.reflect::<ponko::d2::Transform>();
            world.spawn((ponko::d2::Transform::default(),));
        }
        capture.capture(&world);
        assert_eq!(captured(&capture), state(&world), "round {round}");
    }
}

#[test]
fn a_reflected_component_that_isnt_clone_is_captured_the_slow_way() {
    #[derive(Component, Serialize, Deserialize)]
    struct Handle(u32);
    let mut world = World::new();
    reflect(&mut world);
    world.reflect::<Handle>();
    world.spawn((Health(1), Handle(2)));
    let mut capture = WorldCapture::new();
    capture.capture(&world);
    assert!(capture.uncopied().unwrap().ends_with("Handle"));
    let then = state(&world);
    world.spawn((Health(3),));
    assert_eq!(captured(&capture), then);
    // Without it, captures are copies again.
    let gone: Vec<Entity> = world.query::<(Entity, &Handle)>().iter().map(|(e, _)| e).collect();
    for e in gone {
        world.despawn(e);
    }
    capture.capture(&world);
    assert_eq!(capture.uncopied(), None);
    assert_eq!(captured(&capture), state(&world));
}

/// Moves every entity a little and changes its health, each tick.
fn churn(ctx: &mut Ctx) {
    let tick = ctx.time.sim_tick() as i32;
    ctx.world
        .query::<(&mut ponko::d2::Transform, &mut Health)>()
        .for_each(|(t, h)| {
            t.position.x += 1.0;
            h.0 = h.0.wrapping_mul(31).wrapping_add(tick);
        });
    let e = ctx.world.spawn((Health(tick), Name(format!("t{tick}"))));
    if tick % 2 == 0 {
        ctx.world.despawn(e);
    }
}

#[test]
fn a_background_save_taken_while_systems_mutate_loads_as_its_tick() {
    let dir = temp_dir("mutating");
    const SAVE_AT: u64 = 5;
    let reference = std::sync::Arc::new(std::sync::Mutex::new(None));
    let job = std::sync::Arc::new(std::sync::Mutex::new(None));
    let (r, j) = (reference.clone(), job.clone());
    let end = Game::new("t", 1, 1)
        .data_dir(&dir)
        .sim_system(churn)
        .sim_system(move |ctx: &mut Ctx| {
            if ctx.time.sim_tick() == SAVE_AT {
                ctx.storage.set_save_format(SaveFormat::Binary);
                // The state at this tick, taken with the game paused.
                *r.lock().unwrap() = Some((world_hash(&ctx.world), ctx.world.save().unwrap()));
                *j.lock().unwrap() = Some(ctx.save_world_in_background("slot").unwrap());
            }
        })
        .run_headless_with(40, |ctx| {
            reflect(&mut ctx.world);
            ctx.world.reflect::<ponko::d2::Transform>();
            for i in 0..20_000 {
                ctx.world.spawn((
                    ponko::d2::Transform::at(vec2(i as f32, 0.0)),
                    Health(i),
                    Name(i.to_string()),
                ));
            }
        });
    let job = job.lock().unwrap().take().expect("saved");
    job.wait().expect("written");
    let (hash, save) = reference.lock().unwrap().take().unwrap();
    // The systems went on changing the world after the call.
    assert_ne!(world_hash(&end), hash);
    let bytes = std::fs::read(dir.join("saves/slot.save")).expect("the slot");
    let mut loaded = SaveFormat::decode(&bytes).unwrap();
    // A slot also says when in the game it was saved.
    let beside = loaded.as_object_mut().expect("a save is an object");
    assert_eq!(beside.remove("sim_tick"), Some(SAVE_AT.into()));
    assert!(beside.remove("playtime").is_some());
    assert!(loaded == save, "the background save isn't the world at its tick");
    let mut world = World::new();
    reflect(&mut world);
    world.reflect::<ponko::d2::Transform>();
    world.load(&loaded).unwrap();
    assert_eq!(world_hash(&world), hash);
    let _ = std::fs::remove_dir_all(dir);
}

/// Models name their mesh and material through tables the capture shares.
#[cfg(feature = "3d")]
#[test]
fn a_capture_of_models_saves_like_the_world() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let house = ctx.gfx.load_mesh("models/house.glb");
        let world = &mut ctx.world;
        reflect(world);
        for i in 0..50 {
            let e = world.spawn((ponko::d3::Transform::default(), Health(i)));
            if i % 2 == 0 {
                world.insert(e, ponko::render::Model::new(house));
            }
        }
        let then = state(world);
        assert!(
            then.0.to_string().contains("house.glb"),
            "the models are saved by file name"
        );
        let mut capture = WorldCapture::new();
        capture.capture(world);
        world.query::<&mut Health>().for_each(|h| h.0 = 0);
        assert_eq!(captured(&capture), then);
    });
}
