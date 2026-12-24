//! Rooms, doors and walls as they are heard. The level
//! (`assets/levels/rooms.json`) has a wooden room, a bathroom, a cellar, a
//! hall and a meadow, and a door between each; nothing here says what is
//! heard where. Listen with headphones.
//!
//! WASD and the mouse walk, E opens and shuts the door in front, C claps.
//!
//!   `cargo run --example sound_rooms --features physics3d`
use ponko::d3::*;
use ponko::hierarchy::EntityName;
use ponko::prelude::*;
use std::f32::consts::TAU;

const RATE: u32 = 44_100;

/// A door's hinge, and how far it is open: 0 shut, 1 open.
#[derive(Component)]
struct Door {
    shut: Transform,
    hinge: Vec3,
    open: f32,
    goal: f32,
}

struct Clap(Sound);

/// A sound from a formula of the seconds, `length` of them.
fn made(ctx: &mut Ctx, length: f32, at: impl Fn(f32) -> f32) -> Sound {
    let count = (length * RATE as f32) as u32;
    let samples: Vec<f32> = (0..count).map(|i| at(i as f32 / RATE as f32)).collect();
    ctx.audio.create(RATE, &samples)
}

/// Hiss: another number for every moment.
fn hiss(t: f32) -> f32 {
    ((t * 12_989.8).sin() * 43_758.547).fract()
}

fn setup(ctx: &mut Ctx) {
    ctx.load_scene("levels/rooms.json").expect("the level loads");
    ctx.world.insert_resource(FirstPersonCamera::default());

    // A drip, a clock and a music box, each at its place in the level.
    let drip = |t: f32| (TAU * (900.0 + 2_600.0 * t) * t).sin() * (-t * 45.0).exp();
    let tap = made(ctx, 1.3, move |t| 0.7 * drip(t) + 0.4 * drip((t - 0.55).max(0.0)));
    let tick = |t: f32| hiss(t) * (-t * 260.0).exp() + (TAU * 2_100.0 * t).sin() * (-t * 120.0).exp();
    let clock = made(ctx, 1.0, move |t| 0.6 * tick(t % 0.5));
    let notes = [0, 4, 7, 12, 11, 7, 4, 7, 5, 9, 12, 9, 7, 4, 2, -1];
    let music_box = made(ctx, 0.35 * notes.len() as f32, move |t| {
        let (note, t) = (notes[(t / 0.35) as usize % notes.len()], t % 0.35);
        let hz = 523.25 * 2f32.powf(note as f32 / 12.0);
        let ring = |n: f32, fade: f32| (TAU * hz * n * t).sin() * (-t * fade).exp();
        0.4 * (t * 400.0).min(1.0) * (ring(1.0, 6.0) + 0.5 * ring(3.0, 14.0) + 0.3 * ring(5.4, 30.0)) * (1.0 - t / 0.35)
    });
    for (name, sound) in [("Tap", tap), ("Clock", clock), ("Music box", music_box)] {
        let mut names = ctx.world.query::<(Entity, &EntityName)>();
        let source = names.iter().find(|(_, n)| n.0 == name).expect("the level has it").0;
        let settings = AudioSettings::default()
            .with_sound(SoundParams::default().with_looping(true))
            .with_max_distance(40.0);
        ctx.world.insert(source, AudioSource::new(sound, settings));
    }
    let clap = made(ctx, 0.12, |t| 0.9 * hiss(t) * (-t * 60.0).exp());
    ctx.world.insert_resource(Clap(clap));

    let mut doors = Vec::new();
    for (entity, place, name) in ctx.world.query::<(Entity, &Transform, &EntityName)>().iter() {
        if name.0 == "Door" {
            // At one end of the longer side.
            let along = if place.scale.x > place.scale.z {
                Vec3::X
            } else {
                Vec3::Z
            };
            let hinge = place.position - along * 0.5;
            doors.push((
                entity,
                Door {
                    shut: *place,
                    hinge,
                    open: 0.0,
                    goal: 0.0,
                },
            ));
        }
    }
    for (entity, door) in doors {
        ctx.world.insert(entity, door);
    }

    let mut map = ActionMap::default();
    map.move2d("walk");
    map.button("door", (Key::E, GamepadButton::South));
    map.button("clap", (Key::C, GamepadButton::West));
    map.button("quit", (Key::Escape, GamepadButton::Start));
    ctx.input.set_actions(map);
    ctx.input.capture_mouse(true);
}

fn walk(ctx: &mut Ctx) {
    let axis = ctx.input.action_axis2("walk");
    let wish = ctx.world.resource::<FirstPersonCamera>().walk_direction(axis) * 3.0;
    ctx.world.query::<&mut Character>().for_each(|walker| {
        (walker.velocity.x, walker.velocity.z) = (wish.x, wish.z);
    });
    let dt = ctx.time.dt();
    ctx.world
        .query::<(&mut Transform, &mut Door)>()
        .for_each(|(place, door)| {
            let step = dt / 1.2; // a door takes 1.2 seconds
            door.open += (door.goal - door.open).clamp(-step, step);
            let turn = Quat::from_rotation_y(door.open * 1.6);
            place.rotation = turn * door.shut.rotation;
            place.position = door.hinge + turn * (door.shut.position - door.hinge);
        });
}

fn hands(ctx: &mut Ctx) {
    let keys = "WASD: walk    E: door    C: clap    Escape: quit";
    ctx.gfx.draw_text(keys, vec2(20.0, 20.0), 20.0, Color::WHITE);
    ctx.world.resource_mut::<FirstPersonCamera>().look_input(&ctx.input);
    let eye = ctx.scene3d.camera.position;
    if ctx.input.action_pressed("door") {
        let mut doors = ctx.world.query::<&mut Door>();
        // The nearest, rather one in front.
        let ahead = eye + ctx.scene3d.camera.forward() * 1.5;
        let far = |door: &&mut Door| door.shut.position.distance(ahead);
        if let Some(door) = doors.iter().min_by(|a, b| far(a).total_cmp(&far(b))) {
            door.goal = 1.0 - door.goal;
        }
    }
    if ctx.input.action_pressed("clap") {
        let clap = ctx.world.resource::<Clap>().0;
        let hands = eye + ctx.scene3d.camera.rotation * vec3(0.0, -0.3, -0.5);
        ctx.audio.play_at(clap, hands, AudioSettings::default());
    }
    if ctx.input.action_pressed("quit") {
        ctx.quit();
    }
}

fn main() {
    Game::new("Ponko: rooms, doors and walls", 1280, 720)
        .physics3d(vec3(0.0, -9.81, 0.0))
        .setup(setup)
        .sim_system(walk)
        .system(hands)
        .run();
}
